//! QA harness for black-box xtt-server tests.
//!
//! * [`TestServer`] spawns the real `xtt-server` binary on a free port with a temp SQLite DB
//!   (env: `XTT_ADDR`, `XTT_DB`, `XTT_WEB_DIR`). Override the binary with `XTT_SERVER_BIN`.
//! * [`Client`] is a minimal protocol client that keeps a materialized `xtt_doc::Document`
//!   exactly like the real client is supposed to (optimistic local apply, pending queue, seq).
//! * [`export`] fetches `/api/boards/{id}/export` and parses it (JSON array, JSON
//!   `{ "elements": [...] }`, or postcard `Vec<Element>`).

use futures::{SinkExt, StreamExt};
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use xtt_doc::*;
use xtt_protocol::{ClientMsg, Presence, ServerMsg, Sync, PROTOCOL_VERSION};

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub const STEP: Duration = Duration::from_secs(5);

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// True when this test binary is an optimized build (`cargo test --release`). The server under
/// test is then built with the same profile, so perf numbers measure an optimized server.
pub const RELEASE: bool = !cfg!(debug_assertions);

/// Builds the server once per test binary (cheap if already built) and returns its path.
/// Uses the release profile when the tests themselves are release ([`RELEASE`]).
pub fn server_bin() -> PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        if let Ok(p) = std::env::var("XTT_SERVER_BIN") {
            return PathBuf::from(p);
        }
        let root = workspace_root();
        let mut args = vec!["build", "-q", "-p", "xtt-server"];
        if RELEASE {
            args.push("--release");
        }
        let status = std::process::Command::new(env!("CARGO"))
            .args(&args)
            .current_dir(&root)
            .status()
            .expect("cargo build -p xtt-server");
        assert!(status.success(), "building xtt-server failed");
        let target = std::env::var("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| root.join("target"));
        target.join(if RELEASE { "release" } else { "debug" }).join("xtt-server")
    })
    .clone()
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

pub struct TestServer {
    pub addr: SocketAddr,
    pub dir: tempfile::TempDir,
    pub env: Vec<(String, String)>,
    child: Option<Child>,
}

impl TestServer {
    pub async fn start() -> Self {
        Self::start_with(&[]).await
    }

    /// Start with extra env, e.g. `[("XTT_SNAPSHOT_EVERY", "50")]` (see crates/server/src/config.rs).
    pub async fn start_with(env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let addr: SocketAddr = format!("127.0.0.1:{}", free_port()).parse().unwrap();
        let env = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let mut s = TestServer { addr, dir, env, child: None };
        s.spawn().await;
        s
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.path().join("xtt.db")
    }

    async fn spawn(&mut self) {
        let log = std::fs::File::create(self.dir.path().join("server.log")).unwrap();
        let child = Command::new(server_bin())
            .env("XTT_ADDR", self.addr.to_string())
            .env("XTT_DB", self.db_path())
            .env("XTT_WEB_DIR", workspace_root().join("web"))
            .env("RUST_LOG", std::env::var("RUST_LOG").unwrap_or_else(|_| "warn".into()))
            .envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdout(Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .expect("spawn xtt-server");
        self.child = Some(child);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Ok((200, _, _)) = http_get(self.addr, "/healthz").await {
                return;
            }
            if let Some(c) = self.child.as_mut()
                && let Ok(Some(st)) = c.try_wait()
            {
                panic!("xtt-server exited early: {st}\n{}", self.log());
            }
            assert!(Instant::now() < deadline, "server not healthy in 20s\n{}", self.log());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// SIGKILL (no graceful shutdown) — acked data must survive this.
    pub async fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill().await;
            let _ = c.wait().await;
        }
    }

    pub async fn restart(&mut self) {
        self.kill().await;
        self.spawn().await;
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("server.log")).unwrap_or_default()
    }

    pub fn ws_url(&self, board: &str) -> String {
        format!("ws://{}/ws/{}", self.addr, board)
    }
}

