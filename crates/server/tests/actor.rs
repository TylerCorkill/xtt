//! Board actor edge cases: claims that are slow, refused or abandoned, ACL changes and
//! deletes that race other commands, and peers whose queues are full or gone. Some drive the
//! actor's inbox directly (`BoardCmd`), standing in for a connection.

mod common;

use common::*;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use xtt_protocol::{ClientMsg, ErrorCode, PROTOCOL_VERSION, Presence, ServerMsg};
use xtt_server::Config;
use xtt_server::acl::Denied;
use xtt_server::board::{BoardCmd, PeerRx, peer_channel};

fn config(db: &std::path::Path) -> Config {
    Config {
        dev_login: true,
        secret_key: Some([7; 32]),
        ..test_config(db)
    }
}

async fn user_id(srv: &TestServer, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE display_name = ?")
        .bind(name)
        .fetch_one(srv.state.store().pool())
        .await
        .unwrap()
}

/// Connect (signed in as `cookie`) and send Hello, without waiting for the answer.
async fn hello(srv: &TestServer, board: &str, cookie: &str, client_id: u64) -> Client {
    let mut c = Client::connect_with_cookie(&srv.ws_url(board), cookie).await;
    c.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: board.into(),
        client_id,
        name: String::new(),
        last_seq: None,
    })
    .await;
    c
}

/// The Error and close code a refused or kicked connection gets.
async fn refusal(c: &mut Client) -> (ErrorCode, Option<u16>) {
    loop {
        match c.try_recv().await {
            Some(ServerMsg::Error { code, .. }) => return (code, c.expect_close().await),
            Some(_) => continue,
            None => panic!("closed without an Error"),
        }
    }
}

/// A peer that is only a queue: the test holds (or drops) the receiving end.
struct FakePeer {
    rx: PeerRx,
    reply: oneshot::Receiver<Result<(), Denied>>,
}

async fn fake_join(
    board: &mpsc::Sender<BoardCmd>,
    conn_id: u64,
    user: Option<i64>,
    max_frames: usize,
) -> FakePeer {
    let (tx, rx) = peer_channel(max_frames, 1 << 20);
    let (reply, done) = oneshot::channel();
    board
        .send(BoardCmd::Join {
            conn_id,
            client_id: conn_id,
            name: format!("peer{conn_id}"),
            last_seq: None,
            user,
            tx,
            reply,
        })
        .await
        .unwrap();
    FakePeer { rx, reply: done }
}

/// While a claim's write waits on the database: a second connection of the claimant
/// waits with it, an ACL change is ignored (the claim sets the ACL), and both are
/// admitted once it commits.
#[tokio::test]
async fn joins_and_acl_changes_during_a_slow_claim() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let ann = login(&srv, "Ann").await;

    let lock = hold_write_lock(&srv).await;
    let mut first = hello(&srv, "slow", &ann, 1).await;
    let board = {
        let reg = srv.state.registry().clone();
        eventually(move || reg.get("slow").is_some()).await;
        srv.state.registry().get("slow").unwrap()
    };
    // Let the claim reach the database.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut second = hello(&srv, "slow", &ann, 2).await;
    board.send(BoardCmd::AclChanged).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    release(lock).await;

    assert!(matches!(first.recv().await, ServerMsg::Welcome { .. }));
    assert!(matches!(second.recv().await, ServerMsg::Welcome { .. }));
    srv.stop().await;
}

/// A delete that arrives while the board's claim is still being written refuses the
/// waiting joins (4403), then deletes once the claim lands.
#[tokio::test]
async fn delete_during_a_claim() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let ann = login(&srv, "Ann").await;

    let lock = hold_write_lock(&srv).await;
    let mut c = hello(&srv, "gone", &ann, 1).await;
    let reg = srv.state.registry().clone();
    eventually(move || reg.get("gone").is_some()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (reply, deleted) = oneshot::channel();
    let board = srv.state.registry().get("gone").unwrap();
    board.send(BoardCmd::Delete { reply }).await.unwrap();
    assert_eq!(refusal(&mut c).await, (ErrorCode::Forbidden, Some(4403)));
    release(lock).await;
    assert!(deleted.await.unwrap());
    let owner: Option<i64> =
        sqlx::query_scalar("SELECT owner_id FROM boards WHERE board_id = 'gone'")
            .fetch_optional(srv.state.store().pool())
            .await
            .unwrap();
    assert_eq!(owner, None);
    srv.stop().await;
}

