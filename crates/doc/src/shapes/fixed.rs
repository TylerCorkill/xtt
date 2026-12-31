//! One axis of an entry stretched to a box, where some spans keep their size.

/// Maps one of the entry's coordinates into the box.
#[derive(Clone, Copy)]
pub(super) struct Axis {
    origin: f32,
    spans: &'static [(f32, f32)],
    /// Box units per entry unit, inside the spans and outside them.
    fixed: f32,
    flex: f32,
}

/// How much of `0..v` lies in `spans`.
fn covered(spans: &[(f32, f32)], v: f32) -> f32 {
    spans.iter().map(|&(a, b)| (v - a).clamp(0.0, b - a)).sum()
}

fn total(spans: &[(f32, f32)]) -> f32 {
    spans.iter().map(|&(a, b)| b - a).sum()
}

impl Axis {
    /// `size` units of box from `origin`, for `default` units of the entry. The spans keep
    /// their size and the rest takes what's left; in a box smaller than the spans they shrink
    /// together to fill it. An axis that is all spans stretches them to a bigger box.
    pub(super) fn new(origin: f32, size: f32, default: f32, spans: &'static [(f32, f32)]) -> Axis {
        let held = total(spans);
        let free = default - held;
        let (fixed, flex) = if size < held || free <= 0.0 {
            (size / held, 0.0)
        } else {
            (1.0, (size - held) / free)
        };
        Axis { origin, spans, fixed, flex }
    }

    pub(super) fn at(self, v: f32) -> f32 {
        let held = covered(self.spans, v);
        self.origin + held * self.fixed + (v - held) * self.flex
    }

    /// The length in the box of `len` entry units starting at `from`.
    pub(super) fn length(self, from: f32, len: f32) -> f32 {
        let held = covered(self.spans, from + len) - covered(self.spans, from);
        held * self.fixed + (len - held) * self.flex
    }

    /// The most box units any entry unit takes.
    pub(super) fn most(self) -> f32 {
        if self.spans.is_empty() { self.flex } else { self.fixed.max(self.flex) }
    }

    /// The box size at which `len` entry units from `from` are `want` long: `None` when they
    /// are all held, so that no size changes them.
    pub(super) fn size_for(default: f32, spans: &[(f32, f32)], from: f32, len: f32, want: f32) -> Option<f32> {
        let total = total(spans);
        let held = covered(spans, from + len) - covered(spans, from);
        let free = len - held;
        if free <= 1e-3 {
            None
        } else if want >= held {
            Some(total + (want - held) * (default - total) / free)
        } else {
            // Smaller than the spans: everything held shrinks together.
            Some(want * total / held)
        }
    }
}
