//! Fixed letters: text that is part of a shape's drawing, such as a multiplexer's 0 and 1.
//! The board's font can't draw them all (it has no Σ) and they turn with the shape, so they
//! are lines: one shared set of 0–9, A, B, D, H, M, Q, Σ, f and a bar over a Q.

use super::Seg::{self, Arc, Close, Cubic, Line, Move};
use super::fixed::Axis;
use super::geometry::{Path, Stretch, flatten};

/// The bar over an active-low name, drawn where a Q of the same place and size would be.
pub const BAR: char = '‾';

/// A letter in a catalogue entry, in the entry's coordinates: centred across on `x`, standing
/// on the baseline `y`, at the font size `size`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letter {
    pub glyph: char,
    pub x: f32,
    pub y: f32,
    pub size: f32,
}

/// Letters placed in a box: paths stroked solid, `width` wide, in the stroke colour, or the
/// theme's muted colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Lettering {
    pub paths: Vec<Path>,
    pub width: f32,
    pub muted: bool,
}

/// A capital's height, in font sizes.
const CAP: f32 = 0.72;
/// The pen's width, in font sizes.
const PEN: f32 = 0.09;
/// Height of a capital in the units the glyphs are written in.
const UNITS: f32 = 10.0;
/// Gap between the glyphs of a word, in glyph units.
const SPACING: f32 = 1.8;

/// Width and strokes of a glyph: y down from the top of a capital (0) to the baseline (10).
fn glyph(c: char) -> Option<(f32, &'static [Seg])> {
    Some(match c {
        '0' => (
            6.0,
            &[Move(3.0, 0.0), Arc(3.0, 5.0, false, true, 3.0, 10.0), Arc(3.0, 5.0, false, true, 3.0, 0.0), Close],
        ),
        '1' => (4.0, &[Move(0.3, 2.2), Line(2.8, 0.0), Line(2.8, 10.0)]),
        '2' => (
            6.0,
            &[
                Move(0.3, 2.8),
                Cubic(0.5, 1.0, 1.6, 0.0, 3.1, 0.0),
                Cubic(4.7, 0.0, 5.8, 1.1, 5.8, 2.6),
                Cubic(5.8, 3.6, 5.3, 4.4, 4.4, 5.3),
                Line(0.0, 10.0),
                Line(6.0, 10.0),
            ],
        ),
        '3' => (
            6.0,
            &[
                Move(0.3, 1.5),
                Cubic(1.0, 0.5, 2.0, 0.0, 3.0, 0.0),
                Cubic(4.6, 0.0, 5.7, 1.0, 5.7, 2.4),
                Cubic(5.7, 3.9, 4.5, 4.7, 2.4, 4.7),
                Cubic(4.7, 4.7, 6.0, 5.8, 6.0, 7.3),
                Cubic(6.0, 8.9, 4.7, 10.0, 3.0, 10.0),
                Cubic(1.8, 10.0, 0.8, 9.5, 0.0, 8.5),
            ],
        ),
        '4' => (6.0, &[Move(4.6, 10.0), Line(4.6, 0.0), Line(0.0, 7.0), Line(6.0, 7.0)]),
        '5' => (
            6.0,
            &[
                Move(5.4, 0.0),
                Line(1.0, 0.0),
                Line(0.6, 4.6),
                Cubic(1.4, 4.0, 2.2, 3.8, 3.0, 3.8),
                Cubic(4.8, 3.8, 6.0, 5.0, 6.0, 6.8),
                Cubic(6.0, 8.7, 4.7, 10.0, 2.9, 10.0),
                Cubic(1.7, 10.0, 0.7, 9.5, 0.0, 8.6),
            ],
        ),
        '6' => (
            6.0,
            &[
                Move(5.3, 0.9),
                Cubic(4.7, 0.3, 4.0, 0.0, 3.3, 0.0),
                Cubic(1.2, 0.0, 0.0, 2.2, 0.0, 5.8),
                Cubic(0.0, 8.4, 1.2, 10.0, 3.1, 10.0),
                Cubic(4.8, 10.0, 6.0, 8.7, 6.0, 6.9),
                Cubic(6.0, 5.2, 4.8, 4.0, 3.2, 4.0),
                Cubic(1.6, 4.0, 0.4, 4.9, 0.1, 6.4),
            ],
        ),
        '7' => (6.0, &[Move(0.0, 0.0), Line(6.0, 0.0), Line(2.0, 10.0)]),
        '8' => (
            6.0,
            &[
                Move(3.0, 0.0),
                Arc(2.5, 2.35, false, true, 3.0, 4.7),
                Arc(2.5, 2.35, false, true, 3.0, 0.0),
                Close,
                Move(3.0, 4.7),
                Arc(3.0, 2.65, false, true, 3.0, 10.0),
                Arc(3.0, 2.65, false, true, 3.0, 4.7),
                Close,
            ],
        ),
        '9' => (
            6.0,
            &[
                Move(0.7, 9.1),
                Cubic(1.3, 9.7, 2.0, 10.0, 2.7, 10.0),
                Cubic(4.8, 10.0, 6.0, 7.8, 6.0, 4.2),
                Cubic(6.0, 1.6, 4.8, 0.0, 2.9, 0.0),
                Cubic(1.2, 0.0, 0.0, 1.3, 0.0, 3.1),
                Cubic(0.0, 4.8, 1.2, 6.0, 2.8, 6.0),
                Cubic(4.4, 6.0, 5.6, 5.1, 5.9, 3.6),
            ],
        ),
        'A' => (7.0, &[Move(0.0, 10.0), Line(3.5, 0.0), Line(7.0, 10.0), Move(1.2, 6.6), Line(5.8, 6.6)]),
        'B' => (
            6.2,
            &[
                Move(0.0, 4.7),
                Line(3.0, 4.7),
                Cubic(4.6, 4.7, 5.6, 3.8, 5.6, 2.35),
                Cubic(5.6, 0.9, 4.6, 0.0, 3.0, 0.0),
                Line(0.0, 0.0),
                Line(0.0, 10.0),
                Line(3.2, 10.0),
                Cubic(5.0, 10.0, 6.2, 8.9, 6.2, 7.35),
                Cubic(6.2, 5.8, 5.0, 4.7, 3.0, 4.7),
            ],
        ),
        'D' => (
            7.0,
            &[
                Move(0.0, 0.0),
                Line(2.5, 0.0),
                Cubic(5.3, 0.0, 7.0, 2.0, 7.0, 5.0),
                Cubic(7.0, 8.0, 5.3, 10.0, 2.5, 10.0),
                Line(0.0, 10.0),
                Close,
            ],
        ),
        'H' => (6.6, &[Move(0.0, 0.0), Line(0.0, 10.0), Move(6.6, 0.0), Line(6.6, 10.0), Move(0.0, 5.0), Line(6.6, 5.0)]),
        'M' => (8.0, &[Move(0.0, 10.0), Line(0.0, 0.0), Line(4.0, 7.0), Line(8.0, 0.0), Line(8.0, 10.0)]),
        'Q' => (
            7.6,
            &[
                Move(3.8, 0.0),
                Arc(3.8, 5.0, false, true, 3.8, 10.0),
                Arc(3.8, 5.0, false, true, 3.8, 0.0),
                Close,
                Move(4.6, 7.0),
                Line(7.8, 10.6),
            ],
        ),
        'Σ' => (
            6.6,
            &[
                Move(6.6, 1.8),
                Line(6.6, 0.0),
                Line(0.0, 0.0),
                Line(3.8, 5.0),
                Line(0.0, 10.0),
                Line(6.6, 10.0),
                Line(6.6, 8.2),
            ],
        ),
        'f' => (
            6.0,
            &[
                Move(5.8, 0.3),
                Cubic(4.4, -0.4, 3.5, 0.4, 3.2, 2.0),
                Line(1.9, 9.4),
                Cubic(1.6, 11.1, 1.0, 11.6, 0.0, 11.2),
                Move(1.2, 3.8),
                Line(5.0, 3.8),
            ],
        ),
        BAR => (7.6, &[Move(0.3, -2.4), Line(7.3, -2.4)]),
        _ => return None,
    })
}

