//! WebSocket connection task: handshake, validation, rate limiting, and pumping frames
//! between the socket and the board actor.
//!
//! Close codes: 1008 bad/forbidden input, 1011 internal, 1012 server restarting,
//! 1013 dropped for falling behind (reconnect + resync), 4000 idle timeout,
//! 4001 protocol version mismatch.

use crate::AppState;
use crate::board::BoardCmd;
use crate::ratelimit::TokenBucket;
use crate::validate::{presence_ok, sanitize_name, valid_board_id, validate_ops};
use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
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

/// A socket write that can't complete in this long (client not reading, TCP window full)
/// closes the connection, so a stalled client can't pin its task forever.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Minimum spacing of informational RateLimited errors while a connection is throttled.
const RATE_LIMIT_NOTICE_EVERY: Duration = Duration::from_secs(5);

pub async fn upgrade(
    Path(board_id): Path<String>,
    State(state): State<AppState>,
    ws: WebSocketUpgrade,
) -> Response {
    if !valid_board_id(&board_id) {
        return (StatusCode::BAD_REQUEST, "invalid board id").into_response();
    }
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| run(socket, board_id, state))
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

async fn run(mut socket: WebSocket, board_id: String, state: AppState) {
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
    let conn_id = state.next_conn_id();
    let span = tracing::info_span!("conn", board_id = %board_id, client_id, conn_id);
    let conn = Conn {
        state,
        board_id,
        client_id,
        conn_id,
    };
    conn.serve(socket, sanitize_name(&name), last_seq)
        .instrument(span)
        .await;
}

struct Conn {
    state: AppState,
    board_id: String,
    client_id: ClientId,
    conn_id: u64,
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
    ) -> Option<(mpsc::Sender<BoardCmd>, mpsc::Receiver<Bytes>)> {
        for _ in 0..3 {
            let board = self.state.registry().get_or_spawn(&self.board_id)?;
            let (tx, rx) = mpsc::channel(self.state.config().peer_queue.max(1));
            let (reply, done) = oneshot::channel();
            let cmd = BoardCmd::Join {
                conn_id: self.conn_id,
                client_id: self.client_id,
                name: name.to_owned(),
                last_seq,
                tx,
                reply,
            };
            if board.send(cmd).await.is_err() {
                continue;
            }
            if done.await.is_ok() {
                return Some((board, rx));
            }
        }
        None
    }

    async fn serve(self, mut socket: WebSocket, name: String, last_seq: Option<u64>) {
        let cfg = self.state.config().clone();
        let Some((board, mut out)) = self.join(&name, last_seq).await else {
            send_error(&mut socket, ErrorCode::Internal, "board unavailable").await;
            close(&mut socket, CLOSE_RESTART, "board unavailable").await;
            return;
        };
        let mut shutdown = self.state.shutdown_rx();
        let mut ops_bucket = TokenBucket::new(cfg.rate_per_sec, cfg.rate_burst);
        let mut presence_bucket = TokenBucket::new(cfg.rate_per_sec, cfg.rate_burst);
        let mut last_notice: Option<Instant> = None;
        let mut ping =
            tokio::time::interval_at(Instant::now() + cfg.ping_interval, cfg.ping_interval);
        let idle = tokio::time::sleep(cfg.conn_idle_timeout);
        tokio::pin!(idle);

        loop {
            tokio::select! {
                biased;
                _ = async { let _ = shutdown.wait_for(|v| *v).await; } => {
                    close(&mut socket, CLOSE_RESTART, "server restarting").await;
                    break;
                }
                frame = out.recv() => match frame {
                    Some(b) => if !send_frame(&mut socket, Message::Binary(b)).await {
                        tracing::info!("send stalled or failed; closing");
                        break
                    },
                    None => {
                        tracing::info!("dropped by board (slow consumer or board closing)");
                        close(&mut socket, CLOSE_TRY_AGAIN, "fell behind; reconnect").await;
                        break;
                    }
                },
                inbound = socket.recv() => {
                    let Some(Ok(msg)) = inbound else { break };
                    idle.as_mut().reset(Instant::now() + cfg.conn_idle_timeout);
                    let flow = match msg {
                        Message::Binary(b) => {
                            self.frame(&mut socket, &board, &b, &mut ops_bucket, &mut presence_bucket, &mut last_notice).await
                        }
                        Message::Text(_) => {
                            send_error(&mut socket, ErrorCode::BadMessage, "binary frames only").await;
                            Flow::Continue
                        }
                        Message::Close(_) => break,
                        Message::Ping(_) | Message::Pong(_) => Flow::Continue,
                    };
                    if let Flow::Close(code, why) = flow {
                        close(&mut socket, code, why).await;
                        break;
                    }
                }
                _ = ping.tick() => {
                    if !send_frame(&mut socket, Message::Ping(Bytes::new())).await { break }
                }
                _ = &mut idle => {
                    tracing::info!("idle timeout");
                    close(&mut socket, CLOSE_IDLE, "idle timeout").await;
                    break;
                }
            }
        }
        let _ = board
            .send(BoardCmd::Leave {
                conn_id: self.conn_id,
            })
            .await;
        tracing::debug!("connection closed");
    }

    async fn frame(
        &self,
        socket: &mut WebSocket,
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
                send_error(
                    socket,
                    ErrorCode::BadMessage,
                    format!("undecodable frame: {e}"),
                )
                .await;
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
        // socket until the bucket refills, which backpressures the client.
        let delay = ops_bucket.take_or_delay();
        if !delay.is_zero() {
            if last_notice.is_none_or(|t| t.elapsed() >= RATE_LIMIT_NOTICE_EVERY) {
                *last_notice = Some(Instant::now());
                tracing::info!("rate limited; throttling");
                send_error(
                    socket,
                    ErrorCode::RateLimited,
                    "rate limited; messages are being delayed",
                )
                .await;
            }
            tokio::time::sleep(delay).await;
        }
        match msg {
            ClientMsg::Hello { .. } => {
                send_error(socket, ErrorCode::BadMessage, "duplicate Hello").await;
                Flow::Continue
            }
            ClientMsg::Ops { batch_id, ops } => {
                if let Err(inv) = validate_ops(self.client_id, &ops) {
                    tracing::info!(batch_id, code = ?inv.code, message = %inv.message, "batch rejected");
                    send(
                        socket,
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
                send(socket, &ServerMsg::Pong(n)).await;
                Flow::Continue
            }
            ClientMsg::Presence(_) => unreachable!(),
        }
    }
}
