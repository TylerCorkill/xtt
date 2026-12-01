//! WebSocket connection task: handshake, validation, rate limiting, and pumping frames
//! between the socket and the board actor.
//!
//! Close codes: 1008 bad/forbidden input, 1011 internal, 1012 server restarting,
//! 1013 dropped for falling behind (reconnect + resync), 4000 idle timeout,
//! 4001 protocol version mismatch, 4401 private board and not signed in, 4403 signed in
//! but not a member of the private board. 4001, 4401 and 4403 are terminal: the client
//! doesn't reconnect. 4401/4403 also close a live connection whose access the owner
//! revoked (board made private, member removed, board deleted).
//!
//! Identity comes only from the `xtt_session` cookie on the upgrade request (resolved
//! before upgrading); a session still waiting on its second factor counts as signed out.

use crate::AppState;
use crate::accounts::session::MaybeUser;
use crate::acl::{Denied, UserId};
use crate::board::{BoardCmd, PeerRx, peer_channel};
use crate::ratelimit::TokenBucket;
use crate::validate::{presence_ok, sanitize_name, valid_board_id, validate_ops};
use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use tracing::Instrument;
use xtt_doc::ClientId;
use xtt_protocol::{
    ClientMsg, ErrorCode, MAX_FRAME_BYTES, PROTOCOL_VERSION, ServerMsg, decode, encode_server_msg,
};

pub const CLOSE_POLICY: u16 = 1008;
pub const CLOSE_INTERNAL: u16 = 1011;
pub const CLOSE_RESTART: u16 = 1012;
pub const CLOSE_TRY_AGAIN: u16 = 1013;
pub const CLOSE_IDLE: u16 = 4000;
pub const CLOSE_VERSION: u16 = 4001;
pub const CLOSE_SIGN_IN: u16 = 4401;
pub const CLOSE_FORBIDDEN: u16 = 4403;

/// The signed-in account behind a connection.
#[derive(Clone, Debug)]
struct Account {
    id: UserId,
    name: String,
}

/// A socket write that can't complete in this long (client not reading, TCP window full)
/// closes the connection, so a stalled client can't pin its task forever.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Minimum spacing of informational RateLimited errors while a connection is throttled.
const RATE_LIMIT_NOTICE_EVERY: Duration = Duration::from_secs(5);

pub async fn upgrade(
    Path(board_id): Path<String>,
    State(state): State<AppState>,
    MaybeUser(session): MaybeUser,
    ws: WebSocketUpgrade,
) -> Response {
    if !valid_board_id(&board_id) {
        return (StatusCode::BAD_REQUEST, "invalid board id").into_response();
    }
    let account = session.map(|s| Account {
        id: s.user.id,
        name: s.user.display_name,
    });
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| run(socket, board_id, state, account))
}

async fn send_frame(socket: &mut WebSocket, msg: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND_TIMEOUT, socket.send(msg)).await,
        Ok(Ok(()))
    )
}

async fn send(socket: &mut WebSocket, msg: &ServerMsg) -> bool {
    match encode_server_msg(msg) {
        Ok(b) => send_frame(socket, Message::Binary(Bytes::from(b))).await,
        Err(_) => false,
    }
}

async fn send_error(socket: &mut WebSocket, code: ErrorCode, message: impl Into<String>) -> bool {
    send(
        socket,
        &ServerMsg::Error {
            code,
            message: message.into(),
        },
    )
    .await
}

async fn close(socket: &mut WebSocket, code: u16, reason: &str) {
    send_frame(
        socket,
        Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })),
    )
    .await;
}

