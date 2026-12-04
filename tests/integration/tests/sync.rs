//! P0: convergence, LWW, late join, reconnect/delta, resend dedup.
use std::time::Duration;
use xtt_doc::*;
use xtt_integration_tests::*;
use xtt_protocol::ServerMsg;

#[tokio::test]
async fn five_clients_random_concurrent_ops_converge() {
    let server = TestServer::start().await;
    let board = unique_board("converge");
    let mut rng = Rng::from_env();
    let mut clients = Vec::new();
    for i in 0..5u64 {
        clients.push(Client::join(&server, &board, 100 + i).await);
    }
    // 60 rounds; each round every client fires 0-2 batches without waiting for acks,
    // interleaved with draining so they also edit elements created by peers.
    for round in 0..60 {
        for c in clients.iter_mut() {
            for _ in 0..rng.below(3) {
                let ops = random_batch(c, &mut rng);
                c.send_ops(ops);
            }
            if round % 3 == 0 {
                c.drain();
            }
        }
        tokio::time::sleep(Duration::from_millis(rng.below(15))).await;
    }
    let seq = quiesce(&mut clients).await;
    assert!(seq > 0, "no batches were sequenced");
    let first = snapshot_of(&clients[0].doc);
    for c in &clients[1..] {
        if let Some(d) = diff(&first, &snapshot_of(&c.doc)) {
            panic!("client {} vs client {}: {d}", clients[0].id, c.id);
        }
    }
    assert_converged(&server, &board, &clients).await;
}

