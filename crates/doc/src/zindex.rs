//! Fractional indexing for z-order: strings that sort lexicographically and
//! always admit a key strictly between any two keys.
//!
//! Alphabet: base-62 digits '0'-'9','A'-'Z','a'-'z' (ASCII-sorted).
//! A *valid* key is non-empty, uses only those digits and does not end in '0'
//! (a key ending in '0' has no key between it and its prefix, e.g. "A" < ? < "A0").
//! Concurrent inserts may produce identical keys; paint order breaks ties by id.
//! OWNER: Eng 2.

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const BASE: usize = 62;
/// Longest key accepted by [`is_valid`] (matches the server limit; keys grow ~1 digit per 6 halvings at one spot).
pub const MAX_KEY_LEN: usize = 256;

fn val(c: u8) -> Option<usize> {
    match c {
        b'0'..=b'9' => Some((c - b'0') as usize),
        b'A'..=b'Z' => Some((c - b'A') as usize + 10),
        b'a'..=b'z' => Some((c - b'a') as usize + 36),
        _ => None,
    }
}

fn digits_of(s: &str) -> Option<Vec<usize>> {
    s.bytes().map(val).collect()
}

/// Whether `key` is a well-formed z key (see module docs).
pub fn is_valid(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && !key.ends_with('0')
        && key.bytes().all(|c| val(c).is_some())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZError {
    Invalid(String),
    NotOrdered,
}

/// Strict version of [`between`]: errors instead of falling back.
pub fn try_between(a: Option<&str>, b: Option<&str>) -> Result<String, ZError> {
    for k in [a, b].into_iter().flatten() {
        if !is_valid(k) {
            return Err(ZError::Invalid(k.to_string()));
        }
    }
    if let (Some(a), Some(b)) = (a, b)
        && a >= b
    {
        return Err(ZError::NotOrdered);
    }
    let da = digits_of(a.unwrap_or("")).unwrap_or_default();
    let db = b.and_then(digits_of);
    // Appending on top is the common path (every new element): increment instead of
    // bisecting, so key length grows ~log(n) rather than ~1 digit per 5 inserts.
    let appended = if db.is_none() && !da.is_empty() { append_after(&da) } else { None };
    let out = appended.unwrap_or_else(|| midpoint(&da, db.as_deref()));
    Ok(out.into_iter().map(|d| DIGITS[d] as char).collect())
}

/// Returns a key strictly between `a` and `b` (None = open-ended).
///
/// Never panics. With valid, ordered inputs the result is valid and strictly
/// between them. Invalid bounds are ignored (treated as open); if `a >= b` the
/// result is just above `a` (ordering w.r.t. `b` can't be honoured).
pub fn between(a: Option<&str>, b: Option<&str>) -> String {
    if let Ok(k) = try_between(a, b) {
        return k;
    }
    let a = a.filter(|k| is_valid(k));
    let b = b.filter(|k| is_valid(k));
    match (a, b) {
        (Some(x), Some(y)) if x < y => try_between(Some(x), Some(y)),
        (Some(x), _) => try_between(Some(x), None),
        (None, y) => try_between(None, y),
    }
    .unwrap_or_else(|_| "V".to_string())
}

/// `n` keys strictly increasing, all strictly between `a` and `b`, spread by
/// bisection so key length grows ~log(n) instead of ~n.
pub fn n_between(a: Option<&str>, b: Option<&str>, n: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(n);
    fill(a.map(str::to_string), b.map(str::to_string), n, &mut out);
    out
}

fn fill(a: Option<String>, b: Option<String>, n: usize, out: &mut Vec<String>) {
    if n == 0 {
        return;
    }
    let mid = between(a.as_deref(), b.as_deref());
    let left = (n - 1) / 2;
    fill(a, Some(mid.clone()), left, out);
    out.push(mid.clone());
    fill(Some(mid), b, n - 1 - left, out);
}

/// Smallest-ish key above `a` using a length-prefixed integer head:
/// head digit 'a'..'y' (36..=60) means an integer part of (head - 35) digits follows,
/// so "a1".."az", then "b11".."bzz", "c111"… sort correctly and stay short.
/// Integer parts never end in '0' (keeps keys valid). Returns None to fall back to bisection.
fn append_after(a: &[usize]) -> Option<Vec<usize>> {
    const FIRST_HEAD: usize = 36; // 'a'
    const LAST_HEAD: usize = 60; // 'y'; 'z' is left to bisection
    let h = *a.first()?;
    if h < FIRST_HEAD {
        return Some(vec![FIRST_HEAD, 1]);
    }
    if h > LAST_HEAD {
        return None;
    }
    let len = h - FIRST_HEAD + 1;
    let mut int: Vec<usize> = (0..len).map(|i| a.get(1 + i).copied().unwrap_or(0)).collect();
    loop {
        let mut carry = true;
        for d in int.iter_mut().rev() {
            *d += 1;
            if *d == BASE {
                *d = 0;
            } else {
                carry = false;
                break;
            }
        }
        if carry {
            if h == LAST_HEAD {
                return None;
            }
            let mut v = vec![h + 1];
            v.extend(std::iter::repeat_n(1, len + 1));
            return Some(v);
        }
        if int.last() != Some(&0) {
            break;
        }
    }
    let mut v = vec![h];
    v.extend(int);
    Some(v)
}

/// Digits of a key strictly between a and b (b = None: +inf). a < b, both valid.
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
    let db = b.map(|b| b[0]).unwrap_or(BASE);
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
    use proptest::prelude::*;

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
            assert!(a < n && n < k && is_valid(&n));
            k = n;
        }
    }

    #[test]
    fn top_inserts_stay_short() {
        let mut top: Option<String> = None;
        for _ in 0..5000 {
            let k = between(top.as_deref(), None);
            if let Some(t) = &top {
                assert!(k > *t, "{k} <= {t}");
            }
            assert!(is_valid(&k), "{k}");
            top = Some(k);
        }
        assert!(top.unwrap().len() <= 5);
        // also from a fractional / legacy key
        for a in ["V", "a1V", "b1", "bzz", "zzV"] {
            let k = between(Some(a), None);
            assert!(k.as_str() > a && is_valid(&k), "{a} -> {k}");
        }
    }

    #[test]
    fn validity() {
        assert!(is_valid("V"));
        assert!(!is_valid(""));
        assert!(!is_valid("A0"));
        assert!(!is_valid("A!"));
        assert!(between(Some("!!"), Some("??")) == between(None, None));
        // misordered never panics, result is above a
        let k = between(Some("b"), Some("a"));
        assert!(k.as_str() > "b");
        // a key with zeros in the middle
        let k = between(Some("A"), Some("A05"));
        assert!("A" < k.as_str() && k.as_str() < "A05" && is_valid(&k));
    }

    #[test]
    fn n_between_spreads() {
        let ks = n_between(Some("A"), Some("B"), 100);
        assert_eq!(ks.len(), 100);
        assert!(ks.windows(2).all(|w| w[0] < w[1]));
        assert!(ks.iter().all(|k| is_valid(k) && k.as_str() > "A" && k.as_str() < "B"));
        assert!(ks.iter().map(|k| k.len()).max().unwrap() <= 4);
    }

    fn key() -> impl Strategy<Value = String> {
        "[0-9A-Za-z]{0,6}[1-9A-Za-z]"
    }

    proptest! {
        #[test]
        fn between_strictly_ordered(x in key(), y in key()) {
            prop_assume!(x != y);
            let (a, b) = if x < y { (x, y) } else { (y, x) };
            let m = between(Some(&a), Some(&b));
            prop_assert!(a < m && m < b, "{} {} {}", a, m, b);
            prop_assert!(is_valid(&m));
            let hi = between(Some(&b), None);
            prop_assert!(hi > b && is_valid(&hi));
            let lo = between(None, Some(&a));
            prop_assert!(lo < a && is_valid(&lo));
        }

        #[test]
        fn repeated_inserts_stay_ordered(ops in proptest::collection::vec(0u8..3, 1..200)) {
            // Simulate inserting at front / back / random middle of an ordered list.
            let mut keys = vec![between(None, None)];
            for (i, o) in ops.iter().enumerate() {
                match o {
                    0 => keys.insert(0, between(None, Some(&keys[0]))),
                    1 => keys.push(between(keys.last().map(|s| s.as_str()), None)),
                    _ => {
                        let at = (i * 7919) % keys.len();
                        if at + 1 < keys.len() {
                            let k = between(Some(&keys[at]), Some(&keys[at + 1]));
                            keys.insert(at + 1, k);
                        }
                    }
                }
            }
            prop_assert!(keys.windows(2).all(|w| w[0] < w[1]));
            prop_assert!(keys.iter().all(|k| is_valid(k)));
        }

        #[test]
        fn n_between_ordered(x in key(), y in key(), n in 0usize..40) {
            prop_assume!(x != y);
            let (a, b) = if x < y { (x, y) } else { (y, x) };
            let ks = n_between(Some(&a), Some(&b), n);
            prop_assert_eq!(ks.len(), n);
            prop_assert!(ks.windows(2).all(|w| w[0] < w[1]));
            prop_assert!(ks.iter().all(|k| is_valid(k) && *k > a && *k < b));
        }
    }
}
