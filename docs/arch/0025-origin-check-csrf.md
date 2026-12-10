---
type: adr
project: "[[xtt]]"
summary: "State-changing /api/* and /auth/* requests must carry an Origin matching the server's, backed by SameSite=Lax session cookies, except the Apple callback, which state protects."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Origin-header CSRF protection

## Context
Cookie-based sessions ([[0024-server-side-sessions-in-opaque-cookie]]) are sent automatically, so state-changing endpoints need CSRF protection. The server already enforces a canonical origin ([[0015-enforce-canonical-public-origin]]).

## Decision
([host.rs](../../crates/server/src/host.rs) `csrf_ok`, [AUTH.md](../AUTH.md))
- Non-GET `/api/*` and `/auth/*` requests must carry an **`Origin` matching** the server's origin, else they're refused.
- Session cookies are `SameSite=Lax` as a second layer.
- `/auth/*` is refused on non-canonical hosts.
- **Exception:** `/auth/{provider}/callback`, which Apple POSTs cross-site; the sealed `state` cookie protects it ([[0030-sso-only-no-passwords]]).
- Invite links redeem on POST only, so link previews can't use them ([[0032-hashed-expiring-invite-tokens]]).

## Alternatives considered
No alternatives are recorded.

## Consequences
- No CSRF tokens to thread through pages or forms.
- Relies on browsers sending `Origin` on non-GET requests, which current browsers do.
- Any new cross-site POST endpoint needs its own protection and an explicit exemption.
