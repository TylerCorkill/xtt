//! Turned titles (`xtt_doc::shape_text::turned_title`): glyphon can't turn text, so the
//! letters' outlines are filled as triangles by the path pipeline, cut off at the band.

use super::frame::TextSink;
use super::paths::{self, Mesh, PathCache, PathVertex};
use super::style::{LINE_HEIGHT, Theme};
use glyphon::Command;
use lyon::math::{Transform, point, vector};
use lyon::path::Path;
use xtt_doc::geom::one_line;
use xtt_doc::shape_text::{TurnedTitle, turned_title};
use xtt_doc::{Element, shapes};

/// The glyph outlines of one line of text at a font size of 1: y is down from the top of the
/// line, which is [`LINE_HEIGHT`] high.
pub struct Outline {
    pub path: Path,
    pub width: f32,
}

pub(super) fn is_turned(el: &Element) -> bool {
    shapes::of(el).is_some_and(|d| d.label_turned)
}

/// Builds an [`Outline`] from glyphs' commands.
pub(super) struct OutlineBuilder {
    path: lyon::path::path::Builder,
    scale: f32,
}

impl OutlineBuilder {
    /// `scale` takes the size the outlines are given at down to a font size of 1.
    pub(super) fn new(scale: f32) -> Self {
        Self { path: Path::builder(), scale }
    }

    /// A glyph whose origin is at `x` on the line `baseline` (y down); its outline is y up.
    pub(super) fn glyph(&mut self, commands: &[Command], x: f32, baseline: f32) {
        let k = self.scale;
        macro_rules! at {
            ($p:expr) => {
                point((x + $p.x) * k, (baseline - $p.y) * k)
            };
        }
        let mut open = false;
        for c in commands {
            match *c {
                Command::MoveTo(p) => {
                    if open {
                        self.path.end(true);
                    }
                    self.path.begin(at!(p));
                    open = true;
                }
                Command::LineTo(p) if open => {
                    self.path.line_to(at!(p));
                }
                Command::QuadTo(a, p) if open => {
                    self.path.quadratic_bezier_to(at!(a), at!(p));
                }
                Command::CurveTo(a, b, p) if open => {
                    self.path.cubic_bezier_to(at!(a), at!(b), at!(p));
                }
                Command::Close if open => {
                    self.path.end(true);
                    open = false;
                }
                _ => {}
            }
        }
        if open {
            self.path.end(true);
        }
    }

    pub(super) fn finish(self, width: f32) -> Outline {
        Outline { path: self.path.build(), width }
    }
}

/// A block for each character, for a [`TextSink`] without a font.
pub(super) fn blocks(text: &str) -> Outline {
    let mut path = Path::builder();
    let mut x = 0.0;
    for c in text.chars() {
        if !c.is_whitespace() {
            path.begin(point(x + 0.05, 0.3));
            for p in [(x + 0.5, 0.3), (x + 0.5, 0.95), (x + 0.05, 0.95)] {
                path.line_to(point(p.0, p.1));
            }
            path.end(true);
        }
        x += 0.55;
    }
    Outline { path: path.build(), width: x }
}

/// Append the turned title of `el` (nothing unless it has one).
pub(super) fn title(
    out: &mut Mesh,
    el: &Element,
    version: u64,
    tol_bucket: i32,
    theme: Theme,
    cache: &mut PathCache,
    text: &mut dyn TextSink,
) {
    if el.text.is_empty() {
        return;
    }
    let Some(frame) = turned_title(el) else { return };
    let mesh = cache.title(el, version, tol_bucket, theme, |tol| build(el, &frame, theme, text, tol));
    out.extend(mesh);
}

/// The title's triangles in board space. It is one line, centred along the band; one too long
/// starts at the band's beginning and is cut at its end.
fn build(el: &Element, frame: &TurnedTitle, theme: Theme, text: &mut dyn TextSink, tol: f32) -> Mesh {
    let mut mesh = Mesh::default();
    let fs = el.font_size.max(0.1);
    // No more characters than could show: none is narrower than a fifth of the size.
    let most = (frame.length / (fs * 0.2)).clamp(0.0, 4096.0) as usize + 8;
    let line: String = one_line(&el.text).chars().take(most).collect();
    let outline = text.outline(&line);
    let u = ((frame.length - outline.width * fs) / 2.0).max(0.0);
    let v = (frame.thickness - fs * LINE_HEIGHT) / 2.0;
    let placed = outline.path.clone().transformed(&Transform::scale(fs, fs).then_translate(vector(u, v)));
    let color = paths::with_opacity(theme.color(el.stroke_color), el.opacity);
    let mut flat = Mesh::default();
    paths::fill_path(&mut flat, &placed, color, tol);
    // A unit before the start is kept for a letter that overhangs it, as for upright bands.
    let (lo, hi) = ([-1.0, 0.0], [frame.length, frame.thickness]);
    for t in flat.indices.as_chunks::<3>().0 {
        let corners = [0, 1, 2].map(|i| flat.verts[t[i] as usize].pos);
        let inside = corners.iter().all(|p| (lo[0]..=hi[0]).contains(&p[0]) && (lo[1]..=hi[1]).contains(&p[1]));
        let polygon = if inside { corners.to_vec() } else { clip(&corners, lo, hi) };
        let base = mesh.verts.len() as u32;
        mesh.verts.extend(polygon.iter().map(|p| {
            let w = frame.point(p[0], p[1]);
            PathVertex { pos: [w.x, w.y], color }
        }));
        for i in 2..polygon.len() as u32 {
            mesh.indices.extend([base, base + i - 1, base + i]);
        }
    }
    mesh
}

/// The part of a convex polygon inside the box from `lo` to `hi` (Sutherland–Hodgman).
fn clip(polygon: &[[f32; 2]], lo: [f32; 2], hi: [f32; 2]) -> Vec<[f32; 2]> {
    let mut points = polygon.to_vec();
    for (axis, limit, keep_above) in [(0, lo[0], true), (0, hi[0], false), (1, lo[1], true), (1, hi[1], false)] {
        let inside = |p: &[f32; 2]| if keep_above { p[axis] >= limit } else { p[axis] <= limit };
        let mut next = Vec::with_capacity(points.len() + 1);
        for (i, a) in points.iter().enumerate() {
            let b = &points[(i + 1) % points.len()];
            if inside(a) {
                next.push(*a);
            }
            if inside(a) != inside(b) {
                let k = (limit - a[axis]) / (b[axis] - a[axis]);
                let mut p = [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k];
                p[axis] = limit;
                next.push(p);
            }
        }
        points = next;
    }
    points
}
