//! Build encoded frames from already-encoded parts, so a batch of ops is serialized once
//! and reused for the store row, the `RemoteOps` fan-out, `Sync::Delta` replies and client
//! resends.
//!
//! Postcard output concatenates: an enum is `varint(variant index)` followed by its
//! fields, a struct is its fields in order, a `Vec` is `varint(len)` followed by its items
//! and every unsigned integer is a LEB128 varint. These builders produce exactly what
//! [`crate::encode`] produces for the matching message (the tests check that), so the wire
//! format is unchanged.

use crate::Peer;
use serde::Serialize;
use xtt_doc::{ClientId, Element, Op};

// Variant indices, in declaration order (see `ClientMsg`, `ServerMsg`, `Sync`).
const CLIENT_OPS: u64 = 1;
const SERVER_WELCOME: u64 = 0;
const SERVER_REMOTE_OPS: u64 = 2;
const SYNC_SNAPSHOT: u64 = 0;
const SYNC_DELTA: u64 = 1;

/// Upper bound on a [`client_ops`] header (variant + batch id + op count).
pub const CLIENT_OPS_HEADER_MAX: usize = 1 + 10 + 10;

/// Append postcard's varint (unsigned LEB128) encoding of `v`.
pub fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn to_vec<T: Serialize + ?Sized>(v: &T) -> Vec<u8> {
    // Plain data only: postcard serialization cannot fail.
    postcard::to_allocvec(v).expect("postcard encode")
}

/// One op, encoded (an item of an ops list).
pub fn op(op: &Op) -> Vec<u8> {
    to_vec(op)
}

/// An encoded `Vec<Op>` (the body shared by store rows, `RemoteOps` and `Sync::Delta`).
pub fn ops(ops: &[Op]) -> Vec<u8> {
    to_vec(ops)
}

/// `ClientMsg::Ops { batch_id, ops }` from individually encoded ops.
pub fn client_ops<'a>(batch_id: u64, ops: impl ExactSizeIterator<Item = &'a [u8]>) -> Vec<u8> {
    let parts: Vec<&[u8]> = ops.collect();
    let mut out = Vec::with_capacity(CLIENT_OPS_HEADER_MAX + parts.iter().map(|p| p.len()).sum::<usize>());
    varint(&mut out, CLIENT_OPS);
    varint(&mut out, batch_id);
    varint(&mut out, parts.len() as u64);
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}

/// `ServerMsg::RemoteOps { from, seq, ops }` from an encoded `Vec<Op>` ([`ops`]).
pub fn remote_ops(from: ClientId, seq: u64, ops: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(21 + ops.len());
    varint(&mut out, SERVER_REMOTE_OPS);
    varint(&mut out, from);
    varint(&mut out, seq);
    out.extend_from_slice(ops);
    out
}

/// An encoded `Sync::Delta` from `(seq, encoded Vec<Op>)` pairs in seq order.
pub fn sync_delta<'a>(batches: impl ExactSizeIterator<Item = (u64, &'a [u8])> + Clone) -> Vec<u8> {
    let len: usize = batches.clone().map(|(_, b)| 10 + b.len()).sum();
    let mut out = Vec::with_capacity(11 + len);
    varint(&mut out, SYNC_DELTA);
    varint(&mut out, batches.len() as u64);
    for (seq, ops) in batches {
        varint(&mut out, seq);
        out.extend_from_slice(ops);
    }
    out
}

/// An encoded `Sync::Snapshot` from borrowed elements (no copies).
pub fn sync_snapshot(elements: &[&Element]) -> Vec<u8> {
    let body = to_vec(elements);
    let mut out = Vec::with_capacity(1 + body.len());
    varint(&mut out, SYNC_SNAPSHOT);
    out.extend_from_slice(&body);
    out
}

/// `ServerMsg::Welcome` around an already-encoded `sync` section.
pub fn welcome(client_id: ClientId, color: [u8; 4], seq: u64, sync: &[u8], peers: &[Peer]) -> Vec<u8> {
    let peers = to_vec(peers);
    let mut out = Vec::with_capacity(25 + sync.len() + peers.len());
    varint(&mut out, SERVER_WELCOME);
    varint(&mut out, client_id);
    out.extend_from_slice(&color);
    varint(&mut out, seq);
    out.extend_from_slice(sync);
    out.extend_from_slice(&peers);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientMsg, ServerMsg, Sync, encode};
    use proptest::prelude::*;
    use xtt_doc::testing::*;

    fn arb_ops() -> impl Strategy<Value = Vec<Op>> {
        proptest::collection::vec(arb_op(), 0..5)
    }

    fn arb_peers() -> impl Strategy<Value = Vec<Peer>> {
        proptest::collection::vec(
            (any::<u64>(), "[a-z ]{0,8}", any::<[u8; 4]>()).prop_map(|(client_id, name, color)| Peer {
                client_id,
                name,
                color,
                presence: Default::default(),
            }),
            0..3,
        )
    }

    proptest! {
        #[test]
        fn varint_matches_postcard(v in any::<u64>()) {
            let mut out = Vec::new();
            varint(&mut out, v);
            prop_assert_eq!(out, postcard::to_allocvec(&v).unwrap());
        }

        #[test]
        fn client_ops_matches_encode(batch_id in any::<u64>(), ops in arb_ops()) {
            let parts: Vec<Vec<u8>> = ops.iter().map(op).collect();
            let built = client_ops(batch_id, parts.iter().map(|p| p.as_slice()));
            prop_assert_eq!(built, encode(&ClientMsg::Ops { batch_id, ops }).unwrap());
        }

        #[test]
        fn remote_ops_matches_encode(from in any::<u64>(), seq in any::<u64>(), ops_v in arb_ops()) {
            let built = remote_ops(from, seq, &ops(&ops_v));
            prop_assert_eq!(built, encode(&ServerMsg::RemoteOps { from, seq, ops: ops_v }).unwrap());
        }

        #[test]
        fn welcome_delta_matches_encode(
            client_id in any::<u64>(),
            color in any::<[u8; 4]>(),
            seq in any::<u64>(),
            batches in proptest::collection::vec((any::<u64>(), arb_ops()), 0..4),
            peers in arb_peers(),
        ) {
            let enc: Vec<(u64, Vec<u8>)> = batches.iter().map(|(s, o)| (*s, ops(o))).collect();
            let sync_bytes = sync_delta(enc.iter().map(|(s, b)| (*s, b.as_slice())));
            let built = welcome(client_id, color, seq, &sync_bytes, &peers);
            let msg = ServerMsg::Welcome { client_id, color, seq, sync: Sync::Delta(batches), peers };
            prop_assert_eq!(built, encode(&msg).unwrap());
        }

        #[test]
        fn welcome_snapshot_matches_encode(
            client_id in any::<u64>(),
            seq in any::<u64>(),
            els in proptest::collection::vec(arb_element(), 0..4),
            peers in arb_peers(),
        ) {
            let refs: Vec<&Element> = els.iter().collect();
            let built = welcome(client_id, [1, 2, 3, 4], seq, &sync_snapshot(&refs), &peers);
            let msg = ServerMsg::Welcome { client_id, color: [1, 2, 3, 4], seq, sync: Sync::Snapshot(els.clone()), peers };
            prop_assert_eq!(built.clone(), encode(&msg).unwrap());
            prop_assert_eq!(crate::decode_server_msg(&built).unwrap(), msg);
        }
    }
}
