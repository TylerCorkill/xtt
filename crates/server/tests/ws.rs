//! End-to-end tests: real WebSocket clients against an in-process server.

mod common;

use common::*;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;
use xtt_doc::{ElementId, Field, Op, Point, Stamp};
use xtt_protocol::{ClientMsg, ErrorCode, PROTOCOL_VERSION, Presence, ServerMsg, Sync};
use xtt_server::board::PEER_PALETTE;

const SILENCE: Duration = Duration::from_millis(200);

#[tokio::test]
async fn join_gets_welcome_and_peers_are_announced() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;

    let (mut a, wa) = join(&srv, "board1", 1, "Ada").await;
    let ServerMsg::Welcome {
        client_id,
        color,
        seq,
        sync,
        peers,
    } = wa
    else {
        unreachable!()
    };
    assert_eq!((client_id, seq), (1, 0));
    assert_eq!(color, PEER_PALETTE[0].0);
    assert_eq!(sync, Sync::Snapshot(vec![]));
    assert!(peers.is_empty());

    let (_b, wb) = join(&srv, "board1", 2, "Bob").await;
    let ServerMsg::Welcome { color, peers, .. } = wb else {
        unreachable!()
    };
    assert_eq!(
        color, PEER_PALETTE[1].0,
        "distinct colors for concurrent peers"
    );
    assert_eq!(peers.len(), 1);
    assert_eq!((peers[0].client_id, peers[0].name.as_str()), (1, "Ada"));

    match a.recv().await {
        ServerMsg::PeerJoined(p) => assert_eq!(
            (p.client_id, p.name.as_str(), p.color),
            (2, "Bob", PEER_PALETTE[1].0)
        ),
        m => panic!("expected PeerJoined, got {m:?}"),
    }
    srv.stop().await;
}

#[tokio::test]
async fn ops_are_acked_and_fanned_out() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    let (mut b, _) = join(&srv, "b", 2, "B").await;
    let _ = a.recv().await; // PeerJoined(B)

    let ops = vec![rect(1, 1, 5.0), rect(1, 2, 6.0)];
    a.send(&ClientMsg::Ops {
        batch_id: 42,
        ops: ops.clone(),
    })
    .await;
    assert_eq!(
        a.recv().await,
        ServerMsg::Ack {
            batch_id: 42,
            seq: 1
        }
    );
    assert_eq!(
        b.recv().await,
        ServerMsg::RemoteOps {
            from: 1,
            seq: 1,
            ops
        }
    );
    a.expect_silence(SILENCE).await; // not echoed back

    // B edits; A sees it with the next seq.
    let ops = vec![rect(2, 3, 7.0)];
    b.send(&ClientMsg::Ops {
        batch_id: 1,
        ops: ops.clone(),
    })
    .await;
    assert_eq!(
        b.recv().await,
        ServerMsg::Ack {
            batch_id: 1,
            seq: 2
        }
    );
    assert_eq!(
        a.recv().await,
        ServerMsg::RemoteOps {
            from: 2,
            seq: 2,
            ops
        }
    );

    // Export reflects live state.
    let (status, body) = srv.get("/api/boards/b/export").await;
    assert_eq!(status, 200);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["seq"], 2);
    assert_eq!(v["elements"].as_array().unwrap().len(), 3);
    assert!(v["elements"][0].get("stamps").is_none());
    srv.stop().await;
}

