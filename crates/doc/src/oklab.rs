//! sRGB ↔ OKLab ↔ OKLCH (Björn Ottosson's OKLab, D65, the same space as CSS `oklab()`/`oklch()`).
//!
//! The document stores colors as sRGB [`Color`]; this module is for authoring (design tokens
//! in OKLCH, see `docs/DESIGN.md` §8) and for color math that should look even to the eye:
//! contrast decisions and interpolation.
//!
//! Every conversion is a `const fn`, so a token written as `Color::from_oklch(..)` is a
//! compile-time constant. `const fn` can't call `f64::powf`/`sin`/`cos`, so the few
//! transcendental functions are implemented here (accurate to ~1e-15, far below the 1/255
//! that survives rounding to `u8`).

use crate::Color;

/// OKLab: `l` is perceived lightness 0–1; `a` (green–red) and `b` (blue–yellow) are roughly ±0.4.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

/// OKLCH, the polar form of OKLab: `c` is chroma (0 = grey), `h` the hue in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

impl Oklch {
    pub const fn new(l: f64, c: f64, h: f64) -> Self {
        Self { l, c, h }
    }

    pub const fn to_oklab(self) -> Oklab {
        let (s, c) = sin_cos_deg(self.h);
        Oklab { l: self.l, a: self.c * c, b: self.c * s }
    }

    /// sRGB, each channel clamped to 0–255 (callers keep tokens inside the sRGB gamut).
    pub const fn to_color(self, alpha: u8) -> Color {
        self.to_oklab().to_color(alpha)
    }
}

impl Oklab {
    pub const fn to_oklch(self) -> Oklch {
        let c = sqrt(self.a * self.a + self.b * self.b);
        // Hue is meaningless at zero chroma; report 0 like CSS does.
        let h = if c < 1e-12 { 0.0 } else { atan2_deg(self.b, self.a) };
        Oklch { l: self.l, c, h }
    }

    /// Linear-light sRGB, unclamped (out-of-gamut colors fall outside 0–1).
    pub const fn to_linear_srgb(self) -> [f64; 3] {
        let l_ = self.l + 0.396_337_777_4 * self.a + 0.215_803_757_3 * self.b;
        let m_ = self.l - 0.105_561_345_8 * self.a - 0.063_854_172_8 * self.b;
        let s_ = self.l - 0.089_484_177_5 * self.a - 1.291_485_548_0 * self.b;
        let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
        [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
        ]
    }

    pub const fn from_linear_srgb(rgb: [f64; 3]) -> Self {
        let [r, g, b] = rgb;
        let l = 0.412_221_470_8 * r + 0.536_303_432_7 * g + 0.051_445_992_9 * b;
        let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
        let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;
        let (l_, m_, s_) = (cbrt(l), cbrt(m), cbrt(s));
        Oklab {
            l: 0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_,
            a: 1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_,
            b: 0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_,
        }
    }

    /// Is this color inside the sRGB gamut (with a little slack for rounding)?
    pub const fn in_srgb_gamut(self) -> bool {
        let [r, g, b] = self.to_linear_srgb();
        const E: f64 = 1e-4;
        r >= -E && r <= 1.0 + E && g >= -E && g <= 1.0 + E && b >= -E && b <= 1.0 + E
    }

    pub const fn to_color(self, alpha: u8) -> Color {
        let [r, g, b] = self.to_linear_srgb();
        Color([encode_u8(r), encode_u8(g), encode_u8(b), alpha])
    }

    /// Straight interpolation in OKLab (`t` = 0 → `self`, 1 → `other`). Even steps in OKLab
    /// look even, unlike sRGB, which goes muddy and dark between saturated colors.
    pub const fn lerp(self, other: Oklab, t: f64) -> Oklab {
        Oklab {
            l: self.l + (other.l - self.l) * t,
            a: self.a + (other.a - self.a) * t,
            b: self.b + (other.b - self.b) * t,
        }
    }
}

