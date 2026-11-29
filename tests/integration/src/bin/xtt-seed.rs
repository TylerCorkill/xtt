//! Seed a board with N elements over the real protocol (used by e2e perf + manual testing).
//! Usage: xtt-seed ws://127.0.0.1:8085/ws/<board> <board> [count=5000]
use xtt_doc::{Document, ElementKind, Field, Point};
use xtt_integration_tests::Client;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: xtt-seed <ws-url> <board> [count]");
        std::process::exit(2);
    }
    let n: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5000);
    let mut c = Client::join_with(args[1].clone(), &args[2], 0x5EED, None, Document::new()).await;
    let kinds = [ElementKind::Rectangle, ElementKind::Ellipse, ElementKind::Diamond, ElementKind::Freehand, ElementKind::Text, ElementKind::Sticky];
    let cols = (n as f32).sqrt().ceil() as usize;
    // Spread z keys with n_between: plain top-inserts hit the z-length cap after ~1.5k (BUG-4).
    let zs = xtt_doc::zindex::n_between(c.doc.top_z(), None, n);
    let mut batch = Vec::new();
    for i in 0..n {
        let (x, y) = ((i % cols) as f32 * 130.0, (i / cols) as f32 * 90.0);
        let kind = kinds[i % kinds.len()];
        let (_, mut op) = c.create(kind, x, y);
        if let xtt_doc::Op::Create { fields, .. } = &mut op {
            fields.retain(|f| !matches!(f, Field::Z(_)));
            fields.push(Field::Z(zs[i].clone()));
            match kind {
                ElementKind::Freehand => fields.push(Field::Points((0..40).map(|k| Point { x: k as f32 * 2.5, y: (k as f32 * 0.4).sin() * 25.0 + 30.0 }).collect())),
                ElementKind::Text | ElementKind::Sticky => fields.push(Field::Text(format!("item {i}"))),
                _ => {}
            }
        }
        c.doc.apply(&op);
        batch.push(op);
        if batch.len() == 200 {
            let t = std::time::Instant::now();
            c.send_ops(std::mem::take(&mut batch));
            c.pump_until("ack", std::time::Duration::from_secs(60), |c| c.pending.is_empty()).await;
            eprintln!("batch ending at {:5} acked in {:?}", i + 1, t.elapsed());
        }
    }
    if !batch.is_empty() {
        c.send_ops(batch);
    }
    c.wait_acked().await;
    eprintln!("seeded {n} elements, board seq {}", c.seq);
}