#[tokio::test]
async fn reconnect_with_last_seq_gets_delta() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    let mut sent = Vec::new();
    for i in 1..=3u64 {
        let ops = vec![rect(1, i, i as f32)];
        a.send(&ClientMsg::Ops {
            batch_id: i,
            ops: ops.clone(),
        })
        .await;
        assert_eq!(
            a.recv().await,
            ServerMsg::Ack {
                batch_id: i,
                seq: i
            }
        );
        sent.push((i, ops));
    }
    a.close().await;

    let mut a = srv.connect("b").await;
    match a.hello("b", 1, "A", Some(1)).await {
        ServerMsg::Welcome {
            seq,
            sync: Sync::Delta(d),
            ..
        } => {
            assert_eq!(seq, 3);
            assert_eq!(d, sent[1..].to_vec());
        }
        m => panic!("expected Delta, got {m:?}"),
    }
    a.close().await;

    // Up to date → empty delta.
    let mut a = srv.connect("b").await;
    match a.hello("b", 1, "A", Some(3)).await {
        ServerMsg::Welcome {
            sync: Sync::Delta(d),
            ..
        } => assert!(d.is_empty()),
        m => panic!("expected empty Delta, got {m:?}"),
    }
    a.close().await;

    // last_seq from the future (e.g. DB was reset) → snapshot.
    let mut a = srv.connect("b").await;
    match a.hello("b", 1, "A", Some(99)).await {
        ServerMsg::Welcome {
            sync: Sync::Snapshot(els),
            ..
        } => assert_eq!(els.len(), 3),
        m => panic!("expected Snapshot, got {m:?}"),
    }
    srv.stop().await;
}

#[tokio::test]
async fn delta_falls_back_to_snapshot_outside_retention() {
    let (_d, db) = temp_db();
    let mut cfg = test_config(&db);
    cfg.retain_ops = 2;
    cfg.snapshot_every = 2;
    cfg.snapshot_min_interval = Duration::ZERO;
    let srv = TestServer::start_with(cfg).await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    for i in 1..=5u64 {
        a.send(&ClientMsg::Ops {
            batch_id: i,
            ops: vec![rect(1, i, 0.0)],
        })
        .await;
        let _ = a.recv().await;
    }
    a.close().await;
    let mut a = srv.connect("b").await;
    match a.hello("b", 1, "A", Some(1)).await {
        ServerMsg::Welcome {
            seq: 5,
            sync: Sync::Snapshot(els),
            ..
        } => assert_eq!(els.len(), 5),
        m => panic!("expected Snapshot, got {m:?}"),
    }
    a.close().await;
    let mut a = srv.connect("b").await;
    match a.hello("b", 1, "A", Some(3)).await {
        ServerMsg::Welcome {
            seq: 5,
            sync: Sync::Delta(d),
            ..
        } => {
            assert_eq!(d.iter().map(|(s, _)| *s).collect::<Vec<_>>(), vec![4, 5])
        }
        m => panic!("expected Delta, got {m:?}"),
    }
    srv.stop().await;
}

#[tokio::test]
async fn state_persists_across_graceful_restart() {
    let (_d, db) = temp_db();
    let mut cfg = test_config(&db);
    cfg.snapshot_every = 2; // exercise snapshot + replay
    cfg.snapshot_min_interval = Duration::ZERO;
    let srv = TestServer::start_with(cfg.clone()).await;
    let (mut a, _) = join(&srv, "persist", 1, "A").await;
    let id = ElementId::new();
    a.send(&ClientMsg::Ops {
        batch_id: 1,
        ops: vec![Op::Create {
            id,
            kind: xtt_doc::ElementKind::Text,
            stamp: Stamp {
                lamport: 1,
                client: 1,
            },
            fields: vec![Field::Text("hi".into())],
        }],
    })
    .await;
    let _ = a.recv().await;
    for i in 2..=5u64 {
        a.send(&ClientMsg::Ops {
            batch_id: i,
            ops: vec![Op::Set {
                id,
                stamp: Stamp {
                    lamport: i,
                    client: 1,
                },
                field: Field::Text(format!("v{i}")),
            }],
        })
        .await;
        let _ = a.recv().await;
    }
    a.send(&ClientMsg::Ops {
        batch_id: 9,
        ops: vec![Op::Set {
            id,
            stamp: Stamp {
                lamport: 9,
                client: 1,
            },
            field: Field::Deleted(true),
        }],
    })
    .await;
    let _ = a.recv().await;
    srv.stop().await;
    let _ = a.try_recv().await; // server closed us

    let srv = TestServer::start_with(cfg).await;
    let mut b = srv.connect("persist").await;
    match b.hello("persist", 2, "B", None).await {
        ServerMsg::Welcome {
            seq,
            sync: Sync::Snapshot(els),
            ..
        } => {
            assert_eq!(seq, 6);
            assert_eq!(els.len(), 1, "tombstones included in snapshot");
            assert_eq!(els[0].text, "v5");
            assert!(els[0].deleted);
        }
        m => panic!("expected Snapshot, got {m:?}"),
    }
    // Export omits tombstones.
    let (_, body) = srv.get("/api/boards/persist/export").await;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["elements"].as_array().unwrap().len(), 0);
    srv.stop().await;
}

