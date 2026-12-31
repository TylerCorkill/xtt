//! Shapes whose text fills cells, one line each: arrays, stacks, matrices, registers, memory
//! and hash tables. The board, PNG export and thumbnails all lay them out here. Positions
//! come from the text and the box alone, never from font metrics.

use super::geometry::{Path, Rect, Stretch};
use super::letters::{self, Lettering};
use super::{ShapeDef, of};
use crate::{Element, Point};
use std::borrow::Cow;

/// The most cells (or rows) a shape shows; enough for a 32-bit register.
pub const MAX_CELLS: usize = 32;
/// The most columns a matrix shows.
pub const MAX_COLUMNS: usize = 16;
/// The most entries a hash table's chain shows.
pub const MAX_CHAIN: usize = 4;
/// What the last cell shows when there is more than fits.
const MORE: &str = "…";

/// The largest a value is drawn, as a share of its cell's height.
const VALUE_SHARE: f32 = 0.7;

/// Where a shape's cells are and how its lines fill them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells {
    /// What the cells fill, in the entry's coordinates. The text box is centred on it.
    pub area: Rect,
    pub rule: CellRule,
}

/// How lines of text become cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CellRule {
    /// Equal cells side by side, the first line on the left. With `boxes` each is a box of
    /// its own, else dividers split the area. `index`: the baseline and font size of the
    /// numbers under the cells.
    Across { boxes: bool, index: Option<(f32, f32)> },
    /// Equal cells stacked, the first line on top.
    Down { boxes: bool },
    /// A row per line, values separated by spaces or tabs.
    Matrix,
    /// A row per line: its first word in the column left of `split` (an x in the entry), the
    /// rest right of it.
    Memory { split: f32 },
    /// A bucket per line, chain entries separated by spaces. The bucket column ends at
    /// `bucket`, and entries start at `from`: both x in the entry.
    HashTable { bucket: f32, from: f32 },
}

/// One cell's value, in the unturned box.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell<'a> {
    pub rect: Rect,
    pub text: Cow<'a, str>,
}

/// What a shape's text adds to its drawing, in the unturned box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellLayout<'a> {
    /// Filled and stroked like the outline, and clicked like it, but not attached to.
    pub boxes: Vec<Path>,
    pub lines: Vec<Path>,
    /// Filled in the stroke colour.
    pub details: Vec<Path>,
    pub letters: Vec<Lettering>,
    pub cells: Vec<Cell<'a>>,
}

fn open(points: &[(f32, f32)]) -> Path {
    Path { points: points.iter().map(|&(x, y)| Point { x, y }).collect(), closed: false }
}

fn closed(r: Rect) -> Path {
    let (x1, y1) = (r.x + r.w, r.y + r.h);
    let mut p = open(&[(r.x, r.y), (x1, r.y), (x1, y1), (r.x, y1)]);
    p.closed = true;
    p
}

/// The lines of `text`, at most [`MAX_CELLS`]; whether the last one stands for more.
fn rows(text: &str) -> (Vec<&str>, bool) {
    let mut lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).take(MAX_CELLS + 1).collect();
    let more = lines.len() > MAX_CELLS;
    lines.truncate(MAX_CELLS);
    (lines, more)
}