enum HelloErr {
    Gone,
    Bad(&'static str),
}

async fn read_hello(socket: &mut WebSocket) -> Result<ClientMsg, HelloErr> {
    loop {
        match socket.recv().await {
            Some(Ok(Message::Binary(b))) => {
                return decode::<ClientMsg>(&b).map_err(|_| HelloErr::Bad("undecodable Hello"));
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(Message::Text(_))) => return Err(HelloErr::Bad("binary frames only")),
            _ => return Err(HelloErr::Gone),
        }
    }
}

async fn run(mut socket: WebSocket, board_id: String, state: AppState, account: Option<Account>) {
    let cfg = state.config().clone();
    let hello = match tokio::time::timeout(cfg.hello_timeout, read_hello(&mut socket)).await {
        Err(_) => {
            close(&mut socket, CLOSE_POLICY, "no Hello").await;
            return;
        }
        Ok(Err(HelloErr::Gone)) => return,
        Ok(Err(HelloErr::Bad(why))) => {
            send_error(&mut socket, ErrorCode::BadMessage, why).await;
            close(&mut socket, CLOSE_POLICY, why).await;
            return;
        }
        Ok(Ok(m)) => m,
    };
    let ClientMsg::Hello {
        version,
        board_id: hello_board,
        client_id,
        name,
        last_seq,
    } = hello
    else {
        send_error(
            &mut socket,
            ErrorCode::BadMessage,
            "first frame must be Hello",
        )
        .await;
        close(&mut socket, CLOSE_POLICY, "expected Hello").await;
        return;
    };
    if version != PROTOCOL_VERSION {
        tracing::info!(board_id, client_id, version, "protocol version mismatch");
        send_error(
            &mut socket,
            ErrorCode::VersionMismatch,
            format!("server speaks protocol {PROTOCOL_VERSION}, client sent {version}"),
        )
        .await;
        close(&mut socket, CLOSE_VERSION, "protocol version mismatch").await;
        return;
    }
    if hello_board != board_id {
        send_error(
            &mut socket,
            ErrorCode::BadMessage,
            "Hello.board_id does not match URL",
        )
        .await;
        close(&mut socket, CLOSE_POLICY, "board id mismatch").await;
        return;
    }
    if client_id == 0 {
        send_error(
            &mut socket,
            ErrorCode::BadMessage,
            "client_id 0 is reserved",
        )
        .await;
        close(&mut socket, CLOSE_POLICY, "reserved client id").await;
        return;
    }
    // Signed in: an unset name defaults to the account's.
    let mut name = sanitize_name(&name);
    if let Some(a) = &account
        && name == sanitize_name("")
    {
        name = sanitize_name(&a.name);
    }
    let conn_id = state.next_conn_id();
    let user = account.map(|a| a.id);
    let span = tracing::info_span!("conn", board_id = %board_id, client_id, conn_id, user);
    let conn = Conn {
        state,
        board_id,
        client_id,
        conn_id,
        user,
    };
    conn.serve(socket, name, last_seq)
        .instrument(span)
        .await;
}

struct Conn {
    state: AppState,
    board_id: String,
    client_id: ClientId,
    conn_id: u64,
    user: Option<UserId>,
}

enum JoinErr {
    /// The board actor couldn't be reached (shutting down, failed to load).
    Unavailable,
    Denied(Denied),
}

enum Flow {
    Continue,
    Close(u16, &'static str),
}

impl Conn {
    /// Join the board actor, retrying if it was mid-eviction.
    async fn join(
        &self,
        name: &str,
        last_seq: Option<u64>,
    ) -> Result<(mpsc::Sender<BoardCmd>, PeerRx), JoinErr> {
        let cfg = self.state.config();
        for _ in 0..3 {
            let board = self
                .state
                .registry()
                .get_or_spawn(&self.board_id)
                .ok_or(JoinErr::Unavailable)?;
            let (tx, rx) = peer_channel(cfg.peer_queue_frames, cfg.peer_queue_bytes);
            let (reply, done) = oneshot::channel();
            let cmd = BoardCmd::Join {
                conn_id: self.conn_id,
                client_id: self.client_id,
                name: name.to_owned(),
                last_seq,
                user: self.user,
                tx,
                reply,
            };
            if board.send(cmd).await.is_err() {
                continue;
            }
            match done.await {
                Ok(Ok(())) => return Ok((board, rx)),
                Ok(Err(d)) => return Err(JoinErr::Denied(d)),
                Err(_) => continue,
            }
        }
        Err(JoinErr::Unavailable)
    }

    /// After the join, the socket is split: a reader (decode, validate, rate-limit, forward
    /// to the board) and a writer (drain the board's outbound queue, pings, replies). A
    /// throttled or backpressured reader therefore never stops outbound draining, so a
    /// client that sends too fast isn't also dropped for falling behind.
    async fn serve(self, mut socket: WebSocket, name: String, last_seq: Option<u64>) {
        let cfg = self.state.config().clone();
        let (board, out) = match self.join(&name, last_seq).await {
            Ok(j) => j,
            Err(JoinErr::Denied(d)) => {
                send_error(&mut socket, d.error_code(), d.message()).await;
                close(&mut socket, d.close_code(), d.message()).await;
                return;
            }
            Err(JoinErr::Unavailable) => {
                send_error(&mut socket, ErrorCode::Internal, "board unavailable").await;
                close(&mut socket, CLOSE_RESTART, "board unavailable").await;
                return;
            }
        };
        let (sink, stream) = socket.split();
        let (ctrl_tx, ctrl_rx) = mpsc::channel(CTRL_QUEUE);
        let writer = write_loop(sink, out, ctrl_rx, self.state.shutdown_rx(), cfg.ping_interval);
        let reader = self.read_loop(stream, &board, ctrl_tx);
        tokio::pin!(writer, reader);
        tokio::select! {
            () = &mut writer => {}
            // The reader dropped its `ctrl` sender: the writer sends any close it asked for
            // and stops.
            () = &mut reader => writer.await,
        }
        let _ = board
            .send(BoardCmd::Leave {
                conn_id: self.conn_id,
            })
            .await;
        tracing::debug!("connection closed");
    }

