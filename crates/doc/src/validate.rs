//! Op validation. The server must run this on every inbound op before applying it
//! (a single NaN or bogus z key would otherwise poison every replica).

use crate::{ClientId, Field, Op, Point, zindex};

/// Lamports above this are rejected so clocks can't be pushed to overflow.
pub const MAX_LAMPORT: u64 = 1 << 53;
pub const MAX_COORD: f32 = 1.0e7;
pub const MAX_POINTS: usize = 10_000;
pub const MAX_TEXT_BYTES: usize = 20_000;
pub const MAX_STROKE_WIDTH: f32 = 1000.0;
pub const MAX_FONT_SIZE: f32 = 2000.0;
pub const MAX_CREATE_FIELDS: usize = 32;
pub const MAX_WAYPOINTS: usize = 64;
pub const MAX_SHAPE_ID_BYTES: usize = 48;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationError {
    NonFinite(&'static str),
    OutOfRange(&'static str),
    TooLarge(&'static str),
    BadZ(String),
    BadStamp,
    /// Stamp's client doesn't match the sending connection.
    WrongClient { expected: ClientId, got: ClientId },
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ValidationError {}

fn num(v: f32, name: &'static str, lo: f32, hi: f32) -> Result<(), ValidationError> {
    if !v.is_finite() {
        return Err(ValidationError::NonFinite(name));
    }
    if v < lo || v > hi {
        return Err(ValidationError::OutOfRange(name));
    }
    Ok(())
}

fn coords(p: &Point, name: &'static str) -> Result<(), ValidationError> {
    num(p.x, name, -MAX_COORD, MAX_COORD)?;
    num(p.y, name, -MAX_COORD, MAX_COORD)
}

/// The rule for a catalogue shape id, held by boards and by the catalogue itself: at most
/// [`MAX_SHAPE_ID_BYTES`] of `a-z`, `0-9`, `.`, `-` and `_`. Empty passes: no shape.
pub fn shape_id(id: &str) -> Result<(), ValidationError> {
    if id.len() > MAX_SHAPE_ID_BYTES {
        return Err(ValidationError::TooLarge("shape"));
    }
    if !id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_')) {
        return Err(ValidationError::OutOfRange("shape"));
    }
    Ok(())
}

impl Field {
    pub fn validate(&self) -> Result<(), ValidationError> {
        use ValidationError as E;
        match self {
            Field::Transform(t) => {
                num(t.x, "x", -MAX_COORD, MAX_COORD)?;
                num(t.y, "y", -MAX_COORD, MAX_COORD)?;
                num(t.w, "w", -MAX_COORD, MAX_COORD)?;
                num(t.h, "h", -MAX_COORD, MAX_COORD)?;
                num(t.rotation, "rotation", -1000.0, 1000.0)
            }
            Field::Points(p) => {
                if p.len() > MAX_POINTS {
                    return Err(E::TooLarge("points"));
                }
                p.iter().try_for_each(|p| coords(p, "point"))
            }
            Field::Waypoints(p) => {
                if p.len() > MAX_WAYPOINTS {
                    return Err(E::TooLarge("waypoints"));
                }
                p.iter().try_for_each(|p| coords(p, "waypoint"))
            }
            Field::Anchors(a) => [a.start, a.end].into_iter().flatten().try_for_each(|p| {
                num(p.x, "anchor", 0.0, 1.0)?;
                num(p.y, "anchor", 0.0, 1.0)
            }),
            Field::Shape(s) => shape_id(s),
            Field::Text(s) if s.len() > MAX_TEXT_BYTES => Err(E::TooLarge("text")),
            Field::StrokeWidth(v) => num(*v, "stroke_width", 0.0, MAX_STROKE_WIDTH),
            Field::Opacity(v) => num(*v, "opacity", 0.0, 1.0),
            Field::FontSize(v) => num(*v, "font_size", 0.1, MAX_FONT_SIZE),
            Field::Z(z) if !zindex::is_valid(z) => Err(E::BadZ(z.clone())),
            _ => Ok(()),
        }
    }
}

impl Op {
    /// Structural validation (no knowledge of the sender).
    pub fn validate(&self) -> Result<(), ValidationError> {
        let s = self.stamp();
        if s.lamport == 0 || s.lamport > MAX_LAMPORT {
            return Err(ValidationError::BadStamp);
        }
        match self {
            Op::Create { fields, .. } => {
                if fields.len() > MAX_CREATE_FIELDS {
                    return Err(ValidationError::TooLarge("fields"));
                }
                fields.iter().try_for_each(Field::validate)
            }
            Op::Set { field, .. } => field.validate(),
        }
    }

    /// [`Op::validate`] plus: the stamp must carry the sender's client id
    /// (so one client can't forge another's stamps).
    pub fn validate_from(&self, sender: ClientId) -> Result<(), ValidationError> {
        let got = self.stamp().client;
        if got != sender || sender == 0 {
            return Err(ValidationError::WrongClient { expected: sender, got });
        }
        self.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Anchors, ElementId, ElementKind, Stamp};

    #[test]
    fn rejects_bad_ops() {
        let id = ElementId::new();
        let st = Stamp { lamport: 1, client: 5 };
        let set = |f| Op::Set { id, stamp: st, field: f };
        assert!(set(Field::Opacity(f32::NAN)).validate().is_err());
        assert!(set(Field::Z("A0".into())).validate().is_err());
        assert!(set(Field::Z("".into())).validate().is_err());
        assert!(set(Field::Opacity(0.5)).validate().is_ok());
        assert!(set(Field::Opacity(0.5)).validate_from(6).is_err());
        assert!(set(Field::Opacity(0.5)).validate_from(5).is_ok());
        let big = Op::Set { id, stamp: Stamp { lamport: u64::MAX, client: 5 }, field: Field::Locked(true) };
        assert_eq!(big.validate(), Err(ValidationError::BadStamp));
        let c = Op::Create { id, kind: ElementKind::Line, stamp: st, fields: vec![Field::StrokeWidth(-1.0)] };
        assert!(c.validate().is_err());
    }

    fn check(field: Field) -> Result<(), ValidationError> {
        Op::Set { id: ElementId::new(), stamp: Stamp { lamport: 1, client: 5 }, field }.validate()
    }

    #[test]
    fn waypoint_limits() {
        let n = |n| Field::Waypoints(vec![Point::default(); n]);
        assert_eq!(check(n(0)), Ok(()));
        assert_eq!(check(n(MAX_WAYPOINTS)), Ok(()));
        assert_eq!(MAX_WAYPOINTS, 64);
        assert_eq!(check(n(65)), Err(ValidationError::TooLarge("waypoints")));
        let one = |x, y| Field::Waypoints(vec![Point { x, y }]);
        assert_eq!(check(one(MAX_COORD, -MAX_COORD)), Ok(()));
        assert_eq!(check(one(-MAX_COORD, MAX_COORD)), Ok(()));
        let over = 1.0e7 + 1.0;
        for bad in [over, -over, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(check(one(bad, 0.0)).is_err(), "x {bad}");
            assert!(check(one(0.0, bad)).is_err(), "y {bad}");
        }
        // The count is checked first.
        let long_and_nan = Field::Waypoints(vec![Point { x: f32::NAN, y: 0.0 }; 65]);
        assert_eq!(check(long_and_nan), Err(ValidationError::TooLarge("waypoints")));
    }

    #[test]
    fn anchor_limits() {
        let at = |x, y| Some(Point { x, y });
        let both = |start, end| Field::Anchors(Anchors { start, end });
        assert_eq!(check(both(None, None)), Ok(()));
        assert_eq!(check(both(at(0.0, 1.0), at(1.0, 0.0))), Ok(()));
        let below = -f32::from_bits(1);
        let above = f32::from_bits(1.0f32.to_bits() + 1);
        for bad in [below, above, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for p in [at(bad, 0.5), at(0.5, bad)] {
                assert!(check(both(p, None)).is_err(), "start {bad}");
                assert!(check(both(None, p)).is_err(), "end {bad}");
            }
        }
    }

    #[test]
    fn shape_id_limits() {
        let shape = |s: &str| check(Field::Shape(s.into()));
        for ok in ["", "uml.class", "test.unknown", "a_b-c.9", &"a".repeat(MAX_SHAPE_ID_BYTES)] {
            assert_eq!(shape(ok), Ok(()), "{ok}");
        }
        assert_eq!(MAX_SHAPE_ID_BYTES, 48);
        assert_eq!(shape(&"a".repeat(49)), Err(ValidationError::TooLarge("shape")));
        for bad in ["A", "a b", "\u{e9}", "a/b"] {
            assert_eq!(shape(bad), Err(ValidationError::OutOfRange("shape")), "{bad}");
        }
        // The length is checked first.
        assert_eq!(shape(&"A".repeat(49)), Err(ValidationError::TooLarge("shape")));
    }

    #[test]
    fn create_with_a_bad_new_field_is_refused() {
        for field in [
            Field::Waypoints(vec![Point { x: f32::NAN, y: 0.0 }]),
            Field::Anchors(Anchors { start: Some(Point { x: 2.0, y: 0.0 }), end: None }),
            Field::Shape("Bad".into()),
        ] {
            let op = Op::Create {
                id: ElementId::new(),
                kind: ElementKind::Arrow,
                stamp: Stamp { lamport: 1, client: 5 },
                fields: vec![field.clone()],
            };
            assert!(op.validate().is_err(), "{field:?}");
        }
    }
}
