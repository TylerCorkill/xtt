//! Board access control.
//!
//! A board with no `boards` row is unowned and public: every board made anonymously, and
//! every board from before accounts, stays that way forever. A board is *claimed* when a
//! signed-in user joins an id that has no data (seq 0) and no other peers; it then starts
//! private, and only its owner and members (all of whom can edit) may join. A public owned
//! board is open to everyone, like an unowned one.
//!
//! With `XTT_ALLOW_UNOWNED_BOARDS=0` (`allow_unowned` false) unowned boards are off: an
//! anonymous visitor can't create or open one (sign in required), a signed-in user can still
//! claim an empty one, and an unowned board that already has data is forbidden to everyone.
//!
//! The board actor keeps the board's [`Acl`] in memory and runs [`decide`] for every join,
//! so a claim can't race another joiner. The owner manages visibility, members and invites
//! over HTTP (`accounts/boards.rs`); after each write the actor reloads its ACL and closes
//! connected peers who are no longer allowed.

use std::collections::HashSet;
use xtt_protocol::ErrorCode;

pub type UserId = i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Private,
    Public,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Private => "private",
            Visibility::Public => "public",
        }
    }

    /// Anything unrecognized is treated as private (fail closed).
    pub fn parse(s: &str) -> Self {
        match s {
            "public" => Visibility::Public,
            _ => Visibility::Private,
        }
    }
}

/// An owned board's access list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Acl {
    pub owner: UserId,
    pub visibility: Visibility,
    /// Editors other than the owner.
    pub members: HashSet<UserId>,
}

impl Acl {
    /// A freshly claimed board: private, no members besides the owner.
    pub fn claimed(owner: UserId) -> Self {
        Self { owner, visibility: Visibility::Private, members: HashSet::new() }
    }

    pub fn is_member(&self, user: UserId) -> bool {
        user == self.owner || self.members.contains(&user)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Allow, and make `user` the owner of this (empty, unowned) board.
    Claim,
    NeedSignIn,
    Forbidden,
}

/// Why a join (or export) was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denied {
    SignInRequired,
    Forbidden,
}

impl Denied {
    pub fn error_code(self) -> ErrorCode {
        match self {
            Denied::SignInRequired => ErrorCode::SignInRequired,
            Denied::Forbidden => ErrorCode::Forbidden,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Denied::SignInRequired => "sign in to view this board",
            Denied::Forbidden => "you don't have access to this board",
        }
    }

    /// WebSocket close code: 4401 sign in, 4403 forbidden (terminal for the client).
    pub fn close_code(self) -> u16 {
        match self {
            Denied::SignInRequired => crate::ws::CLOSE_SIGN_IN,
            Denied::Forbidden => crate::ws::CLOSE_FORBIDDEN,
        }
    }

    /// Stable machine-readable name (HTTP JSON errors).
    pub fn slug(self) -> &'static str {
        match self {
            Denied::SignInRequired => "sign_in_required",
            Denied::Forbidden => "forbidden",
        }
    }
}

impl Decision {
    /// Access for a read that must not claim (export): `Claim` just means allowed.
    pub fn as_read(self) -> Result<(), Denied> {
        match self {
            Decision::Allow | Decision::Claim => Ok(()),
            Decision::NeedSignIn => Err(Denied::SignInRequired),
            Decision::Forbidden => Err(Denied::Forbidden),
        }
    }
}

/// Access for `user` (None: anonymous) to a board whose ACL is `acl` (None: unowned),
/// currently at `seq`, with `peers_empty` when nobody else is connected or joining.
/// `allow_unowned` is `Config::allow_unowned_boards`.
pub fn decide(acl: Option<&Acl>, user: Option<UserId>, seq: u64, peers_empty: bool, allow_unowned: bool) -> Decision {
    match (acl, user) {
        (None, Some(_)) if seq == 0 && peers_empty => Decision::Claim,
        (None, _) if allow_unowned => Decision::Allow,
        (None, None) => Decision::NeedSignIn,
        (None, Some(_)) => Decision::Forbidden,
        (Some(a), _) if a.visibility == Visibility::Public => Decision::Allow,
        (Some(_), None) => Decision::NeedSignIn,
        (Some(a), Some(u)) if a.is_member(u) => Decision::Allow,
        (Some(_), Some(_)) => Decision::Forbidden,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Decision::*;

    const OWNER: UserId = 1;
    const MEMBER: UserId = 2;
    const STRANGER: UserId = 3;

    fn acl(visibility: Visibility) -> Acl {
        Acl { owner: OWNER, visibility, members: HashSet::from([MEMBER]) }
    }

    /// Every combination of ACL, user, seq and peers.
    #[test]
    fn decide_table() {
        let private = acl(Visibility::Private);
        let public = acl(Visibility::Public);
        let users = [None, Some(OWNER), Some(MEMBER), Some(STRANGER)];
        for seq in [0, 5] {
            for peers_empty in [true, false] {
                for user in users {
                    // Unowned: claimed only by a signed-in user on an empty, unoccupied board.
                    let want = if user.is_some() && seq == 0 && peers_empty { Claim } else { Allow };
                    assert_eq!(
                        decide(None, user, seq, peers_empty, true),
                        want,
                        "unowned {user:?} {seq} {peers_empty}"
                    );

                    // Unowned boards off: a signed-in user still claims an empty one;
                    // otherwise anonymous → sign in, signed in → forbidden.
                    let want = match user {
                        Some(_) if seq == 0 && peers_empty => Claim,
                        None => NeedSignIn,
                        Some(_) => Forbidden,
                    };
                    assert_eq!(
                        decide(None, user, seq, peers_empty, false),
                        want,
                        "unowned off {user:?} {seq} {peers_empty}"
                    );

                    for allow_unowned in [true, false] {
                        // Public owned: open to everyone, never re-claimed.
                        assert_eq!(
                            decide(Some(&public), user, seq, peers_empty, allow_unowned),
                            Allow,
                            "public {user:?}"
                        );

                        // Private owned: owner and members only.
                        let want = match user {
                            None => NeedSignIn,
                            Some(OWNER | MEMBER) => Allow,
                            Some(_) => Forbidden,
                        };
                        assert_eq!(
                            decide(Some(&private), user, seq, peers_empty, allow_unowned),
                            want,
                            "private {user:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn read_access_never_claims() {
        assert_eq!(decide(None, Some(STRANGER), 0, true, true).as_read(), Ok(()));
        assert_eq!(decide(None, Some(STRANGER), 0, true, false).as_read(), Ok(()));
        assert_eq!(decide(None, None, 0, true, false).as_read(), Err(Denied::SignInRequired));
        assert_eq!(NeedSignIn.as_read(), Err(Denied::SignInRequired));
        assert_eq!(Forbidden.as_read(), Err(Denied::Forbidden));
    }

    #[test]
    fn visibility_round_trips_and_fails_closed() {
        for v in [Visibility::Private, Visibility::Public] {
            assert_eq!(Visibility::parse(v.as_str()), v);
        }
        assert_eq!(Visibility::parse("junk"), Visibility::Private);
    }
}