impl ShapeDef {
    /// The cells of `text` in the box `bx`. `None` for an entry without cells or a box that
    /// isn't finite.
    pub fn cell_layout<'a>(&self, bx: Rect, text: &'a str) -> Option<CellLayout<'a>> {
        let cells = self.cells?;
        let s = self.stretch(bx)?;
        let a = cells.area;
        let o = s.point(a.x, a.y);
        let area = Rect { x: o.x, y: o.y, w: s.x.length(a.x, a.w), h: s.y.length(a.y, a.h) };
        // Letters and dots keep their proportions: the smaller of the two resize factors.
        let k = self.scale(bx);
        let (lines, more) = rows(text);
        let n = lines.len();
        let mut out = CellLayout::default();
        let value = |i: usize, line: &'a str| -> Cow<'a, str> {
            if more && i + 1 == MAX_CELLS { MORE.into() } else { line.into() }
        };
        match cells.rule {
            CellRule::Across { boxes, index } => {
                let w = area.w / n as f32;
                for (i, line) in lines.iter().enumerate() {
                    let rect = Rect { x: area.x + w * i as f32, w, ..area };
                    if boxes {
                        out.boxes.push(closed(rect));
                    } else if i > 0 {
                        out.lines.push(open(&[(rect.x, area.y), (rect.x, area.y + area.h)]));
                    }
                    out.cells.push(Cell { rect, text: value(i, line) });
                }
                if let Some(index) = index {
                    out.letters = indexes(s, k, index, &out.cells);
                }
            }
            CellRule::Down { boxes } => {
                let h = area.h / n as f32;
                for (i, line) in lines.iter().enumerate() {
                    let rect = Rect { y: area.y + h * i as f32, h, ..area };
                    if boxes {
                        out.boxes.push(closed(rect));
                    } else if i > 0 {
                        out.lines.push(open(&[(area.x, rect.y), (area.x + area.w, rect.y)]));
                    }
                    out.cells.push(Cell { rect, text: value(i, line) });
                }
            }
            CellRule::Matrix => {
                let h = area.h / n as f32;
                let count = |l: &&str| l.split_whitespace().take(MAX_COLUMNS).count();
                let columns = lines.iter().map(count).max().unwrap_or(0).max(1);
                let w = area.w / columns as f32;
                for (i, line) in lines.iter().enumerate() {
                    let y = area.y + h * i as f32;
                    if more && i + 1 == MAX_CELLS {
                        out.cells.push(Cell { rect: Rect { y, h, ..area }, text: MORE.into() });
                        break;
                    }
                    let mut words = line.split_whitespace();
                    for (j, word) in words.by_ref().take(columns).enumerate() {
                        let cut = j + 1 == MAX_COLUMNS && line.split_whitespace().nth(MAX_COLUMNS).is_some();
                        let rect = Rect { x: area.x + w * j as f32, y, w, h };
                        out.cells.push(Cell { rect, text: if cut { MORE.into() } else { word.into() } });
                    }
                }
            }
            CellRule::Memory { split } => {
                let h = area.h / n as f32;
                let at = s.x.at(split);
                for (i, line) in lines.iter().enumerate() {
                    let y = area.y + h * i as f32;
                    if i > 0 {
                        out.lines.push(open(&[(area.x, y), (area.x + area.w, y)]));
                    }
                    if more && i + 1 == MAX_CELLS {
                        out.cells.push(Cell { rect: Rect { y, h, ..area }, text: MORE.into() });
                        continue;
                    }
                    let line = line.trim();
                    let (address, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                    let left = Rect { x: area.x, y, w: at - area.x, h };
                    let right = Rect { x: at, y, w: area.x + area.w - at, h };
                    for (rect, text) in [(left, address), (right, rest.trim_start())] {
                        if !text.is_empty() {
                            out.cells.push(Cell { rect, text: text.into() });
                        }
                    }
                }
            }
            CellRule::HashTable { bucket, from } => {
                hash_table(&mut out, s, k, area, (bucket, from), &lines, more);
            }
        }
        Some(out)
    }

    /// The smaller of the two factors `bx` scales the entry by.
    pub(super) fn scale(&self, bx: Rect) -> f32 {
        (bx.w.abs() / self.width).min(bx.h.abs() / self.height)
    }
}

