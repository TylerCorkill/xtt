//! P0/P1: bad input must be rejected without hurting the board; slow peers must not stall it.
use futures::SinkExt;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use xtt_doc::*;
use xtt_integration_tests::*;
use xtt_protocol::{ClientMsg, ErrorCode, MAX_FRAME_BYTES, PROTOCOL_VERSION, ServerMsg};

/// Open a raw socket that completed the handshake on `board`.
async fn raw_joined(server: &TestServer, board: &str, id: ClientId) -> Ws {
    let mut ws = raw_connect(&server.ws_url(board)).await;
    ws.send(encode(&hello(board, id, "raw", None))).await.unwrap();
    match next_outcome(&mut ws, STEP).await {
        Outcome::Msg(m) if matches!(*m, ServerMsg::Welcome { .. }) => ws,
        o => panic!("expected Welcome, got {o:?}"),
    }
}

/// The board must still work for honest clients and the server must be healthy.
async fn board_still_works(server: &TestServer, board: &str, a: &mut Client, b: &mut Client) {
    let (id, op) = a.create(ElementKind::Rectangle, 5.0, 5.0);
    a.send_ops(vec![op]);
    a.wait_acked().await;
    b.pump_until("honest op after attack", STEP, |c| c.doc.get(id).is_some()).await;
    let (st, _, _) = http_get(server.addr, "/healthz").await.expect("server died");
    assert_eq!(st, 200);
    let fresh = Client::join(server, board, a.id + 1000).await;
    assert_converged(server, board, &[fresh]).await;
}

#[tokio::test]
async fn wrong_protocol_version_is_rejected_and_closed() {
    let server = TestServer::start().await;
    let board = unique_board("ver");
    let mut ws = raw_connect(&server.ws_url(&board)).await;
    let m = ClientMsg::Hello {
        version: PROTOCOL_VERSION + 1,
        board_id: board.clone(),
        client_id: 9,
        name: "old".into(),
        last_seq: None,
    };
    ws.send(encode(&m)).await.unwrap();
    match next_outcome(&mut ws, STEP).await {
        Outcome::Error(ErrorCode::VersionMismatch) => {}
        o => panic!("expected Error(VersionMismatch), got {o:?}"),
    }
    assert!(matches!(next_outcome(&mut ws, STEP).await, Outcome::Closed), "socket should close after VersionMismatch");
}

#[tokio::test]
async fn malformed_frames_are_rejected_without_killing_the_board() {
    let server = TestServer::start().await;
    let board = unique_board("garbage");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;

    let cases: Vec<(&str, Message)> = vec![
        ("garbage binary", Message::Binary(vec![0xff; 64].into())),
        ("empty binary", Message::Binary(Vec::<u8>::new().into())),
        ("text frame", Message::Text("{\"hello\":1}".into())),
        ("truncated Ops", {
            let mut v = xtt_protocol::encode(&ClientMsg::Ops {
                batch_id: 1,
                ops: vec![a.create(ElementKind::Rectangle, 0.0, 0.0).1],
            })
            .unwrap();
            v.truncate(v.len() / 2);
            Message::Binary(v.into())
        }),
        ("second Hello", encode(&hello(&board, 77, "again", None))),
    ];
    for (i, (name, frame)) in cases.into_iter().enumerate() {
        let mut ws = raw_joined(&server, &board, 50 + i as u64).await;
        ws.send(frame).await.ok();
        let o = next_outcome(&mut ws, Duration::from_millis(1500)).await;
        eprintln!("{name}: {o:?}");
        if let Outcome::Msg(m) = &o {
            // Only harmless relays (e.g. PeerJoined from someone else) are acceptable.
            assert!(
                !matches!(**m, ServerMsg::Ack { .. } | ServerMsg::Welcome { .. }),
                "{name}: server accepted a malformed frame: {m:?}"
            );
        }
    }
    board_still_works(&server, &board, &mut a, &mut b).await;
}

