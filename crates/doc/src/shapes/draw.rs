//! Path pieces several packs draw with. Each macro takes any number of pieces and gives one
//! `&[Seg]`; the caller imports the `Seg` variants it names.

/// Rectangles with rounded corners, from `(x, y, w, h, radius)`.
macro_rules! rounded {
    ($(($x:expr, $y:expr, $w:expr, $h:expr, $r:expr)),+ $(,)?) => {
        &[$(
            Move($x + $r, $y),
            Line($x + $w - $r, $y),
            Arc($r, $r, false, true, $x + $w, $y + $r),
            Line($x + $w, $y + $h - $r),
            Arc($r, $r, false, true, $x + $w - $r, $y + $h),
            Line($x + $r, $y + $h),
            Arc($r, $r, false, true, $x, $y + $h - $r),
            Line($x, $y + $r),
            Arc($r, $r, false, true, $x + $r, $y),
            Close
        ),+]
    };
}

/// Circles, from `(x, y, radius)` of the centre.
macro_rules! circles {
    ($(($x:expr, $y:expr, $r:expr)),+ $(,)?) => {
        &[$(
            Move($x - $r, $y),
            Arc($r, $r, false, true, $x + $r, $y),
            Arc($r, $r, false, true, $x - $r, $y),
            Close
        ),+]
    };
}

pub(super) use {circles, rounded};

use super::{Pin, Side};

/// Points on the top, right, bottom and left, in that order.
pub(super) const fn four(top: (f32, f32), right: (f32, f32), bottom: (f32, f32), left: (f32, f32)) -> [Pin; 4] {
    [
        Pin { x: top.0, y: top.1, side: Side::Top },
        Pin { x: right.0, y: right.1, side: Side::Right },
        Pin { x: bottom.0, y: bottom.1, side: Side::Bottom },
        Pin { x: left.0, y: left.1, side: Side::Left },
    ]
}

/// The middle of each side of a box.
pub(super) const fn middles(w: f32, h: f32) -> [Pin; 4] {
    four((w / 2.0, 0.0), (w, h / 2.0), (w / 2.0, h), (0.0, h / 2.0))
}
