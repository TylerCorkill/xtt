//! All local document writes go through [`Editor`]: it stamps ops, applies them
//! to the store optimistically, queues them for the network, and records the
//! inverse values for per-user undo/redo.
//!
//! Undo policy: an undo writes the recorded "before" value with a *fresh* stamp,
//! but only for fields whose current winning stamp is still ours. If another user
//! has written that field since, their edit wins and we leave it alone.

use crate::store::Store;
use std::collections::{HashMap, HashSet};
use xtt_doc::{ClientId, Element, ElementId, ElementKind, Field, FieldTag, Op, Stamp, Transform};

const HISTORY_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct FieldChange {
    pub id: ElementId,
    pub before: Field,
    pub after: Field,
    /// Stamp of our most recent write of `after`.
    pub stamp: Stamp,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub changes: Vec<FieldChange>,
    /// Per arrow the entry wrote: where each attached shape was when the arrow's `before`
    /// path held, and when its `after` path did.
    seen: Seen,
}

type Seen = HashMap<ElementId, Vec<(ElementId, Transform, Transform)>>;

/// The attached shapes of `arrow` and where they are now.
fn attached(store: &Store, arrow: &Element) -> impl Iterator<Item = (ElementId, Transform)> {
    [arrow.bindings.start, arrow.bindings.end]
        .into_iter()
        .flatten()
        .filter_map(|id| store.doc.get(id).map(|s| (id, s.transform)))
}

#[derive(Default)]
struct Tx {
    changes: Vec<FieldChange>,
    index: HashMap<(ElementId, FieldTag), usize>,
    created: HashSet<ElementId>,
    /// Attached shapes of each arrow written, as they were when it was first written.
    seen: HashMap<ElementId, Vec<(ElementId, Transform)>>,
    /// Where each hand-placed arrow is followed from.
    bases: HashMap<ElementId, Base>,
    /// Arrows whose path someone else wrote during this transaction: it is no longer part of
    /// its undo step.
    released: HashSet<ElementId>,
    /// Hand-placed arrows the gesture moves, resizes or rotates itself.
    carried: HashSet<ElementId>,
}

#[derive(Clone)]
struct Base {
    arrow: Element,
    shapes: Vec<(ElementId, Transform)>,
    /// The newest stamp on the path when the base was taken.
    stamp: Stamp,
}

impl Tx {
    /// Take `arrow`'s path out of the transaction, for good.
    fn release(&mut self, arrow: ElementId) {
        self.released.insert(arrow);
        self.changes.retain(|c| c.id != arrow || !is_path_tag(c.before.tag()));
        self.index = self.changes.iter().enumerate().map(|(i, c)| ((c.id, c.before.tag()), i)).collect();
    }

    fn into_entry(self) -> Entry {
        let seen = self
            .seen
            .into_iter()
            .map(|(arrow, shapes)| {
                let shapes = shapes.into_iter().map(|(id, t)| {
                    // A shape the transaction moved itself: its own record says where it was.
                    match self.index.get(&(id, FieldTag::Transform)).map(|&i| &self.changes[i]) {
                        Some(FieldChange { before: Field::Transform(b), after: Field::Transform(a), .. }) => (id, *b, *a),
                        _ => (id, t, t),
                    }
                });
                (arrow, shapes.collect())
            })
            .collect();
        Entry { changes: self.changes, seen }
    }
}

#[derive(Default)]
pub struct Editor {
    pub client: ClientId,
    /// Ops not yet handed to the network (drained by the app each frame).
    outbox: Vec<Op>,
    tx: Option<Tx>,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// Elements whose Transform/Points we wrote since the last `take_moved` (arrow bindings).
    moved: Vec<ElementId>,
    /// Arrows whose saved path an undo, redo or rollback has just put back, since the last
    /// `take_restored`. False: an attached shape isn't where it was for that path.
    restored: Vec<(ElementId, bool)>,
    /// For arrows that may have to follow after an undo, redo or rollback: where their
    /// attached shapes were when the path they have now held.
    held: HashMap<ElementId, Vec<(ElementId, Transform)>>,
    /// When set, writes are sent but not recorded (derived updates outside a transaction).
    silent: bool,
}