#[tokio::test]
async fn ops_before_hello_are_rejected() {
    let server = TestServer::start().await;
    let board = unique_board("nohello");
    let mut a = Client::join(&server, &board, 1).await;
    let mut ws = raw_connect(&server.ws_url(&board)).await;
    let (id, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
    ws.send(encode(&ClientMsg::Ops { batch_id: 1, ops: vec![op] })).await.unwrap();
    let o = next_outcome(&mut ws, Duration::from_millis(1500)).await;
    assert!(matches!(o, Outcome::Error(_) | Outcome::Closed | Outcome::Silent), "{o:?}");
    assert!(a.no_event_within(Duration::from_millis(300), |_| false).await);
    a.drain();
    assert!(a.doc.get(id).is_none(), "ops before Hello were applied");
    assert!(export(server.addr, &board).await.is_empty());
}

#[tokio::test]
async fn oversized_frame_is_rejected() {
    let server = TestServer::start().await;
    let board = unique_board("big");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let mut ws = raw_joined(&server, &board, 3).await;
    // A *valid* Ops message whose encoding exceeds MAX_FRAME_BYTES.
    let id = ElementId::new();
    let pts: Vec<Point> = (0..(MAX_FRAME_BYTES / 8 + 1000)).map(|i| Point { x: i as f32, y: 1.0 }).collect();
    let op = Op::Create {
        id,
        kind: ElementKind::Freehand,
        stamp: Stamp { lamport: 1, client: 3 },
        fields: vec![Field::Points(pts)],
    };
    let frame = xtt_protocol::encode(&ClientMsg::Ops { batch_id: 1, ops: vec![op] }).unwrap();
    assert!(frame.len() > MAX_FRAME_BYTES);
    ws.send(Message::Binary(frame.into())).await.ok();
    let o = next_outcome(&mut ws, STEP).await;
    assert!(
        matches!(o, Outcome::Error(ErrorCode::TooLarge) | Outcome::Closed),
        "oversized frame should get Error(TooLarge) or close, got {o:?}"
    );
    assert!(!export(server.addr, &board).await.contains_key(&id), "oversized batch was persisted");
    board_still_works(&server, &board, &mut a, &mut b).await;
}

#[tokio::test]
async fn huge_but_legal_batch_is_accepted_or_cleanly_rejected() {
    // 900 KiB of freehand points: under the frame cap. Must either Ack or Error, never wedge.
    let server = TestServer::start().await;
    let board = unique_board("huge");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let pts: Vec<Point> = (0..110_000).map(|i| Point { x: (i as f32).sin() * 500.0, y: i as f32 * 0.01 }).collect();
    let (id, mut op) = a.create(ElementKind::Freehand, 0.0, 0.0);
    if let Op::Create { fields, .. } = &mut op {
        fields.push(Field::Points(pts));
    }
    let t = Instant::now();
    a.send_ops(vec![op]);
    a.pump_until("ack or error", Duration::from_secs(10), |c| {
        c.pending.is_empty()
            || c.events.iter().any(|e| matches!(e, ServerMsg::Error { .. } | ServerMsg::Nack { .. }))
            || c.closed
    })
    .await;
    eprintln!("huge batch handled in {:?}, acked={}", t.elapsed(), a.pending.is_empty());
    if a.pending.is_empty() {
        b.pump_until("huge stroke", Duration::from_secs(10), |c| c.doc.get(id).is_some()).await;
        assert_eq!(b.doc.get(id).unwrap().points.len(), 110_000);
    }
}

#[tokio::test]
async fn set_for_unknown_element_and_non_finite_values_do_not_corrupt_board() {
    let server = TestServer::start().await;
    let board = unique_board("weird");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let ghost = a.set(ElementId::new(), Field::Opacity(0.3));
    a.send_ops(vec![ghost]);
    let (id, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
    a.send_ops(vec![op]);
    let nan = a.set(
        id,
        Field::Transform(Transform { x: f32::NAN, y: f32::INFINITY, w: -1.0, h: 0.0, rotation: f32::NEG_INFINITY }),
    );
    a.send_ops(vec![nan]);
    // Rejection (Error) or acceptance (Ack) are both allowed for the ghost Set; give it time.
    a.pump_for(Duration::from_millis(1000)).await;
    eprintln!("after weird ops: pending={:?} events={:?}", a.pending.keys().collect::<Vec<_>>(), a.events);
    // Whatever the server decided, export must stay parseable (JSON can't carry NaN) and the
    // board must keep working.
    let (st, ct, body) = http_get(server.addr, &format!("/api/boards/{board}/export")).await.unwrap();
    assert_eq!(st, 200);
    parse_export(&ct, &body).unwrap_or_else(|e| panic!("export broken after non-finite op: {e}"));
    let late = Client::join(&server, &board, 3).await;
    assert!(late.doc.get(id).is_some());
    let t = late.doc.get(id).unwrap().transform;
    assert!(t.x.is_finite() && t.y.is_finite(), "server accepted non-finite transform: {t:?}");
    let (id2, op) = b.create(ElementKind::Rectangle, 1.0, 1.0);
    b.send_ops(vec![op]);
    b.wait_acked().await;
    a.pump_until("b's op", STEP, |c| c.doc.get(id2).is_some()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_client_does_not_stall_others() {
    // A 4 MiB queue budget instead of the default 16: Linux loopback sockets autotune to
    // several MB of kernel buffering, which would otherwise absorb most of the ~38 MB the
    // slow peer is sent, and the queue would never reach its budget.
    let server = TestServer::start_with(&[("XTT_PEER_QUEUE_BYTES", "4194304")]).await;
    let board = unique_board("slow");
    let mut b = Client::join(&server, &board, 2).await;
    // The slow client completes the handshake and then never reads its socket.
    let mut slow = raw_joined(&server, &board, 3).await;
    // 4 senders × 150 batches × 64 KB = 600 fan-out messages and ~38 MB (> the 4 MiB queue budget)
    // to the slow peer, each sender paced at ~45 batches/s (server limit: 60/s/connection).
    let t0 = Instant::now();
    let mut tasks = Vec::new();
    for s in 0..4u64 {
        let mut a = Client::join(&server, &board, 10 + s).await;
        tasks.push(tokio::spawn(async move {
            let mut worst = Duration::ZERO;
            let mut last = None;
            for round in 0..30 {
                for _ in 0..5 {
                    let (id, mut op) = a.create(ElementKind::Freehand, round as f32, s as f32);
                    if let Op::Create { fields, .. } = &mut op {
                        fields.push(Field::Points((0..8000).map(|i| Point { x: i as f32, y: 0.0 }).collect()));
                    }
                    last = Some(id);
                    let t = Instant::now();
                    a.send_ops(vec![op]);
                    a.pump_until("ack", Duration::from_secs(3), |c| c.pending.is_empty()).await;
                    worst = worst.max(t.elapsed());
                }
                tokio::time::sleep(Duration::from_millis(110)).await;
            }
            (worst, last.unwrap())
        }));
    }
    let mut worst_ack = Duration::ZERO;
    let mut lasts = Vec::new();
    for t in tasks {
        let (w, id) = t.await.unwrap();
        worst_ack = worst_ack.max(w);
        lasts.push(id);
    }
    b.pump_until("all senders' ops", Duration::from_secs(10), |c| lasts.iter().all(|id| c.doc.get(*id).is_some()))
        .await;
    eprintln!("600 batches in {:?}, worst ack {worst_ack:?}", t0.elapsed());
    assert!(worst_ack < Duration::from_secs(1), "slow peer stalled the board: worst ack {worst_ack:?}");
    assert_eq!(b.doc.len(), 600);
    assert!(!b.closed, "a reading peer was dropped");
    // The slow peer must have been dropped (bounded queue) — it reconnects and resyncs.
    let mut dropped = false;
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        match next_outcome(&mut slow, Duration::from_secs(3)).await {
            Outcome::Closed => {
                dropped = true;
                break;
            }
            Outcome::Silent => break,
            _ => {}
        }
    }
    assert!(dropped, "slow peer was never dropped although more than its queue budget was pending");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn throttled_client_is_not_dropped() {
    // A client over the rate limit (60/s, burst 120) has its reads delayed. Its outbound
    // queue must keep draining meanwhile. It used to stop while the connection slept, so a
    // burst of other peers' traffic during a sleep filled it and the board dropped the client.
    let server = TestServer::start().await;
    let board = unique_board("throttle");
    let mut t = Client::join(&server, &board, 1).await;
    let mut tasks = Vec::new();
    for s in 0..3u64 {
        let mut c = Client::join(&server, &board, 10 + s).await;
        tasks.push(tokio::spawn(async move {
            // Once `t` is throttled: two bursts of 120 (each within the burst allowance, and
            // refilled in between), so 360 RemoteOps for `t` arrive within milliseconds.
            for round in 0..2 {
                tokio::time::sleep(Duration::from_millis(if round == 0 { 500 } else { 2500 })).await;
                for i in 0..120 {
                    let (_, op) = c.create(ElementKind::Rectangle, i as f32, s as f32);
                    c.send_ops(vec![op]);
                }
                c.drain();
            }
            c.pump_until("sender acks", Duration::from_secs(10), |c| c.pending.is_empty()).await;
        }));
    }
    // 400 batches at once: ~4.7 s of throttling.
    for i in 0..400 {
        let (_, op) = t.create(ElementKind::Ellipse, i as f32, -1.0);
        t.send_ops(vec![op]);
    }
    let t0 = Instant::now();
    t.pump_until("throttled batches acked", Duration::from_secs(30), |c| c.pending.is_empty()).await;
    eprintln!("400 throttled batches acked in {:?}", t0.elapsed());
    for task in tasks {
        task.await.unwrap();
    }
    t.pump_until("every element", STEP, |c| c.doc.len() == 1120).await;
    assert!(!t.closed, "throttled client was dropped");
    assert!(
        t.events.iter().any(|e| matches!(e, ServerMsg::Error { code: ErrorCode::RateLimited, .. })),
        "client was never throttled; the test is not exercising the limit"
    );
}
