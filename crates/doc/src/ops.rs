//! Op builders. Each issues fresh stamps from the document clock but does NOT apply
//! the ops — the caller applies them (client: `Store::apply`, which keeps the spatial
//! index in sync) and sends them.

use std::collections::{HashMap, HashSet};

use crate::{ClientId, Document, ElementId, ElementKind, Field, FieldTag, Op, Point, zindex};

/// Create a new element. If `fields` has no `Field::Z`, it is placed on top.
pub fn create(doc: &mut Document, client: ClientId, kind: ElementKind, fields: Vec<Field>) -> Op {
    create_with_id(doc, client, ElementId::new(), kind, fields)
}

pub fn create_with_id(
    doc: &mut Document,
    client: ClientId,
    id: ElementId,
    kind: ElementKind,
    mut fields: Vec<Field>,
) -> Op {
    if !fields.iter().any(|f| f.tag() == FieldTag::Z) {
        fields.push(Field::Z(zindex::between(doc.top_z(), None)));
    }
    let stamp = doc.next_stamp(client);
    Op::Create { id, kind, stamp, fields }
}

pub fn set(doc: &mut Document, client: ClientId, id: ElementId, field: Field) -> Op {
    Op::Set { id, stamp: doc.next_stamp(client), field }
}

pub fn set_many(doc: &mut Document, client: ClientId, id: ElementId, fields: Vec<Field>) -> Vec<Op> {
    fields.into_iter().map(|f| set(doc, client, id, f)).collect()
}

/// Tombstone the given (existing, live) elements.
pub fn delete(doc: &mut Document, client: ClientId, ids: &[ElementId]) -> Vec<Op> {
    let ids: Vec<ElementId> = ids.iter().copied().filter(|id| doc.get_live(*id).is_some()).collect();
    ids.into_iter().map(|id| set(doc, client, id, Field::Deleted(true))).collect()
}

/// Un-delete the given (existing, deleted) elements.
pub fn restore(doc: &mut Document, client: ClientId, ids: &[ElementId]) -> Vec<Op> {
    let ids: Vec<ElementId> =
        ids.iter().copied().filter(|id| doc.get(*id).is_some_and(|e| e.deleted && !e.is_placeholder())).collect();
    ids.into_iter().map(|id| set(doc, client, id, Field::Deleted(false))).collect()
}

fn order(doc: &Document) -> Vec<ElementId> {
    doc.visible_sorted().into_iter().map(|e| e.id).collect()
}

/// Move each selected element one step up past its next unselected neighbour.
pub fn bring_forward(doc: &mut Document, client: ClientId, ids: &[ElementId]) -> Vec<Op> {
    let sel: HashSet<ElementId> = ids.iter().copied().collect();
    let mut o = order(doc);
    for i in (0..o.len().saturating_sub(1)).rev() {
        if sel.contains(&o[i]) && !sel.contains(&o[i + 1]) {
            o.swap(i, i + 1);
        }
    }
    reorder(doc, client, &o, &sel)
}

/// Move each selected element one step down past its next unselected neighbour.
pub fn send_backward(doc: &mut Document, client: ClientId, ids: &[ElementId]) -> Vec<Op> {
    let sel: HashSet<ElementId> = ids.iter().copied().collect();
    let mut o = order(doc);
    for i in 1..o.len() {
        if sel.contains(&o[i]) && !sel.contains(&o[i - 1]) {
            o.swap(i, i - 1);
        }
    }
    reorder(doc, client, &o, &sel)
}

pub fn bring_to_front(doc: &mut Document, client: ClientId, ids: &[ElementId]) -> Vec<Op> {
    let sel: HashSet<ElementId> = ids.iter().copied().collect();
    let o = order(doc);
    let (s, u): (Vec<_>, Vec<_>) = o.into_iter().partition(|id| sel.contains(id));
    let target: Vec<ElementId> = u.into_iter().chain(s).collect();
    reorder(doc, client, &target, &sel)
}

pub fn send_to_back(doc: &mut Document, client: ClientId, ids: &[ElementId]) -> Vec<Op> {
    let sel: HashSet<ElementId> = ids.iter().copied().collect();
    let o = order(doc);
    let (s, u): (Vec<_>, Vec<_>) = o.into_iter().partition(|id| sel.contains(id));
    let target: Vec<ElementId> = s.into_iter().chain(u).collect();
    reorder(doc, client, &target, &sel)
}

