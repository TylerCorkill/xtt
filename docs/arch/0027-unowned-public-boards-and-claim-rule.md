---
type: adr
project: "[[xtt]]"
summary: "Boards with no owner row are public; a signed-in user who joins an empty, unoccupied board claims it as private; and deployment switches can close signup and turn unowned boards off, as production does."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# Unowned boards are public; the first signed-in joiner of an empty board claims it

## Context
Before accounts, every board was an anonymous, public URL. Accounts Phase 4 (`3be4bb5`) added ownership without breaking existing boards or anonymous use. Production later needed to stop anonymous and unowned use entirely (`7fca552`, `72de606`).

## Decision
([acl.rs](../../crates/server/src/acl.rs), [ARCHITECTURE.md § Accounts and access](../ARCHITECTURE.md#accounts-and-access))
- `acl::decide(acl, user, seq, peers_empty, allow_unowned) → Allow | Claim | NeedSignIn | Forbidden` is a pure function, unit-tested over every combination.
- **No `boards` row means unowned and public**, forever. Existing and anonymous boards stay that way.
- **Claim rule:** a signed-in user joining a board id with **no data (seq 0) and no other peers** claims it, and it starts **private**. The claim is an `INSERT OR IGNORE` on the op writer, and the Welcome waits until it's durable.
- A private board admits its owner and members; a public one admits everyone.
- **Switches** (defaults open):
  - `XTT_ALLOW_SIGNUP=0`: unknown identities are refused; existing users still sign in.
  - `XTT_ALLOW_UNOWNED_BOARDS=0`: anonymous joins need sign-in (4401); a signed-in user's new board is still claimed; unowned boards that have data are refused to everyone (4401/4403), export and board info included.
- [fly.toml](../../fly.toml) sets both to `0` in production.

## Alternatives considered
No alternatives are recorded.

## Consequences
- Anonymous, link-only collaboration keeps working where allowed.
- With unowned boards off, pre-accounts boards become unreachable rather than claimable.
- Enforcement lives in the actor ([[0028-board-actor-enforces-access]]).
