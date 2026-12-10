---
type: adr
project: "[[xtt]]"
summary: "Board invite links carry a 32-byte random token, the database stores only its sha256, links expire after 7 days or on revoke, and they are redeemed by POST only."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Invite links store only a token hash and expire in 7 days

## Context
Owners of private boards ([[0027-unowned-public-boards-and-claim-rule]]) need to let people in without knowing their account ahead of time. Accounts Phase 5 (`b160dcb`).

## Decision
([accounts/boards.rs](../../crates/server/src/accounts/boards.rs), [invite.astro](../../frontend/src/pages/invite.astro))
- Links are `/i/{token}` with a **32-byte random token**; `board_invites` keys on its **sha256** (its hex is the invite id in the API).
- **Expire after 7 days** (`INVITE_TTL`) or when revoked.
- **Redeemed by POST only** (`POST /api/invites/{token}/accept`), so link previews and crawlers can't use them. Signed-out visitors go to `/login?next=`.
- Accepting makes the user a permanent member; it's idempotent (404 unknown, 410 expired/revoked).
- Removing a member revokes their live sockets ([[0028-board-actor-enforces-access]]).

## Alternatives considered
No alternatives are recorded.

## Consequences
- A database leak doesn't expose usable invite links.
- Owners can't re-show a link after creating it; they make a new one.
- Membership outlives the link.
