//! Cold join of a 5k-element board: time from sending `Hello` to receiving (and decoding) the
//! `Welcome` snapshot. TEST_PLAN §6 target: under 500 ms. Asserted only under `--release`
//! (debug builds are not representative); the numbers are always printed.
//!   cargo test -p xtt-integration-tests --release --test cold_join -- --nocapture
//! Tunables: XTT_COLD_JOIN_N (5000 elements), XTT_COLD_JOIN_RUNS (5 warm joins).
use futures::StreamExt;
use std::time::{Duration, Instant};
use xtt_doc::Document;
use xtt_integration_tests::*;
use xtt_protocol::{ServerMsg, Sync};

fn env(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

/// One fresh join (no `last_seq`): returns Hello → Welcome latency and the snapshot size.
async fn time_join(server: &TestServer, board: &str, client_id: u64) -> (Duration, usize) {
    let mut ws = raw_connect(&server.ws_url(board)).await;
    let t = Instant::now();
    futures::SinkExt::send(&mut ws, encode(&hello(board, client_id, "cold-join", None))).await.unwrap();
    loop {
        let m = tokio::time::timeout(Duration::from_secs(30), ws.next())
            .await
            .expect("no Welcome in 30s")
            .expect("socket closed before Welcome")
            .expect("ws error before Welcome");
        if let Some(ServerMsg::Welcome { sync, .. }) = decode(&m) {
            let dt = t.elapsed();
            let n = match sync {
                Sync::Snapshot(els) => els.len(),
                Sync::Delta(_) => panic!("fresh join (no last_seq) should get a Snapshot"),
            };
            return (dt, n);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cold_join_5k() {
    let n = env("XTT_COLD_JOIN_N", 5000) as usize;
    let runs = env("XTT_COLD_JOIN_RUNS", 5).max(1);
    let mut server = TestServer::start().await;
    let board = unique_board("coldjoin");
    let t = Instant::now();
    {
        let mut seeder = Client::join_with(server.ws_url(&board), &board, 0x5EED, None, Document::new()).await;
        seed_board(&mut seeder, n, SeedMix::Mixed, false).await;
    }
    let seed_time = t.elapsed();

    // Board actor still loaded (the seeder only just left): the common "open a link" case.
    let mut warm = Vec::new();
    for i in 0..runs {
        let (dt, got) = time_join(&server, &board, 2000 + i).await;
        assert_eq!(got, n, "snapshot should hold every seeded element");
        warm.push(dt);
    }
    warm.sort();

    // Server restarted: the board is loaded from SQLite on this join.
    server.restart().await;
    let (cold, got) = time_join(&server, &board, 3000).await;
    assert_eq!(got, n, "snapshot after restart should hold every seeded element");

    let ms = |d: Duration| format!("{:.1}ms", d.as_secs_f64() * 1e3);
    println!(
        "COLD-JOIN elements={n} server={} seeded in {}\n  warm (actor loaded) runs={runs} p50={} max={}\n  cold (after restart, load from SQLite) {}",
        if RELEASE { "release" } else { "debug" },
        ms(seed_time),
        ms(percentile(&warm, 0.5)),
        ms(percentile(&warm, 1.0)),
        ms(cold),
    );
    if RELEASE {
        let target = Duration::from_millis(500);
        assert!(cold < target, "cold join {} over the 500 ms target", ms(cold));
        assert!(percentile(&warm, 1.0) < target, "warm join {} over the 500 ms target", ms(percentile(&warm, 1.0)));
    }
}