impl Color {
    /// A color from OKLCH (`l` 0–1, `c` chroma, `h` degrees), fully opaque.
    pub const fn from_oklch(l: f64, c: f64, h: f64) -> Color {
        Oklch::new(l, c, h).to_color(255)
    }

    pub const fn to_oklab(self) -> Oklab {
        let [r, g, b, _] = self.0;
        Oklab::from_linear_srgb([decode_u8(r), decode_u8(g), decode_u8(b)])
    }

    pub const fn to_oklch(self) -> Oklch {
        self.to_oklab().to_oklch()
    }

    /// Perceived lightness, OKLab L (0 = black, 1 = white).
    pub const fn lightness(self) -> f64 {
        self.to_oklab().l
    }
}

/// Interpolate two colors in OKLab; alpha is interpolated linearly. `t` is clamped to 0–1.
pub const fn mix(a: Color, b: Color, t: f64) -> Color {
    let t = if t < 0.0 {
        0.0
    } else if t > 1.0 {
        1.0
    } else {
        t
    };
    let alpha = a.0[3] as f64 + (b.0[3] as f64 - a.0[3] as f64) * t;
    a.to_oklab().lerp(b.to_oklab(), t).to_color(round_u8(alpha))
}

/// WCAG 2.x relative luminance (0–1) of an sRGB color.
pub const fn relative_luminance(c: Color) -> f64 {
    let [r, g, b, _] = c.0;
    0.2126 * decode_u8(r) + 0.7152 * decode_u8(g) + 0.0722 * decode_u8(b)
}

/// WCAG 2.x contrast ratio, 1–21.
pub const fn contrast(a: Color, b: Color) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

// ---- sRGB transfer function -------------------------------------------------------------

/// sRGB-encoded 0–255 → linear 0–1.
pub const fn decode_u8(v: u8) -> f64 {
    let v = v as f64 / 255.0;
    if v <= 0.040_45 { v / 12.92 } else { powf((v + 0.055) / 1.055, 2.4) }
}

/// Linear (any value) → sRGB-encoded 0–255, clamped and rounded.
pub const fn encode_u8(v: f64) -> u8 {
    let v = if v <= 0.0 {
        0.0
    } else if v >= 1.0 {
        1.0
    } else if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * powf(v, 1.0 / 2.4) - 0.055
    };
    round_u8(v * 255.0)
}

const fn round_u8(v: f64) -> u8 {
    let v = if v < 0.0 {
        0.0
    } else if v > 255.0 {
        255.0
    } else {
        v
    };
    (v + 0.5) as u8
}

// ---- const-fn math ----------------------------------------------------------------------

const LN_2: f64 = core::f64::consts::LN_2;
const PI: f64 = core::f64::consts::PI;

/// Natural log for x > 0: x = m·2^e with m in [1, 2), ln m = 2·atanh((m−1)/(m+1)).
const fn ln(x: f64) -> f64 {
    let bits = x.to_bits();
    let e = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let m = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
    let z = (m - 1.0) / (m + 1.0);
    let z2 = z * z;
    let (mut term, mut sum, mut k) = (z, 0.0, 1.0);
    while k < 60.0 {
        sum += term / k;
        term *= z2;
        k += 2.0;
    }
    2.0 * sum + e as f64 * LN_2
}

/// e^x: x = k·ln2 + r with |r| ≤ ln2/2, then a Taylor series for e^r.
const fn exp(x: f64) -> f64 {
    let k = (x / LN_2 + if x < 0.0 { -0.5 } else { 0.5 }) as i64;
    let r = x - k as f64 * LN_2;
    let (mut term, mut sum, mut n) = (1.0, 1.0, 1.0);
    while n < 30.0 {
        term *= r / n;
        sum += term;
        n += 1.0;
    }
    if k < -1022 {
        return 0.0;
    }
    sum * f64::from_bits(((k + 1023) as u64) << 52)
}

/// x^y for x ≥ 0.
const fn powf(x: f64, y: f64) -> f64 {
    if x <= 0.0 { 0.0 } else { exp(y * ln(x)) }
}

