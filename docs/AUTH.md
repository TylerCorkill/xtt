# Authentication and access

This doc covers how xtt signs people in, how it decides who can open a board, and how to
configure sign-in locally and in production. `docs/ARCHITECTURE.md` has the short version.
The code is in `crates/server/src/accounts/`, `acl.rs` and `host.rs`.

## Strategy at a glance

* **Accounts are optional.** Unless you turn unowned boards off, an anonymous visitor can
  create and edit public boards with no account. Signing in lets you own private boards,
  invite people and use the account page.
* **No passwords.** People sign in with an SSO provider: GitHub (OAuth2), Google (OIDC) or
  Apple (OIDC). There is also a dev-only login for tests. A second factor (TOTP) is
  optional.
* **Server-side sessions.** The browser holds an opaque random token in an `HttpOnly`
  cookie, and the database keeps only the token's sha256. There are no JWTs to revoke and
  no client-readable auth state.
* **One secret key.** `XTT_SECRET_KEY` encrypts (AES-256-GCM) the short-lived OAuth flow
  cookie and the TOTP secrets at rest. Each use derives its own subkey.
* **Access is decided by the board actor.** Each board's single-writer actor holds that
  board's ACL and checks every WebSocket join and export, so access checks can't race
  board claims or membership changes.
* **CSRF protection uses `Origin`.** State-changing `/api/*` and `/auth/*` requests must
  carry a matching `Origin`. Session cookies are also `SameSite=Lax`.

## Identities and users

| Table | Holds |
|---|---|
| `users` | `id`, `display_name`, `email` (a verified address only, or null) |
| `identities` | `(provider, subject) → user_id`. `subject` is the provider's stable account id |
| `sessions` | `token_hash` (sha256), `user_id`, `mfa_pending`, `created_at`, `expires_at`, `last_seen` |
| `totp` | `secret_enc` (sealed), `enabled`, `last_step` |
| `recovery_codes` | sha256 of each code, `used_at` |
| `boards`, `board_members`, `board_invites` | ownership, visibility, members, invite token hashes |

Rules:

* A user is identified by `(provider, subject)`, **never by email**. Signing in with
  Google and with GitHub under the same address makes two users unless you link them. This
  stops an account takeover through a provider that hands out unverified or recycled
  addresses.
* **Linking is explicit.** A signed-in user links another provider from `/account`, which
  starts the flow with `intent=link`. Each user can have one identity per provider. An
  identity already linked to another user is refused (`identity_in_use`).
* **Unlinking** (`DELETE /api/me/identities/{provider}`) refuses to remove the last identity
  (409 `last_identity`), so nobody is locked out of their own account.
* **Sign-up** happens on the first sign-in with an unknown identity. With
  `XTT_ALLOW_SIGNUP=0` that sign-in is refused (`signup_disabled`), and existing users still
  sign in.
* **Display names** come from the provider's name, then its email, then "GitHub user" and
  similar. Apple sends the name only on the first sign-in, in the callback's `user` form
  field.

## Sessions

`accounts/session.rs`.

* The cookie is `xtt_session=<32 random bytes, base64url>; Path=/; HttpOnly; SameSite=Lax`,
  with `Secure` added when `XTT_PUBLIC_ORIGIN` is https.
* The DB stores only `sha256(token)`, so a leaked database can't be replayed as cookies.
* Lifetime: 30 days from last use. `last_seen`/`expires_at` slide forward at most once a
  minute. The DB expiry is authoritative; the cookie's `Max-Age` is set long so it never
  has to be re-sent.
* Signing in replaces any session the browser already had. `POST /auth/logout` deletes the
  session row and clears the cookie.
* Extractors: `MaybeUser` (optional) and `RequireUser` (401 otherwise). Both treat an
  `mfa_pending` session as signed out. The WebSocket upgrade resolves the session from the
  same cookie before upgrading, with the same rule.
* `GET /api/auth/config` always answers 200 with
  `{enabled_providers, allow_signup, user, mfa_pending}`. Pages call it instead of
  `/api/me` so a signed-out visitor doesn't log a 401.

## SSO flow

