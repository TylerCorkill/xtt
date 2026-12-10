---
type: adr
project: "[[xtt]]"
summary: "People sign in only through GitHub (OAuth2), Google or Apple (OIDC), each enabled when all its env vars are set, with state, nonce and PKCE sealed in an AES-GCM cookie, identities keyed by provider subject and never linked by email."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# SSO only (GitHub, Google, Apple), no passwords

## Context
Accounts needed sign-in without taking on password storage, reset email and breach risk. Accounts Phase 2 (`067da07`).

## Decision
([oauth.rs](../../crates/server/src/accounts/oauth.rs), [providers.rs](../../crates/server/src/accounts/providers.rs), [AUTH.md § SSO flow](../AUTH.md#sso-flow))
- **No passwords.** Providers: GitHub via `oauth2`, Google and Apple via `openidconnect` (JWKS, nonce). Each is on only when **all** its env vars are set; a partial set fails startup.
- `/auth/{p}/start?next=&intent=login|link` seals provider, state, nonce, PKCE verifier, `next` and intent into the `xtt_oauth` cookie with **AES-GCM under `XTT_SECRET_KEY`**; the callback is single-use.
- Users are identified by **`(provider, subject)`, never by email**; linking another provider is explicit from `/account`, and the last identity can't be removed.
- `next` is limited to `/b/…`, `/i/…` or `/account`.
- Apple: `form_post` callback (CSRF-exempt, state-protected, `SameSite=None` cookie), ES256 client secret signed per sign-in, name stored on first sign-in.
- `XTT_DEV_LOGIN=1` adds `POST /auth/dev {name}` for tests; startup refuses it on an https origin.
- Tested against a mock OIDC provider.

## Alternatives considered
- **Linking accounts by email:** rejected in AUTH.md because a provider that hands out unverified or recycled addresses would allow account takeover.
- Passwords: not recorded as considered; AUTH.md states "no passwords" as the strategy.

## Consequences
- No credential storage or reset flows.
- Each provider needs registration and secrets; Apple needs https on a real domain.
- Same person via two providers is two users unless they link.
- `XTT_SECRET_KEY` must stay stable, or in-flight flows and TOTP secrets break.
