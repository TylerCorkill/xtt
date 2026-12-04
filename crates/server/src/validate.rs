//! Input validation for board ids, op batches, presence and names.
//! Runs in the connection task, so the board actor only sees well-formed input.

use xtt_doc::{ClientId, Op, ValidationError};
use xtt_protocol::{ErrorCode, Presence};

pub const MAX_OPS_PER_BATCH: usize = 2000;
pub const MAX_NAME_CHARS: usize = 64;
pub const MAX_TOOL_CHARS: usize = 64;
pub const MAX_SELECTION: usize = 10_000;

/// 1–64 chars of `[A-Za-z0-9_-]`.
pub fn valid_board_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Trim and truncate a display name; empty becomes "Anonymous".
pub fn sanitize_name(name: &str) -> String {
    let n: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    if n.is_empty() { "Anonymous".into() } else { n }
}

#[derive(Debug, PartialEq)]
pub struct Invalid {
    pub code: ErrorCode,
    pub message: String,
}

fn bad(code: ErrorCode, message: impl Into<String>) -> Invalid {
    Invalid {
        code,
        message: message.into(),
    }
}

/// Validate a batch from `client`: batch size here, per-op structure via
/// `xtt_doc::Op::validate_from` (finite/in-range numbers, ≤10k points, ≤20k bytes of text,
/// valid z keys, sane lamport, and the stamp must carry the sender's client id).
pub fn validate_ops(client: ClientId, ops: &[Op]) -> Result<(), Invalid> {
    if ops.len() > MAX_OPS_PER_BATCH {
        return Err(bad(
            ErrorCode::TooLarge,
            format!("batch has {} ops (max {MAX_OPS_PER_BATCH})", ops.len()),
        ));
    }
    for (i, op) in ops.iter().enumerate() {
        if let Err(e) = op.validate_from(client) {
            let code = match e {
                ValidationError::TooLarge(_) => ErrorCode::TooLarge,
                _ => ErrorCode::BadMessage,
            };
            return Err(bad(code, format!("op {i}: {e}")));
        }
    }
    Ok(())
}

/// Presence is best-effort: invalid presence is dropped, never an error.
pub fn presence_ok(p: &Presence) -> bool {
    let cursor_ok = p.cursor.is_none_or(|[x, y]| x.is_finite() && y.is_finite());
    let vp_ok = p
        .viewport
        .is_none_or(|r| [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()));
    let tool_ok = p
        .tool
        .as_ref()
        .is_none_or(|t| t.chars().count() <= MAX_TOOL_CHARS);
    cursor_ok && vp_ok && tool_ok && p.selection.len() <= MAX_SELECTION
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::{ElementId, ElementKind, Field, Point, Stamp};

    #[test]
    fn board_ids() {
        assert!(valid_board_id("abc-DEF_123"));
        assert!(valid_board_id(&"a".repeat(64)));
        assert!(!valid_board_id(""));
        assert!(!valid_board_id(&"a".repeat(65)));
        assert!(!valid_board_id("a/b"));
        assert!(!valid_board_id("a.b"));
        assert!(!valid_board_id("ünï"));
    }

    #[test]
    fn ops_checks() {
        let id = ElementId::new();
        let s = Stamp {
            lamport: 1,
            client: 5,
        };
        let ok = Op::Create {
            id,
            kind: ElementKind::Rectangle,
            stamp: s,
            fields: vec![Field::Z("a".into())],
        };
        assert!(validate_ops(5, std::slice::from_ref(&ok)).is_ok());
        assert_eq!(
            validate_ops(6, std::slice::from_ref(&ok)).unwrap_err().code,
            ErrorCode::BadMessage
        );
        assert_eq!(
            validate_ops(5, &vec![ok; MAX_OPS_PER_BATCH + 1])
                .unwrap_err()
                .code,
            ErrorCode::TooLarge
        );
        let nan = Op::Set {
            id,
            stamp: s,
            field: Field::Opacity(f32::NAN),
        };
        assert_eq!(
            validate_ops(5, &[nan]).unwrap_err().code,
            ErrorCode::BadMessage
        );
        let pts = Op::Set {
            id,
            stamp: s,
            field: Field::Points(vec![Point::default(); 10_001]),
        };
        assert_eq!(
            validate_ops(5, &[pts]).unwrap_err().code,
            ErrorCode::TooLarge
        );
    }

    #[test]
    fn presence_must_be_finite_and_small() {
        let rect = |w: f32| xtt_protocol::Rect {
            x: 0.0,
            y: 0.0,
            w,
            h: 1.0,
        };
        let p = |viewport, tool: &str| Presence {
            cursor: Some([1.0, 2.0]),
            selection: vec![],
            viewport: Some(viewport),
            tool: Some(tool.into()),
        };
        assert!(presence_ok(&p(rect(5.0), "pen")));
        assert!(!presence_ok(&p(rect(f32::INFINITY), "pen")));
        assert!(!presence_ok(&p(rect(5.0), &"t".repeat(MAX_TOOL_CHARS + 1))));
    }

    #[test]
    fn names() {
        assert_eq!(sanitize_name("  "), "Anonymous");
        assert_eq!(sanitize_name(&"x".repeat(100)).len(), MAX_NAME_CHARS);
    }
}
