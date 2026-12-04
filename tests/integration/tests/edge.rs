//! Edge cases that can break convergence in subtle ways.
use std::time::Duration;
use xtt_doc::*;
use xtt_integration_tests::*;
use xtt_protocol::ServerMsg;

/// Chrome "Duplicate tab" copies sessionStorage → two live sockets with the SAME client_id.
/// Identical (lamport, client) stamps with different values make LWW order-dependent.
#[tokio::test]
async fn duplicate_client_id_cannot_cause_divergence() {
    let server = TestServer::start().await;
    let board = unique_board("dupid");
    let mut a1 = Client::join(&server, &board, 42).await;
    let (id, op) = a1.create(ElementKind::Rectangle, 0.0, 0.0);
    a1.send_ops(vec![op]);
    a1.wait_acked().await;
    let mut obs = Client::join(&server, &board, 7).await;
    let a2 = Client::open(server.ws_url(&board), &board, 42, None, Document::new(), Default::default(), 1).await;
    let mut a2 = a2;
    // Same doc clock in both "tabs" → identical stamps.
    let lamport = a1.doc.next_stamp(42).lamport.max(a2.doc.next_stamp(42).lamport) + 1;
    let s = Stamp { lamport, client: 42 };
    a1.send_ops(vec![Op::Set { id, stamp: s, field: Field::Opacity(0.25) }]);
    a2.send_ops(vec![Op::Set { id, stamp: s, field: Field::Opacity(0.75) }]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    for c in [&mut a1, &mut a2, &mut obs] {
        c.pump_for(Duration::from_millis(100)).await;
    }
    let truth = export(server.addr, &board).await;
    let server_op = truth.get(&id).map(|e| e.opacity);
    let alive: Vec<&Client> = [&a1, &a2, &obs].into_iter().filter(|c| !c.closed).collect();
    let views: Vec<(u64, Option<f32>)> = alive.iter().map(|c| (c.id, c.doc.get(id).map(|e| e.opacity))).collect();
    eprintln!("server={server_op:?} clients={views:?} a1.closed={} a2.closed={}", a1.closed, a2.closed);
    // Acceptable: server rejects/kicks/reassigns the duplicate id. Not acceptable: live replicas disagree.
    for (cid, v) in &views {
        assert_eq!(*v, server_op, "client {cid} disagrees with server on opacity (duplicate client_id)");
    }
}

/// Two clients Create the same id with different kinds (paste of the same clipboard id, or a
/// buggy/malicious client). `kind` is not an LWW field: first-writer-wins per replica.
#[tokio::test]
async fn conflicting_create_kinds_converge() {
    let server = TestServer::start().await;
    let board = unique_board("kind");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let id = ElementId::new();
    let sa = a.doc.next_stamp(1);
    let sb = b.doc.next_stamp(2);
    a.send_ops(vec![Op::Create { id, kind: ElementKind::Rectangle, stamp: sa, fields: vec![Field::Opacity(0.5)] }]);
    b.send_ops(vec![Op::Create { id, kind: ElementKind::Ellipse, stamp: sb, fields: vec![Field::Opacity(0.6)] }]);
    let mut all = vec![a, b];
    quiesce(&mut all).await;
    let ka = all[0].doc.get(id).unwrap().kind;
    let kb = all[1].doc.get(id).unwrap().kind;
    let ks = export(server.addr, &board).await.get(&id).map(|e| e.kind);
    eprintln!("kinds: a={ka:?} b={kb:?} server={ks:?}");
    assert_eq!(ka, kb, "replicas disagree on ElementKind for the same id");
    assert_eq!(Some(ka), ks);
}

/// A client that has seen a higher seq than the server has (e.g. server DB restored from backup,
/// or the client talked to a different deployment) must get a full Snapshot, not an empty Delta.
#[tokio::test]
async fn last_seq_ahead_of_server_gets_snapshot() {
    let server = TestServer::start().await;
    let board = unique_board("ahead");
    let mut a = Client::join(&server, &board, 1).await;
    let (id, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
    a.send_ops(vec![op]);
    a.wait_acked().await;
    let c = Client::join_with(server.ws_url(&board), &board, 2, Some(1_000_000), Document::new()).await;
    assert!(!c.was_delta, "last_seq ahead of the board must force a Snapshot");
    assert!(c.doc.get(id).is_some(), "client missing element after Hello with future last_seq");
    assert_eq!(c.seq, a.seq, "Welcome.seq should be the real board head");
}

/// Undo-style ops: a Set issued with a fresh stamp after a peer's later edit wins (by design);
/// a stale stamp loses. Both must be identical on every replica.
#[tokio::test]
async fn delete_vs_concurrent_move_converges() {
    let server = TestServer::start().await;
    let board = unique_board("delmove");
    let mut a = Client::join(&server, &board, 1).await;
    let b = Client::join(&server, &board, 2).await;
    let (id, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
    a.send_ops(vec![op]);
    let mut all = vec![a, b];
    quiesce(&mut all).await;
    // A deletes while B is mid-drag (many Transform updates).
    let del = all[0].set(id, Field::Deleted(true));
    all[0].send_ops(vec![del]);
    for i in 0..30 {
        let mv = all[1].set(id, Field::Transform(Transform { x: i as f32, y: 0.0, w: 100.0, h: 60.0, rotation: 0.0 }));
        all[1].send_ops(vec![mv]);
    }
    quiesce(&mut all).await;
    assert_eq!(all[0].doc.get(id), all[1].doc.get(id));
    assert!(all[0].doc.get(id).unwrap().deleted, "a move must not resurrect a deleted element");
    assert_converged(&server, &board, &all).await;
}

/// Reconnect storm: a client reconnects 20× quickly with pending ops each time.
#[tokio::test]
async fn reconnect_storm_converges_without_duplicates() {
    let server = TestServer::start().await;
    let board = unique_board("storm");
    let mut rng = Rng::from_env();
    let mut a = Client::join(&server, &board, 1).await;
    let mut ids = Vec::new();
    for _ in 0..20 {
        let (id, op) = a.create(ElementKind::Sticky, rng.f(0.0, 500.0), 0.0);
        ids.push(id);
        a.send_ops(vec![op]);
        let ops = random_batch(&mut a, &mut rng);
        a.send_ops(ops);
        let off = a.disconnect();
        a = off.reconnect().await;
    }
    let mut all = vec![a, Client::join(&server, &board, 2).await];
    quiesce(&mut all).await;
    assert_converged(&server, &board, &all).await;
    let ev: Vec<_> =
        all[0].events.iter().filter(|e| matches!(e, ServerMsg::Error { .. } | ServerMsg::Nack { .. })).collect();
    assert!(ev.is_empty(), "errors during reconnect storm: {ev:?}");
    for id in ids {
        assert!(all[1].doc.get(id).is_some(), "element lost in reconnect storm");
    }
}

/// Normal usage puts every new element on top: `between(top_z, None)`. A board must accept
/// thousands of those (keys must not grow linearly past the server's z-length cap).
#[tokio::test]
async fn thousands_of_top_inserts_are_accepted() {
    let server = TestServer::start().await;
    let board = unique_board("ztop");
    let mut a = Client::join(&server, &board, 1).await;
    for _ in 0..15 {
        let mut ops = Vec::new();
        for _ in 0..200 {
            let (_, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
            a.doc.apply(&op);
            ops.push(op);
        }
        a.send_ops(ops);
        a.pump_until("ack or error", STEP, |c| {
            c.pending.is_empty() || c.events.iter().any(|e| matches!(e, ServerMsg::Error { .. }))
        })
        .await;
        let errs: Vec<_> = a.events.iter().filter(|e| matches!(e, ServerMsg::Error { .. })).collect();
        assert!(errs.is_empty(), "after {} top-inserts the server rejects new elements: {:.300?}", a.doc.len(), errs);
    }
    let top = a.doc.top_z().unwrap().len();
    assert!(top <= 64, "z key length after 3000 top-inserts is {top}; should grow ~log(n)");
}
