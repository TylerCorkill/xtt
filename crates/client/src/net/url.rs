//! Pure URL / id helpers (native-testable).

const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const BOARD_ID_LEN: usize = 10;

/// 1–64 chars of `[A-Za-z0-9_-]` (same rule as the server).
pub fn valid_board_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Board id from a location pathname like `/b/{id}` (trailing slash allowed).
pub fn board_id_from_path(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/b/")?;
    let id = rest.strip_suffix('/').unwrap_or(rest);
    valid_board_id(id).then(|| id.to_string())
}

/// WebSocket URL for a board given `location.protocol` ("https:" → wss) and `location.host`.
pub fn ws_url(protocol: &str, host: &str, board_id: &str) -> String {
    let scheme = if protocol == "https:" { "wss" } else { "ws" };
    format!("{scheme}://{host}/ws/{board_id}")
}

/// Short random board id from a u64 source.
pub fn random_board_id(mut next: impl FnMut() -> u64) -> String {
    let mut s = String::with_capacity(BOARD_ID_LEN);
    let mut bits = next();
    for i in 0..BOARD_ID_LEN {
        if i == 5 {
            bits = next();
        }
        s.push(ALPHABET[(bits % ALPHABET.len() as u64) as usize] as char);
        bits /= ALPHABET.len() as u64;
    }
    s
}

/// Parse a stored client id; 0 / garbage → None. Ids are kept below 2^53 so they survive JS numbers.
pub fn parse_client_id(s: &str) -> Option<u64> {
    s.trim().parse::<u64>().ok().filter(|v| *v != 0 && *v < (1u64 << 53))
}

/// Turn random bits into a valid client id (non-zero, < 2^53).
pub fn client_id_from_bits(bits: u64) -> u64 {
    let v = bits & ((1u64 << 53) - 1);
    if v == 0 { 1 } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(board_id_from_path("/b/abc-1_X"), Some("abc-1_X".into()));
        assert_eq!(board_id_from_path("/b/abc/"), Some("abc".into()));
        assert_eq!(board_id_from_path("/"), None);
        assert_eq!(board_id_from_path("/b/"), None);
        assert_eq!(board_id_from_path("/b/a/b"), None);
        assert_eq!(board_id_from_path("/b/%20"), None);
    }

    #[test]
    fn urls_and_ids() {
        assert_eq!(ws_url("https:", "x.io", "b1"), "wss://x.io/ws/b1");
        assert_eq!(ws_url("http:", "127.0.0.1:8082", "b1"), "ws://127.0.0.1:8082/ws/b1");
        let mut n = 0u64;
        let id = random_board_id(|| {
            n += 0x1234_5678_9abc_def1;
            n
        });
        assert_eq!(id.len(), BOARD_ID_LEN);
        assert!(valid_board_id(&id));
        assert_eq!(parse_client_id("42"), Some(42));
        assert_eq!(parse_client_id("0"), None);
        assert_eq!(parse_client_id("x"), None);
        assert_eq!(client_id_from_bits(0), 1);
        assert!(client_id_from_bits(u64::MAX) < 1 << 53);
    }
}