/// Minimal HTTP/1.1 GET → (status, content-type, body).
pub async fn http_get(addr: SocketAddr, path: &str) -> std::io::Result<(u16, String, Vec<u8>)> {
    let mut s = TcpStream::connect(addr).await?;
    s.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAccept: application/json\r\n\r\n")
            .as_bytes(),
    )
    .await?;
    let mut buf = Vec::new();
    tokio::time::timeout(STEP, s.read_to_end(&mut buf))
        .await
        .map_err(|_| std::io::Error::other("http timeout"))??;
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| std::io::Error::other("no header end"))?;
    let head = String::from_utf8_lossy(&buf[..split]).to_string();
    let mut body = buf[split + 4..].to_vec();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| std::io::Error::other("bad status line"))?;
    let mut ctype = String::new();
    let mut chunked = false;
    for line in head.lines().skip(1) {
        let (k, v) = line.split_once(':').unwrap_or((line, ""));
        let k = k.trim().to_ascii_lowercase();
        if k == "content-type" {
            ctype = v.trim().to_string();
        }
        if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        }
    }
    if chunked {
        body = dechunk(&body);
    }
    Ok((status, ctype, body))
}

fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(nl) = b.windows(2).position(|w| w == b"\r\n") {
        let len = usize::from_str_radix(String::from_utf8_lossy(&b[..nl]).trim(), 16).unwrap_or(0);
        if len == 0 {
            break;
        }
        b = &b[nl + 2..];
        out.extend_from_slice(&b[..len.min(b.len())]);
        b = &b[(len + 2).min(b.len())..];
    }
    out
}

/// Parsed export of a board: live + tombstoned elements keyed by id.
pub type Snapshot = BTreeMap<ElementId, Element>;

pub fn parse_export(ctype: &str, body: &[u8]) -> Result<Vec<Element>, String> {
    if ctype.contains("json") || body.first().is_some_and(|c| *c == b'[' || *c == b'{') {
        let v: serde_json::Value = serde_json::from_slice(body).map_err(|e| format!("json: {e}"))?;
        let arr = match v {
            serde_json::Value::Array(_) => v,
            serde_json::Value::Object(mut m) => m
                .remove("elements")
                .ok_or("export JSON object has no `elements` key")?,
            _ => return Err("export JSON is neither array nor object".into()),
        };
        // The export omits per-field stamps; fill an empty map so it parses as `Element`.
        let arr = match arr {
            serde_json::Value::Array(items) => serde_json::Value::Array(
                items
                    .into_iter()
                    .map(|mut v| {
                        if let Some(o) = v.as_object_mut() {
                            o.entry("stamps").or_insert_with(|| serde_json::json!({}));
                        }
                        v
                    })
                    .collect(),
            ),
            other => other,
        };
        serde_json::from_value(arr).map_err(|e| format!("export elements don't match xtt_doc::Element: {e}"))
    } else {
        postcard::from_bytes(body).map_err(|e| format!("postcard: {e}"))
    }
}

/// Server export: live (non-deleted) elements only, stamps omitted (see server http.rs).
pub async fn export(addr: SocketAddr, board: &str) -> Snapshot {
    let (status, ctype, body) = http_get(addr, &format!("/api/boards/{board}/export"))
        .await
        .expect("export request");
    assert_eq!(status, 200, "export status; body: {}", String::from_utf8_lossy(&body));
    let els = parse_export(&ctype, &body).unwrap_or_else(|e| {
        panic!("cannot parse export ({ctype}): {e}\n{}", String::from_utf8_lossy(&body[..body.len().min(400)]))
    });
    els.into_iter().map(|e| (e.id, strip(e))).collect()
}

fn strip(mut e: Element) -> Element {
    e.stamps.clear();
    e
}

/// A doc as the export would show it: live elements, stamps stripped.
pub fn live_view(doc: &Document) -> Snapshot {
    doc.all().filter(|e| !e.deleted).map(|e| (e.id, strip(e.clone()))).collect()
}

pub fn snapshot_of(doc: &Document) -> Snapshot {
    doc.all().map(|e| (e.id, e.clone())).collect()
}

/// Human-readable diff of two snapshots (first few mismatches).
pub fn diff(a: &Snapshot, b: &Snapshot) -> Option<String> {
    let mut out = Vec::new();
    for (id, ea) in a {
        match b.get(id) {
            None => out.push(format!("{id:?} only on left (deleted={})", ea.deleted)),
            Some(eb) if !same_element(ea, eb) => out.push(format!("{id:?} differs:\n  L={ea:?}\n  R={eb:?}")),
            _ => {}
        }
    }
    for (id, eb) in b {
        if !a.contains_key(id) {
            out.push(format!("{id:?} only on right (deleted={})", eb.deleted));
        }
    }
    if out.is_empty() {
        None
    } else {
        let n = out.len();
        out.truncate(5);
        Some(format!("{n} mismatches; first: {}", out.join("\n")))
    }
}

