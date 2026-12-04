//! Presence fan-out probe: N clients each move their cursor at ~30 Hz (the client's presence
//! throttle). Prints, per receiving client, the frames, bytes and presence updates it got per
//! second, plus cursor latency (send → receive). Checks that every client ends up seeing every
//! other client's final cursor.
//!   cargo test -p xtt-integration-tests --release --test presence -- --nocapture
//! Tunables: XTT_PRESENCE_CLIENTS (12), XTT_PRESENCE_SECS (3), XTT_PRESENCE_HZ (30).
use futures::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use xtt_integration_tests::*;
use xtt_protocol::{ClientMsg, Presence, Rect, ServerMsg};

fn env(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

/// Presence carried in one server frame, as (client_id, presence) pairs.
fn presences(m: ServerMsg) -> Vec<(u64, Presence)> {
    match m {
        ServerMsg::PeerPresence { client_id, presence } => vec![(client_id, presence)],
        ServerMsg::PeerPresenceBatch(v) => v,
        _ => vec![],
    }
}

#[derive(Default)]
struct Stats {
    frames: usize,
    bytes: usize,
    updates: usize,
    latencies: Vec<Duration>,
    /// Last cursor x seen from each peer (the sender's tick number).
    last: HashMap<u64, f32>,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn presence_fanout() {
    let n = env("XTT_PRESENCE_CLIENTS", 12);
    let secs = env("XTT_PRESENCE_SECS", 3);
    let hz = env("XTT_PRESENCE_HZ", 30).max(1);
    let server = TestServer::start().await;
    let board = unique_board("presence");
    let t0 = Instant::now();

    // Join everyone first, so the measured window has a full room.
    let mut sockets = Vec::new();
    for i in 0..n {
        let mut ws = raw_connect(&server.ws_url(&board)).await;
        ws.send(encode(&hello(&board, 100 + i, "p", None))).await.unwrap();
        loop {
            let m = ws.next().await.unwrap().unwrap();
            if matches!(decode(&m), Some(ServerMsg::Welcome { .. })) {
                break;
            }
        }
        sockets.push(ws);
    }
    let start = Instant::now();
    let end = start + Duration::from_secs(secs);
    let period = Duration::from_millis(1000 / hz);
    let mut handles = Vec::new();
    for (i, ws) in sockets.into_iter().enumerate() {
        let (mut tx, mut rx) = ws.split();
        handles.push(tokio::spawn(async move {
            let mut st = Stats::default();
            let mut tick = tokio::time::interval(period);
            let mut ticks = 0u32;
            loop {
                tokio::select! {
                    _ = tick.tick(), if Instant::now() < end => {
                        ticks += 1;
                        // cursor = (tick number, send time in ms since t0): both exact in f32.
                        let ms = t0.elapsed().as_millis() as f32;
                        let p = Presence {
                            cursor: Some([ticks as f32, ms]),
                            selection: vec![],
                            viewport: Some(Rect { x: i as f32, y: 0.0, w: 1280.0, h: 720.0 }),
                            tool: Some("select".into()),
                        };
                        tx.send(encode(&ClientMsg::Presence(p))).await.unwrap();
                    }
                    m = tokio::time::timeout(Duration::from_millis(300), rx.next()) => {
                        let Ok(Some(Ok(m))) = m else { break };
                        if let Message::Binary(b) = &m {
                            st.frames += 1;
                            st.bytes += b.len();
                        }
                        for (cid, p) in decode(&m).map(presences).unwrap_or_default() {
                            st.updates += 1;
                            if let Some([x, sent_ms]) = p.cursor {
                                let now = t0.elapsed().as_millis() as f32;
                                st.latencies.push(Duration::from_millis((now - sent_ms).max(0.0) as u64));
                                st.last.insert(cid, x);
                            }
                        }
                    }
                }
            }
            (ticks, st)
        }));
    }
    let mut total = Stats::default();
    let mut finals = Vec::new();
    for h in handles {
        let (ticks, st) = h.await.unwrap();
        total.frames += st.frames;
        total.bytes += st.bytes;
        total.updates += st.updates;
        total.latencies.extend(st.latencies);
        finals.push((ticks, st.last));
    }
    total.latencies.sort();
    let per = |x: usize| x as f64 / n as f64 / secs as f64;
    let ms = |d: Duration| format!("{}ms", d.as_millis());
    println!(
        "PRESENCE server={} clients={n} secs={secs} hz={hz}\n  per client: {:.0} frames/s, {:.1} KB/s, {:.0} presence updates/s\n  cursor latency p50={} p95={} max={}",
        if RELEASE { "release" } else { "debug" },
        per(total.frames),
        per(total.bytes) / 1e3,
        per(total.updates),
        ms(percentile(&total.latencies, 0.5)),
        ms(percentile(&total.latencies, 0.95)),
        ms(percentile(&total.latencies, 1.0)),
    );
    // Lossy but eventually current: every receiver ends on each sender's last tick.
    let last_tick: Vec<u32> = finals.iter().map(|(t, _)| *t).collect();
    for (r, (_, seen)) in finals.iter().enumerate() {
        for (s, t) in last_tick.iter().enumerate() {
            if r != s {
                assert_eq!(
                    seen.get(&(100 + s as u64)).copied(),
                    Some(*t as f32),
                    "client {r} missed client {s}'s last cursor"
                );
            }
        }
    }
}