#[tokio::test]
async fn ack_assigns_increasing_seq_and_is_not_echoed() {
    let server = TestServer::start().await;
    let board = unique_board("ack");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let mut last = 0;
    for _ in 0..5 {
        let (_, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
        a.send_ops(vec![op]);
        a.wait_acked().await;
        assert!(a.seq > last, "seq must strictly increase per batch");
        last = a.seq;
    }
    // handle() panics if A gets its own batch as RemoteOps.
    b.wait_seq(last).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    a.drain();
    assert_eq!(b.doc.len(), 5);
}

#[tokio::test]
async fn concurrent_same_field_edit_has_identical_winner_everywhere() {
    let server = TestServer::start().await;
    let board = unique_board("lww");
    let mut a = Client::join(&server, &board, 10).await;
    let b = Client::join(&server, &board, 20).await;
    let c = Client::join(&server, &board, 30).await;
    let (id, op) = a.create(ElementKind::Ellipse, 0.0, 0.0);
    a.send_ops(vec![op]);
    let mut all = vec![a, b, c];
    quiesce(&mut all).await;
    // Every client sets Opacity at the SAME lamport (forced tie) and also a racing StrokeColor.
    let lamport = all.iter_mut().map(|c| c.doc.next_stamp(c.id).lamport).max().unwrap() + 5;
    for c in all.iter_mut() {
        let v = c.id as f32 / 100.0;
        let ops = vec![
            Op::Set { id, stamp: Stamp { lamport, client: c.id }, field: Field::Opacity(v) },
            c.set(id, Field::StrokeColor(Color([c.id as u8, 0, 0, 255]))),
        ];
        c.send_ops(ops);
    }
    quiesce(&mut all).await;
    let expected = all.iter().map(|c| c.id).max().unwrap() as f32 / 100.0;
    for c in &all {
        let e = c.doc.get(id).unwrap();
        assert_eq!(e.opacity, expected, "tie must be broken by highest client id (client {})", c.id);
    }
    let winner = all[0].doc.get(id).unwrap().stroke_color;
    assert!(all.iter().all(|c| c.doc.get(id).unwrap().stroke_color == winner));
    assert_converged(&server, &board, &all).await;
}

#[tokio::test]
async fn late_joiner_gets_correct_snapshot() {
    let server = TestServer::start().await;
    let board = unique_board("late");
    let mut rng = Rng::from_env();
    let mut a = Client::join(&server, &board, 1).await;
    for _ in 0..50 {
        let ops = random_batch(&mut a, &mut rng);
        a.send_ops(ops);
    }
    // a tombstone must be in the snapshot too
    let (id, op) = a.create(ElementKind::Text, 1.0, 1.0);
    a.send_ops(vec![op]);
    let del = a.set(id, Field::Deleted(true));
    a.send_ops(vec![del]);
    a.wait_acked().await;
    let late = Client::join(&server, &board, 2).await;
    assert_eq!(late.seq, a.seq, "Welcome.seq should be the board head");
    if let Some(d) = diff(&snapshot_of(&a.doc), &snapshot_of(&late.doc)) {
        panic!("late joiner snapshot wrong: {d}");
    }
    assert!(late.doc.get(id).is_some_and(|e| e.deleted), "tombstone missing from snapshot");
    assert_converged(&server, &board, &[a, late]).await;
}

#[tokio::test]
async fn welcome_lists_connected_peers_and_peer_join_leave_events() {
    let server = TestServer::start().await;
    let board = unique_board("peers");
    let mut a = Client::join(&server, &board, 1).await;
    let b = Client::join(&server, &board, 2).await;
    assert!(b.welcome_peers.iter().any(|p| p.client_id == 1), "Welcome.peers lacks A: {:?}", b.welcome_peers);
    assert!(!b.welcome_peers.iter().any(|p| p.client_id == 2), "Welcome.peers should not list self");
    a.wait_event("PeerJoined(2)", STEP, |m| matches!(m, ServerMsg::PeerJoined(p) if p.client_id == 2)).await;
    assert_ne!(a.color, [0, 0, 0, 0], "server should assign a color");
    drop(b);
    a.wait_event("PeerLeft(2)", STEP, |m| matches!(m, ServerMsg::PeerLeft(2))).await;
}

#[tokio::test]
async fn reconnect_with_last_seq_gets_delta_and_converges() {
    let server = TestServer::start().await;
    let board = unique_board("delta");
    let mut rng = Rng::from_env();
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    for _ in 0..10 {
        let ops = random_batch(&mut a, &mut rng);
        a.send_ops(ops);
    }
    quiesce(std::slice::from_mut(&mut a)).await;
    b.wait_seq(a.seq).await;
    let mut off = b.disconnect();
    // While B is offline: A keeps editing, B queues local edits.
    for _ in 0..20 {
        let ops = random_batch(&mut a, &mut rng);
        a.send_ops(ops);
    }
    a.wait_acked().await;
    let (_, op) = {
        let id = ElementId::new();
        let stamp = off.doc.next_stamp(2);
        (id, Op::Create { id, kind: ElementKind::Sticky, stamp, fields: vec![Field::Text("offline".into())] })
    };
    off.queue(vec![op]);
    let mut b = off.reconnect().await;
    assert!(b.was_delta, "Hello{{last_seq}} within retention should get Sync::Delta, not a Snapshot");
    let mut all = vec![a, b];
    quiesce(&mut all).await;
    assert_converged(&server, &board, &all).await;
    b = all.pop().unwrap();
    assert!(b.doc.all().any(|e| e.text == "offline"));
}

#[tokio::test]
async fn unacked_batch_resent_after_disconnect_is_not_harmfully_duplicated() {
    let server = TestServer::start().await;
    let board = unique_board("resend");
    let mut a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    let (id, create) = a.create(ElementKind::Rectangle, 0.0, 0.0);
    let old = a.set(id, Field::Opacity(0.5));
    a.send_ops(vec![create.clone(), old.clone()]);
    // Disconnect without reading the Ack: from A's point of view the batch is un-acked.
    let mut off = a.disconnect();
    b.pump_until("A's batch", STEP, |c| c.doc.get(id).is_some()).await;
    // B overwrites opacity with a newer stamp.
    let newer = b.set(id, Field::Opacity(0.9));
    b.send_ops(vec![newer]);
    b.wait_acked().await;
    // A also queued another batch offline.
    let txt = Op::Set { id, stamp: off.doc.next_stamp(1), field: Field::Text("x".into()) };
    off.queue(vec![txt]);
    let mut a = off.reconnect().await; // resends BOTH batches (the first one is a duplicate)
    let mut all = vec![a, b];
    quiesce(&mut all).await;
    assert_converged(&server, &board, &all).await;
    a = all.remove(0);
    let e = a.doc.get(id).unwrap();
    assert_eq!(e.opacity, 0.9, "stale resent Set must not override a newer edit");
    assert_eq!(e.text, "x");
    let exported = export(server.addr, &board).await;
    assert_eq!(exported.len(), 1, "duplicate batch created extra elements");
}

#[tokio::test]
async fn boards_are_isolated() {
    let server = TestServer::start().await;
    let b1 = unique_board("iso1");
    let b2 = unique_board("iso2");
    let mut a = Client::join(&server, &b1, 1).await;
    let mut b = Client::join(&server, &b2, 2).await;
    let (_, op) = a.create(ElementKind::Rectangle, 0.0, 0.0);
    a.send_ops(vec![op]);
    a.wait_acked().await;
    assert!(b.no_event_within(Duration::from_millis(300), |_| false).await);
    b.drain();
    assert!(b.doc.is_empty(), "op leaked across boards");
    assert!(export(server.addr, &b2).await.is_empty());
    assert_eq!(export(server.addr, &b1).await.len(), 1);
}

#[tokio::test]
async fn ping_pong() {
    let server = TestServer::start().await;
    let mut a = Client::join(&server, &unique_board("ping"), 1).await;
    a.send(&xtt_protocol::ClientMsg::Ping(42));
    a.wait_event("Pong(42)", STEP, |m| matches!(m, ServerMsg::Pong(42))).await;
}

#[tokio::test]
async fn rename_is_relayed() {
    let server = TestServer::start().await;
    let board = unique_board("rename");
    let a = Client::join(&server, &board, 1).await;
    let mut b = Client::join(&server, &board, 2).await;
    a.send(&xtt_protocol::ClientMsg::Rename("Grace".into()));
    b.wait_event(
        "PeerRenamed",
        STEP,
        |m| matches!(m, ServerMsg::PeerRenamed { client_id: 1, name } if name == "Grace"),
    )
    .await;
}