    async fn read_loop(
        &self,
        mut stream: SplitStream<WebSocket>,
        board: &mpsc::Sender<BoardCmd>,
        ctrl: mpsc::Sender<Ctrl>,
    ) {
        let cfg = self.state.config().clone();
        let mut ops_bucket = TokenBucket::new(cfg.rate_per_sec, cfg.rate_burst);
        let mut presence_bucket = TokenBucket::new(cfg.rate_per_sec, cfg.rate_burst);
        let mut last_notice: Option<Instant> = None;
        let idle = tokio::time::sleep(cfg.conn_idle_timeout);
        tokio::pin!(idle);
        loop {
            let msg = tokio::select! {
                inbound = stream.next() => match inbound {
                    Some(Ok(m)) => m,
                    _ => return,
                },
                _ = &mut idle => {
                    tracing::info!("idle timeout");
                    let _ = ctrl.send(Ctrl::Close(CLOSE_IDLE, "idle timeout")).await;
                    return;
                }
            };
            idle.as_mut().reset(Instant::now() + cfg.conn_idle_timeout);
            let flow = match msg {
                Message::Binary(b) => {
                    self.frame(&ctrl, board, &b, &mut ops_bucket, &mut presence_bucket, &mut last_notice)
                        .await
                }
                Message::Text(_) => {
                    reply_error(&ctrl, ErrorCode::BadMessage, "binary frames only").await;
                    Flow::Continue
                }
                Message::Close(_) => return,
                Message::Ping(_) | Message::Pong(_) => Flow::Continue,
            };
            if let Flow::Close(code, why) = flow {
                let _ = ctrl.send(Ctrl::Close(code, why)).await;
                return;
            }
        }
    }