impl Editor {
    pub fn new(client: ClientId) -> Self {
        Self { client, ..Default::default() }
    }

    pub fn in_tx(&self) -> bool {
        self.tx.is_some()
    }

    /// Start a history transaction (a drag, a paste…). Nested begins are merged.
    pub fn begin(&mut self) {
        if self.tx.is_none() {
            self.tx = Some(Tx::default());
        }
    }

    /// Close the transaction and push it onto the undo stack (if it changed anything).
    pub fn commit(&mut self) {
        if let Some(tx) = self.tx.take()
            && !tx.changes.is_empty()
        {
            self.undo.push(tx.into_entry());
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    /// Close the transaction, putting back what it changed. As with undo, a field someone
    /// else has written since is left alone.
    pub fn rollback(&mut self, store: &mut Store) {
        if let Some(tx) = self.tx.take() {
            self.revert(store, &mut tx.into_entry(), true, true);
        }
    }

    /// Whether the open transaction has changed anything.
    pub fn tx_changed(&self) -> bool {
        self.tx.as_ref().is_some_and(|tx| !tx.changes.is_empty())
    }

    /// Whether the open transaction would leave everything as it found it.
    pub fn tx_is_noop(&self) -> bool {
        self.tx.as_ref().is_none_or(|tx| tx.changes.iter().all(|c| c.before == c.after))
    }

    /// The value `tag` of `id` had before the open transaction first wrote it. `None` when
    /// it hasn't, and for elements the transaction created.
    pub fn tx_before(&self, id: ElementId, tag: FieldTag) -> Option<&Field> {
        let tx = self.tx.as_ref()?;
        tx.index.get(&(id, tag)).map(|&i| &tx.changes[i].before).filter(|_| !tx.created.contains(&id))
    }

    /// Note that the open transaction changes `arrow`'s bends itself.
    pub(crate) fn carry(&mut self, arrow: ElementId) {
        if let Some(tx) = self.tx.as_mut() {
            tx.carried.insert(arrow);
        }
    }

    pub(crate) fn carried(&self, arrow: ElementId) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.carried.contains(&arrow))
    }

    /// The path a hand-placed `arrow` is to be followed from, and where its shapes were
    /// then: as the transaction began, or as someone else has left it since.
    pub(crate) fn follow_base(&mut self, store: &Store, arrow: &Element) -> (Element, Vec<(ElementId, Transform)>) {
        let now = || attached(store, arrow).collect::<Vec<_>>();
        let Some(tx) = self.tx.as_mut() else {
            let shapes = self.held.remove(&arrow.id).unwrap_or_else(now);
            return (arrow.clone(), shapes);
        };
        let id = arrow.id;
        let path = [FieldTag::Transform, FieldTag::Points, FieldTag::Waypoints];
        let stamps = || path.iter().filter_map(|&tag| arrow.stamps.get(tag));
        let newest = stamps().max().copied().unwrap_or_default();
        let known = tx.bases.get(&id).map(|b| b.stamp).or_else(|| {
            path[1..].iter().filter_map(|&tag| tx.index.get(&(id, tag))).map(|&i| tx.changes[i].stamp).max()
        });
        let theirs = known.is_some_and(|k| stamps().any(|s| s.client != self.client && *s > k));
        if theirs {
            tx.release(id);
            tx.bases.insert(id, Base { arrow: arrow.clone(), shapes: now(), stamp: newest });
        }
        let base = tx.bases.entry(id).or_insert_with(|| {
            let mut start = arrow.clone();
            for tag in path {
                match tx.index.get(&(id, tag)).map(|&i| &tx.changes[i].before) {
                    Some(Field::Transform(t)) => start.transform = *t,
                    Some(Field::Points(p)) => start.points.clone_from(p),
                    Some(Field::Waypoints(w)) => start.waypoints.clone_from(w),
                    _ => {}
                }
            }
            let shapes = now()
                .into_iter()
                .map(|(shape, t)| match tx.index.get(&(shape, FieldTag::Transform)).map(|&i| &tx.changes[i].before) {
                    Some(&Field::Transform(before)) => (shape, before),
                    _ => (shape, t),
                })
                .collect();
            Base { arrow: start, shapes, stamp: newest }
        });
        (base.arrow.clone(), base.shapes.clone())
    }