/// Field-wise equality. Stamps are compared too: they must converge as well.
pub fn same_element(a: &Element, b: &Element) -> bool {
    a == b
}

pub fn encode(msg: &ClientMsg) -> Message {
    Message::Binary(xtt_protocol::encode(msg).unwrap().into())
}

pub fn decode(m: &Message) -> Option<ServerMsg> {
    match m {
        Message::Binary(b) => Some(xtt_protocol::decode_server_msg(b).unwrap_or_else(|e| panic!("undecodable server frame: {e}"))),
        _ => None,
    }
}

pub async fn raw_connect(url: &str) -> Ws {
    let (ws, _) = tokio::time::timeout(STEP, tokio_tungstenite::connect_async(url))
        .await
        .expect("ws connect timeout")
        .unwrap_or_else(|e| panic!("ws connect {url}: {e}"));
    ws
}

pub fn hello(board: &str, client_id: ClientId, name: &str, last_seq: Option<u64>) -> ClientMsg {
    ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: board.into(),
        client_id,
        name: name.into(),
        last_seq,
    }
}

/// What happened to a raw socket after we provoked it.
#[derive(Debug)]
pub enum Outcome {
    Error(xtt_protocol::ErrorCode),
    Closed,
    Msg(Box<ServerMsg>),
    Silent,
}

/// Read until an Error/close/other server message or `wait` elapses.
pub async fn next_outcome(ws: &mut Ws, wait: Duration) -> Outcome {
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Err(_) => return Outcome::Silent,
            Ok(None) | Ok(Some(Err(_))) => return Outcome::Closed,
            Ok(Some(Ok(Message::Close(_)))) => return Outcome::Closed,
            Ok(Some(Ok(m))) => match decode(&m) {
                Some(ServerMsg::Error { code, .. } | ServerMsg::Nack { code, .. }) => return Outcome::Error(code),
                Some(other) => return Outcome::Msg(Box::new(other)),
                None => continue,
            },
        }
    }
}

/// A protocol client that mirrors the intended browser client behaviour.
pub struct Client {
    pub id: ClientId,
    pub board: String,
    pub doc: Document,
    pub seq: u64,
    pub color: [u8; 4],
    pub welcome_peers: Vec<xtt_protocol::Peer>,
    pub was_delta: bool,
    pub next_batch: u64,
    /// batch_id → ops, not yet acked.
    pub pending: BTreeMap<u64, Vec<Op>>,
    /// Non-op messages received (presence, joins, errors…) for assertions.
    pub events: Vec<ServerMsg>,
    /// (from, lamport) → receive time for latency stats.
    pub received_at: HashMap<(ClientId, u64), Instant>,
    /// batch_id → Ack receive time.
    pub acked_at: HashMap<u64, Instant>,
    tx: mpsc::UnboundedSender<Message>,
    rx: mpsc::UnboundedReceiver<Option<ServerMsg>>,
    pub closed: bool,
    url: String,
}

impl Client {
    pub async fn join(server: &TestServer, board: &str, id: ClientId) -> Self {
        Self::join_with(server.ws_url(board), board, id, None, Document::new()).await
    }

    pub async fn join_with(url: String, board: &str, id: ClientId, last_seq: Option<u64>, doc: Document) -> Self {
        Self::open(url, board, id, last_seq, doc, BTreeMap::new(), 1).await
    }