#[tokio::test]
async fn acked_ops_survive_a_crash() {
    // Server 1 is never shut down (no final snapshot): acked batches must already be on disk.
    let (_d, db) = temp_db();
    let srv1 = TestServer::start(&db).await;
    let (mut a, _) = join(&srv1, "crash", 1, "A").await;
    for i in 1..=3u64 {
        a.send(&ClientMsg::Ops {
            batch_id: i,
            ops: vec![rect(1, i, 0.0)],
        })
        .await;
        assert_eq!(
            a.recv().await,
            ServerMsg::Ack {
                batch_id: i,
                seq: i
            }
        );
    }
    let srv2 = TestServer::start(&db).await;
    let mut b = srv2.connect("crash").await;
    match b.hello("crash", 2, "B", Some(1)).await {
        ServerMsg::Welcome {
            seq: 3,
            sync: Sync::Delta(d),
            ..
        } => assert_eq!(d.len(), 2),
        m => panic!("expected Delta, got {m:?}"),
    }
    srv2.stop().await;
}

#[tokio::test]
async fn version_mismatch_is_rejected() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    let mut c = srv.connect("b").await;
    c.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION + 1,
        board_id: "b".into(),
        client_id: 1,
        name: "x".into(),
        last_seq: None,
    })
    .await;
    match c.recv().await {
        ServerMsg::Error {
            code: ErrorCode::VersionMismatch,
            ..
        } => {}
        m => panic!("expected VersionMismatch, got {m:?}"),
    }
    assert_eq!(c.expect_close().await, Some(4001));
    srv.stop().await;
}

#[tokio::test]
async fn bad_handshakes_are_rejected() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    // Board id in Hello must match the URL.
    let mut c = srv.connect("b").await;
    c.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: "other".into(),
        client_id: 1,
        name: "x".into(),
        last_seq: None,
    })
    .await;
    assert!(matches!(
        c.recv().await,
        ServerMsg::Error {
            code: ErrorCode::BadMessage,
            ..
        }
    ));
    // First frame must be Hello.
    let mut c = srv.connect("b").await;
    c.send(&ClientMsg::Ping(1)).await;
    assert!(matches!(
        c.recv().await,
        ServerMsg::Error {
            code: ErrorCode::BadMessage,
            ..
        }
    ));
    // Invalid board ids are refused before upgrade.
    let (status, _) = srv.get("/ws/bad.id").await;
    assert_eq!(status, 400);
    let (status, _) = srv
        .get(&format!("/api/boards/{}/export", "x".repeat(65)))
        .await;
    assert_eq!(status, 400);
    let (status, body) = srv.get("/healthz").await;
    assert_eq!((status, body.as_str()), (200, "ok"));
    srv.stop().await;
}

