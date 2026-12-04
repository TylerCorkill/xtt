//! Hash maps keyed by element ids (UUIDs) or other already-random keys. The std SipHash is
//! DoS-resistant but slow, and these maps are hit once or more per element per rebuilt frame.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// FxHash-style hasher: fold each 8-byte word into the state with a rotate, xor and multiply.
#[derive(Default, Clone, Copy)]
pub struct IdHasher(u64);

impl IdHasher {
    #[inline]
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for IdHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.add(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let mut w = [0u8; 8];
            w[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(w));
        }
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    #[inline]
    fn write_u128(&mut self, v: u128) {
        self.add(v as u64);
        self.add((v >> 64) as u64);
    }
    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

pub type IdBuild = BuildHasherDefault<IdHasher>;
pub type IdMap<K, V> = HashMap<K, V, IdBuild>;
pub type IdSet<K> = HashSet<K, IdBuild>;

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::ElementId;

    #[test]
    fn distinct_ids_spread() {
        let mut m: IdMap<ElementId, usize> = IdMap::default();
        let ids: Vec<ElementId> = (0..1000).map(|_| ElementId::new()).collect();
        for (i, id) in ids.iter().enumerate() {
            m.insert(*id, i);
        }
        assert!(ids.iter().enumerate().all(|(i, id)| m[id] == i));
        let hashes: IdSet<u64> = ids
            .iter()
            .map(|id| {
                let mut h = IdHasher::default();
                std::hash::Hash::hash(id, &mut h);
                h.finish()
            })
            .collect();
        assert_eq!(hashes.len(), ids.len());
    }

    #[test]
    fn other_keys_hash_their_whole_value() {
        let h = |f: &dyn Fn(&mut IdHasher)| {
            let mut s = IdHasher::default();
            f(&mut s);
            s.finish()
        };
        // Byte tails shorter than a word still count.
        assert_ne!(h(&|s| s.write(b"abcdefghi")), h(&|s| s.write(b"abcdefghj")));
        assert_ne!(h(&|s| s.write_usize(1)), h(&|s| s.write_usize(2)));
        let set: IdSet<&str> = ["a", "ab", "abc", "abcdefghijk"].into_iter().collect();
        assert!(set.contains("abc") && !set.contains("abcd"));
    }
}
