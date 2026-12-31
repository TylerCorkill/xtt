//! Seed a board with N elements over the real protocol (used by e2e perf + manual testing).
//! Usage: xtt-seed ws://127.0.0.1:8085/ws/<board> <board> [count=5000] [mixed|text|hub|pairs|bent]
//! Layout: see `xtt_integration_tests::seed_board`.
use xtt_doc::Document;
use xtt_integration_tests::{seed_board, Client, SeedMix};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: xtt-seed <ws-url> <board> [count] [mixed|text|hub|pairs|bent]");
        std::process::exit(2);
    }
    let n: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5000);
    let mix = match args.get(4) {
        None => SeedMix::Mixed,
        Some(s) => SeedMix::parse(s).unwrap_or_else(|| {
            eprintln!("unknown mix {s:?}; expected mixed, text, hub, pairs or bent");
            std::process::exit(2);
        }),
    };
    let mut c = Client::join_with(args[1].clone(), &args[2], 0x5EED, None, Document::new()).await;
    seed_board(&mut c, n, mix, true).await;
    eprintln!("seeded {n} elements, board seq {}", c.seq);
}