/// The actor thought the board was unowned, but someone else's claim is already stored:
/// the claim is refused, the actor restarts from the database, and the join is decided
/// against the real owner.
#[tokio::test]
async fn claim_of_a_board_owned_meanwhile() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let ann = login(&srv, "Ann").await;
    let _bob = login(&srv, "Bob").await;
    let bob = user_id(&srv, "Bob").await;

    srv.state.registry().get_or_spawn("taken").unwrap();
    exec(
        &srv,
        &format!(
            "INSERT INTO boards (board_id, owner_id, visibility, created_at) VALUES ('taken', {bob}, 'private', 0)"
        ),
    )
    .await;
    let mut c = hello(&srv, "taken", &ann, 1).await;
    assert_eq!(refusal(&mut c).await, (ErrorCode::Forbidden, Some(4403)));
    srv.stop().await;
}

/// A claim whose write fails outright: the board can't load either, so the join gives up.
#[tokio::test]
async fn claim_that_cannot_be_written() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let ann = login(&srv, "Ann").await;
    srv.state.registry().get_or_spawn("nowhere").unwrap();
    break_table(&srv, "boards").await;
    let mut c = hello(&srv, "nowhere", &ann, 1).await;
    assert_eq!(refusal(&mut c).await, (ErrorCode::Internal, Some(1012)));
    srv.stop().await;
}

/// The claimant's connection went away before its claim committed: nobody is admitted,
/// and the board is idle again.
#[tokio::test]
async fn claim_whose_joiner_left() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    login(&srv, "Ann").await;
    let ann = user_id(&srv, "Ann").await;
    let board = srv.state.registry().get_or_spawn("left").unwrap();
    let lock = hold_write_lock(&srv).await;
    let peer = fake_join(&board, 1_000_001, Some(ann), 8).await;
    drop(peer.rx);
    tokio::time::sleep(Duration::from_millis(100)).await;
    release(lock).await;
    // Its reply is dropped unanswered: the Welcome had nowhere to go.
    assert!(peer.reply.await.is_err());
    srv.stop().await;
}

/// An ACL reload that fails stops the actor (peers reconnect, 1013) rather than keep a
/// stale ACL; a Shutdown that queued meanwhile is still answered.
#[tokio::test]
async fn failed_acl_reload_stops_the_board() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let (mut c, _) = join(&srv, "b", 1, "A").await;
    let board = srv.state.registry().get("b").unwrap();
    break_table(&srv, "boards").await;
    let (reply, stopped) = oneshot::channel();
    let (export, exported) = oneshot::channel();
    board.send(BoardCmd::AclChanged).await.unwrap();
    board
        .send(BoardCmd::Export {
            user: None,
            reply: export,
        })
        .await
        .unwrap();
    board.send(BoardCmd::Shutdown { reply }).await.unwrap();
    assert_eq!(c.expect_close().await, Some(1013));
    stopped.await.unwrap();
    // Anything else queued is dropped unanswered.
    assert!(exported.await.is_err());
    srv.stop().await;
}

/// A delete right after writes: they land first, then everything goes. Commands queued
/// behind it are answered (a second delete with the same outcome).
#[tokio::test]
async fn delete_after_writes_answers_queued_commands() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(Config {
        snapshot_every: 1,
        snapshot_min_interval: Duration::ZERO,
        ..config(&db)
    })
    .await;
    let ann = login(&srv, "Ann").await;
    let mut c = hello(&srv, "busy", &ann, 1).await;
    assert!(matches!(c.recv().await, ServerMsg::Welcome { .. }));
    for i in 1..=3 {
        c.send(&ClientMsg::Ops {
            batch_id: i,
            ops: vec![rect(1, i, 0.0)],
        })
        .await;
    }
    for _ in 1..=3 {
        assert!(matches!(c.recv().await, ServerMsg::Ack { .. }));
    }
    let board = srv.state.registry().get("busy").unwrap();
    let (r1, d1) = oneshot::channel();
    let (r2, shut) = oneshot::channel();
    let (r3, d2) = oneshot::channel();
    board.send(BoardCmd::Delete { reply: r1 }).await.unwrap();
    board.send(BoardCmd::Shutdown { reply: r2 }).await.unwrap();
    board.send(BoardCmd::Delete { reply: r3 }).await.unwrap();
    assert!(d1.await.unwrap());
    shut.await.unwrap();
    assert!(d2.await.unwrap());
    assert_eq!(refusal(&mut c).await, (ErrorCode::Forbidden, Some(4403)));
    let ops: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ops WHERE board_id = 'busy'")
        .fetch_one(srv.state.store().pool())
        .await
        .unwrap();
    assert_eq!(ops, 0);
    srv.stop().await;
}