`accounts/oauth.rs` runs the flow for every provider. `accounts/providers.rs` has the
provider-specific code.

```
browser                         xtt                                  provider
  │ GET /auth/{p}/start?next=…&intent=login|link                       │
  │──────────────────────────────▶│ new state, nonce, PKCE verifier    │
  │                               │ seal {provider,state,nonce,pkce,   │
  │                               │       next,link?,exp} → xtt_oauth  │
  │◀── 302 to provider + Set-Cookie xtt_oauth (Path=/auth/, 10 min) ───│
  │──────────────────────────────────────────────────────────────────▶│ user consents
  │◀────────────────────── redirect (Apple: cross-site form POST) ─────│
  │ GET|POST /auth/{p}/callback?code&state                             │
  │──────────────────────────────▶│ open cookie, check provider, expiry│
  │                               │ constant-time compare state        │
  │                               │ exchange code + PKCE ─────────────▶│
  │                               │ verify id_token (iss, aud, exp,    │
  │                               │   nonce) / GitHub /user + /emails  │
  │                               │ sign in, sign up, or link          │
  │◀── 302 to next (or /login#2fa) + Set-Cookie xtt_session ───────────│
```

Details:

* **Single use.** The callback always clears `xtt_oauth`, whether it succeeded or not.
* **`next` is restricted** to `/b/…`, `/i/…` or `/account` (`safe_next`). Anything else,
  including `//host`, absolute URLs, backslashes and `..`, becomes `/`. This prevents open
  redirects.
* **Linking without the session cookie.** For `intent=link`, the flow cookie records the
  sha256 of the session that started it. The callback checks that session is still live
  and not `mfa_pending`, because Apple's cross-site POST doesn't carry the `Lax` session
  cookie.
* **Scopes:** GitHub `read:user user:email` (the email is best-effort: the primary,
  verified address); Google `email profile`; Apple `name email` with
  `response_mode=form_post`. An OIDC email is stored only when `email_verified` is true.
* **Apple's client secret** is an ES256 JWT, valid for 5 minutes, signed per sign-in with
  the `.p8` key.
* **Errors** redirect to `/login#error=<code>`, or `/account#error=<code>` for a link:
  `bad_state`, `denied`, `provider_error`, `sign_in_failed`, `signup_disabled`,
  `not_signed_in`, `identity_in_use`, `provider_already_linked`.
* **Flow cookie attributes:** `SameSite=Lax` for GitHub and Google (they return with a
  top-level GET), with `Secure` when the site or auth base is https. Apple uses
  `SameSite=None; Secure`, because only that comes back on a cross-site POST, so Apple
  needs https.

## Two-factor authentication (TOTP)

`accounts/totp.rs`. RFC 6238: SHA1, 6 digits, 30 s steps, ±1 step of drift.

* **Setup** (`/account`): `POST /api/me/totp/setup` stores a new secret (160 bits, sealed
  with `XTT_SECRET_KEY` and bound to the user id) that isn't enabled yet, and returns the
  `otpauth://` URI plus a QR SVG. `POST /api/me/totp/enable {code}` turns it on and returns
  **10 recovery codes**, shown once. Each code is 80 random bits in Crockford base32, and
  only its sha256 is stored.
* **Disable:** `POST /api/me/totp/disable {code}` accepts a TOTP code or a recovery code.
* **Sign-in with TOTP on:** every first-factor sign-in (SSO or dev) issues an
  **`mfa_pending`** session. It lasts 10 minutes, doesn't slide, and counts as signed out
  everywhere. The browser goes to `/login?next=…#2fa`, which posts the code to
  `POST /auth/2fa {code}`. A correct code deletes the pending session and issues a **new**
  full one, under a new token.
* **Replay:** `last_step` records the last accepted time step, so a code can't be used
  twice, even within its window. Recovery codes are single-use.
* **Brute force:** wrong codes on `/auth/2fa` and `disable` count against the session (a
  keyed token bucket of 5, refilling one every 10 minutes). Running out revokes the
  session, and the user has to sign in again.

## Board access

`acl.rs` (`decide`, pure and table-tested), `board.rs` (the actor) and
`accounts/boards.rs` (management API).