    /// Close the transaction without recording history (ops already sent stay sent).
    pub fn discard(&mut self) {
        self.tx = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn take_ops(&mut self) -> Vec<Op> {
        coalesce(std::mem::take(&mut self.outbox))
    }

    pub fn has_ops(&self) -> bool {
        !self.outbox.is_empty()
    }

    pub fn take_moved(&mut self) -> Vec<ElementId> {
        std::mem::take(&mut self.moved)
    }

    pub fn take_restored(&mut self) -> Vec<(ElementId, bool)> {
        std::mem::take(&mut self.restored)
    }

    /// Create an element. `Deleted(false)` is always written so undo can tombstone it.
    pub fn create(&mut self, store: &mut Store, id: ElementId, kind: ElementKind, mut fields: Vec<Field>) {
        if !fields.iter().any(|f| f.tag() == FieldTag::Deleted) {
            fields.push(Field::Deleted(false));
        }
        let op = xtt_doc::ops::create_with_id(&mut store.doc, self.client, id, kind, fields);
        let stamp = op.stamp();
        store.apply(&op);
        self.outbox.push(op);
        self.moved.push(id);
        let auto = self.tx.is_none();
        self.begin();
        let tx = self.tx.as_mut().expect("tx");
        tx.created.insert(id);
        let key = (id, FieldTag::Deleted);
        tx.index.insert(key, tx.changes.len());
        tx.changes.push(FieldChange { id, before: Field::Deleted(true), after: Field::Deleted(false), stamp });
        if auto {
            self.commit();
        }
    }

    /// Run `f` with history recording suppressed unless a transaction is open
    /// (derived writes like arrow re-routing after an undo must not clear redo).
    pub fn derived<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let prev = self.silent;
        self.silent = self.tx.is_none();
        let r = f(self);
        self.silent = prev;
        r
    }

    /// Set one field (skipped when the value is unchanged).
    pub fn set(&mut self, store: &mut Store, id: ElementId, field: Field) {
        self.write(store, id, field, false);
    }

    /// Set one field even when its value is unchanged, so that fields which only make sense
    /// together (an arrow's Transform and Points) win or lose together.
    pub fn set_forced(&mut self, store: &mut Store, id: ElementId, field: Field) {
        self.write(store, id, field, true);
    }

    fn write(&mut self, store: &mut Store, id: ElementId, field: Field, force: bool) {
        // Placeholders (orphan Sets awaiting their Create) are not ours to edit.
        let Some(el) = store.doc.get(id).filter(|e| !e.is_placeholder()) else { return };
        let tag = field.tag();
        if !force && field_equals(el, &field) {
            return;
        }
        // Only copy values (a path's whole point array) when history actually needs them.
        let released = is_path_tag(tag) && self.tx.as_ref().is_some_and(|tx| tx.released.contains(&id));
        let record = !self.silent && !released;
        let auto = record && self.tx.is_none();
        if record {
            self.begin();
        }
        if record && el.kind == ElementKind::Arrow && let Some(tx) = self.tx.as_mut() {
            let seen = tx.seen.entry(id).or_insert_with(|| attached(store, el).collect());
            // A shape the arrow is attached to anew: note where it is too, for redo.
            if let Field::Bindings(b) = &field {
                for shape in [b.start, b.end].into_iter().flatten() {
                    if let Some(s) = store.doc.get(shape).filter(|_| !seen.iter().any(|t| t.0 == shape)) {
                        seen.push((shape, s.transform));
                    }
                }
            }
            // Someone else wrote this arrow since we did: theirs is what to put back now.
            if let Some(&i) = tx.index.get(&(id, tag))
                && el.stamps.get(tag).is_some_and(|s| s.client != self.client && *s > tx.changes[i].stamp)
            {
                tx.changes[i].before = el.get(tag);
            }
        }
        let need_before = record
            && self.tx.as_ref().is_some_and(|tx| {
                !(tx.created.contains(&id) && tag != FieldTag::Deleted) && !tx.index.contains_key(&(id, tag))
            });
        let need_after = record && !self.tx.as_ref().is_some_and(|tx| tx.created.contains(&id) && tag != FieldTag::Deleted);
        let before = need_before.then(|| el.get(tag));
        let after = need_after.then(|| field.clone());
        let op = xtt_doc::ops::set(&mut store.doc, self.client, id, field);
        let stamp = op.stamp();
        store.apply(&op);
        self.outbox.push(op);
        if is_path_tag(tag) || tag == FieldTag::Deleted {
            self.moved.push(id);
        }
        if !record {
            return;
        }
        let tx = self.tx.as_mut().expect("tx");
        if let Some(after) = after {
            if let Some(&i) = tx.index.get(&(id, tag)) {
                tx.changes[i].after = after;
                tx.changes[i].stamp = stamp;
            } else if let Some(before) = before {
                tx.index.insert((id, tag), tx.changes.len());
                tx.changes.push(FieldChange { id, before, after, stamp });
            }
        }
        if auto {
            self.commit();
        }
    }

