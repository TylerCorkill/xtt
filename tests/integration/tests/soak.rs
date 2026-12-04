//! Soak: N clients × D seconds of concurrent edits; prints fan-out latency and checks convergence.
//! Ignored by default (slow). Under `--release` the server under test is a release build too.
//! Run:
//!   cargo test -p xtt-integration-tests --release --test soak -- --ignored --nocapture
//!
//! Traffic modes:
//! * `soak` / `mini_soak`: small random batches (create, set a field, delete, reorder).
//! * `soak_freehand` / `mini_soak_freehand`: every client draws pen strokes like the real pen
//!   tool during a live drag. A stroke is a `Create` followed by a `Set Points` with the whole,
//!   growing point array every tick, so payloads grow with the stroke. The defaults match the
//!   pen's live sync (`LIVE_STROKE_SYNC_MS` = 150 ms, ~7 Hz); the real tool also simplifies the
//!   points, so this is an upper bound. `XTT_SOAK_HZ=25 XTT_SOAK_PTS_PER_TICK=4` reproduces the
//!   old pen, which sent the whole raw stroke every 40 ms.
//!
//! Tunables: XTT_SOAK_CLIENTS (20), XTT_SOAK_SECS (30), XTT_SOAK_HZ (10 batches/s/client in
//! random mode, 7 in freehand mode), XTT_SOAK_PTS_PER_TICK (14 points added per freehand tick),
//! XTT_SOAK_STROKE_PTS (1000 points before a stroke ends and a new one starts).
use std::collections::HashMap;
use std::time::{Duration, Instant};
use xtt_doc::{ClientId, ElementKind, Field, Op, Point};
use xtt_integration_tests::*;

fn env(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    Random,
    Freehand { pts_per_tick: usize, stroke_pts: usize },
}

impl Mode {
    fn freehand() -> Self {
        Mode::Freehand {
            pts_per_tick: env("XTT_SOAK_PTS_PER_TICK", 14).max(1) as usize,
            stroke_pts: env("XTT_SOAK_STROKE_PTS", 1000).max(2) as usize,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Mode::Random => "random",
            Mode::Freehand { .. } => "freehand",
        }
    }
}

/// A pen stroke in progress: the element and its points so far.
struct Stroke {
    id: xtt_doc::ElementId,
    points: Vec<Point>,
}

/// Next freehand batch: start a stroke, or extend the current one and send all its points.
fn freehand_batch(
    c: &mut Client,
    rng: &mut Rng,
    stroke: &mut Option<Stroke>,
    pts_per_tick: usize,
    stroke_pts: usize,
) -> Vec<Op> {
    if stroke.as_ref().is_some_and(|s| s.points.len() >= stroke_pts) {
        *stroke = None;
    }
    let Some(s) = stroke else {
        let (id, mut op) = c.create(ElementKind::Freehand, rng.f(-2000.0, 2000.0), rng.f(-2000.0, 2000.0));
        let points = vec![Point { x: 0.0, y: 0.0 }];
        if let Op::Create { fields, .. } = &mut op {
            fields.push(Field::Points(points.clone()));
        }
        *stroke = Some(Stroke { id, points });
        return vec![op];
    };
    for _ in 0..pts_per_tick {
        let k = s.points.len() as f32;
        s.points.push(Point { x: k * 0.8, y: (k * 0.15).sin() * 40.0 + rng.f(-1.0, 1.0) });
    }
    let (id, points) = (s.id, s.points.clone());
    vec![c.set(id, Field::Points(points))]
}

