//! In-process test server + a minimal postcard WebSocket client.
#![allow(dead_code)]

use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use xtt_doc::{ClientId, ElementId, ElementKind, Field, Op, Stamp, Transform};
use xtt_protocol::{ClientMsg, PROTOCOL_VERSION, ServerMsg};
use xtt_server::{AppState, Config};

pub const TIMEOUT: Duration = Duration::from_secs(5);

pub fn test_config(db: &Path) -> Config {
    Config {
        db_path: db.to_path_buf(),
        web_dir: "/nonexistent".into(),
        ..Default::default()
    }
}

/// Breaks `table` under a running server (renames it away), so the next query on it fails
/// like a disk or schema error would.
pub async fn break_table(srv: &TestServer, table: &str) {
    exec(
        srv,
        &format!("ALTER TABLE {table} RENAME TO broken_{table}"),
    )
    .await;
}

/// Makes every `op` (`INSERT`, `UPDATE` or `DELETE`) on `table` fail, leaving other
/// statements on it working.
pub async fn fail_on(srv: &TestServer, op: &str, table: &str) {
    exec(
        srv,
        &format!(
            "CREATE TRIGGER fail_{op}_{table} BEFORE {op} ON {table} \
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END"
        ),
    )
    .await;
}

/// Run one statement on the server's database.
pub async fn exec(srv: &TestServer, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_string()))
        .execute(srv.state.store().pool())
        .await
        .unwrap();
}

/// Takes SQLite's write lock (`BEGIN IMMEDIATE` on a pooled connection) until
/// [`release`], so the server's next write waits on it.
pub async fn hold_write_lock(srv: &TestServer) -> sqlx::pool::PoolConnection<sqlx::Sqlite> {
    let mut c = srv.state.store().pool().acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *c)
        .await
        .unwrap();
    c
}

/// Commit what was done under [`hold_write_lock`] and let waiting writers in.
pub async fn release(mut c: sqlx::pool::PoolConnection<sqlx::Sqlite>) {
    sqlx::query("COMMIT").execute(&mut *c).await.unwrap();
}

