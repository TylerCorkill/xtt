---
type: adr
project: "[[xtt]]"
summary: "Sign-in creates a server-side session: the browser holds 32 random bytes in an HttpOnly SameSite=Lax cookie, the database keeps only their sha256, and sessions last 30 days from last use."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Server-side sessions in an opaque cookie

## Context
Accounts Phase 1 (`bfbae4d`) needed a way to know who is signed in on HTTP requests and on the WebSocket upgrade, with immediate revocation (sign-out, TOTP lockout, removed access).

## Decision
([session.rs](../../crates/server/src/accounts/session.rs), [AUTH.md § Sessions](../AUTH.md#sessions))
- Cookie `xtt_session=<32 random bytes, base64url>; Path=/; HttpOnly; SameSite=Lax`, plus `Secure` when the public origin is https.
- The `sessions` table stores only **`sha256(token)`**, so a leaked database can't be replayed as cookies.
- **30 days from last use**; `last_seen`/`expires_at` slide at most once a minute. The DB expiry is authoritative.
- Signing in replaces any existing session; `POST /auth/logout` deletes the row.
- `MaybeUser` / `RequireUser` extractors; the WebSocket upgrade resolves the same cookie. Identity never travels in `Hello`.
- `mfa_pending` sessions count as signed out everywhere ([[0031-totp-with-mfa-pending-session]]).

## Alternatives considered
- **JWTs:** AUTH.md's strategy section names the reason for opaque sessions: "no JWTs to revoke and no client-readable auth state". Revocation is a row delete.

## Consequences
- Every authenticated request costs a DB lookup.
- Revocation is instant and total.
- Sessions survive restarts; they live in the same SQLite database as boards.