/// The numbers under an array's cells, muted: none when the widest doesn't fit its cell with
/// 2 units to spare.
fn indexes(s: Stretch, k: f32, (baseline, size): (f32, f32), cells: &[Cell<'_>]) -> Vec<Lettering> {
    let Some(last) = cells.len().checked_sub(1) else { return Vec::new() };
    let widest = letters::width(&last.to_string(), size) * k;
    if cells.iter().any(|c| widest + 2.0 > c.rect.w) {
        return Vec::new();
    }
    let y = s.point(0.0, letters::middle(baseline, size)).y;
    let at = |(i, c): (usize, &Cell<'_>)| {
        letters::draw(&i.to_string(), (c.rect.x + c.rect.w / 2.0, y), size, k, true, 0.05)
    };
    cells.iter().enumerate().map(at).collect()
}

/// The buckets, and for each line with entries a dot, an arrow and a chain of boxes.
fn hash_table<'a>(
    out: &mut CellLayout<'a>,
    s: Stretch,
    k: f32,
    area: Rect,
    (bucket, from): (f32, f32),
    lines: &[&'a str],
    more: bool,
) {
    let row = area.h / lines.len() as f32;
    let entries: Vec<Vec<&str>> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if more && i + 1 == MAX_CELLS {
                return vec![MORE];
            }
            let mut words: Vec<&str> = l.split_whitespace().take(MAX_CHAIN + 1).collect();
            if words.len() > MAX_CHAIN {
                words.truncate(MAX_CHAIN);
                words[MAX_CHAIN - 1] = MORE;
            }
            words
        })
        .collect();
    // Every entry of the table is as wide as those of its longest chain.
    let chain = entries.iter().map(Vec::len).max().unwrap_or(0).max(1) as f32;
    let (split, start) = (s.x.at(bucket), s.x.at(from));
    let (sx, right) = (s.x.length(from, 1.0), area.x + area.w);
    let gap = 12.0 * sx;
    let w = ((right - start - gap * (chain - 1.0)) / chain).min(40.0 * sx).max(0.0);
    let h = (row * 0.8).min(20.0);
    let dot = (3.0 * k).min(row * 0.35);
    let head = k.min(row / 20.0);
    for (i, words) in entries.iter().enumerate() {
        let top = area.y + row * i as f32;
        if i > 0 {
            out.lines.push(open(&[(area.x, top), (split, top)]));
        }
        if words.is_empty() {
            continue;
        }
        let y = top + row / 2.0;
        let cx = area.x + (split - area.x) / 2.0;
        let ring = (0..16).map(|j| {
            let (sin, cos) = (j as f32 / 16.0 * std::f32::consts::TAU).sin_cos();
            Point { x: cx + dot * cos, y: y + dot * sin }
        });
        out.details.push(Path { points: ring.collect(), closed: true });
        let tip = start - sx;
        out.lines.push(open(&[(cx, y), (tip, y)]));
        out.lines.push(open(&[(tip - 4.3 * head, y - 3.6 * head), (tip, y), (tip - 4.3 * head, y + 3.6 * head)]));
        for (j, &word) in words.iter().enumerate() {
            let rect = Rect { x: start + (w + gap) * j as f32, y: y - h / 2.0, w, h };
            if j > 0 {
                out.lines.push(open(&[(rect.x - gap, y), (rect.x, y)]));
            }
            out.boxes.push(closed(rect));
            out.cells.push(Cell { rect, text: word.into() });
        }
    }
}

/// A cell's value as drawn: upright, centred in `clip` and cut off at its edges.
#[derive(Clone, Debug, PartialEq)]
pub struct CellValue<'a> {
    pub text: Cow<'a, str>,
    /// World box, never turned.
    pub clip: Rect,
    pub font_size: f32,
}