    async fn frame(
        &self,
        ctrl: &mpsc::Sender<Ctrl>,
        board: &mpsc::Sender<BoardCmd>,
        bytes: &[u8],
        ops_bucket: &mut TokenBucket,
        presence_bucket: &mut TokenBucket,
        last_notice: &mut Option<Instant>,
    ) -> Flow {
        let msg: ClientMsg = match decode(bytes) {
            Ok(m) => m,
            Err(e) => {
                tracing::debug!(error = %e, "undecodable frame");
                reply_error(ctrl, ErrorCode::BadMessage, format!("undecodable frame: {e}")).await;
                return Flow::Continue;
            }
        };
        if let ClientMsg::Presence(p) = msg {
            // Presence is lossy: over the limit or malformed → silently dropped.
            if presence_bucket.try_take() && presence_ok(&p) {
                let _ = board.try_send(BoardCmd::Presence {
                    conn_id: self.conn_id,
                    presence: p,
                });
            }
            return Flow::Continue;
        }
        // Everything else is throttled (never dropped): over the limit we stop reading the
        // socket until the bucket refills, which backpressures the client. Outbound frames
        // keep flowing meanwhile (the writer is a separate loop).
        let delay = ops_bucket.take_or_delay();
        if !delay.is_zero() {
            if last_notice.is_none_or(|t| t.elapsed() >= RATE_LIMIT_NOTICE_EVERY) {
                *last_notice = Some(Instant::now());
                tracing::info!("rate limited; throttling");
                reply_error(ctrl, ErrorCode::RateLimited, "rate limited; messages are being delayed").await;
            }
            tokio::time::sleep(delay).await;
        }
        match msg {
            ClientMsg::Hello { .. } => {
                reply_error(ctrl, ErrorCode::BadMessage, "duplicate Hello").await;
                Flow::Continue
            }
            ClientMsg::Ops { batch_id, ops } => {
                if let Err(inv) = validate_ops(self.client_id, &ops) {
                    tracing::info!(batch_id, code = ?inv.code, message = %inv.message, "batch rejected");
                    reply(
                        ctrl,
                        &ServerMsg::Nack {
                            batch_id,
                            code: inv.code,
                            message: format!("batch {batch_id} rejected: {}", inv.message),
                        },
                    )
                    .await;
                    return Flow::Continue;
                }
                if board
                    .send(BoardCmd::Ops {
                        conn_id: self.conn_id,
                        batch_id,
                        ops,
                    })
                    .await
                    .is_err()
                {
                    return Flow::Close(CLOSE_INTERNAL, "board gone");
                }
                Flow::Continue
            }
            ClientMsg::Rename(name) => {
                let name = sanitize_name(&name);
                if board
                    .send(BoardCmd::Rename {
                        conn_id: self.conn_id,
                        name,
                    })
                    .await
                    .is_err()
                {
                    return Flow::Close(CLOSE_INTERNAL, "board gone");
                }
                Flow::Continue
            }
            ClientMsg::Ping(n) => {
                reply(ctrl, &ServerMsg::Pong(n)).await;
                Flow::Continue
            }
            ClientMsg::Presence(_) => unreachable!(),
        }
    }
}

/// Reader → writer.
enum Ctrl {
    /// A reply frame (Error, Nack, Pong).
    Frame(Bytes),
    /// Send a close frame and stop.
    Close(u16, &'static str),
}

const CTRL_QUEUE: usize = 64;
/// Most outbound frames written before one flush.
const MAX_BATCH_FRAMES: usize = 64;
/// Stop adding frames to a flush once this many bytes are buffered.
const MAX_BATCH_BYTES: usize = 1 << 20;

async fn reply(ctrl: &mpsc::Sender<Ctrl>, msg: &ServerMsg) {
    if let Ok(b) = encode_server_msg(msg) {
        let _ = ctrl.send(Ctrl::Frame(Bytes::from(b))).await;
    }
}

async fn reply_error(ctrl: &mpsc::Sender<Ctrl>, code: ErrorCode, message: impl Into<String>) {
    reply(
        ctrl,
        &ServerMsg::Error {
            code,
            message: message.into(),
        },
    )
    .await;
}

type Sink = SplitSink<WebSocket, Message>;

/// Write `first`, then (if `more` is given) up to `MAX_BATCH_FRAMES` already-queued
/// frames, then flush once — all under one `SEND_TIMEOUT`.
async fn send_batch(sink: &mut Sink, first: Message, more: Option<&mut PeerRx>) -> bool {
    let write = async {
        let mut bytes = match &first {
            Message::Binary(b) => b.len(),
            _ => 0,
        };
        sink.feed(first).await?;
        if let Some(out) = more {
            for _ in 1..MAX_BATCH_FRAMES {
                if bytes >= MAX_BATCH_BYTES {
                    break;
                }
                let Some(b) = out.try_recv() else { break };
                bytes += b.len();
                sink.feed(Message::Binary(b)).await?;
            }
        }
        sink.flush().await
    };
    matches!(tokio::time::timeout(SEND_TIMEOUT, write).await, Ok(Ok(())))
}

async fn close_sink(sink: &mut Sink, code: u16, reason: &str) {
    let frame = Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }));
    send_batch(sink, frame, None).await;
}

async fn write_loop(
    mut sink: Sink,
    mut out: PeerRx,
    mut ctrl: mpsc::Receiver<Ctrl>,
    mut shutdown: watch::Receiver<bool>,
    ping_interval: Duration,
) {
    let mut ping = tokio::time::interval_at(Instant::now() + ping_interval, ping_interval);
    loop {
        tokio::select! {
            biased;
            _ = async { let _ = shutdown.wait_for(|v| *v).await; } => {
                close_sink(&mut sink, CLOSE_RESTART, "server restarting").await;
                return;
            }
            c = ctrl.recv() => match c {
                Some(Ctrl::Frame(b)) => {
                    if !send_batch(&mut sink, Message::Binary(b), None).await {
                        return;
                    }
                }
                Some(Ctrl::Close(code, why)) => {
                    close_sink(&mut sink, code, why).await;
                    return;
                }
                // Reader finished: the socket is closed or closing.
                None => return,
            },
            frame = out.recv() => match frame {
                Some(b) => {
                    if !send_batch(&mut sink, Message::Binary(b), Some(&mut out)).await {
                        tracing::info!("send stalled or failed; closing");
                        return;
                    }
                }
                None => {
                    // Access revoked (made private, removed, board deleted): a terminal code.
                    if let Some(d) = out.revoked() {
                        tracing::info!(?d, "access revoked by board");
                        close_sink(&mut sink, d.close_code(), d.message()).await;
                    } else {
                        tracing::info!("dropped by board (slow consumer or board closing)");
                        close_sink(&mut sink, CLOSE_TRY_AGAIN, "fell behind; reconnect").await;
                    }
                    return;
                }
            },
            _ = ping.tick() => {
                if !send_batch(&mut sink, Message::Ping(Bytes::new()), None).await {
                    return;
                }
            }
        }
    }
}
