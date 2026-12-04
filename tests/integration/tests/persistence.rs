//! P0: acked data survives SIGKILL (crash) and SIGTERM (graceful) restarts; seq never goes backwards; presence is not persisted.
use std::time::Duration;
use xtt_doc::*;
use xtt_integration_tests::*;
use xtt_protocol::{Presence, ServerMsg};

#[tokio::test]
async fn server_restart_preserves_board() {
    let mut server = TestServer::start().await;
    let board = unique_board("restart");
    let mut rng = Rng::from_env();
    let mut a = Client::join(&server, &board, 1).await;
    for _ in 0..80 {
        let ops = random_batch(&mut a, &mut rng);
        a.send_ops(ops);
    }
    a.wait_acked().await;
    let before = export(server.addr, &board).await;
    let seq_before = a.seq;
    let off = a.disconnect();
    server.crash_restart().await; // SIGKILL — no graceful flush
    let after = export(server.addr, &board).await;
    if let Some(d) = diff(&before, &after) {
        panic!("board changed across restart: {d}");
    }
    let mut a = off.reconnect().await;
    assert!(a.seq >= seq_before, "board seq went backwards after restart ({} < {seq_before})", a.seq);
    let (_, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
    a.send_ops(vec![op]);
    a.wait_acked().await;
    assert!(a.seq > seq_before, "new batch after restart reused an old seq");
    assert_converged(&server, &board, &[a]).await;
}

#[tokio::test]
async fn sigterm_flushes_acked_data_and_exits_zero() {
    let mut server = TestServer::start().await;
    let board = unique_board("sigterm");
    let mut rng = Rng::from_env();
    let mut a = Client::join(&server, &board, 1).await;
    for _ in 0..40 {
        let ops = random_batch(&mut a, &mut rng);
        a.send_ops(ops);
    }
    a.wait_acked().await;
    let before = export(server.addr, &board).await;
    let seq_before = a.seq;
    // `a` stays connected: an open WebSocket must not hold the shutdown up.
    let t = std::time::Instant::now();
    let status = server.stop().await.expect("server was running");
    assert_eq!(status.code(), Some(0), "SIGTERM exit status {status}\n{}", server.log());
    assert!(t.elapsed() < Duration::from_secs(5), "graceful shutdown took {:?}", t.elapsed());
    a.pump_for(Duration::from_secs(1)).await;
    assert!(a.closed, "WebSocket still open after the server exited");
    server.restart().await;
    let after = export(server.addr, &board).await;
    if let Some(d) = diff(&before, &after) {
        panic!("board changed across a graceful restart: {d}");
    }
    let b = Client::join(&server, &board, 2).await;
    assert_eq!(b.seq, seq_before, "seq changed across a graceful restart");
}

#[tokio::test]
async fn rounded_rectangle_syncs_and_survives_restart_and_snapshot() {
    // Snapshot after every batch so the restart reads the kind back from a snapshot too.
    let mut server = TestServer::start_with(&[("XTT_SNAPSHOT_EVERY", "1"), ("XTT_SNAPSHOT_SECS", "0")]).await;
    let board = unique_board("roundrect");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let (id, op) = a.create(ElementKind::RoundedRectangle, 10.0, 20.0);
    a.send_ops(vec![op]);
    a.wait_acked().await;
    b.pump_until("rounded rect", Duration::from_secs(5), |c| c.doc.get(id).is_some()).await;
    assert_eq!(b.doc.get(id).unwrap().kind, ElementKind::RoundedRectangle);
    let off = a.disconnect();
    drop(b);
    server.crash_restart().await;
    let a = off.reconnect().await;
    assert_eq!(a.doc.get(id).map(|e| e.kind), Some(ElementKind::RoundedRectangle));
    let fresh = Client::join(&server, &board, 3).await;
    assert_eq!(fresh.doc.get(id).map(|e| e.kind), Some(ElementKind::RoundedRectangle));
    assert_converged(&server, &board, &[a, fresh]).await;
}

#[tokio::test]
async fn arrowheads_sync_and_survive_restart_and_snapshot() {
    // Snapshot after every batch so the restart reads the heads back from a snapshot too.
    let mut server = TestServer::start_with(&[("XTT_SNAPSHOT_EVERY", "1"), ("XTT_SNAPSHOT_SECS", "0")]).await;
    let board = unique_board("arrowheads");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let (plain, op) = a.create(ElementKind::Arrow, 0.0, 0.0);
    a.send_ops(vec![op]);
    let (double, op) = a.create(ElementKind::Arrow, 0.0, 100.0);
    let heads = a.set(double, Field::Arrowheads(Arrowheads::BOTH));
    a.send_ops(vec![op, heads]);
    a.wait_acked().await;
    b.pump_until("heads", Duration::from_secs(5), |c| {
        c.doc.get(double).is_some_and(|e| e.arrowheads == Arrowheads::BOTH)
    })
    .await;
    // An arrow that never wrote the field keeps the end head.
    assert_eq!(b.doc.get(plain).unwrap().arrowheads, Arrowheads::END);
    // A peer edits them (LWW like any field).
    let none = b.set(double, Field::Arrowheads(Arrowheads::START));
    b.send_ops(vec![none]);
    b.wait_acked().await;
    a.pump_until("start head", Duration::from_secs(5), |c| {
        c.doc.get(double).is_some_and(|e| e.arrowheads == Arrowheads::START)
    })
    .await;
    let off = a.disconnect();
    drop(b);
    server.crash_restart().await;
    let a = off.reconnect().await;
    assert_eq!(a.doc.get(double).map(|e| e.arrowheads), Some(Arrowheads::START));
    let fresh = Client::join(&server, &board, 3).await;
    assert_eq!(fresh.doc.get(double).map(|e| e.arrowheads), Some(Arrowheads::START));
    assert_eq!(fresh.doc.get(plain).map(|e| e.arrowheads), Some(Arrowheads::END));
    assert_converged(&server, &board, &[a, fresh]).await;
}

#[tokio::test]
async fn many_batches_survive_restart_past_snapshot_threshold() {
    // Small thresholds so a few hundred batches cross snapshot + truncation several times.
    let mut server =
        TestServer::start_with(&[("XTT_SNAPSHOT_EVERY", "50"), ("XTT_SNAPSHOT_SECS", "0"), ("XTT_RETAIN_OPS", "100")])
            .await;
    let board = unique_board("snap");
    let mut rng = Rng::from_env();
    let mut a = Client::join(&server, &board, 1).await;
    for _ in 0..6 {
        for _ in 0..50 {
            let ops = random_batch(&mut a, &mut rng);
            a.send_ops(ops);
        }
        a.pump_until("acks", Duration::from_secs(15), |c| c.pending.is_empty()).await;
    }
    let before = export(server.addr, &board).await;
    let seq = a.seq;
    assert!(seq >= 300);
    let mut b = Client::join(&server, &board, 2).await;
    if let Some(d) = diff(&snapshot_of(&a.doc), &snapshot_of(&b.doc)) {
        panic!("snapshot+tail differs from live doc: {d}");
    }
    let off_b = b.disconnect();
    drop(a);
    server.crash_restart().await;
    let after = export(server.addr, &board).await;
    if let Some(d) = diff(&before, &after) {
        panic!("board changed across restart (snapshot+truncate path): {d}");
    }
    // A client far behind the retention window must get a Snapshot, not a partial Delta.
    let old = Client::join_with(server.ws_url(&board), &board, 9, Some(5), Document::new()).await;
    assert!(!old.was_delta, "last_seq outside retention must get Sync::Snapshot");
    assert!(old.seq >= seq);
    // A client inside the window reconnects (delta) and converges.
    b = off_b.reconnect().await;
    assert_converged(&server, &board, &[old, b]).await;
}

#[tokio::test]
async fn presence_is_relayed_but_not_persisted() {
    let mut server = TestServer::start().await;
    let board = unique_board("presence");
    let a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let p = Presence { cursor: Some([12.5, -3.0]), selection: vec![], viewport: None, tool: Some("rectangle".into()) };
    a.presence(p.clone());
    let got = b
        .wait_event(
            "PeerPresenceBatch",
            STEP,
            |m| matches!(m, ServerMsg::PeerPresenceBatch(v) if v.iter().any(|(c, _)| *c == 1)),
        )
        .await;
    let ServerMsg::PeerPresenceBatch(v) = got else { unreachable!() };
    assert_eq!(v, vec![(1, p)], "only A changed, and B doesn't get its own presence");
    let seq = b.seq;
    for i in 0..50 {
        a.presence(Presence { cursor: Some([i as f32, 0.0]), ..Default::default() });
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Presence must not consume seq or touch the document.
    let c = Client::join(&server, &board, 3).await;
    assert_eq!(c.seq, seq, "presence consumed board seq");
    assert!(c.doc.is_empty());
    let pa = c.welcome_peers.iter().find(|p| p.client_id == 1).expect("A in peers");
    assert!(pa.presence.cursor.is_some(), "late joiner should see A's current presence");
    drop(a);
    b.wait_event("PeerLeft(1)", STEP, |m| matches!(m, ServerMsg::PeerLeft(1))).await;
    let d = Client::join(&server, &board, 4).await;
    assert!(!d.welcome_peers.iter().any(|p| p.client_id == 1), "departed peer still listed");
    drop((b, c, d));
    server.crash_restart().await;
    let e = Client::join(&server, &board, 5).await;
    assert!(e.welcome_peers.is_empty(), "presence/peers survived restart: {:?}", e.welcome_peers);
    assert!(export(server.addr, &board).await.is_empty());
}

#[tokio::test]
async fn presence_rate_is_throttled_or_tolerated() {
    // 1000 presence frames as fast as possible: the server may throttle/drop, but must not
    // disconnect honest peers or fall behind on ops.
    let server = TestServer::start().await;
    let board = unique_board("pflood");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    for i in 0..1000 {
        a.presence(Presence { cursor: Some([i as f32, 0.0]), ..Default::default() });
    }
    let (id, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
    a.send_ops(vec![op]);
    a.pump_until("ack after presence flood", STEP, |c| c.pending.is_empty() || c.closed).await;
    b.pump_until("op after presence flood", STEP, |c| c.doc.get(id).is_some()).await;
    let n: usize = b.events.iter().map(|m| if let ServerMsg::PeerPresenceBatch(v) = m { v.len() } else { 0 }).sum();
    eprintln!("B received {n}/1000 presence updates");
    assert!(!b.closed);
}

#[tokio::test]
async fn http_routes() {
    let server = TestServer::start().await;
    let (st, _, body) = http_get(server.addr, "/healthz").await.unwrap();
    assert_eq!((st, body.as_slice()), (200, b"ok".as_slice()));
    let (st, ct, _) = http_get(server.addr, "/b/some-board").await.unwrap();
    assert_eq!(st, 200, "/b/{{id}} should serve the app shell");
    assert!(ct.contains("html"), "content-type {ct}");
    // Unknown board export: 200 with empty list (or 404) — never 500.
    let (st, ct, body) = http_get(server.addr, &format!("/api/boards/{}/export", unique_board("none"))).await.unwrap();
    assert!(st == 200 || st == 404, "export of unknown board: {st}");
    if st == 200 {
        assert!(parse_export(&ct, &body).unwrap().is_empty());
    }
    let (st, _, _) = http_get(server.addr, "/api/boards/..%2f..%2fetc/export").await.unwrap();
    assert!(st < 500, "path traversal-ish board id caused {st}");
}