/// The values of `el`'s cells that have one. Each stays upright on its turned cell; nearer a
/// quarter turn than not, the cell's width and height swap.
pub fn cell_values(el: &Element) -> Vec<CellValue<'_>> {
    let Some(def) = of(el) else { return Vec::new() };
    let Some(layout) = def.cell_layout(Rect::from(&el.transform), &el.text) else { return Vec::new() };
    let (rotation, centre) = (el.transform.rotation, el.center());
    let (sin, cos) = rotation.sin_cos();
    let quarter = sin.abs() > cos.abs();
    let upright = |c: Cell<'_>| -> Option<Rect> {
        let r = c.rect;
        let mid = crate::geom::rotate(Point { x: r.x + r.w / 2.0, y: r.y + r.h / 2.0 }, centre, rotation);
        let (w, h) = if quarter { (r.h, r.w) } else { (r.w, r.h) };
        let clip = Rect { x: mid.x - w / 2.0, y: mid.y - h / 2.0, w, h };
        [clip.x, clip.y, w, h].iter().all(|v| v.is_finite()).then_some(clip)
    };
    layout
        .cells
        .into_iter()
        .filter(|c| !c.text.trim().is_empty())
        .filter_map(|c| {
            let text = c.text.clone();
            let clip = upright(c)?;
            let font_size = el.font_size.min(clip.h * VALUE_SHARE);
            (font_size > 0.0).then_some(CellValue { text, clip, font_size })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ElementId, ElementKind, Transform};

    /// A shape of its default size with its top left at (100, 200).
    fn el(id: &str, text: &str) -> Element {
        let def = crate::shapes::get(id).unwrap();
        let mut e = Element::new(ElementId::new(), ElementKind::Shape);
        e.shape = id.into();
        e.transform = Transform { x: 100.0, y: 200.0, w: def.width, h: def.height, rotation: 0.0 };
        e.text = text.into();
        e.font_size = def.starting_size;
        e
    }

    fn layout(e: &Element) -> CellLayout<'_> {
        of(e).unwrap().cell_layout(Rect::from(&e.transform), &e.text).unwrap()
    }

    fn texts(e: &Element) -> Vec<String> {
        layout(e).cells.iter().map(|c| c.text.to_string()).collect()
    }

    fn lines(n: usize) -> String {
        (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn an_array_has_a_cell_a_line_with_dividers_and_indexes() {
        for (text, n) in
            [("", 1), ("7", 1), ("7\n3\n9\n1\n4", 5), ("1\n\n3", 3), ("1\n2\n", 3), ("\n\n", 3), ("7, 3, 9", 1)]
        {
            let e = el("th.array", text);
            let l = layout(&e);
            assert_eq!((l.cells.len(), l.lines.len(), l.letters.len()), (n, n - 1, n), "{text:?}");
            let w = 160.0 / n as f32;
            for (i, c) in l.cells.iter().enumerate() {
                assert_eq!(c.rect, Rect { x: 100.0 + w * i as f32, y: 200.0, w, h: 40.0 }, "{text:?}");
            }
            assert!(l.letters.iter().all(|l| l.muted));
        }
        assert_eq!(texts(&el("th.array", " a \nb")), [" a ", "b"]);
        // Blank cells show nothing.
        assert!(cell_values(&el("th.array", "\n\n")).is_empty());
        assert_eq!(cell_values(&el("th.array", "1\n\n3")).len(), 2);
    }

    #[test]
    fn past_32_cells_the_last_shows_that_there_is_more() {
        let full = el("th.array", &lines(32));
        assert_eq!((texts(&full).len(), texts(&full)[31].clone()), (32, "31".into()));
        let over = el("th.array", &lines(33));
        assert_eq!((texts(&over).len(), texts(&over)[30].clone(), texts(&over)[31].clone()), (32, "30".into(), "…".into()));
    }

    #[test]
    fn a_value_is_cut_at_its_cell_and_drawn_no_larger_than_70_percent_of_it() {
        let mut e = el("th.array", "a very long value indeed\nb");
        e.font_size = 100.0;
        let v = cell_values(&e);
        assert_eq!(v[0].clip, Rect { x: 100.0, y: 200.0, w: 80.0, h: 40.0 });
        assert_eq!(v[1].clip, Rect { x: 180.0, y: 200.0, w: 80.0, h: 40.0 });
        assert!((v[0].font_size - 28.0).abs() < 1e-3);
        e.font_size = 14.0;
        assert_eq!(cell_values(&e)[0].font_size, 14.0);
    }

    #[test]
    fn a_turned_shapes_values_stay_upright_on_their_turned_cells() {
        let mut e = el("th.array", "a\nb");
        e.transform.rotation = std::f32::consts::FRAC_PI_2;
        let v = cell_values(&e);
        // About the centre (180, 230), the cells now run downwards: width and height swap.
        let want = [(170.0, 150.0), (170.0, 230.0)];
        for (v, (x, y)) in v.iter().zip(want) {
            let r = v.clip;
            assert!((r.x - x).abs() < 1e-2 && (r.y - y).abs() < 1e-2 && (r.w, r.h) == (40.0, 80.0), "{r:?}");
        }
        e.transform.rotation = std::f32::consts::FRAC_PI_6;
        let r = cell_values(&e)[0].clip;
        let mid = crate::geom::rotate(Point { x: 140.0, y: 220.0 }, e.center(), std::f32::consts::FRAC_PI_6);
        assert_eq!((r.w, r.h), (80.0, 40.0));
        assert!((r.x + 40.0 - mid.x).abs() < 1e-3 && (r.y + 20.0 - mid.y).abs() < 1e-3);
    }

    #[test]
    fn indexes_hide_when_the_widest_does_not_fit_with_2_to_spare() {
        // Twelve cells: the widest index is "11".
        let mut e = el("th.array", &lines(12));
        let need = 12.0 * (letters::width("11", 11.0) + 2.0);
        for (w, shown) in [(need + 0.5, 12), (need - 0.5, 0)] {
            e.transform.w = w;
            e.transform.h = 60.0 * (w / 160.0).max(1.0);
            let k = of(&e).unwrap().scale(Rect::from(&e.transform));
            let need = 12.0 * (letters::width("11", 11.0) * k + 2.0);
            assert_eq!(layout(&e).letters.len(), if w >= need { 12 } else { shown }, "{w}");
        }
        e.transform.w = 20.0;
        assert!(layout(&e).letters.is_empty());
    }

    #[test]
    fn stack_queue_register_and_memory_layout_follow_the_line_count() {
        for id in ["th.stack", "th.queue", "hw.register", "th.memory-layout"] {
            let def = crate::shapes::get(id).unwrap();
            let start = def.starting_text;
            let n = start.split('\n').count();
            let fewer = start.rsplit_once('\n').unwrap().0;
            for (text, n) in [
                (start.to_string(), n),
                (format!("{start}\nx"), n + 1),
                (fewer.to_string(), n - 1),
                (String::new(), 1),
                (format!("{start}\n\n"), n + 2),
                (lines(40), 32),
            ] {
                let e = el(id, &text);
                let l = layout(&e);
                assert_eq!(l.cells.len(), n, "{id} {text:?}");
                let boxes = if matches!(id, "th.stack" | "th.queue") { n } else { 0 };
                assert_eq!(l.boxes.len(), boxes, "{id}");
                // Equal cells filling the area, across or down, in order.
                let area = def.cells.unwrap().area;
                let across = matches!(id, "th.queue" | "hw.register");
                for (i, c) in l.cells.iter().enumerate() {
                    let (w, h) = if across { (area.w / n as f32, area.h) } else { (area.w, area.h / n as f32) };
                    let (dx, dy) = if across { (w * i as f32, 0.0) } else { (0.0, h * i as f32) };
                    let want = [100.0 + area.x + dx, 200.0 + area.y + dy, w, h];
                    let got = [c.rect.x, c.rect.y, c.rect.w, c.rect.h];
                    assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3), "{id} {got:?} {want:?}");
                }
            }
        }
        // Line 1 is the stack's top.
        assert_eq!(texts(&el("th.stack", "read\nparse\nmain")), ["read", "parse", "main"]);
        // The mock's boxes.
        let stack = el("th.stack", "a\nb\nc");
        assert_eq!(layout(&stack).cells[0].rect, Rect { x: 108.0, y: 230.0, w: 68.0, h: 22.0 });
    }

    #[test]
    fn a_memory_line_is_an_address_and_the_rest() {
        let e = el("hw.memory", "00 7F 45  4C\n04\n\n  08   01 ");
        let l = layout(&e);
        assert_eq!(texts(&e), ["00", "7F 45  4C", "04", "08", "01"]);
        assert_eq!(l.lines.len(), 3);
        assert_eq!(l.cells[0].rect, Rect { x: 100.0, y: 200.0, w: 34.0, h: 25.0 });
        assert_eq!(l.cells[1].rect, Rect { x: 134.0, y: 200.0, w: 78.0, h: 25.0 });
        for text in ["", "\n\n\n"] {
            assert!(texts(&el("hw.memory", text)).is_empty(), "{text:?}");
        }
        let starting = crate::shapes::get("hw.memory").unwrap().starting_text;
        assert_eq!(layout(&el("hw.memory", starting)).lines.len(), 4);
        assert_eq!(layout(&el("hw.memory", &format!("{starting}\n14"))).lines.len(), 5);
        assert_eq!(layout(&el("hw.memory", &format!("{starting}\n\n"))).lines.len(), 6);
        let over = el("hw.memory", &lines(33));
        assert_eq!((texts(&over).len(), texts(&over)[31].clone()), (32, "…".into()));
    }

    #[test]
    fn a_matrix_has_as_many_columns_as_its_longest_row() {
        let e = el("th.matrix", "1 0 0\n0 1 0\n0 0 1");
        let l = layout(&e);
        assert_eq!(l.cells.len(), 9);
        assert_eq!(l.cells[4].rect, Rect { x: 138.0, y: 232.0, w: 28.0, h: 26.0 });
        // Shorter rows end in blank cells; spaces and tabs separate.
        let e = el("th.matrix", "1\n1 \t  2\t3 4\n");
        let l = layout(&e);
        assert_eq!(texts(&e), ["1", "1", "2", "3", "4"]);
        assert_eq!(l.cells[0].rect, Rect { x: 110.0, y: 206.0, w: 21.0, h: 26.0 });
        assert!(texts(&el("th.matrix", "")).is_empty());
        let wide = el("th.matrix", &format!("{}\n1", ["7"; 17].join(" ")));
        assert_eq!(texts(&wide).len(), 17);
        assert_eq!(texts(&wide)[15], "…");
        assert!((layout(&wide).cells[0].rect.w - 84.0 / 16.0).abs() < 1e-3);
        let tall = el("th.matrix", &["1"; 33].join("\n"));
        assert_eq!((texts(&tall).len(), texts(&tall)[31].clone()), (32, "…".into()));
    }

    #[test]
    fn a_hash_table_has_a_bucket_a_line_and_a_chain_of_entries() {
        let e = el("th.hash-table", "ada\n\nbob eve\n");
        let l = layout(&e);
        assert_eq!((l.details.len(), l.boxes.len()), (2, 3));
        assert_eq!(texts(&e), ["ada", "bob", "eve"]);
        // The mock's: 40 x 20 entries at 60 and 112.
        assert_eq!(l.cells[0].rect, Rect { x: 160.0, y: 202.5, w: 40.0, h: 20.0 });
        assert_eq!(l.cells[2].rect, Rect { x: 212.0, y: 252.5, w: 40.0, h: 20.0 });
        for (n, drawn, w) in [(1, 1, 40.0), (2, 2, 40.0), (3, 3, 68.0 / 3.0), (4, 4, 14.0), (5, 4, 14.0)] {
            let chain = ["k"; 5][..n].join(" ");
            let e = el("th.hash-table", &format!("{chain}\nz"));
            let l = layout(&e);
            assert_eq!(l.boxes.len(), drawn + 1, "{n}");
            assert!(l.cells.iter().all(|c| (c.rect.w - w).abs() < 1e-3 && c.rect.x + c.rect.w <= 252.001), "{n}");
            assert_eq!(texts(&e)[drawn - 1], if n > 4 { "…" } else { "k" }, "{n}");
        }
        for (text, buckets) in [("", 1), ("a\nb\nc", 3), ("a\nb\nc\nd\ne", 5), ("a\n\n\n", 4)] {
            let e = el("th.hash-table", text);
            let filled = text.split('\n').filter(|l| !l.is_empty()).count();
            let l = layout(&e);
            assert_eq!(l.details.len(), filled, "{text:?}");
            let dividers = l.lines.iter().filter(|p| p.points[0].x == 100.0 && p.points[1].x == 136.0).count();
            assert_eq!(dividers, buckets - 1, "{text:?}");
        }
        // An entry is 80% of a small bucket.
        let e = el("th.hash-table", &lines(10));
        assert!((layout(&e).cells[0].rect.h - 8.0).abs() < 1e-3);
        let over = el("th.hash-table", &lines(33));
        assert_eq!((layout(&over).boxes.len(), texts(&over)[31].clone()), (32, "…".into()));
    }
}
