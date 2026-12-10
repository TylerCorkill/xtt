---
type: adr
project: "[[xtt]]"
summary: "Users can turn on TOTP with ten single-use recovery codes; any sign-in for them yields a 10-minute mfa_pending session that counts as signed out until /auth/2fa swaps it for a full one, and five wrong codes revoke it."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# TOTP second factor with an mfa_pending session

## Context
SSO accounts ([[0030-sso-only-no-passwords]]) inherit the provider's security. Users who want more need an optional second factor that works with every provider. Accounts Phase 3 (`1700f19`).

## Decision
([totp.rs](../../crates/server/src/accounts/totp.rs), [AUTH.md](../AUTH.md))
- TOTP (SHA1, 6 digits, 30 s, ±1 step) via `totp-rs`; enrollment QR as SVG.
- Secrets sealed with `XTT_SECRET_KEY`, bound to the user id; **`last_step` blocks replay**.
- **Ten recovery codes** (80 bits, stored as sha256, single use).
- With TOTP on, any sign-in (OAuth callback, dev login) creates an **`mfa_pending` session**: 10 minutes, no sliding, **signed out** for `MaybeUser`, `RequireUser` and the WebSocket. `/login#2fa` posts to `POST /auth/2fa`, which swaps it for a new full session.
- **Five wrong codes** on a session (2FA or disable) revoke it (`ratelimit::KeyedLimiter`).

## Alternatives considered
No alternatives are recorded.

## Consequences
- One 2FA path for all providers.
- A lost authenticator plus lost recovery codes means account loss; there's no other reset.
- Pending sessions must be treated as signed out everywhere, including new extractors.