async fn run(mode: Mode, clients_n: u64, secs: u64, hz: u64) {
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
            let mut stroke = None;
            let mut bytes = 0usize;
            let mut max_bytes = 0usize;
            while Instant::now() < end {
                let ops = match mode {
                    Mode::Random => random_batch(&mut c, &mut rng),
                    Mode::Freehand { pts_per_tick, stroke_pts } => {
                        freehand_batch(&mut c, &mut rng, &mut stroke, pts_per_tick, stroke_pts)
                    }
                };
                let size = postcard::to_allocvec(&ops).map(|v| v.len()).unwrap_or(0);
                bytes += size;
                max_bytes = max_bytes.max(size);
                let t = Instant::now();
                for op in &ops {
                    sent.insert((c.id, op.stamp().lamport), t);
                }
                let b = c.send_ops(ops);
                batch_sent.insert(b, t);
                c.pump_for((t + period).saturating_duration_since(Instant::now())).await;
            }
            c.wait_acked().await;
            let ack_lat: Vec<Duration> = batch_sent
                .iter()
                .filter_map(|(b, t)| c.acked_at.get(b).map(|a| a.saturating_duration_since(*t)))
                .collect();
            (c, sent, ack_lat, bytes, max_bytes)
        }));
    }
    let mut clients = Vec::new();
    let mut sent_all = HashMap::new();
    let mut acks = Vec::new();
    let (mut bytes, mut max_bytes) = (0usize, 0usize);
    for h in handles {
        let (c, s, a, b, m) = h.await.unwrap();
        sent_all.extend(s);
        acks.extend(a);
        bytes += b;
        max_bytes = max_bytes.max(m);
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
    let mb = |b: usize| format!("{:.2}MB", b as f64 / 1e6);
    println!(
        "SOAK mode={} server={} clients={clients_n} secs={secs} hz={hz} batches={seq} deliveries={}\n  upload {} total ({}/s, largest batch {:.1}KB), fan-out ~{}/s\n  remote-op latency p50={} p95={} p99={} max={}\n  ack latency p50={} p95={} p99={}",
        mode.name(),
        if RELEASE { "release" } else { "debug" },
        fanout.len(),
        mb(bytes),
        mb(bytes / secs.max(1) as usize),
        max_bytes as f64 / 1e3,
        mb(bytes * (clients_n.saturating_sub(1) as usize) / secs.max(1) as usize),
        p(&fanout, 0.5),
        p(&fanout, 0.95),
        p(&fanout, 0.99),
        p(&fanout, 1.0),
        p(&acks, 0.5),
        p(&acks, 0.95),
        p(&acks, 0.99),
    );
    // One machine-readable line per run, for scripts/soak-check.sh (the nightly workflow).
    let ms = |v: &[Duration], q| format!("{:.2}", percentile(v, q).as_secs_f64() * 1e3);
    println!(
        "SOAK_RESULT mode={} clients={clients_n} secs={secs} p50_ms={} p95_ms={} p99_ms={} max_ms={} ack_p99_ms={}",
        mode.name(),
        ms(&fanout, 0.5),
        ms(&fanout, 0.95),
        ms(&fanout, 0.99),
        ms(&fanout, 1.0),
        ms(&acks, 0.99),
    );
    assert!(clients.iter().all(|c| !c.closed), "a client was disconnected during soak");
    assert_converged(&server, &board, &clients).await;
    assert!(percentile(&fanout, 0.99) < Duration::from_millis(200), "p99 remote-op latency over 200ms target");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn soak() {
    run(Mode::Random, env("XTT_SOAK_CLIENTS", 20), env("XTT_SOAK_SECS", 30), env("XTT_SOAK_HZ", 10)).await;
}

/// Live-drag traffic: every client streams a growing pen stroke at the pen tool's live-sync rate.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn soak_freehand() {
    run(Mode::freehand(), env("XTT_SOAK_CLIENTS", 20), env("XTT_SOAK_SECS", 30), env("XTT_SOAK_HZ", 7)).await;
}

/// Small always-on version so latency regressions show up in `cargo test`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mini_soak() {
    run(Mode::Random, 5, 3, 10).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mini_soak_freehand() {
    run(Mode::Freehand { pts_per_tick: 14, stroke_pts: 200 }, 5, 3, 7).await;
}
