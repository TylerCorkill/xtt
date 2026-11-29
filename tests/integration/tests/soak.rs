//! Soak: N clients × D seconds of concurrent edits; prints fan-out latency and checks convergence.
//! Ignored by default (slow). Run:
//!   cargo test -p xtt-integration-tests --release --test soak -- --ignored --nocapture
//! Tunables: XTT_SOAK_CLIENTS (20), XTT_SOAK_SECS (30), XTT_SOAK_HZ (10 batches/s/client).
use std::collections::HashMap;
use std::time::{Duration, Instant};
use xtt_doc::ClientId;
use xtt_integration_tests::*;

fn env(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

async fn run(clients_n: u64, secs: u64, hz: u64) {
    let server = TestServer::start().await;
    let board = unique_board("soak");
    let mut clients = Vec::new();
    for i in 0..clients_n {
        clients.push(Client::join(&server, &board, 1000 + i).await);
    }
    let period = Duration::from_millis(1000 / hz.max(1));
    let end = Instant::now() + Duration::from_secs(secs);
    let mut handles = Vec::new();
    for (i, mut c) in clients.into_iter().enumerate() {
        handles.push(tokio::spawn(async move {
            let mut rng = Rng(0xC0FFEE + i as u64);
            let mut sent: HashMap<(ClientId, u64), Instant> = HashMap::new();
            let mut batch_sent: HashMap<u64, Instant> = HashMap::new();
            while Instant::now() < end {
                let ops = random_batch(&mut c, &mut rng);
                let t = Instant::now();
                for op in &ops {
                    sent.insert((c.id, op.stamp().lamport), t);
                }
                let b = c.send_ops(ops);
                batch_sent.insert(b, t);
                c.pump_for((t + period).saturating_duration_since(Instant::now())).await;
            }
            c.wait_acked().await;
            let ack_lat: Vec<Duration> =
                batch_sent.iter().filter_map(|(b, t)| c.acked_at.get(b).map(|a| a.saturating_duration_since(*t))).collect();
            (c, sent, ack_lat)
        }));
    }
    let mut clients = Vec::new();
    let mut sent_all = HashMap::new();
    let mut acks = Vec::new();
    for h in handles {
        let (c, s, a) = h.await.unwrap();
        sent_all.extend(s);
        acks.extend(a);
        clients.push(c);
    }
    let seq = quiesce(&mut clients).await;
    let mut fanout = Vec::new();
    for c in &clients {
        for (k, recv) in &c.received_at {
            if let Some(s) = sent_all.get(k) {
                fanout.push(recv.saturating_duration_since(*s));
            }
        }
    }
    fanout.sort();
    acks.sort();
    let p = |v: &[Duration], q| format!("{:.1}ms", percentile(v, q).as_secs_f64() * 1e3);
    println!(
        "SOAK clients={clients_n} secs={secs} hz={hz} batches={seq} deliveries={} \n  remote-op latency p50={} p95={} p99={} max={}\n  ack latency p50={} p95={} p99={}",
        fanout.len(),
        p(&fanout, 0.5),
        p(&fanout, 0.95),
        p(&fanout, 0.99),
        p(&fanout, 1.0),
        p(&acks, 0.5),
        p(&acks, 0.95),
        p(&acks, 0.99),
    );
    assert!(clients.iter().all(|c| !c.closed), "a client was disconnected during soak");
    assert_converged(&server, &board, &clients).await;
    assert!(percentile(&fanout, 0.99) < Duration::from_millis(200), "p99 remote-op latency over 200ms target");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn soak() {
    run(env("XTT_SOAK_CLIENTS", 20), env("XTT_SOAK_SECS", 30), env("XTT_SOAK_HZ", 10)).await;
}

/// Small always-on version so latency regressions show up in `cargo test`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mini_soak() {
    run(5, 3, 10).await;
}