const fn cbrt(x: f64) -> f64 {
    if x == 0.0 {
        0.0
    } else if x < 0.0 {
        -powf(-x, 1.0 / 3.0)
    } else {
        powf(x, 1.0 / 3.0)
    }
}

const fn sqrt(x: f64) -> f64 {
    if x <= 0.0 { 0.0 } else { exp(0.5 * ln(x)) }
}

/// (sin, cos) of an angle in degrees.
const fn sin_cos_deg(deg: f64) -> (f64, f64) {
    // Reduce to [-180, 180] so the series below converges fast.
    let mut d = deg % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    let x = d * PI / 180.0;
    let x2 = x * x;
    let (mut s_term, mut c_term) = (x, 1.0);
    let (mut s, mut c) = (0.0, 0.0);
    let mut n = 0.0;
    while n < 40.0 {
        s += s_term;
        c += c_term;
        // sin: x^(2k+1)/(2k+1)!, cos: x^(2k)/(2k)!, alternating.
        s_term *= -x2 / ((n + 2.0) * (n + 3.0));
        c_term *= -x2 / ((n + 1.0) * (n + 2.0));
        n += 2.0;
    }
    (s, c)
}

/// atan2 in degrees, 0–360.
const fn atan2_deg(y: f64, x: f64) -> f64 {
    let (ax, ay) = (if x < 0.0 { -x } else { x }, if y < 0.0 { -y } else { y });
    // atan on [0, 1] of the smaller ratio, then unfold by octant.
    let (t, swap) = if ay > ax { (ax / ay, true) } else { (ay / ax, false) };
    let mut a = atan01(t);
    if swap {
        a = PI / 2.0 - a;
    }
    if x < 0.0 {
        a = PI - a;
    }
    if y < 0.0 {
        a = -a;
    }
    let deg = a * 180.0 / PI;
    if deg < 0.0 { deg + 360.0 } else { deg }
}