#[tokio::test]
async fn invalid_batches_are_rejected_and_connection_survives() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    let (mut b, _) = join(&srv, "b", 2, "B").await;
    let _ = a.recv().await;

    let too_many: Vec<Op> = (0..2001).map(|i| rect(1, i + 1, 0.0)).collect();
    a.send(&ClientMsg::Ops {
        batch_id: 7,
        ops: too_many,
    })
    .await;
    match a.recv().await {
        ServerMsg::Nack {
            batch_id: 7,
            code: ErrorCode::TooLarge,
            message,
        } => assert!(message.contains("batch 7")),
        m => panic!("expected TooLarge, got {m:?}"),
    }
    let id = ElementId::new();
    let pts = Op::Set {
        id,
        stamp: Stamp {
            lamport: 1,
            client: 1,
        },
        field: Field::Points(vec![Point::default(); 10_001]),
    };
    a.send(&ClientMsg::Ops {
        batch_id: 8,
        ops: vec![pts],
    })
    .await;
    assert!(matches!(
        a.recv().await,
        ServerMsg::Nack {
            batch_id: 8,
            code: ErrorCode::TooLarge,
            ..
        }
    ));
    let nan = Op::Set {
        id,
        stamp: Stamp {
            lamport: 1,
            client: 1,
        },
        field: Field::StrokeWidth(f32::INFINITY),
    };
    a.send(&ClientMsg::Ops {
        batch_id: 9,
        ops: vec![nan],
    })
    .await;
    assert!(matches!(
        a.recv().await,
        ServerMsg::Nack {
            batch_id: 9,
            code: ErrorCode::BadMessage,
            ..
        }
    ));
    // Spoofed stamp (another client's id).
    a.send(&ClientMsg::Ops {
        batch_id: 10,
        ops: vec![rect(2, 1, 0.0)],
    })
    .await;
    assert!(matches!(
        a.recv().await,
        ServerMsg::Nack {
            batch_id: 10,
            code: ErrorCode::BadMessage,
            ..
        }
    ));
    // Garbage frame.
    a.send_raw(Message::Binary(vec![0xFF, 0xFF, 0xFF].into()))
        .await;
    assert!(matches!(
        a.recv().await,
        ServerMsg::Error {
            code: ErrorCode::BadMessage,
            ..
        }
    ));

    // Nothing reached B, and A's connection still works.
    b.expect_silence(SILENCE).await;
    a.send(&ClientMsg::Ping(5)).await;
    assert_eq!(a.recv().await, ServerMsg::Pong(5));
    a.send(&ClientMsg::Ops {
        batch_id: 11,
        ops: vec![rect(1, 1, 0.0)],
    })
    .await;
    assert_eq!(
        a.recv().await,
        ServerMsg::Ack {
            batch_id: 11,
            seq: 1
        }
    );
    srv.stop().await;
}

#[tokio::test]
async fn presence_and_rename_are_relayed() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    let (mut b, _) = join(&srv, "b", 2, "B").await;
    let _ = a.recv().await;

    let p = Presence {
        cursor: Some([1.0, 2.0]),
        tool: Some("rectangle".into()),
        ..Default::default()
    };
    a.send(&ClientMsg::Presence(p.clone())).await;
    // Coalesced into the next presence tick, without A's own entry echoed to A.
    assert_eq!(
        b.recv().await,
        ServerMsg::PeerPresenceBatch(vec![(1, p.clone())])
    );
    a.send(&ClientMsg::Rename("Ada".into())).await;
    assert_eq!(
        b.recv().await,
        ServerMsg::PeerRenamed {
            client_id: 1,
            name: "Ada".into()
        }
    );
    // Malformed presence is dropped silently.
    a.send(&ClientMsg::Presence(Presence {
        cursor: Some([f32::NAN, 0.0]),
        ..Default::default()
    }))
    .await;
    b.expect_silence(SILENCE).await;
    a.expect_silence(SILENCE).await;

    // A late joiner sees current presence + name in Welcome.peers.
    let (_c, wc) = join(&srv, "b", 3, "C").await;
    let ServerMsg::Welcome { peers, .. } = wc else {
        unreachable!()
    };
    let pa = peers.iter().find(|x| x.client_id == 1).unwrap();
    assert_eq!((pa.name.as_str(), &pa.presence), ("Ada", &p));

    // Leave → PeerLeft.
    a.close().await;
    loop {
        match b.recv().await {
            ServerMsg::PeerLeft(1) => break,
            ServerMsg::PeerJoined(_) => continue,
            m => panic!("expected PeerLeft, got {m:?}"),
        }
    }
    srv.stop().await;
}