    /// Apply ops made by the `xtt_doc::ops` builders (already stamped from `store.doc`),
    /// recording inverses exactly like `create`/`set`.
    pub fn apply_ops(&mut self, store: &mut Store, ops: Vec<Op>) {
        let auto = self.tx.is_none();
        self.begin();
        for op in ops {
            match op {
                Op::Create { id, kind, fields, .. } => self.create(store, id, kind, fields),
                Op::Set { id, field, .. } => self.set(store, id, field),
            }
        }
        if auto {
            self.commit();
        }
    }

    /// Undo our most recent action. Returns the ids touched (empty = nothing to undo).
    pub fn undo(&mut self, store: &mut Store) -> Vec<ElementId> {
        self.step(store, true)
    }

    pub fn redo(&mut self, store: &mut Store) -> Vec<ElementId> {
        self.step(store, false)
    }

    fn step(&mut self, store: &mut Store, undo: bool) -> Vec<ElementId> {
        if self.tx.is_some() {
            return Vec::new();
        }
        loop {
            let entry = if undo { self.undo.pop() } else { self.redo.pop() };
            let Some(mut entry) = entry else { return Vec::new() };
            let (mut applied, touched) = self.revert(store, &mut entry, undo, false);
            if applied.is_empty() {
                continue; // fully superseded by others' edits; try the next entry
            }
            let seen = entry.seen;
            if undo {
                applied.reverse();
                self.redo.push(Entry { changes: applied, seen });
            } else {
                self.undo.push(Entry { changes: applied, seen });
            }
            return touched;
        }
    }

    /// Write the `before` (or `after`) values of `entry`, leaving alone what others have
    /// written since. Returns what was written and the ids touched. When `cancelling` a
    /// gesture, a path someone else wrote during it stays as they left it; an undo instead
    /// lets such an arrow follow its shapes.
    fn revert(
        &mut self,
        store: &mut Store,
        entry: &mut Entry,
        undo: bool,
        cancelling: bool,
    ) -> (Vec<FieldChange>, Vec<ElementId>) {
        let mut applied = Vec::new();
        let mut touched = Vec::new();
        // Elements whose path came back, and those where part of it was someone else's.
        let mut paths = HashSet::new();
        let mut partial = HashSet::new();
        // Arrows following a shape about to be put back start from where it is now.
        self.held.clear();
        for ch in &entry.changes {
            if ch.before.tag() == FieldTag::Transform {
                for id in store.arrows_bound_to(ch.id) {
                    if let Some(arrow) = store.doc.get(id) {
                        self.held.entry(id).or_insert_with(|| attached(store, arrow).collect());
                    }
                }
            }
        }
        for group in write_groups(store, entry, undo) {
            // Elements can vanish under us (snapshot resync after a Nack rolled back
            // their Create, or a placeholder never materialised): skip those changes.
            let id = entry.changes[group[0]].id;
            let Some(el) = store.doc.get(id).filter(|e| !e.is_placeholder()) else { continue };
            // Never clobber a newer write by someone else.
            let superseded = group.iter().any(|&i| {
                let ch = &entry.changes[i];
                el.stamps.get(ch.before.tag()).is_some_and(|cur| cur.client != self.client && *cur > ch.stamp)
            });
            if superseded {
                if is_path_tag(entry.changes[group[0]].before.tag()) {
                    partial.insert(id);
                }
                continue;
            }
            for i in group {
                let ch = &entry.changes[i];
                let tag = ch.before.tag();
                let value = if undo { ch.before.clone() } else { ch.after.clone() };
                if is_path_tag(tag) || value == Field::Deleted(false) {
                    paths.insert(id);
                }
                let op = xtt_doc::ops::set(&mut store.doc, self.client, id, value);
                let stamp = op.stamp();
                store.apply(&op);
                self.outbox.push(op);
                if is_path_tag(tag) || tag == FieldTag::Deleted {
                    self.moved.push(id);
                }
                if !touched.contains(&id) {
                    touched.push(id);
                }
                applied.push(FieldChange { stamp, ..ch.clone() });
            }
        }
        if cancelling {
            let bent = |id: ElementId| store.doc.get(id).is_some_and(|e| !e.waypoints.is_empty());
            self.restored.extend(partial.iter().map(|&id| (id, !bent(id))));
        }
        for &id in &touched {
            let Some(arrow) = store.doc.get(id).filter(|e| e.kind == ElementKind::Arrow) else { continue };
            // An arrow the entry only created or deleted: note where its shapes are now.
            let seen = entry.seen.entry(id).or_insert_with(|| attached(store, arrow).map(|(s, t)| (s, t, t)).collect());
            if !arrow.is_live() || !paths.contains(&id) || partial.contains(&id) {
                continue;
            }
            let unmoved = attached(store, arrow).all(|(shape, now)| {
                let then = seen.iter().find(|s| s.0 == shape);
                then.is_none_or(|&(_, before, after)| now == if undo { before } else { after })
                    || store.doc.get_live(shape).is_none()
            });
            self.held.insert(id, seen.iter().map(|&(s, before, after)| (s, if undo { before } else { after })).collect());
            self.restored.push((id, unmoved));
        }
        (applied, touched)
    }
}