    /// Connect, send Hello, wait for Welcome. `pending` is re-applied after a snapshot.
    pub async fn open(
        url: String,
        board: &str,
        id: ClientId,
        last_seq: Option<u64>,
        doc: Document,
        pending: BTreeMap<u64, Vec<Op>>,
        next_batch: u64,
    ) -> Self {
        let ws = raw_connect(&url).await;
        let (mut sink, mut stream) = ws.split();
        let (tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
        let (in_tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(m) = out_rx.recv().await {
                if sink.send(m).await.is_err() {
                    break;
                }
            }
            let _ = sink.close().await;
        });
        tokio::spawn(async move {
            while let Some(m) = stream.next().await {
                match m {
                    Ok(m @ Message::Binary(_)) => {
                        if in_tx.send(decode(&m)).is_err() {
                            break;
                        }
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let _ = in_tx.send(None);
        });
        let mut c = Client {
            id,
            board: board.into(),
            doc,
            seq: last_seq.unwrap_or(0),
            color: [0; 4],
            welcome_peers: vec![],
            was_delta: false,
            next_batch,
            pending,
            events: vec![],
            received_at: HashMap::new(),
            acked_at: HashMap::new(),
            tx,
            rx,
            closed: false,
            url,
        };
        c.send(&hello(board, id, &format!("qa-{id}"), last_seq));
        c.await_welcome().await;
        c
    }

    async fn await_welcome(&mut self) {
        let deadline = Instant::now() + STEP;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let m = tokio::time::timeout(left, self.rx.recv())
                .await
                .unwrap_or_else(|_| panic!("client {} got no Welcome in {STEP:?}", self.id));
            match m.flatten() {
                Some(ServerMsg::Welcome { client_id, color, seq, sync, peers }) => {
                    assert_eq!(client_id, self.id, "Welcome.client_id should echo Hello.client_id");
                    self.color = color;
                    self.welcome_peers = peers;
                    match sync {
                        Sync::Snapshot(els) => {
                            self.was_delta = false;
                            self.doc = Document::from_elements(els);
                        }
                        Sync::Delta(batches) => {
                            self.was_delta = true;
                            let mut prev = self.seq;
                            for (s, ops) in batches {
                                assert!(s > prev, "Delta not in increasing seq order ({prev} then {s})");
                                prev = s;
                                for op in &ops {
                                    self.doc.apply(op);
                                }
                            }
                        }
                    }
                    // Re-apply pending local ops (as the real client must after a snapshot).
                    for ops in self.pending.values() {
                        for op in ops {
                            self.doc.apply(op);
                        }
                    }
                    self.seq = seq;
                    return;
                }
                Some(other) => self.events.push(other),
                None => panic!("client {} closed before Welcome; events={:?}", self.id, self.events),
            }
        }
    }

    pub fn send(&self, m: &ClientMsg) {
        let _ = self.tx.send(encode(m));
    }

    pub fn send_raw(&self, m: Message) {
        let _ = self.tx.send(m);
    }

    /// Apply locally, queue as pending, send. Returns batch id.
    pub fn send_ops(&mut self, ops: Vec<Op>) -> u64 {
        for op in &ops {
            self.doc.apply(op);
        }
        let b = self.next_batch;
        self.next_batch += 1;
        self.send(&ClientMsg::Ops { batch_id: b, ops: ops.clone() });
        self.pending.insert(b, ops);
        b
    }

    /// Re-send every un-acked batch (as after reconnect).
    pub fn resend_pending(&self) {
        for (b, ops) in &self.pending {
            self.send(&ClientMsg::Ops { batch_id: *b, ops: ops.clone() });
        }
    }

    pub fn create(&mut self, kind: ElementKind, x: f32, y: f32) -> (ElementId, Op) {
        let id = ElementId::new();
        let stamp = self.doc.next_stamp(self.id);
        let z = xtt_doc::zindex::between(self.doc.top_z(), None);
        let op = Op::Create {
            id,
            kind,
            stamp,
            fields: vec![
                Field::Transform(Transform { x, y, w: 100.0, h: 60.0, rotation: 0.0 }),
                Field::Z(z),
            ],
        };
        (id, op)
    }

    pub fn set(&mut self, id: ElementId, field: Field) -> Op {
        Op::Set { id, stamp: self.doc.next_stamp(self.id), field }
    }

    fn handle(&mut self, m: ServerMsg) {
        match m {
            ServerMsg::Ack { batch_id, seq } => {
                assert!(
                    self.pending.remove(&batch_id).is_some(),
                    "client {}: Ack for unknown/duplicate batch {batch_id}",
                    self.id
                );
                assert!(seq >= self.seq, "Ack seq went backwards");
                self.seq = self.seq.max(seq);
                self.acked_at.insert(batch_id, Instant::now());
            }
            ServerMsg::RemoteOps { from, seq, ops } => {
                assert_ne!(from, self.id, "server echoed own batch back as RemoteOps");
                let now = Instant::now();
                for op in &ops {
                    self.received_at.entry((from, op.stamp().lamport)).or_insert(now);
                    self.doc.apply(op);
                }
                self.seq = self.seq.max(seq);
            }
            other => self.events.push(other),
        }
    }

    /// Process every message already queued (non-blocking).
    pub fn drain(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Some(m) => self.handle(m),
                None => self.closed = true,
            }
        }
    }