#[tokio::test]
async fn same_client_id_reconnect_replaces_old_connection() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    let (mut a1, w1) = join(&srv, "b", 1, "A").await;
    let (_a2, w2) = join(&srv, "b", 1, "A").await;
    let (
        ServerMsg::Welcome { color: c1, .. },
        ServerMsg::Welcome {
            color: c2, peers, ..
        },
    ) = (w1, w2)
    else {
        unreachable!()
    };
    assert_eq!(c1, c2, "color is stable across reconnects");
    assert!(peers.is_empty());
    assert_eq!(a1.expect_close().await, Some(1013));
    srv.stop().await;
}

#[tokio::test]
async fn idle_boards_are_evicted_and_reload() {
    let (_d, db) = temp_db();
    let mut cfg = test_config(&db);
    cfg.board_idle_evict = Duration::from_millis(150);
    let srv = TestServer::start_with(cfg).await;
    let (mut a, _) = join(&srv, "evict", 1, "A").await;
    a.send(&ClientMsg::Ops {
        batch_id: 1,
        ops: vec![rect(1, 1, 0.0)],
    })
    .await;
    let _ = a.recv().await;
    a.close().await;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while srv.state.registry().active_boards() > 0 {
        assert!(tokio::time::Instant::now() < deadline, "board not evicted");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Export works without an actor (reads the snapshot).
    let (_, body) = srv.get("/api/boards/evict/export").await;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["seq"], 1);
    let (_b, w) = join(&srv, "evict", 2, "B").await;
    let ServerMsg::Welcome {
        seq,
        sync: Sync::Snapshot(els),
        ..
    } = w
    else {
        panic!()
    };
    assert_eq!((seq, els.len()), (1, 1));
    srv.stop().await;
}

#[tokio::test]
async fn shutdown_closes_connections_with_restart_code() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    srv.stop().await;
    assert_eq!(a.expect_close().await, Some(1012));
}

#[tokio::test]
async fn slow_consumer_is_dropped_without_stalling_others() {
    let (_d, db) = temp_db();
    let mut cfg = test_config(&db);
    cfg.peer_queue_bytes = 8 * 20_000; // ~8 of the 19 KB frames below
    cfg.rate_per_sec = 1e6;
    cfg.rate_burst = 1e6;
    let srv = TestServer::start_with(cfg).await;
    let (mut fast, _) = join(&srv, "slow", 1, "Fast").await;
    let (_slow, _) = join(&srv, "slow", 2, "Slow").await; // never reads again
    let _ = fast.recv().await; // PeerJoined(Slow)

    // Incompressible, so frames stay big on the wire and the slow peer's buffers fill.
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    let big: String = (0..19_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (b'!' + (x % 90) as u8) as char
        })
        .collect();
    let mut dropped = false;
    for i in 1..=3000u64 {
        let op = Op::Create {
            id: ElementId::new(),
            kind: xtt_doc::ElementKind::Text,
            stamp: Stamp {
                lamport: i,
                client: 1,
            },
            fields: vec![Field::Text(big.clone())],
        };
        fast.send(&ClientMsg::Ops {
            batch_id: i,
            ops: vec![op],
        })
        .await;
        match fast.recv().await {
            ServerMsg::Ack { batch_id, .. } if batch_id == i => {}
            ServerMsg::PeerLeft(2) => {
                dropped = true;
                break;
            }
            m => panic!("unexpected {m:?}"),
        }
    }
    assert!(dropped, "non-reading peer was never dropped");
    // The board still works for the fast peer.
    fast.send(&ClientMsg::Ping(1)).await;
    loop {
        match fast.recv().await {
            ServerMsg::Pong(1) => break,
            ServerMsg::Ack { .. } => continue,
            m => panic!("unexpected {m:?}"),
        }
    }
    srv.stop().await;
}

