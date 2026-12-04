//! Op validation. The server must run this on every inbound op before applying it
//! (a single NaN or bogus z key would otherwise poison every replica).

use crate::{ClientId, Field, Op, zindex};

/// Lamports above this are rejected so clocks can't be pushed to overflow.
pub const MAX_LAMPORT: u64 = 1 << 53;
pub const MAX_COORD: f32 = 1.0e7;
pub const MAX_POINTS: usize = 10_000;
pub const MAX_TEXT_BYTES: usize = 20_000;
pub const MAX_STROKE_WIDTH: f32 = 1000.0;
pub const MAX_FONT_SIZE: f32 = 2000.0;
pub const MAX_CREATE_FIELDS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationError {
    NonFinite(&'static str),
    OutOfRange(&'static str),
    TooLarge(&'static str),
    BadZ(String),
    BadStamp,
    /// Stamp's client doesn't match the sending connection.
    WrongClient {
        expected: ClientId,
        got: ClientId,
    },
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
                p.iter().try_for_each(|p| {
                    num(p.x, "point", -MAX_COORD, MAX_COORD)?;
                    num(p.y, "point", -MAX_COORD, MAX_COORD)
                })
            }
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
    use crate::{ElementId, ElementKind, Stamp};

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
}