/// The width of `word` as drawn at the font size `size`; glyphs outside the set take none.
pub(crate) fn width(word: &str, size: f32) -> f32 {
    let widths: Vec<f32> = word.chars().filter_map(|c| glyph(c).map(|g| g.0)).collect();
    let gaps = widths.len().saturating_sub(1) as f32 * SPACING;
    (widths.iter().sum::<f32>() + gaps) * CAP * size / UNITS
}

/// `word` with the middle of its capitals at `(cx, cy)` in the box, at the font size `size`
/// scaled by `scale`, curves flattened to within `tol`.
pub(crate) fn draw(word: &str, (cx, cy): (f32, f32), size: f32, scale: f32, muted: bool, tol: f32) -> Lettering {
    let unit = CAP * size * scale / UNITS;
    let mut x = cx - width(word, size) * scale / 2.0;
    let mut paths = Vec::new();
    for c in word.chars() {
        let Some((w, segs)) = glyph(c) else { continue };
        let s = Stretch {
            x: Axis::new(x, w * unit, w, &[]),
            y: Axis::new(cy - UNITS / 2.0 * unit, UNITS * unit, UNITS, &[]),
        };
        paths.extend(flatten(segs, s, tol));
        x += (w + SPACING) * unit;
    }
    Lettering { paths, width: PEN * size * scale, muted }
}

/// Where the middle of the capitals of a letter standing on `baseline` is.
pub(crate) fn middle(baseline: f32, size: f32) -> f32 {
    baseline - CAP * size / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_set_is_all_there() {
        for c in "0123456789ABDHMQΣf‾".chars() {
            let l = draw(&c.to_string(), (100.0, 100.0), 10.0, 1.0, false, 0.05);
            assert!(!l.paths.is_empty(), "{c}");
            for p in l.paths.iter().flat_map(|p| &p.points) {
                assert!((p.x - 100.0).abs() < 5.0 && (p.y - 100.0).abs() < 7.0, "{c} {p:?}");
            }
        }
        assert!(glyph('x').is_none());
        assert_eq!(width("", 10.0), 0.0);
        assert!(width("31", 11.0) > width("3", 11.0) * 2.0 - 3.0);
    }
}