#[tokio::test]
async fn presence_is_coalesced_per_tick() {
    let (_d, db) = temp_db();
    let mut cfg = test_config(&db);
    cfg.presence_tick = Duration::from_millis(200);
    let srv = TestServer::start_with(cfg).await;
    let (mut a, _) = join(&srv, "p", 1, "A").await;
    let (mut b, _) = join(&srv, "p", 2, "B").await;
    let (mut c, _) = join(&srv, "p", 3, "C").await;
    let _ = (a.recv().await, a.recv().await, b.recv().await); // PeerJoined
    let at = |x: f32| Presence {
        cursor: Some([x, 0.0]),
        ..Default::default()
    };
    // After a quiet spell an update goes out at once; A alone moved, so A gets nothing back.
    a.send(&ClientMsg::Presence(at(0.0))).await;
    let first = ServerMsg::PeerPresenceBatch(vec![(1, at(0.0))]);
    assert_eq!(c.recv().await, first);
    assert_eq!(b.recv().await, first);
    // Within the next tick: one frame with only the latest presence of each peer that moved.
    for i in 1..5 {
        a.send(&ClientMsg::Presence(at(i as f32))).await;
    }
    b.send(&ClientMsg::Presence(at(100.0))).await;
    let want = ServerMsg::PeerPresenceBatch(vec![(1, at(4.0)), (2, at(100.0))]);
    assert_eq!(c.recv().await, want);
    // Several changed, so all peers share the frame (each ignores its own entry).
    assert_eq!(a.recv().await, want);
    assert_eq!(b.recv().await, want);
    c.expect_silence(Duration::from_millis(400)).await;
    srv.stop().await;
}

async fn bad(c: &mut Client) {
    match c.recv().await {
        ServerMsg::Error {
            code: ErrorCode::BadMessage,
            ..
        } => {}
        m => panic!("expected BadMessage, got {m:?}"),
    }
    assert_eq!(c.expect_close().await, Some(1008));
}

/// Hello problems: a bad board id in the URL, no Hello in time, a text or undecodable
/// first frame, client id 0. Each gets an Error (where a socket is open) and 1008.
#[tokio::test]
async fn handshake_failures() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(xtt_server::Config {
        hello_timeout: Duration::from_millis(100),
        ..test_config(&db)
    })
    .await;
    assert!(
        tokio_tungstenite::connect_async(srv.ws_url("bad.id"))
            .await
            .is_err()
    );

    let mut c = srv.connect("b").await;
    assert_eq!(c.expect_close().await, Some(1008));

    // Control frames before Hello are fine; text isn't.
    let mut c = srv.connect("b").await;
    c.send_raw(Message::Ping(vec![1].into())).await;
    c.send_raw(Message::Text("hi".into())).await;
    bad(&mut c).await;
    let mut c = srv.connect("b").await;
    c.send_raw(Message::Binary(vec![0xff, 0xff, 0xff].into()))
        .await;
    bad(&mut c).await;
    let mut c = srv.connect("b").await;
    c.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: "b".into(),
        client_id: 0,
        name: "x".into(),
        last_seq: None,
    })
    .await;
    bad(&mut c).await;
    srv.stop().await;
}

