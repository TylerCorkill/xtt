---
type: adr
project: "[[xtt]]"
summary: "When XTT_PUBLIC_ORIGIN is set, the server redirects pages on other hosts to it, answers 421 for API and WebSocket paths there, and refuses WebSocket upgrades whose Origin doesn't match, with /healthz exempt."
status: accepted
date: 2026-11-30
supersedes:
superseded_by:
---
# Enforce one canonical public origin

## Context
Fly's `<app>.fly.dev` hostname can't be disabled ([[0014-one-fly-machine-with-sqlite-volume]]). Serving the app on two origins splits cookies and lets other sites open WebSockets to the server. `e277e31` added host enforcement.

## Decision
([host.rs](../../crates/server/src/host.rs))
- `XTT_PUBLIC_ORIGIN` (unset by default; `https://xtt.me` in production). When set:
  - page requests on any other host get **301** to the public origin;
  - `/ws/*` and `/api/*` on other hosts get **421**;
  - WebSocket upgrades with a non-matching `Origin` get **403**;
  - `/healthz` is exempt so platform health checks work.
- Later, `/auth/*` is refused on non-canonical hosts too, and the same origin check backs CSRF protection ([[0025-origin-check-csrf]]).
- Unset keeps the open local-development behaviour.

## Alternatives considered
No alternatives are recorded.

## Consequences
- One origin for cookies, OAuth redirect URIs and WebSockets.
- Cross-site WebSocket hijacking is blocked.
- Staging or tunnels need their own `XTT_PUBLIC_ORIGIN`.