    /// Process messages until `pred` holds or timeout.
    pub async fn pump_until(&mut self, what: &str, wait: Duration, mut pred: impl FnMut(&Client) -> bool) {
        let deadline = Instant::now() + wait;
        self.drain();
        while !pred(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            match tokio::time::timeout(left, self.rx.recv()).await {
                Err(_) => panic!(
                    "client {}: timed out waiting for {what} (seq={}, pending={:?}, closed={}, last events={:?})",
                    self.id,
                    self.seq,
                    self.pending.keys().collect::<Vec<_>>(),
                    self.closed,
                    &self.events[self.events.len().saturating_sub(3)..]
                ),
                Ok(Some(Some(m))) => self.handle(m),
                Ok(_) => {
                    self.closed = true;
                    if !pred(self) {
                        panic!("client {}: socket closed while waiting for {what}; events={:?}", self.id, self.events);
                    }
                }
            }
        }
    }

    /// Process messages for `dur` (never panics on silence).
    pub async fn pump_for(&mut self, dur: Duration) {
        let deadline = Instant::now() + dur;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            match tokio::time::timeout(left, self.rx.recv()).await {
                Err(_) => return,
                Ok(Some(Some(m))) => self.handle(m),
                Ok(_) => {
                    self.closed = true;
                    return;
                }
            }
        }
    }

    pub async fn wait_acked(&mut self) {
        self.pump_until("all acks", STEP, |c| c.pending.is_empty()).await;
    }

    pub async fn wait_seq(&mut self, seq: u64) {
        self.pump_until(&format!("seq {seq}"), STEP, |c| c.seq >= seq).await;
    }

    /// Wait up to `wait` for an event matching `pred`; returns it.
    pub async fn wait_event(&mut self, what: &str, wait: Duration, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let found = |c: &Client| c.events.iter().any(&pred);
        self.pump_until(what, wait, found).await;
        let i = self.events.iter().position(&pred).unwrap();
        self.events.remove(i)
    }

    /// True if no matching event arrives within `wait`.
    pub async fn no_event_within(&mut self, wait: Duration, pred: impl Fn(&ServerMsg) -> bool) -> bool {
        let deadline = Instant::now() + wait;
        loop {
            self.drain();
            if self.events.iter().any(&pred) {
                return false;
            }
            if Instant::now() >= deadline {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub fn presence(&self, p: Presence) {
        self.send(&ClientMsg::Presence(p));
    }

    /// Drop the socket (pending batches are kept, like a real client going offline).
    pub fn disconnect(self) -> Offline {
        Offline { id: self.id, board: self.board, doc: self.doc, seq: self.seq, pending: self.pending, next_batch: self.next_batch, url: self.url }
    }
}

/// State a client keeps while offline.
pub struct Offline {
    pub id: ClientId,
    pub board: String,
    pub doc: Document,
    pub seq: u64,
    pub pending: BTreeMap<u64, Vec<Op>>,
    pub next_batch: u64,
    pub url: String,
}

impl Offline {
    /// Local edit while offline: applied optimistically and queued.
    pub fn queue(&mut self, ops: Vec<Op>) {
        for op in &ops {
            self.doc.apply(op);
        }
        self.pending.insert(self.next_batch, ops);
        self.next_batch += 1;
    }

    /// Reconnect with Hello{last_seq}, keep the doc and pending queue, then resend pending.
    pub async fn reconnect(self) -> Client {
        let c = Client::open(self.url, &self.board, self.id, Some(self.seq), self.doc, self.pending, self.next_batch).await;
        c.resend_pending();
        c
    }
}

/// Wait until every client has all its batches acked and has caught up to the max seq seen.
pub async fn quiesce(clients: &mut [Client]) -> u64 {
    for c in clients.iter_mut() {
        c.wait_acked().await;
    }
    let max = clients.iter().map(|c| c.seq).max().unwrap_or(0);
    for c in clients.iter_mut() {
        c.wait_seq(max).await;
    }
    // Any stragglers beyond max (shouldn't be) — drain once more.
    tokio::time::sleep(Duration::from_millis(50)).await;
    for c in clients.iter_mut() {
        c.drain();
    }
    max
}

pub async fn assert_converged(server: &TestServer, board: &str, clients: &[Client]) {
    let truth = export(server.addr, board).await;
    for c in clients {
        if let Some(d) = diff(&live_view(&c.doc), &truth) {
            panic!("client {} diverged from server export: {d}", c.id);
        }
    }
}

/// Deterministic tiny PRNG (splitmix64) so failures are reproducible via XTT_SEED.
pub struct Rng(pub u64);

impl Rng {
    pub fn from_env() -> Self {
        let seed = std::env::var("XTT_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| {
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64
        });
        eprintln!("XTT_SEED={seed}");
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
    pub fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (self.next_u64() % 10_000) as f32 / 10_000.0 * (hi - lo)
    }
}

const KINDS: [ElementKind; 9] = [
    ElementKind::Rectangle,
    ElementKind::Ellipse,
    ElementKind::Diamond,
    ElementKind::Line,
    ElementKind::Arrow,
    ElementKind::Freehand,
    ElementKind::Text,
    ElementKind::Sticky,
    ElementKind::RoundedRectangle,
];

/// One random user action as a batch of ops (create, edit a field, delete, restore, reorder).
pub fn random_batch(c: &mut Client, rng: &mut Rng) -> Vec<Op> {
    let ids: Vec<ElementId> = c.doc.all().map(|e| e.id).collect();
    let roll = rng.below(100);
    if ids.is_empty() || roll < 25 {
        let kind = KINDS[rng.below(KINDS.len() as u64) as usize];
        let (_, op) = c.create(kind, rng.f(-2000.0, 2000.0), rng.f(-2000.0, 2000.0));
        return vec![op];
    }
    let id = ids[rng.below(ids.len() as u64) as usize];
    let n = 1 + rng.below(3);
    let mut ops = Vec::new();
    for _ in 0..n {
        let field = match rng.below(11) {
            0 => Field::Transform(Transform {
                x: rng.f(-2000.0, 2000.0),
                y: rng.f(-2000.0, 2000.0),
                w: rng.f(1.0, 400.0),
                h: rng.f(1.0, 400.0),
                rotation: rng.f(0.0, std::f32::consts::TAU),
            }),
            1 => Field::Points((0..rng.below(20)).map(|i| Point { x: i as f32, y: rng.f(0.0, 50.0) }).collect()),
            2 => Field::Text(format!("t{} 😀 שלום", rng.below(1000))),
            3 => Field::StrokeColor(Color([rng.below(256) as u8, 0, 0, 255])),
            4 => Field::FillColor(Color([0, rng.below(256) as u8, 0, 255])),
            5 => Field::StrokeWidth(rng.f(1.0, 8.0)),
            6 => Field::Opacity(rng.f(0.1, 1.0)),
            7 => Field::Deleted(rng.below(3) == 0),
            8 => Field::Z(xtt_doc::zindex::between(c.doc.top_z(), None)),
            9 => Field::StrokeStyle([StrokeStyle::Solid, StrokeStyle::Dashed, StrokeStyle::Dotted][rng.below(3) as usize]),
            _ => Field::Arrowheads([Arrowheads::NONE, Arrowheads::START, Arrowheads::END, Arrowheads::BOTH][rng.below(4) as usize]),
        };
        ops.push(c.set(id, field));
    }
    ops
}

/// Element mix for [`seed_board`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedMix {
    /// Rectangles, ellipses, diamonds, freehand strokes, text and stickies in rotation.
    Mixed,
    /// Text and stickies only, with longer strings (text-shaping heavy).
    Text,
    /// Shapes only, the middle one (filled) with elbow arrows to [`HUB_ARROWS`] others.
    Hub,
    /// Shapes only, each pair of cells joined by an elbow arrow.
    Pairs,
    /// [`SeedMix::Mixed`], then [`BENT_ARROWS`] unattached elbow arrows with saved bends in the
    /// gaps between its rows.
    Bent,
}