| Board state | Anonymous | Signed in, not a member | Owner / member |
|---|---|---|---|
| Unowned, `XTT_ALLOW_UNOWNED_BOARDS=1` (default) | allow | allow (claims it if empty) | n/a |
| Unowned, `XTT_ALLOW_UNOWNED_BOARDS=0` | 4401 sign in | claims it if empty, else 4403 | n/a |
| Owned, public | allow | allow | allow |
| Owned, private | 4401 sign in | 4403 forbidden | allow |

* **Claim rule:** a signed-in user who joins a board id with no data (seq 0) and no other
  peers becomes its owner, and the board starts **private**. Boards created anonymously,
  and boards from before accounts existed, stay unowned and public.
* Every member can edit. There are no read-only roles.
* Refused sockets get `Error{SignInRequired|Forbidden}` and close with **4401** or **4403**.
  The client treats both as terminal (no reconnect) and shows `#access-gate`. Exports and
  `GET /api/boards/{id}` use the same decision but never claim.
* **Management** (owner only): `PATCH /api/boards/{id} {visibility}`, `DELETE`, member
  removal, and invite links. Non-owners get 403, even on unowned boards, so the API
  doesn't reveal which private boards exist.
* **Invites:** `/i/{token}` holds 32 random bytes, and only their sha256 is stored. A link
  works for anyone until it expires (7 days) or is revoked, and grants permanent
  membership. Redeeming happens only on `POST /api/invites/{token}/accept`, so link
  previews and crawlers can't use it.
* **Revocation is live.** After any access change, the endpoint sends the actor
  `BoardCmd::AclChanged`. The actor reloads the ACL and closes peers who lost access with
  4401/4403.

## Request-level protections

`host.rs`.

* **CSRF:** non-GET/HEAD/OPTIONS requests to `/api/*` and `/auth/*` need an `Origin` that
  matches `XTT_PUBLIC_ORIGIN`, or the request's `Host` when no public origin is set. The
  only exception is `/auth/{provider}/callback`, which the sealed `state` protects.
* **Canonical host:** with `XTT_PUBLIC_ORIGIN` set, other hostnames (such as
  `<app>.fly.dev`) are redirected for pages and refused for `/ws/*`, `/api/*` and
  `/auth/*`. WebSocket upgrades must carry a matching `Origin`, so other sites can't open
  sockets with a visitor's cookie. `/healthz` is exempt.

## Configuration reference

| Variable | Default | Notes |
|---|---|---|
| `XTT_SECRET_KEY` | unset | Base64 (standard or URL-safe), exactly 32 bytes. **Required** once any sign-in method is on. |
| `XTT_PUBLIC_ORIGIN` | unset | e.g. `https://xtt.me`. Enables the canonical-host checks and `Secure` cookies. |
| `XTT_AUTH_BASE_URL` | `XTT_PUBLIC_ORIGIN` | Base for redirect URIs. Required (directly or through the public origin) when an SSO provider is on. |
| `XTT_ALLOW_SIGNUP` | `1` | `0`: unknown identities are refused, existing users still sign in. |
| `XTT_ALLOW_UNOWNED_BOARDS` | `1` | `0`: anonymous users must sign in; unowned boards with data are refused to everyone. |
| `XTT_DEV_LOGIN` | `0` | `1` enables `POST /auth/dev {name}`. Startup refuses it when the public origin is https. |
| `XTT_GITHUB_CLIENT_ID`, `XTT_GITHUB_CLIENT_SECRET` | unset | GitHub. |
| `XTT_GOOGLE_CLIENT_ID`, `XTT_GOOGLE_CLIENT_SECRET` | unset | Google. |
| `XTT_APPLE_CLIENT_ID`, `XTT_APPLE_TEAM_ID`, `XTT_APPLE_KEY_ID`, `XTT_APPLE_KEY_PATH` | unset | Apple. The client id is the **Services ID**; the key path points at the `.p8` file. |

Booleans accept `1/0`, `true/false`, `yes/no` and `on/off`. Startup fails, with a message
naming the variable, when:

