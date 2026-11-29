//! QA probe: z-key length when every new element is placed on top (the normal create path).
fn main() {
    let mut top: Option<String> = None;
    for n in 1..=5000 {
        let k = xtt_doc::zindex::between(top.as_deref(), None);
        if [10, 100, 500, 1000, 1500, 2000, 5000].contains(&n) {
            println!("after {n:5} top-inserts: key len {:4} valid={}", k.len(), xtt_doc::zindex::is_valid(&k));
        }
        top = Some(k);
    }
}