/// Arrows on the hub of [`SeedMix::Hub`].
pub const HUB_ARROWS: usize = 200;

/// Arrows [`SeedMix::Bent`] adds to the `n` elements asked for.
pub const BENT_ARROWS: usize = 200;

impl SeedMix {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mixed" => Some(Self::Mixed),
            "text" => Some(Self::Text),
            "hub" => Some(Self::Hub),
            "pairs" => Some(Self::Pairs),
            "bent" => Some(Self::Bent),
            _ => None,
        }
    }
}

/// A one-bend path from the edge of the cell at `a` to the edge of the one at `b`, not yet
/// around anything: the client routes it when a shape moves. It stays outside both shapes,
/// so they can still be grabbed.
fn elbow_between((ax, ay): (f32, f32), (bx, by): (f32, f32)) -> Vec<Point> {
    let p = |x, y| Point { x, y };
    // The side of the shape at (x, y) that faces `towards`, on the horizontal midline.
    let side = |x: f32, y: f32, towards: f32| p(if towards > x { x + 100.0 } else { x }, y + 30.0);
    if ay == by {
        vec![side(ax, ay, bx), side(bx, by, ax)]
    } else {
        let from = p(ax + 50.0, if by > ay { ay + 60.0 } else { ay });
        if ax == bx {
            vec![from, p(bx + 50.0, if by > ay { by } else { by + 60.0 })]
        } else {
            let to = side(bx, by, ax);
            vec![from, p(from.x, to.y), to]
        }
    }
}