* a provider's variables are only partly set;
* a sign-in method is on without `XTT_SECRET_KEY`, or the key isn't 32 bytes;
* an SSO provider is on without `XTT_AUTH_BASE_URL` or `XTT_PUBLIC_ORIGIN`;
* the Apple `.p8` isn't an EC private key;
* dev login is combined with an https public origin.

Startup also warns when Apple is on without an https base URL.

**Keep `XTT_SECRET_KEY` stable.** Changing it breaks OAuth flows in progress and makes
every stored TOTP secret unreadable, so users with 2FA would have to use a recovery code.
Sessions don't depend on it.

## Setup

### 1. Local, no SSO apps (dev login)

```sh
export XTT_SECRET_KEY=$(openssl rand -base64 32)   # keep it to survive restarts
XTT_DEV_LOGIN=1 make dev
```

Open http://127.0.0.1:8080/login and type any name. A new name creates that user. Use two
browser profiles to test sharing between users. TOTP works here too.

In a worktree, if port 8080 is already taken, add `XTT_ADDR=127.0.0.1:8081` and use that
port everywhere below.

### 2. Local with real providers

Redirect URIs are `<XTT_AUTH_BASE_URL>/auth/<provider>/callback`. **Browse on exactly the
same host as the base URL.** The flow cookie is set on the host you started from, so
starting on `localhost` with a callback on `127.0.0.1` fails with `bad_state`.

```sh
export XTT_SECRET_KEY=…                       # from above
export XTT_AUTH_BASE_URL=http://127.0.0.1:8080
export XTT_GITHUB_CLIENT_ID=… XTT_GITHUB_CLIENT_SECRET=…
export XTT_GOOGLE_CLIENT_ID=… XTT_GOOGLE_CLIENT_SECRET=…
make dev
```

**GitHub:** Settings → Developer settings → OAuth Apps → New OAuth App. Set the homepage
to your base URL and the callback to `http://127.0.0.1:8080/auth/github/callback`. Copy
the client id and generate a client secret. An OAuth App allows only one callback URL, so
make one app per environment (local, staging, production).

**Google:** Google Cloud console → APIs & Services:
1. Configure the OAuth consent screen. External, with the `openid`, `email` and `profile`
   scopes. Add yourself as a test user while it's in testing.
2. Credentials → Create credentials → OAuth client ID → **Web application**.
3. Add the authorized redirect URI `http://127.0.0.1:8080/auth/google/callback`. Google
   allows plain http only for localhost/127.0.0.1. Add the production URI to the same
   client or to a separate one.

**Apple** won't work on plain http or localhost: its flow cookie must be `Secure`, and
Apple only redirects to registered https domains. Test it on staging, or through an https
tunnel, with `XTT_AUTH_BASE_URL` (and ideally `XTT_PUBLIC_ORIGIN`) set to the tunnel's URL.

### 3. Sign in with Apple

In the Apple Developer account (Certificates, Identifiers & Profiles):
1. **App ID** (Identifiers → App IDs) with the *Sign in with Apple* capability. Note the
   **Team ID** shown at the top right.
2. **Services ID** (Identifiers → Services IDs), e.g. `me.xtt.web`. This is
   `XTT_APPLE_CLIENT_ID`. Enable Sign in with Apple, choose the App ID as primary, and add:
   * Domains: `xtt.me`
   * Return URLs: `https://xtt.me/auth/apple/callback`
3. **Key** (Keys → +) with Sign in with Apple enabled for that App ID. Download the
   `AuthKey_XXXXXXXXXX.p8`. Apple lets you download it only once. The `XXXXXXXXXX` part is
   `XTT_APPLE_KEY_ID`.

```sh
XTT_APPLE_CLIENT_ID=me.xtt.web
XTT_APPLE_TEAM_ID=ABCDE12345
XTT_APPLE_KEY_ID=XXXXXXXXXX
XTT_APPLE_KEY_PATH=/data/apple.p8
```

Apple sends the user's name only on the first authorization. To test the first sign-in
again, remove the app under appleid.apple.com → Sign-In and Security → Sign in with Apple.

### 4. Production (Fly.io)