/// Emit Z ops so live elements paint in `target` order. Unselected elements keep their
/// key when it is valid and strictly above the previous kept key; everything else is
/// re-keyed with evenly spread keys between its kept neighbours.
fn reorder(doc: &mut Document, client: ClientId, target: &[ElementId], sel: &HashSet<ElementId>) -> Vec<Op> {
    let keys: Vec<String> =
        target.iter().map(|id| doc.get(*id).map(|e| e.z.clone()).unwrap_or_default()).collect();
    let mut keep = vec![false; target.len()];
    let mut prev: Option<&str> = None;
    for (i, id) in target.iter().enumerate() {
        let k = keys[i].as_str();
        if !sel.contains(id) && zindex::is_valid(k) && prev.is_none_or(|p| k > p) {
            keep[i] = true;
            prev = Some(k);
        }
    }
    let mut assigned: Vec<(ElementId, String)> = Vec::new();
    let mut i = 0;
    while i < target.len() {
        if keep[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < target.len() && !keep[i] {
            i += 1;
        }
        let lo = (0..start).rev().find(|j| keep[*j]).map(|j| keys[j].as_str());
        let hi = (i < target.len()).then(|| keys[i].as_str());
        let run = &keys[start..i];
        let already_ok = run.iter().all(|k| zindex::is_valid(k))
            && run.windows(2).all(|w| w[0] < w[1])
            && lo.is_none_or(|lo| run[0].as_str() > lo)
            && hi.is_none_or(|hi| run[run.len() - 1].as_str() < hi);
        if already_ok {
            continue;
        }
        let new = zindex::n_between(lo, hi, i - start);
        for (j, k) in (start..i).zip(new) {
            if keys[j] != k {
                assigned.push((target[j], k));
            }
        }
    }
    assigned.into_iter().map(|(id, k)| set(doc, client, id, Field::Z(k))).collect()
}

/// Duplicate live elements (new ids, translated by `offset`, placed on top keeping
/// their relative order). Arrow bindings are remapped when both ends are duplicated,
/// otherwise cleared. Returns the new ids (in the order of `ids`) and the Create ops.
pub fn duplicate(
    doc: &mut Document,
    client: ClientId,
    ids: &[ElementId],
    offset: Point,
) -> (Vec<ElementId>, Vec<Op>) {
    let wanted: HashSet<ElementId> = ids.iter().copied().collect();
    let srcs: Vec<_> = doc.visible_sorted().into_iter().filter(|e| wanted.contains(&e.id)).cloned().collect();
    let map: HashMap<ElementId, ElementId> = srcs.iter().map(|e| (e.id, ElementId::new())).collect();
    let keys = zindex::n_between(doc.top_z(), None, srcs.len());
    let mut ops = Vec::with_capacity(srcs.len());
    for (e, z) in srcs.iter().zip(keys) {
        let mut fields = Vec::new();
        for f in e.fields() {
            let f = match f {
                Field::Transform(mut t) => {
                    t.x += offset.x;
                    t.y += offset.y;
                    Field::Transform(t)
                }
                Field::Waypoints(bends) => {
                    Field::Waypoints(bends.into_iter().map(|p| Point { x: p.x + offset.x, y: p.y + offset.y }).collect())
                }
                Field::Z(_) => Field::Z(z.clone()),
                Field::Anchors(mut a) => {
                    // A pin goes with its binding.
                    let copied = |s: Option<ElementId>| s.is_none_or(|s| map.contains_key(&s));
                    a.start = a.start.filter(|_| copied(e.bindings.start));
                    a.end = a.end.filter(|_| copied(e.bindings.end));
                    Field::Anchors(a)
                }
                Field::Bindings(mut b) => {
                    b.start = b.start.and_then(|s| map.get(&s).copied());
                    b.end = b.end.and_then(|s| map.get(&s).copied());
                    Field::Bindings(b)
                }
                Field::Deleted(_) | Field::Locked(_) => continue,
                other => other,
            };
            fields.push(f);
        }
        ops.push(create_with_id(doc, client, map[&e.id], e.kind, fields));
    }
    let new_ids = ids.iter().filter_map(|id| map.get(id).copied()).collect();
    (new_ids, ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Transform;

    fn setup(n: usize) -> (Document, Vec<ElementId>) {
        let mut d = Document::new();
        let mut ids = vec![];
        for i in 0..n {
            let op = create(&mut d, 1, ElementKind::Rectangle, vec![Field::Opacity(i as f32 / 10.0)]);
            ids.push(op.id());
            d.apply(&op);
        }
        (d, ids)
    }

    fn apply(d: &mut Document, ops: Vec<Op>) {
        for o in ops {
            d.apply(&o);
        }
    }

    fn ord(d: &Document) -> Vec<ElementId> {
        d.visible_sorted().iter().map(|e| e.id).collect()
    }

    #[test]
    fn create_places_on_top() {
        let (d, ids) = setup(3);
        assert_eq!(ord(&d), ids);
    }

    #[test]
    fn z_helpers() {
        let (mut d, ids) = setup(5);
        let ops = bring_to_front(&mut d, 1, &[ids[1]]);
        assert_eq!(ops.len(), 1);
        apply(&mut d, ops);
        assert_eq!(ord(&d), vec![ids[0], ids[2], ids[3], ids[4], ids[1]]);
        let ops = send_to_back(&mut d, 1, &[ids[4], ids[1]]);
        apply(&mut d, ops);
        assert_eq!(ord(&d), vec![ids[4], ids[1], ids[0], ids[2], ids[3]]);
        let ops = bring_forward(&mut d, 1, &[ids[4], ids[1]]);
        apply(&mut d, ops);
        assert_eq!(ord(&d), vec![ids[0], ids[4], ids[1], ids[2], ids[3]]);
        let ops = send_backward(&mut d, 1, &[ids[2]]);
        apply(&mut d, ops);
        assert_eq!(ord(&d), vec![ids[0], ids[4], ids[2], ids[1], ids[3]]);
        // no-op at the top
        assert!(bring_forward(&mut d, 1, &[ids[3]]).is_empty());
        assert!(bring_to_front(&mut d, 1, &[ids[3]]).is_empty());
    }

    #[test]
    fn reorder_fixes_duplicate_and_missing_keys() {
        let mut d = Document::new();
        let a = ElementId::new();
        let b = ElementId::new();
        let c = ElementId::new();
        for (id, z) in [(a, "V"), (b, "V"), (c, "")] {
            let st = d.next_stamp(2);
            d.apply(&Op::Create { id, kind: ElementKind::Ellipse, stamp: st, fields: vec![Field::Z(z.into())] });
        }
        let before = ord(&d);
        let ops = bring_to_front(&mut d, 1, &[before[0]]);
        apply(&mut d, ops);
        let after = ord(&d);
        assert_eq!(after, vec![before[1], before[2], before[0]]);
        let keys: Vec<_> = d.visible_sorted().iter().map(|e| e.z.clone()).collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]) && keys.iter().all(|k| zindex::is_valid(k)));
    }

    #[test]
    fn delete_restore() {
        let (mut d, ids) = setup(2);
        let ops = delete(&mut d, 1, &ids);
        assert_eq!(ops.len(), 2);
        apply(&mut d, ops);
        assert!(d.visible_sorted().is_empty());
        assert!(delete(&mut d, 1, &ids).is_empty());
        let ops = restore(&mut d, 1, &ids[..1]);
        apply(&mut d, ops);
        assert_eq!(ord(&d), vec![ids[0]]);
    }

    #[test]
    fn duplicate_offsets_and_remaps() {
        let mut d = Document::new();
        let r = create(&mut d, 1, ElementKind::Rectangle, vec![Field::Transform(Transform { x: 1.0, ..Default::default() })]);
        let rid = r.id();
        d.apply(&r);
        let other = create(&mut d, 1, ElementKind::Rectangle, vec![]);
        d.apply(&other);
        let bindings = crate::Bindings { start: Some(rid), end: Some(other.id()) };
        let a = create(&mut d, 1, ElementKind::Arrow, vec![Field::Bindings(bindings)]);
        let aid = a.id();
        d.apply(&a);
        let (new, ops) = duplicate(&mut d, 1, &[aid, rid], Point { x: 10.0, y: 5.0 });
        apply(&mut d, ops);
        assert_eq!(new.len(), 2);
        let na = d.get(new[0]).unwrap();
        let nr = d.get(new[1]).unwrap();
        assert_eq!(na.kind, ElementKind::Arrow);
        assert_eq!(na.bindings.start, Some(new[1]));
        assert_eq!(na.bindings.end, None);
        assert_eq!(nr.transform.x, 11.0);
        let o = ord(&d);
        // duplicates on top, preserving relative order (rect below arrow)
        assert_eq!(&o[3..], &[new[1], new[0]]);
    }

    use proptest::prelude::*;

    proptest! {
        #[test]
        fn z_ops_keep_keys_ordered(steps in proptest::collection::vec((0u8..4, any::<u16>()), 1..60)) {
            let (mut d, ids) = setup(8);
            for (kind, mask) in steps {
                let sel: Vec<ElementId> = ids.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, id)| *id).collect();
                let before = ord(&d);
                let ops = match kind {
                    0 => bring_forward(&mut d, 1, &sel),
                    1 => send_backward(&mut d, 1, &sel),
                    2 => bring_to_front(&mut d, 1, &sel),
                    _ => send_to_back(&mut d, 1, &sel),
                };
                // only selected elements get new keys when the existing keys are clean
                for op in &ops {
                    prop_assert!(sel.contains(&op.id()));
                }
                apply(&mut d, ops);
                let after = ord(&d);
                let keys: Vec<String> = d.visible_sorted().iter().map(|e| e.z.clone()).collect();
                prop_assert!(keys.windows(2).all(|w| w[0] < w[1]));
                prop_assert!(keys.iter().all(|k| zindex::is_valid(k)));
                let selected_in = |o: &Vec<ElementId>| o.iter().filter(|id| sel.contains(id)).copied().collect::<Vec<_>>();
                let unsel_in = |o: &Vec<ElementId>| o.iter().filter(|id| !sel.contains(id)).copied().collect::<Vec<_>>();
                // relative order within selected and within unselected is preserved
                prop_assert_eq!(selected_in(&before), selected_in(&after));
                prop_assert_eq!(unsel_in(&before), unsel_in(&after));
                if kind == 2 && !sel.is_empty() {
                    prop_assert_eq!(&after[after.len() - sel.len()..], &selected_in(&before)[..]);
                }
                if kind == 3 && !sel.is_empty() {
                    prop_assert_eq!(&after[..sel.len()], &selected_in(&before)[..]);
                }
            }
        }
    }
}