/// The fields that make up a path.
fn is_path_tag(tag: FieldTag) -> bool {
    matches!(tag, FieldTag::Transform | FieldTag::Points | FieldTag::Waypoints)
}

/// The changes of `entry` in the order to write them back (backwards for an undo), as groups
/// that are written together or not at all. An arrow's path fields are one group, in the
/// order every path write uses: two people's stamps then compare the same way for each field.
fn write_groups(store: &Store, entry: &Entry, undo: bool) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::with_capacity(entry.changes.len());
    let mut arrows: HashMap<ElementId, usize> = HashMap::new();
    for n in 0..entry.changes.len() {
        let i = if undo { entry.changes.len() - 1 - n } else { n };
        let ch = &entry.changes[i];
        let arrow = is_path_tag(ch.before.tag())
            && store.doc.get(ch.id).is_some_and(|e| e.kind == ElementKind::Arrow);
        match arrows.get(&ch.id) {
            Some(&g) if arrow => groups[g].push(i),
            _ => {
                if arrow {
                    arrows.insert(ch.id, groups.len());
                }
                groups.push(vec![i]);
            }
        }
    }
    for &g in arrows.values() {
        groups[g].sort_by_key(|&i| match entry.changes[i].before.tag() {
            FieldTag::Transform => 0,
            FieldTag::Points => 1,
            _ => 2,
        });
    }
    groups
}

/// `el`'s current value of `field`'s tag equals `field`, without copying the current value.
fn field_equals(el: &xtt_doc::Element, field: &Field) -> bool {
    match field {
        Field::Points(p) => el.points == *p,
        Field::Text(t) => el.text == *t,
        Field::Z(z) => el.z == *z,
        f => el.get(f.tag()) == *f,
    }
}

/// Drop `Set` ops that are superseded by a later `Set` of the same (element, field)
/// in the same batch. Safe under LWW because the later op carries a higher stamp.
pub fn coalesce(ops: Vec<Op>) -> Vec<Op> {
    if ops.len() < 2 {
        return ops;
    }
    let mut seen: HashSet<(ElementId, FieldTag)> = HashSet::new();
    let mut keep = vec![true; ops.len()];
    for (i, op) in ops.iter().enumerate().rev() {
        if let Op::Set { id, field, .. } = op
            && !seen.insert((*id, field.tag()))
        {
            keep[i] = false;
        }
    }
    ops.into_iter().zip(keep).filter(|(_, k)| *k).map(|(o, _)| o).collect()
}