/// After joining: text frames and a second Hello are errors the connection survives;
/// control frames are ignored; the server pings an otherwise quiet connection.
#[tokio::test]
async fn frames_after_joining() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(xtt_server::Config {
        ping_interval: Duration::from_millis(30),
        ..test_config(&db)
    })
    .await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    a.send_raw(Message::Text("hi".into())).await;
    a.send_raw(Message::Ping(vec![1].into())).await;
    a.send_raw(Message::Pong(vec![1].into())).await;
    a.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: "b".into(),
        client_id: 1,
        name: "A".into(),
        last_seq: None,
    })
    .await;
    for _ in 0..2 {
        assert!(matches!(
            a.recv().await,
            ServerMsg::Error {
                code: ErrorCode::BadMessage,
                ..
            }
        ));
    }
    // Pings flow meanwhile (the client skips them).
    tokio::time::sleep(Duration::from_millis(150)).await;
    a.send(&ClientMsg::Ping(5)).await;
    assert_eq!(a.recv().await, ServerMsg::Pong(5));

    // An empty batch is acked at the current seq without taking one.
    a.send(&ClientMsg::Ops {
        batch_id: 1,
        ops: vec![],
    })
    .await;
    assert_eq!(
        a.recv().await,
        ServerMsg::Ack {
            batch_id: 1,
            seq: 0
        }
    );
    // A Set for an element nobody created is kept (its Create may come later).
    a.send(&ClientMsg::Ops {
        batch_id: 2,
        ops: vec![Op::Set {
            id: ElementId::new(),
            stamp: Stamp {
                lamport: 1,
                client: 1,
            },
            field: Field::Text("orphan".into()),
        }],
    })
    .await;
    assert_eq!(
        a.recv().await,
        ServerMsg::Ack {
            batch_id: 2,
            seq: 1
        }
    );
    srv.stop().await;
}

/// Over the rate limit, messages are delayed (not dropped), with one notice.
#[tokio::test]
async fn throttled_messages_are_delayed_with_a_notice() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(xtt_server::Config {
        rate_per_sec: 20.0,
        rate_burst: 1.0,
        ..test_config(&db)
    })
    .await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    for n in 1..=3 {
        a.send(&ClientMsg::Ping(n)).await;
    }
    assert_eq!(a.recv().await, ServerMsg::Pong(1));
    assert!(matches!(
        a.recv().await,
        ServerMsg::Error {
            code: ErrorCode::RateLimited,
            ..
        }
    ));
    assert_eq!(a.recv().await, ServerMsg::Pong(2));
    assert_eq!(a.recv().await, ServerMsg::Pong(3));
    srv.stop().await;
}

#[tokio::test]
async fn idle_connections_are_closed() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(xtt_server::Config {
        conn_idle_timeout: Duration::from_millis(150),
        ..test_config(&db)
    })
    .await;
    let (mut a, _) = join(&srv, "b", 1, "A").await;
    assert_eq!(a.expect_close().await, Some(4000));
    srv.stop().await;
}

/// A reader that falls behind gets its backlog in flushes of at most ~1 MB.
#[tokio::test]
async fn big_backlogs_are_flushed_in_parts() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(xtt_server::Config {
        rate_per_sec: 1e6,
        rate_burst: 1e6,
        ..test_config(&db)
    })
    .await;
    let (mut a, _) = join(&srv, "big", 1, "A").await;
    let (mut b, _) = join(&srv, "big", 2, "B").await;
    let _ = a.recv().await; // PeerJoined(B)
    // Incompressible text, so frames stay big on the wire.
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    let big: String = (0..19_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (b'!' + (x % 90) as u8) as char
        })
        .collect();
    let n = 300u64;
    for i in 1..=n {
        a.send(&ClientMsg::Ops {
            batch_id: i,
            ops: vec![Op::Create {
                id: ElementId::new(),
                kind: xtt_doc::ElementKind::Text,
                stamp: Stamp {
                    lamport: i,
                    client: 1,
                },
                fields: vec![Field::Text(big.clone())],
            }],
        })
        .await;
    }
    for _ in 1..=n {
        assert!(matches!(a.recv().await, ServerMsg::Ack { .. }));
    }
    for i in 1..=n {
        match b.recv().await {
            ServerMsg::RemoteOps { seq, .. } => assert_eq!(seq, i),
            m => panic!("expected RemoteOps, got {m:?}"),
        }
    }
    srv.stop().await;
}