/// Seed `n` elements over the protocol in 200-op batches, each acked before the next.
///
/// Layout (the e2e perf spec relies on it): cell `i` sits at world
/// `((i % cols) * 130, (i / cols) * 90)` with `cols = ceil(sqrt(n))`, size 100×60. With
/// [`SeedMix::Mixed`] the kind cycles rectangle, ellipse, diamond, freehand, text, sticky.
///
/// [`SeedMix::Hub`] and [`SeedMix::Pairs`] cycle rectangle, ellipse, diamond, sticky and add
/// arrows on top of the `n` shapes: the hub is cell `cols * (cols / 2) + cols / 2`, pairs are
/// cells `2k` and `2k + 1`.
pub async fn seed_board(c: &mut Client, n: usize, mix: SeedMix, verbose: bool) {
    let kinds: &[ElementKind] = match mix {
        SeedMix::Mixed | SeedMix::Bent => &[
            ElementKind::Rectangle,
            ElementKind::Ellipse,
            ElementKind::Diamond,
            ElementKind::Freehand,
            ElementKind::Text,
            ElementKind::Sticky,
        ],
        SeedMix::Text => &[ElementKind::Text, ElementKind::Sticky],
        SeedMix::Hub | SeedMix::Pairs => {
            &[ElementKind::Rectangle, ElementKind::Ellipse, ElementKind::Diamond, ElementKind::Sticky]
        }
    };
    let cols = (n as f32).sqrt().ceil() as usize;
    // Spread z keys with n_between: plain top-inserts hit the z-length cap after ~1.5k (BUG-4).
    let hub = cols * (cols / 2) + cols / 2;
    let joins: Vec<(usize, usize)> = match mix {
        SeedMix::Hub => {
            (0..HUB_ARROWS).map(|k| (hub, (hub + 1 + k * (n - 1) / HUB_ARROWS) % n)).collect()
        }
        SeedMix::Pairs => (0..n / 2).map(|k| (2 * k, 2 * k + 1)).collect(),
        SeedMix::Mixed | SeedMix::Text | SeedMix::Bent => Vec::new(),
    };
    let zs = xtt_doc::zindex::n_between(c.doc.top_z(), None, n + joins.len());
    let mut ids = Vec::with_capacity(n);
    let mut batch = Vec::new();
    let cell = |i: usize| ((i % cols) as f32 * 130.0, (i / cols) as f32 * 90.0);
    for i in 0..n + joins.len() {
        let join = i.checked_sub(n).map(|k| joins[k]);
        let (x, y) = cell(i);
        let kind = if join.is_some() { ElementKind::Arrow } else { kinds[i % kinds.len()] };
        let (id, mut op) = c.create(kind, x, y);
        ids.push(id);
        if let Op::Create { fields, .. } = &mut op {
            fields.retain(|f| !matches!(f, Field::Z(_)));
            fields.push(Field::Z(zs[i].clone()));
            // The style fields every tool-made element carries (client `tools::Style::fields`),
            // each with its own stamp, so snapshot sizes are realistic.
            fields.extend([
                Field::StrokeColor(xtt_doc::Color::BLACK),
                Field::FillColor(xtt_doc::Color::TRANSPARENT),
                Field::StrokeWidth(2.0),
                Field::StrokeStyle(xtt_doc::StrokeStyle::Solid),
                Field::Opacity(1.0),
                Field::FontSize(20.0),
            ]);
            if mix == SeedMix::Hub && i == hub {
                // Filled, so it can be grabbed anywhere inside.
                fields.retain(|f| !matches!(f, Field::FillColor(_)));
                fields.push(Field::FillColor(xtt_doc::Color([200, 200, 200, 255])));
            }
            if let Some((a, b)) = join {
                let points = elbow_between(cell(a), cell(b));
                let min = |f: fn(&Point) -> f32| points.iter().map(f).fold(f32::INFINITY, f32::min);
                let max = |f: fn(&Point) -> f32| points.iter().map(f).fold(f32::NEG_INFINITY, f32::max);
                let (x, y) = (min(|p| p.x), min(|p| p.y));
                let (w, h) = (max(|p| p.x) - x, max(|p| p.y) - y);
                fields.retain(|f| !matches!(f, Field::Transform(_)));
                fields.extend([
                    Field::Transform(xtt_doc::Transform { x, y, w, h, rotation: 0.0 }),
                    Field::Points(points.iter().map(|p| Point { x: p.x - x, y: p.y - y }).collect()),
                    Field::Routing(xtt_doc::Routing::Elbow),
                    Field::Bindings(xtt_doc::Bindings { start: Some(ids[a]), end: Some(ids[b]) }),
                    Field::Arrowheads(xtt_doc::Arrowheads::END),
                ]);
            }
            match kind {
                ElementKind::Freehand => fields.push(Field::Points(
                    (0..40).map(|k| Point { x: k as f32 * 2.5, y: (k as f32 * 0.4).sin() * 25.0 + 30.0 }).collect(),
                )),
                ElementKind::Text | ElementKind::Sticky => fields.push(Field::Text(match mix {
                    SeedMix::Mixed | SeedMix::Hub | SeedMix::Pairs | SeedMix::Bent => format!("item {i}"),
                    SeedMix::Text => format!("item {i}: the quick brown fox jumps over the lazy dog"),
                })),
                _ => {}
            }
        }
        c.doc.apply(&op);
        batch.push(op);
        if batch.len() == 200 {
            let t = Instant::now();
            c.send_ops(std::mem::take(&mut batch));
            c.pump_until("seed ack", Duration::from_secs(60), |c| c.pending.is_empty()).await;
            if verbose {
                eprintln!("batch ending at {:5} acked in {:?}", i + 1, t.elapsed());
            }
        }
    }
    if !batch.is_empty() {
        c.send_ops(batch);
    }
    c.pump_until("seed ack", Duration::from_secs(60), |c| c.pending.is_empty()).await;
    if mix == SeedMix::Bent {
        seed_bent_arrows(c, cols).await;
    }
}

