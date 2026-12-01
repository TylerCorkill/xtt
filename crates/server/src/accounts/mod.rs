//! Optional accounts: users, linked sign-in identities and cookie sessions.
//!
//! Anonymous use is unaffected: nothing on the board or WebSocket path requires a session.
//! Accounts are never linked automatically by email; a signed-in user links more
//! providers explicitly.
//!
//! * `db` — account queries, straight to the pool (not the op/snapshot writer tasks).
//! * `session` — the `xtt_session` cookie, sliding expiry, and the `MaybeUser` /
//!   `RequireUser` extractors.
//! * `routes` — `/api/me`, `/api/auth/config`, `/auth/logout`, `/auth/dev`.
//! * `oauth` — `/auth/{provider}/start|callback` and unlinking; `providers` — the GitHub,
//!   Google and Apple halves of it; `crypto` — sealing with `XTT_SECRET_KEY`.
//! * `totp` — optional TOTP second factor, recovery codes, and `/auth/2fa`.
//! * `boards` — owners manage their boards: visibility, invite links, members, deletion.
//!
//! `XTT_ALLOW_SIGNUP=0` closes account creation: a sign-in whose identity isn't already
//! linked to a user is refused, while existing users keep signing in.

pub mod boards;
pub mod crypto;
pub mod db;
pub mod oauth;
pub mod providers;
pub mod routes;
pub mod session;
pub mod totp;