`fly.toml` already sets `XTT_PUBLIC_ORIGIN`, `XTT_ALLOW_SIGNUP` and
`XTT_ALLOW_UNOWNED_BOARDS` in `[env]`. Put the secrets in with `fly secrets set`. Each
call restarts the machine, so pass everything in one call where you can:

```sh
fly secrets set \
  XTT_SECRET_KEY=$(openssl rand -base64 32) \
  XTT_GITHUB_CLIENT_ID=… XTT_GITHUB_CLIENT_SECRET=… \
  XTT_GOOGLE_CLIENT_ID=… XTT_GOOGLE_CLIENT_SECRET=… \
  XTT_APPLE_CLIENT_ID=me.xtt.web XTT_APPLE_TEAM_ID=… XTT_APPLE_KEY_ID=… \
  XTT_APPLE_KEY_PATH=/data/apple.p8
```

Before setting `XTT_APPLE_KEY_PATH`, upload the `.p8` to the volume:

```sh
fly ssh sftp shell
» put AuthKey_XXXXXXXXXX.p8 /data/apple.p8
```

Register these redirect URIs, which use `XTT_AUTH_BASE_URL`, defaulting to the public
origin:

```
https://xtt.me/auth/github/callback
https://xtt.me/auth/google/callback
https://xtt.me/auth/apple/callback
```

Checklist:
- [ ] `XTT_SECRET_KEY` is set and backed up somewhere safe (a password manager).
- [ ] `XTT_PUBLIC_ORIGIN` is https, which makes cookies `Secure`.
- [ ] `XTT_DEV_LOGIN` is **not** set. The server refuses to start with it anyway.
- [ ] Each provider's redirect URI matches exactly, including the scheme and no trailing
      slash.
- [ ] Decide on `XTT_ALLOW_SIGNUP` (open or invite-only instance) and
      `XTT_ALLOW_UNOWNED_BOARDS` (whether anonymous boards are allowed). To flip either
      without a deploy, run `fly secrets set XTT_ALLOW_SIGNUP=0`. A secret overrides the
      `[env]` value, and `fly secrets unset` reverts it.
- [ ] Sign in with each provider, enable TOTP on a test account, and sign in again through
      `/login#2fa`.

To check which providers are on, run `curl https://xtt.me/api/auth/config`.

## Troubleshooting

| Symptom | Cause |
|---|---|
| `/login#error=bad_state` | The flow cookie was missing or expired: you started on a different host from the callback's, waited more than 10 minutes, or (for Apple) used http. |
| `/login#error=sign_in_failed` | The code exchange or token verification failed: wrong client secret, a redirect URI mismatch, a clock skewed by minutes, or an Apple key/team/Services ID mismatch. The server logs it at `warn` with the reason. |
| `signup_disabled` | `XTT_ALLOW_SIGNUP=0` and this identity isn't linked to an existing user. Sign in with an identity that is, or open sign-up temporarily. |
| `identity_in_use` while linking | That provider account already belongs to another xtt user. Sign in as that user and unlink it first (each user must keep one identity). |
| 403 on a POST to `/api/*` | `Origin` mismatch: the page was served from a different host or port than `XTT_PUBLIC_ORIGIN`. |
| Provider button missing on `/login` | Its variables aren't all set. Check `/api/auth/config`. |
| Users with 2FA can't sign in after a deploy | `XTT_SECRET_KEY` changed. Restore the old key; otherwise they need their recovery codes. |
| Startup error naming an `XTT_*` variable | See the startup checks in [Configuration reference](#configuration-reference). |

## Tests

* `crates/server/tests/accounts.rs`, `totp.rs`, `boards.rs`, `acl.rs`, `host.rs`: the HTTP
  and WebSocket behavior.
* `crates/server/tests/oauth.rs`: the whole SSO flow against a mock OIDC provider, whose
  endpoint URLs are overridden in `Config`.
* `tests/e2e/specs/accounts.spec.ts`: browser sign-in, TOTP and sharing, using dev login. The
  spawned e2e server sets `XTT_DEV_LOGIN=1` and `XTT_SECRET_KEY`. With `XTT_E2E_URL`,
  start your server with both or the spec skips.