/// atan(t) for t in [0, 1]: halve the argument twice (atan t = 2·atan(t / (1 + √(1+t²))))
/// so the Taylor series converges quickly.
const fn atan01(t: f64) -> f64 {
    let t1 = t / (1.0 + sqrt(1.0 + t * t));
    let t2 = t1 / (1.0 + sqrt(1.0 + t1 * t1));
    let t22 = t2 * t2;
    let (mut term, mut sum, mut k) = (t2, 0.0, 1.0);
    let mut sign = 1.0;
    while k < 60.0 {
        sum += sign * term / k;
        term *= t22;
        sign = -sign;
        k += 2.0;
    }
    4.0 * sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn const_math_matches_std() {
        for i in 1..200 {
            let x = i as f64 * 0.037;
            assert!(close(ln(x), x.ln(), 1e-13), "ln {x}");
            assert!(close(exp(x - 3.0), (x - 3.0).exp(), 1e-12), "exp {x}");
            assert!(close(powf(x, 2.4), x.powf(2.4), 1e-11), "pow {x}");
            assert!(close(cbrt(x), x.cbrt(), 1e-13), "cbrt {x}");
            assert!(close(cbrt(-x), (-x).cbrt(), 1e-13), "cbrt -{x}");
            assert!(close(sqrt(x), x.sqrt(), 1e-13), "sqrt {x}");
        }
        for d in -720..=720 {
            let deg = d as f64 * 0.75;
            let (s, c) = sin_cos_deg(deg);
            assert!(close(s, deg.to_radians().sin(), 1e-12), "sin {deg}");
            assert!(close(c, deg.to_radians().cos(), 1e-12), "cos {deg}");
        }
        for i in -20..=20 {
            for j in -20..=20 {
                let (y, x) = (i as f64 * 0.1, j as f64 * 0.1);
                if x == 0.0 && y == 0.0 {
                    continue;
                }
                let want = y.atan2(x).to_degrees().rem_euclid(360.0);
                let got = atan2_deg(y, x);
                assert!(
                    close(got, want, 1e-10) || close((got - want).abs(), 360.0, 1e-10),
                    "atan2 {y} {x}: {got} vs {want}"
                );
            }
        }
    }

    #[test]
    fn srgb_roundtrip_is_exact() {
        // Every grey, and a lattice through the whole cube, survive sRGB → OKLab → sRGB.
        for v in 0..=255u8 {
            let c = Color([v, v, v, 255]);
            assert_eq!(c.to_oklab().to_color(255), c);
        }
        for r in (0..=255u16).step_by(15) {
            for g in (0..=255u16).step_by(17) {
                for b in (0..=255u16).step_by(5) {
                    let c = Color([r as u8, g as u8, b as u8, 200]);
                    assert_eq!(c.to_oklab().to_color(200), c, "{c:?}");
                    assert_eq!(c.to_oklch().to_color(200), c, "via oklch {c:?}");
                }
            }
        }
    }

    #[test]
    fn oklab_oklch_roundtrip() {
        for i in 0..=20 {
            for j in 0..=20 {
                let lab = Oklab { l: 0.5, a: (i as f64 - 10.0) * 0.03, b: (j as f64 - 10.0) * 0.03 };
                let back = lab.to_oklch().to_oklab();
                assert!(close(lab.a, back.a, 1e-12) && close(lab.b, back.b, 1e-12), "{lab:?} {back:?}");
            }
        }
        let lch = Oklch::new(0.7, 0.1, 300.0);
        let back = lch.to_oklab().to_oklch();
        assert!(close(back.c, 0.1, 1e-12) && close(back.h, 300.0, 1e-9));
    }

    #[test]
    fn reference_values() {
        // CSS Color 4: white and black, and the OKLab of pure sRGB red from Ottosson's post.
        let w = Color([255, 255, 255, 255]).to_oklab();
        assert!(close(w.l, 1.0, 1e-4) && close(w.a, 0.0, 1e-4) && close(w.b, 0.0, 1e-4), "{w:?}");
        assert_eq!(Color([0, 0, 0, 255]).to_oklab().l, 0.0);
        let red = Color([255, 0, 0, 255]).to_oklab();
        assert!(
            close(red.l, 0.627_955, 1e-4) && close(red.a, 0.224_863, 1e-4) && close(red.b, 0.125_846, 1e-4),
            "{red:?}"
        );
        // A token straight from the design system ramps (neutral-950 → #212326).
        assert_eq!(Color::from_oklch(0.255, 0.007, 262.0), Color([0x21, 0x23, 0x26, 255]));
        const AT_COMPILE_TIME: Color = Color::from_oklch(0.59, 0.205, 25.0);
        assert_eq!(AT_COMPILE_TIME, Color([0xdd, 0x34, 0x38, 255])); // red-600
    }

    #[test]
    fn gamut() {
        assert!(Oklch::new(0.59, 0.165, 252.0).to_oklab().in_srgb_gamut());
        assert!(!Oklch::new(0.9, 0.3, 252.0).to_oklab().in_srgb_gamut());
    }

    #[test]
    fn mix_interpolates_in_oklab() {
        let (a, b) = (Color([255, 0, 0, 255]), Color([0, 0, 255, 0]));
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
        let mid = mix(a, b, 0.5);
        assert_eq!(mid.0[3], 128);
        // OKLab's midpoint keeps the lightness between the ends; sRGB's (128, 0, 128) is darker.
        let l = mid.lightness();
        assert!(l > Color([128, 0, 128, 255]).lightness() + 0.05, "{mid:?}");
        assert!(close(l, (a.lightness() + b.lightness()) / 2.0, 0.01));
    }

    #[test]
    fn wcag_contrast() {
        assert!(close(contrast(Color([0, 0, 0, 255]), Color([255, 255, 255, 255])), 21.0, 1e-9));
        assert!(close(contrast(Color([0x21, 0x23, 0x26, 255]), Color([0xfd, 0xfd, 0xfe, 255])), 15.50, 0.01));
    }
}