/// Wait (up to [`TIMEOUT`]) for `f` to hold.
pub async fn eventually(mut f: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + TIMEOUT;
    while !f() {
        assert!(
            std::time::Instant::now() < deadline,
            "condition not met in time"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Replace `board`'s stored snapshot with bytes that don't decode, so loading it fails.
pub async fn corrupt_snapshot(srv: &TestServer, board: &str) {
    exec(
        srv,
        &format!(
            "INSERT OR REPLACE INTO snapshots (board_id, seq, bytes, format) \
             VALUES ('{board}', 1, x'00', 99)"
        ),
    )
    .await;
}

pub struct TestServer {
    pub addr: SocketAddr,
    pub state: AppState,
    stop: Option<oneshot::Sender<()>>,
    join: JoinHandle<anyhow::Result<()>>,
}

impl TestServer {
    pub async fn start(db: &Path) -> Self {
        Self::start_with(test_config(db)).await
    }

    pub async fn start_with(cfg: Config) -> Self {
        let (router, state) = xtt_server::build_app(cfg).await.expect("build_app");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, rx) = oneshot::channel::<()>();
        let join = tokio::spawn(xtt_server::serve(listener, router, state.clone(), async {
            let _ = rx.await;
        }));
        Self {
            addr,
            state,
            stop: Some(stop),
            join,
        }
    }

    /// Graceful shutdown (snapshots all boards, closes DB).
    pub async fn stop(mut self) {
        let _ = self.stop.take().unwrap().send(());
        tokio::time::timeout(TIMEOUT, self.join)
            .await
            .expect("shutdown timed out")
            .unwrap()
            .unwrap();
    }

    pub fn ws_url(&self, board: &str) -> String {
        format!("ws://{}/ws/{board}", self.addr)
    }

    pub async fn connect(&self, board: &str) -> Client {
        Client::connect(&self.ws_url(board)).await
    }

    /// Raw HTTP/1.1 GET; returns (status, body).
    pub async fn get(&self, path: &str) -> (u16, String) {
        let mut s = TcpStream::connect(self.addr).await.unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf).to_string();
        let status: u16 = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default();
        (status, body)
    }
}

/// Raw HTTP/1.1 request with a same-site `Origin`; returns (status, `name=value` of any
/// Set-Cookie, body).
pub async fn http(
    srv: &TestServer,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    json: Option<&str>,
) -> (u16, Option<String>, String) {
    let mut s = TcpStream::connect(srv.addr).await.unwrap();
    let mut r = format!(
        "{method} {path} HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nConnection: close\r\n",
        srv.addr
    );
    if let Some(c) = cookie {
        r += &format!("Cookie: {c}\r\n");
    }
    let body = json.unwrap_or("");
    if json.is_some() {
        r += "Content-Type: application/json\r\n";
    }
    r += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
    s.write_all(r.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let set_cookie = head.lines().find_map(|l| {
        l.strip_prefix("set-cookie: ")
            .and_then(|v| v.split(';').next())
            .map(str::to_string)
    });
    (
        head.split(' ').nth(1).unwrap().parse().unwrap(),
        set_cookie,
        body.to_string(),
    )
}

/// Sign in as `name` with dev login (needs `Config::dev_login`); returns the session
/// cookie (`xtt_session=...`).
pub async fn login(srv: &TestServer, name: &str) -> String {
    let (status, cookie, body) = http(
        srv,
        "POST",
        "/auth/dev",
        None,
        Some(&format!(r#"{{"name":"{name}"}}"#)),
    )
    .await;
    assert_eq!(status, 204, "dev login: {body}");
    cookie.expect("session cookie")
}

pub struct Client {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Client {
    pub async fn connect(url: &str) -> Self {
        let (ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .expect("ws connect");
        Self { ws }
    }

    /// Connect sending `Cookie: <cookie>` on the upgrade request.
    pub async fn connect_with_cookie(url: &str, cookie: &str) -> Self {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut req = url.into_client_request().unwrap();
        req.headers_mut().insert("Cookie", cookie.parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req)
            .await
            .expect("ws connect");
        Self { ws }
    }

    pub async fn send(&mut self, msg: &ClientMsg) {
        let bytes = xtt_protocol::encode(msg).unwrap();
        self.ws.send(Message::Binary(bytes.into())).await.unwrap();
    }

    pub async fn send_raw(&mut self, msg: Message) {
        self.ws.send(msg).await.unwrap();
    }

    /// Next ServerMsg, or None if the socket closed. Panics on timeout.
    pub async fn try_recv(&mut self) -> Option<ServerMsg> {
        loop {
            let next = tokio::time::timeout(TIMEOUT, self.ws.next())
                .await
                .expect("recv timed out");
            match next {
                Some(Ok(Message::Binary(b))) => {
                    return Some(xtt_protocol::decode_server_msg(&b).unwrap());
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return None,
                Some(Ok(other)) => panic!("unexpected frame {other:?}"),
            }
        }
    }

    pub async fn recv(&mut self) -> ServerMsg {
        self.try_recv().await.expect("socket closed")
    }

    /// Asserts no ServerMsg arrives within `d`.
    pub async fn expect_silence(&mut self, d: Duration) {
        loop {
            match tokio::time::timeout(d, self.ws.next()).await {
                Err(_) => return,
                Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
                Ok(Some(Ok(Message::Binary(b)))) => {
                    panic!(
                        "expected silence, got {:?}",
                        xtt_protocol::decode_server_msg(&b)
                    )
                }
                Ok(other) => panic!("expected silence, got {other:?}"),
            }
        }
    }

    /// Wait for the server to close the socket; returns the close code if any.
    pub async fn expect_close(&mut self) -> Option<u16> {
        loop {
            match tokio::time::timeout(TIMEOUT, self.ws.next())
                .await
                .expect("close timed out")
            {
                Some(Ok(Message::Close(f))) => return f.map(|f| f.code.into()),
                None | Some(Err(_)) => return None,
                Some(Ok(_)) => continue,
            }
        }
    }

    pub async fn hello(
        &mut self,
        board: &str,
        client_id: ClientId,
        name: &str,
        last_seq: Option<u64>,
    ) -> ServerMsg {
        self.send(&ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            board_id: board.into(),
            client_id,
            name: name.into(),
            last_seq,
        })
        .await;
        let m = self.recv().await;
        assert!(
            matches!(m, ServerMsg::Welcome { .. }),
            "expected Welcome, got {m:?}"
        );
        m
    }

    pub async fn close(mut self) {
        let _ = self.ws.close(None).await;
    }
}

pub async fn join(
    srv: &TestServer,
    board: &str,
    client_id: ClientId,
    name: &str,
) -> (Client, ServerMsg) {
    let mut c = srv.connect(board).await;
    let w = c.hello(board, client_id, name, None).await;
    (c, w)
}

/// A Create(Rectangle) op stamped by `client`.
pub fn rect(client: ClientId, lamport: u64, x: f32) -> Op {
    Op::Create {
        id: ElementId::new(),
        kind: ElementKind::Rectangle,
        stamp: Stamp { lamport, client },
        fields: vec![
            Field::Transform(Transform {
                x,
                y: 0.0,
                w: 10.0,
                h: 10.0,
                rotation: 0.0,
            }),
            Field::Z("a1".into()),
        ],
    }
}

pub fn temp_db() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("xtt-test.db");
    (dir, path)
}