/// Elbow arrows with two saved bends, one under each of the first [`BENT_ARROWS`] cells.
async fn seed_bent_arrows(c: &mut Client, cols: usize) {
    let at = |x, y| Point { x, y };
    let mut batch = Vec::new();
    for i in 0..BENT_ARROWS {
        let (x, y) = ((i % cols) as f32 * 130.0 + 10.0, (i / cols) as f32 * 90.0 + 64.0);
        let (_, mut op) = c.create(ElementKind::Arrow, x, y);
        if let Op::Create { fields, .. } = &mut op {
            fields.retain(|f| !matches!(f, Field::Transform(_)));
            fields.extend([
                Field::Transform(xtt_doc::Transform { x, y, w: 90.0, h: 20.0, rotation: 0.0 }),
                Field::Points(vec![at(0.0, 0.0), at(40.0, 0.0), at(40.0, 20.0), at(90.0, 20.0)]),
                Field::Routing(xtt_doc::Routing::Elbow),
                Field::Waypoints(vec![at(x + 40.0, y), at(x + 40.0, y + 20.0)]),
                Field::StrokeColor(xtt_doc::Color::BLACK),
                Field::StrokeWidth(2.0),
            ]);
        }
        c.doc.apply(&op);
        batch.push(op);
    }
    c.send_ops(batch);
    c.pump_until("seed ack", Duration::from_secs(60), |c| c.pending.is_empty()).await;
}

pub fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let i = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[i]
}

pub fn unique_board(tag: &str) -> String {
    format!("qa-{tag}-{}", uuid::Uuid::now_v7().simple())
}