/// Peers whose queue is full are dropped wherever a frame doesn't fit: their own Ack, or
/// a broadcast to everyone. Commands for a connection that isn't a peer are ignored.
#[tokio::test]
async fn full_queues_and_unknown_peers() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    // C is a real client that watches the others come and go.
    let (mut c, _) = join(&srv, "q", 3, "C").await;
    let board = srv.state.registry().get("q").unwrap();
    // One frame each: the Welcome fills it.
    let mut a = fake_join(&board, 1_000_001, None, 1).await;
    assert_eq!(a.reply.await.unwrap(), Ok(()));
    assert!(matches!(c.recv().await, ServerMsg::PeerJoined(_)));
    board
        .send(BoardCmd::Ops {
            conn_id: 1_000_001,
            batch_id: 1,
            ops: vec![rect(1_000_001, 1, 0.0)],
        })
        .await
        .unwrap();
    // The same release that sends C the ops finds no room for A's Ack, and drops A.
    assert!(matches!(c.recv().await, ServerMsg::RemoteOps { .. }));
    assert_eq!(c.recv().await, ServerMsg::PeerLeft(1_000_001));
    assert!(a.rx.recv().await.is_some());
    assert!(a.rx.recv().await.is_none());

    // B has no room for "D joined".
    let mut b = fake_join(&board, 1_000_002, None, 1).await;
    assert_eq!(b.reply.await.unwrap(), Ok(()));
    assert!(matches!(c.recv().await, ServerMsg::PeerJoined(_)));
    let (_d, _) = join(&srv, "q", 4, "D").await;
    assert!(matches!(c.recv().await, ServerMsg::PeerJoined(_)));
    assert_eq!(c.recv().await, ServerMsg::PeerLeft(1_000_002));
    assert!(b.rx.recv().await.is_some());
    assert!(b.rx.recv().await.is_none());

    for cmd in [
        BoardCmd::Presence {
            conn_id: 42,
            presence: Presence::default(),
        },
        BoardCmd::Rename {
            conn_id: 42,
            name: "x".into(),
        },
        BoardCmd::Ops {
            conn_id: 42,
            batch_id: 1,
            ops: vec![],
        },
    ] {
        board.send(cmd).await.unwrap();
    }
    c.send(&ClientMsg::Ping(7)).await;
    assert_eq!(c.recv().await, ServerMsg::Pong(7));
    srv.stop().await;
}

/// A peer that leaves with presence still waiting for the next tick: the tick finds
/// nothing to send.
#[tokio::test]
async fn presence_of_a_peer_that_left() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(Config {
        presence_tick: Duration::from_millis(300),
        ..config(&db)
    })
    .await;
    let (mut watcher, _) = join(&srv, "p", 1, "W").await;
    let board = srv.state.registry().get("p").unwrap();
    let peer = fake_join(&board, 1_000_001, None, 64).await;
    assert_eq!(peer.reply.await.unwrap(), Ok(()));
    assert!(matches!(watcher.recv().await, ServerMsg::PeerJoined(_)));
    let moved = |x: f32| BoardCmd::Presence {
        conn_id: 1_000_001,
        presence: Presence {
            cursor: Some([x, 0.0]),
            ..Default::default()
        },
    };
    board.send(moved(1.0)).await.unwrap();
    assert!(matches!(
        watcher.recv().await,
        ServerMsg::PeerPresenceBatch(_)
    ));
    // The next batch is due a tick after that one; the peer leaves first.
    board.send(moved(2.0)).await.unwrap();
    board
        .send(BoardCmd::Leave { conn_id: 1_000_001 })
        .await
        .unwrap();
    assert_eq!(watcher.recv().await, ServerMsg::PeerLeft(1_000_001));
    watcher.expect_silence(Duration::from_millis(500)).await;
    srv.stop().await;
}

/// A board whose stored data doesn't load can't be joined: after its retries the
/// connection is told to come back later (1012). A Shutdown queued before the failed
/// load is reported as never confirmed, not waited on forever.
#[tokio::test]
async fn unloadable_board() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    corrupt_snapshot(&srv, "bad").await;
    let mut c = srv.connect("bad").await;
    c.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: "bad".into(),
        client_id: 1,
        name: String::new(),
        last_seq: None,
    })
    .await;
    assert_eq!(refusal(&mut c).await, (ErrorCode::Internal, Some(1012)));

    srv.state.registry().get_or_spawn("bad").unwrap();
    srv.state.registry().shutdown_all().await;
    srv.stop().await;
}
