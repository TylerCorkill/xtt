---
type: adr
project: "[[xtt]]"
summary: "The board actor holds its board's ACL and decides every join and export, closing refused or revoked sockets with 4401 or 4403, and ACL writes and deletes go through the actor so access changes take effect on live connections."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# The board actor enforces access, including live revocation

## Context
Access checks done in HTTP handlers could race claims and membership changes, and wouldn't affect sockets already connected. The actor is already the single writer for its board ([[0005-one-single-writer-actor-per-board]]). Accounts Phases 4 and 5 (`3be4bb5`, `b160dcb`).

## Decision
([board.rs](../../crates/server/src/board.rs), [accounts/boards.rs](../../crates/server/src/accounts/boards.rs))
- The actor loads the ACL (`boards`, `board_members`) and runs `acl::decide` ([[0027-unowned-public-boards-and-claim-rule]]) for **every join and export**.
- Refusals send `Error{SignInRequired|Forbidden}` and close **4401** (sign in) or **4403** (forbidden). The client treats both as terminal and shows `#access-gate`. Protocol v3.
- Owner-only endpoints (visibility, title, members, invites) write the DB, then send `BoardCmd::AclChanged`; the actor reloads and **revokes** peers no longer allowed via `PeerTx::revoke` (4401/4403 rather than 1013).
- **Delete** goes through the actor (`BoardCmd::Delete`): it closes every peer, flushes queued writes, deletes ops, snapshots, invites, members and the board row in one transaction, then stops.
- Export and `GET /api/boards/{id}/thumbnail` decide access the same way (actor if running, else DB).
- Management endpoints answer 403 for unowned boards too, so private boards aren't revealed.

## Alternatives considered
No alternatives are recorded. AUTH.md gives the reason: checks in the actor "can't race board claims or membership changes".

## Consequences
- Removing a member or going private kicks the affected sockets immediately.
- Every ACL mutation must notify the actor.
- The client needs a terminal state for 4401/4403, in the `sync_ui` key.
