//! Fractional indexing for z-order: strings that sort lexicographically and
//! always admit a key strictly between any two keys.
//!
//! Alphabet: base-62 digits '0'-'9','A'-'Z','a'-'z' (ASCII-sorted).
//! OWNER: Eng 2. TODO(eng2): harden (property tests, key-length growth, jitter
//! to avoid identical keys from concurrent inserts — ties are broken by id anyway).

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn val(c: u8) -> usize {
    DIGITS.iter().position(|&d| d == c).expect("invalid zindex digit")
}

/// Returns a key strictly between `a` and `b` (None = open-ended).
/// Precondition: a < b when both are Some, and keys never end in '0'
/// (every key produced here satisfies that).
pub fn between(a: Option<&str>, b: Option<&str>) -> String {
    let a: Vec<usize> = a.unwrap_or("").bytes().map(val).collect();
    let b: Option<Vec<usize>> = b.map(|s| s.bytes().map(val).collect());
    let digits = midpoint(&a, b.as_deref());
    digits.into_iter().map(|d| DIGITS[d] as char).collect()
}

fn midpoint(a: &[usize], b: Option<&[usize]>) -> Vec<usize> {
    if let Some(b) = b {
        let mut n = 0;
        while n < b.len() && a.get(n).copied().unwrap_or(0) == b[n] {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            out.extend(midpoint(a.get(n..).unwrap_or(&[]), Some(&b[n..])));
            return out;
        }
    }
    let da = a.first().copied().unwrap_or(0);
    let db = b.map(|b| b[0]).unwrap_or(DIGITS.len());
    if db - da > 1 {
        return vec![(da + db) / 2];
    }
    if let Some(b) = b
        && b.len() > 1
    {
        return vec![b[0]];
    }
    let mut out = vec![da];
    out.extend(midpoint(a.get(1..).unwrap_or(&[]), None));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordering() {
        let a = between(None, None);
        let b = between(Some(&a), None);
        let m = between(Some(&a), Some(&b));
        assert!(a < m && m < b, "{a} {m} {b}");
        let lo = between(None, Some(&a));
        assert!(lo < a);
        let mut k = b.clone();
        for _ in 0..200 {
            let n = between(Some(&a), Some(&k));
            assert!(a < n && n < k);
            k = n;
        }
    }
}
