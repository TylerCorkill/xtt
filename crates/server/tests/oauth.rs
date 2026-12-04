//! SSO flow against a mock OpenID Connect provider: a tiny axum server with a token
//! endpoint and JWKS, wired in as "google" through the overridable endpoint URLs.
//!
//! Covers a good login, a bad nonce, a bad state, linking (including an identity that
//! belongs to someone else) and unlinking.

mod common;

use axum::extract::{Form, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use xtt_server::Config;
use xtt_server::config::{AppleConfig, GithubConfig, OidcConfig, Secret};

const CLIENT_ID: &str = "mock-client";
const CLIENT_SECRET: &str = "mock-secret";
const KID: &str = "k1";
/// Throwaway RSA key for signing mock id_tokens, and its modulus (base64url).
const RSA_PEM: &str = include_str!("fixtures/mock_oidc_rsa.pem");
const RSA_N: &str = include_str!("fixtures/mock_oidc_rsa.n");

const APPLE_CLIENT_ID: &str = "me.xtt.test";
/// Throwaway P-256 key standing in for Apple's `.p8`.
const APPLE_P8: &str = include_str!("fixtures/mock_apple_key.p8");
const APPLE_PUB: &str = include_str!("fixtures/mock_apple_key.pub");

/// Apple's token endpoint accepts an ES256 JWT from the team about the Services ID.
fn apple_secret_ok(jwt: &str) -> bool {
    let mut v = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::ES256);
    v.set_audience(&["https://appleid.apple.com"]);
    v.set_issuer(&["TEAM"]);
    v.sub = Some(APPLE_CLIENT_ID.into());
    let key = jsonwebtoken::DecodingKey::from_ec_pem(APPLE_PUB.as_bytes()).unwrap();
    jsonwebtoken::decode::<Value>(jwt, &key, &v).is_ok()
        && jsonwebtoken::decode_header(jwt).is_ok_and(|h| h.kid.as_deref() == Some("KEYID"))
}

// ---- mock provider ----

#[derive(Clone)]
struct Grant {
    sub: String,
    /// What the id_token claims as its nonce.
    nonce: String,
    /// The PKCE challenge from the authorization request; the token request must match it.
    challenge: String,
    name: Option<String>,
    email: Option<String>,
}

#[derive(Default)]
struct MockState {
    issuer: String,
    grants: HashMap<String, Grant>,
    token_calls: usize,
}

type Mock = Arc<Mutex<MockState>>;

async fn mock_token(
    State(m): State<Mock>,
    Form(f): Form<HashMap<String, String>>,
) -> (axum::http::StatusCode, Json<Value>) {
    let bad = |e: &str| {
        (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({ "error": e })),
        )
    };
    let mut m = m.lock().unwrap();
    m.token_calls += 1;
    let client_ok = match f.get("client_id").map(String::as_str) {
        Some(CLIENT_ID) => f.get("client_secret").map(String::as_str) == Some(CLIENT_SECRET),
        Some(APPLE_CLIENT_ID) => f.get("client_secret").is_some_and(|s| apple_secret_ok(s)),
        _ => false,
    };
    if !client_ok || f.get("grant_type").map(String::as_str) != Some("authorization_code") {
        return bad("invalid_client");
    }
    let aud = f["client_id"].clone();
    let Some(g) = f.get("code").and_then(|c| m.grants.remove(c)) else {
        return bad("invalid_grant");
    };
    let verifier = f.get("code_verifier").cloned().unwrap_or_default();
    if URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) != g.challenge {
        return bad("invalid_grant");
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut claims = json!({
        "iss": m.issuer, "aud": aud, "sub": g.sub, "nonce": g.nonce,
        "iat": now, "exp": now + 300,
    });
    if let Some(n) = g.name {
        claims["name"] = json!(n);
    }
    if let Some(e) = g.email {
        claims["email"] = json!(e);
        // Apple sends this as a string.
        claims["email_verified"] = if aud == APPLE_CLIENT_ID {
            json!("true")
        } else {
            json!(true)
        };
    }
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
    header.kid = Some(KID.into());
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(RSA_PEM.as_bytes()).unwrap();
    let id_token = jsonwebtoken::encode(&header, &claims, &key).unwrap();
    (
        axum::http::StatusCode::OK,
        Json(json!({
            "access_token": "at", "token_type": "Bearer", "expires_in": 3600,
            "id_token": id_token,
        })),
    )
}

async fn mock_jwks() -> Json<Value> {
    Json(json!({ "keys": [{
        "kty": "RSA", "kid": KID, "use": "sig", "alg": "RS256",
        "n": RSA_N.trim(), "e": "AQAB",
    }]}))
}

/// GitHub's token endpoint. The code picks the answer: `gh-denied` an OAuth error,
/// `gh-parse` a 200 that isn't a token, `gh-other` an empty 500; any other code is
/// exchanged for an access token equal to it.
async fn mock_gh_token(
    h: axum::http::HeaderMap,
    Form(f): Form<HashMap<String, String>>,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    // The client authenticates with HTTP Basic.
    let basic =
        base64::engine::general_purpose::STANDARD.encode(format!("{CLIENT_ID}:{CLIENT_SECRET}"));
    let auth = h.get("authorization").and_then(|v| v.to_str().ok());
    if auth != Some(&format!("Basic {basic}")) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid_client" })),
        )
            .into_response();
    }
    match f.get("code").map(String::as_str).unwrap_or_default() {
        "gh-denied" => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "bad_verification_code" })),
        )
            .into_response(),
        "gh-parse" => Json(json!({ "unexpected": true })).into_response(),
        "gh-other" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        code => Json(json!({ "access_token": code, "token_type": "bearer" })).into_response(),
    }
}

fn bearer(h: &axum::http::HeaderMap) -> String {
    h.get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default()
        .to_string()
}

/// GitHub's `/user`: `gh-ann` has a name, `gh-quiet` only a login, `gh-broken` fails, and
/// `gh-junk` answers something that isn't a user.
async fn mock_gh_user(h: axum::http::HeaderMap) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    match bearer(&h).as_str() {
        "gh-ann" => Json(json!({ "id": 101, "login": "ann", "name": "Ann Hub" })).into_response(),
        "gh-quiet" => Json(json!({ "id": 102, "login": "quiet", "name": "  " })).into_response(),
        "gh-junk" => "not json".into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// GitHub's `/user/emails`: only `gh-ann` granted the scope.
async fn mock_gh_emails(h: axum::http::HeaderMap) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    if bearer(&h) != "gh-ann" {
        return StatusCode::FORBIDDEN.into_response();
    }
    Json(json!([
        { "email": "old@hub.example", "primary": false, "verified": true },
        { "email": "ann@hub.example", "primary": true, "verified": true },
    ]))
    .into_response()
}

async fn start_mock() -> (Mock, SocketAddr) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock: Mock = Arc::new(Mutex::new(MockState {
        issuer: format!("http://{addr}"),
        ..Default::default()
    }));
    let app = Router::new()
        .route("/token", post(mock_token))
        .route("/jwks", get(mock_jwks))
        .route("/gh/token", post(mock_gh_token))
        .route("/gh/api/user", get(mock_gh_user))
        .route("/gh/api/user/emails", get(mock_gh_emails))
        .with_state(mock.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (mock, addr)
}

fn config(db: &std::path::Path, mock: SocketAddr) -> Config {
    let base = format!("http://{mock}");
    Config {
        dev_login: true,
        secret_key: Some([7; 32]),
        auth_base_url: Some(xtt_server::host::PublicOrigin::parse("http://xtt.test").unwrap()),
        google: Some(OidcConfig {
            client_id: CLIENT_ID.into(),
            client_secret: Secret(CLIENT_SECRET.into()),
            issuer: base.clone(),
            auth_url: format!("{base}/authorize"),
            token_url: format!("{base}/token"),
            jwks_url: format!("{base}/jwks"),
        }),
        apple: Some(AppleConfig {
            oidc: OidcConfig {
                client_id: APPLE_CLIENT_ID.into(),
                client_secret: Secret::default(),
                issuer: base.clone(),
                auth_url: format!("{base}/authorize"),
                token_url: format!("{base}/token"),
                jwks_url: format!("{base}/jwks"),
            },
            team_id: "TEAM".into(),
            key_id: "KEYID".into(),
            key_pem: Secret(APPLE_P8.into()),
        }),
        ..test_config(db)
    }
}

// ---- raw HTTP client ----

struct Resp {
    status: u16,
    location: Option<String>,
    /// `name=value` of each `Set-Cookie`.
    cookies: Vec<String>,
    body: String,
}

impl Resp {
    fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies
            .iter()
            .find(|c| c.starts_with(&format!("{name}=")))
            .map(String::as_str)
    }

    fn session(&self) -> Option<&str> {
        self.cookie("xtt_session").filter(|c| *c != "xtt_session=")
    }
}

async fn req(
    srv: &TestServer,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<(&str, &str)>,
) -> Resp {
    let mut s = TcpStream::connect(srv.addr).await.unwrap();
    let mut r = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        srv.addr
    );
    if method != "GET" {
        r += &format!("Origin: http://{}\r\n", srv.addr);
    }
    if let Some(c) = cookie {
        r += &format!("Cookie: {c}\r\n");
    }
    let (ctype, body) = body.unwrap_or(("text/plain", ""));
    r += &format!(
        "Content-Type: {ctype}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(r.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    Resp {
        status: head.split(' ').nth(1).unwrap().parse().unwrap(),
        location: head
            .lines()
            .find_map(|l| l.strip_prefix("location: "))
            .map(str::to_string),
        cookies: head
            .lines()
            .filter_map(|l| l.strip_prefix("set-cookie: "))
            .filter_map(|v| v.split(';').next())
            .map(str::to_string)
            .collect(),
        body: body.to_string(),
    }
}

struct Started {
    flow_cookie: String,
    state: String,
    nonce: String,
    challenge: String,
}

/// `GET /auth/google/start?<query>`, checked to redirect to the mock's authorize URL.
async fn begin(srv: &TestServer, session: Option<&str>, query: &str) -> Started {
    let r = req(
        srv,
        "GET",
        &format!("/auth/google/start?{query}"),
        session,
        None,
    )
    .await;
    assert_eq!(r.status, 303, "{}", r.body);
    let loc = url::Url::parse(r.location.as_deref().unwrap()).unwrap();
    assert_eq!(loc.path(), "/authorize");
    let q: HashMap<_, _> = loc.query_pairs().into_owned().collect();
    assert_eq!(q["client_id"], CLIENT_ID);
    assert_eq!(q["redirect_uri"], "http://xtt.test/auth/google/callback");
    assert_eq!(q["code_challenge_method"], "S256");
    Started {
        flow_cookie: r.cookie("xtt_oauth").expect("flow cookie").to_string(),
        state: q["state"].clone(),
        nonce: q["nonce"].clone(),
        challenge: q["code_challenge"].clone(),
    }
}

fn grant(mock: &Mock, code: &str, s: &Started, sub: &str, nonce: Option<&str>) {
    mock.lock().unwrap().grants.insert(
        code.into(),
        Grant {
            sub: sub.into(),
            nonce: nonce.unwrap_or(&s.nonce).into(),
            challenge: s.challenge.clone(),
            name: Some(format!("User {sub}")),
            email: Some(format!("{sub}@example.com")),
        },
    );
}

async fn callback(srv: &TestServer, cookies: &str, code: &str, state: &str) -> Resp {
    req(
        srv,
        "GET",
        &format!("/auth/google/callback?code={code}&state={state}"),
        Some(cookies),
        None,
    )
    .await
}

async fn me(srv: &TestServer, session: &str) -> Value {
    let r = req(srv, "GET", "/api/me", Some(session), None).await;
    assert_eq!(r.status, 200, "{}", r.body);
    serde_json::from_str(&r.body).unwrap()
}

/// Sign in as `sub` through the mock; returns the session cookie.
async fn google_login(srv: &TestServer, mock: &Mock, sub: &str, code: &str) -> String {
    let s = begin(srv, None, "next=/b/abc").await;
    grant(mock, code, &s, sub, None);
    let r = callback(srv, &s.flow_cookie, code, &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/b/abc"), "{:?}", r.location);
    r.session().expect("session cookie").to_string()
}

async fn dev_login(srv: &TestServer, name: &str) -> String {
    let r = req(
        srv,
        "POST",
        "/auth/dev",
        None,
        Some(("application/json", &format!(r#"{{"name":"{name}"}}"#))),
    )
    .await;
    assert_eq!(r.status, 204);
    r.session().unwrap().to_string()
}

// ---- tests ----

#[tokio::test]
async fn good_login_creates_then_reuses_the_user() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;

    let cfg: Value =
        serde_json::from_str(&req(&srv, "GET", "/api/auth/config", None, None).await.body).unwrap();
    assert_eq!(cfg["enabled_providers"], json!(["google", "apple", "dev"]));

    let s = begin(&srv, None, "next=/b/abc").await;
    grant(&mock, "c1", &s, "g-ann", None);
    let r = callback(&srv, &s.flow_cookie, "c1", &s.state).await;
    assert_eq!(r.status, 303);
    assert_eq!(r.location.as_deref(), Some("/b/abc"));
    // The flow cookie is cleared, and a session issued.
    assert_eq!(r.cookie("xtt_oauth"), Some("xtt_oauth="));
    let session = r.session().expect("session cookie").to_string();
    let v = me(&srv, &session).await;
    assert_eq!(v["user"]["display_name"], "User g-ann");
    assert_eq!(v["user"]["email"], "g-ann@example.com");
    assert_eq!(
        v["providers"],
        json!([{ "provider": "google", "email": "g-ann@example.com" }])
    );

    // Replaying the same callback fails: the code is single-use at the provider.
    let replay = callback(&srv, &s.flow_cookie, "c1", &s.state).await;
    assert_eq!(
        replay.location.as_deref(),
        Some("/login#error=sign_in_failed")
    );
    assert!(replay.session().is_none());

    // Signing in again finds the same user; an unsafe `next` falls back to `/`.
    let s = begin(&srv, None, "next=//evil.example").await;
    grant(&mock, "c2", &s, "g-ann", None);
    let r = callback(&srv, &s.flow_cookie, "c2", &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/"));
    let v2 = me(&srv, r.session().unwrap()).await;
    assert_eq!(v2["user"]["id"], v["user"]["id"]);

    srv.stop().await;
}

#[tokio::test]
async fn bad_nonce_is_refused() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;

    let s = begin(&srv, None, "").await;
    grant(&mock, "c1", &s, "g-ann", Some("someone-elses-nonce"));
    let r = callback(&srv, &s.flow_cookie, "c1", &s.state).await;
    assert_eq!(r.status, 303);
    assert_eq!(r.location.as_deref(), Some("/login#error=sign_in_failed"));
    assert!(r.session().is_none());
    assert_eq!(mock.lock().unwrap().token_calls, 1);

    srv.stop().await;
}

#[tokio::test]
async fn bad_state_is_refused_before_the_code_is_used() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;

    let s = begin(&srv, None, "").await;
    grant(&mock, "c1", &s, "g-ann", None);

    // Wrong state.
    let r = callback(&srv, &s.flow_cookie, "c1", "forged").await;
    assert_eq!(r.location.as_deref(), Some("/login#error=bad_state"));
    assert!(r.session().is_none());
    // No flow cookie (e.g. a callback link sent to a victim).
    let r = callback(&srv, "a=1", "c1", &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/login#error=bad_state"));
    // A tampered flow cookie.
    let mut tampered = s.flow_cookie.clone();
    tampered.pop();
    tampered.push(if s.flow_cookie.ends_with('A') {
        'B'
    } else {
        'A'
    });
    let r = callback(&srv, &tampered, "c1", &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/login#error=bad_state"));
    // A flow cookie from another provider's slot doesn't apply: GitHub is off, so 404.
    let r = req(
        &srv,
        "GET",
        "/auth/github/callback?code=c1",
        Some(&s.flow_cookie),
        None,
    )
    .await;
    assert_eq!(r.status, 404);
    // The provider's error is reported once state checks out.
    let r = req(
        &srv,
        "GET",
        &format!(
            "/auth/google/callback?error=access_denied&state={}",
            s.state
        ),
        Some(&s.flow_cookie),
        None,
    )
    .await;
    assert_eq!(r.location.as_deref(), Some("/login#error=denied"));

    assert_eq!(mock.lock().unwrap().token_calls, 0);
    srv.stop().await;
}

#[tokio::test]
async fn link_refuses_an_identity_owned_by_another_user() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;

    // Bob signs up with Google.
    google_login(&srv, &mock, "g-bob", "c-bob").await;

    // Ann (dev login) tries to link Bob's Google account.
    let ann = dev_login(&srv, "Ann").await;
    let s = begin(&srv, Some(&ann), "intent=link").await;
    grant(&mock, "c1", &s, "g-bob", None);
    let r = callback(&srv, &format!("{}; {ann}", s.flow_cookie), "c1", &s.state).await;
    assert_eq!(
        r.location.as_deref(),
        Some("/account#error=identity_in_use")
    );
    assert!(r.session().is_none());
    assert_eq!(
        me(&srv, &ann).await["providers"],
        json!([{ "provider": "dev", "email": null }])
    );

    // Her own Google account links fine. The callback doesn't need her session cookie
    // (Apple's cross-site POST wouldn't carry it); the flow remembers which session began.
    let s = begin(&srv, Some(&ann), "intent=link&next=/b/xyz").await;
    grant(&mock, "c2", &s, "g-ann", None);
    let r = callback(&srv, &s.flow_cookie, "c2", &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/b/xyz"));
    assert!(r.session().is_none(), "linking doesn't replace the session");
    let v = me(&srv, &ann).await;
    assert_eq!(v["user"]["display_name"], "Ann");
    let providers: Vec<&str> = v["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["provider"].as_str().unwrap())
        .collect();
    assert_eq!(providers, ["dev", "google"]);

    // Now Google signs her in as Ann.
    let session = google_login(&srv, &mock, "g-ann", "c3").await;
    assert_eq!(me(&srv, &session).await["user"]["id"], v["user"]["id"]);

    // Linking needs a signed-in session.
    let r = req(&srv, "GET", "/auth/google/start?intent=link", None, None).await;
    assert_eq!(r.location.as_deref(), Some("/account#error=not_signed_in"));
    // A link flow whose session has since logged out is refused.
    let s = begin(&srv, Some(&ann), "intent=link").await;
    assert_eq!(
        req(&srv, "POST", "/auth/logout", Some(&ann), None)
            .await
            .status,
        204
    );
    grant(&mock, "c4", &s, "g-ann-2", None);
    let r = callback(&srv, &s.flow_cookie, "c4", &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/account#error=not_signed_in"));

    srv.stop().await;
}

#[tokio::test]
async fn link_from_the_account_page_returns_there() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;
    let ann = dev_login(&srv, "Ann").await;
    let s = begin(&srv, Some(&ann), "intent=link&next=/account").await;
    grant(&mock, "c1", &s, "g-ann", None);
    let r = callback(&srv, &s.flow_cookie, "c1", &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/account"));
    srv.stop().await;
}

#[tokio::test]
async fn totp_users_go_to_the_code_step_keeping_next() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;
    let session = google_login(&srv, &mock, "g-ann", "c1").await;

    let setup = req(&srv, "POST", "/api/me/totp/setup", Some(&session), None).await;
    assert_eq!(setup.status, 200, "{}", setup.body);
    let v: Value = serde_json::from_str(&setup.body).unwrap();
    let secret = totp_rs::Secret::try_from_base32(v["secret"].as_str().unwrap())
        .unwrap()
        .to_vec();
    let step = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 30;
    let body = format!(
        r#"{{"code":"{}"}}"#,
        xtt_server::accounts::totp::code_at(&secret, step)
    );
    let enabled = req(
        &srv,
        "POST",
        "/api/me/totp/enable",
        Some(&session),
        Some(("application/json", &body)),
    )
    .await;
    assert_eq!(enabled.status, 200, "{}", enabled.body);

    for (i, (next, to)) in [
        ("next=/b/abc", "/login?next=/b/abc#2fa"),
        ("next=/i/tok", "/login?next=/i/tok#2fa"),
        ("", "/login#2fa"),
    ]
    .into_iter()
    .enumerate()
    {
        let s = begin(&srv, None, next).await;
        let code = format!("c{}", i + 2);
        grant(&mock, &code, &s, "g-ann", None);
        let r = callback(&srv, &s.flow_cookie, &code, &s.state).await;
        assert_eq!(r.location.as_deref(), Some(to));
        assert!(r.session().is_some(), "a pending session is issued");
    }
    srv.stop().await;
}

#[tokio::test]
async fn unlink_keeps_at_least_one_identity() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;

    let ann = dev_login(&srv, "Ann").await;
    let s = begin(&srv, Some(&ann), "intent=link").await;
    grant(&mock, "c1", &s, "g-ann", None);
    callback(&srv, &s.flow_cookie, "c1", &s.state).await;

    let del = |p: &'static str, c: Option<String>| {
        let srv = &srv;
        async move {
            req(
                srv,
                "DELETE",
                &format!("/api/me/identities/{p}"),
                c.as_deref(),
                None,
            )
            .await
        }
    };
    assert_eq!(del("google", None).await.status, 401);
    assert_eq!(del("github", Some(ann.clone())).await.status, 404);
    assert_eq!(del("dev", Some(ann.clone())).await.status, 204);
    let last = del("google", Some(ann.clone())).await;
    assert_eq!(last.status, 409);
    assert!(last.body.contains("last_identity"));
    assert_eq!(
        me(&srv, &ann).await["providers"],
        json!([{ "provider": "google", "email": "g-ann@example.com" }])
    );

    srv.stop().await;
}

/// Apple: `response_mode=form_post`, so the callback is a cross-site POST with no matching
/// Origin, its flow cookie is `SameSite=None; Secure`, the name arrives in the `user` field
/// on the first sign-in only, and the client secret is an ES256 JWT (checked by the mock).
#[tokio::test]
async fn apple_form_post_callback() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;

    let post_callback = |s: &Started, code: &str, user: Option<&str>| {
        let mut form = format!("code={code}&state={}", s.state);
        if let Some(u) = user {
            form += &format!(
                "&user={}",
                url::form_urlencoded::byte_serialize(u.as_bytes()).collect::<String>()
            );
        }
        let (cookie, srv) = (s.flow_cookie.clone(), &srv);
        async move {
            // Sent the way Apple's page sends it: Origin is Apple's, no session cookie.
            let mut s = TcpStream::connect(srv.addr).await.unwrap();
            let r = format!(
                "POST /auth/apple/callback HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\
                 Origin: https://appleid.apple.com\r\nCookie: {cookie}\r\n\
                 Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
                srv.addr,
                form.len()
            );
            s.write_all(r.as_bytes()).await.unwrap();
            let mut buf = Vec::new();
            s.read_to_end(&mut buf).await.unwrap();
            String::from_utf8_lossy(&buf).to_string()
        }
    };
    let start = |next: &'static str| {
        let srv = &srv;
        async move {
            let r = req(
                srv,
                "GET",
                &format!("/auth/apple/start?next={next}"),
                None,
                None,
            )
            .await;
            assert_eq!(r.status, 303);
            let loc = url::Url::parse(r.location.as_deref().unwrap()).unwrap();
            let q: HashMap<_, _> = loc.query_pairs().into_owned().collect();
            assert_eq!(q["response_mode"], "form_post");
            Started {
                flow_cookie: r.cookie("xtt_oauth").unwrap().to_string(),
                state: q["state"].clone(),
                nonce: q["nonce"].clone(),
                challenge: q["code_challenge"].clone(),
            }
        }
    };

    let s = start("/b/apple").await;
    let mut g = Grant {
        sub: "000123.abc".into(),
        nonce: s.nonce.clone(),
        challenge: s.challenge.clone(),
        name: None,
        email: Some("x@privaterelay.appleid.com".into()),
    };
    mock.lock().unwrap().grants.insert("a1".into(), g.clone());
    let raw = post_callback(
        &s,
        "a1",
        Some(
            r#"{"name":{"firstName":"Ann","lastName":"Lee"},"email":"x@privaterelay.appleid.com"}"#,
        ),
    )
    .await;
    assert!(raw.starts_with("HTTP/1.1 303"), "{raw}");
    assert!(raw.contains("\r\nlocation: /b/apple\r\n"), "{raw}");
    let session = raw
        .lines()
        .filter_map(|l| l.strip_prefix("set-cookie: "))
        .find(|c| c.starts_with("xtt_session=") && !c.starts_with("xtt_session=;"))
        .and_then(|c| c.split(';').next())
        .expect("session cookie")
        .to_string();
    let v = me(&srv, &session).await;
    assert_eq!(v["user"]["display_name"], "Ann Lee");
    assert_eq!(v["user"]["email"], "x@privaterelay.appleid.com");

    // Later sign-ins carry no name; the stored one stays.
    let s = start("/b/apple").await;
    g.nonce = s.nonce.clone();
    g.challenge = s.challenge.clone();
    mock.lock().unwrap().grants.insert("a2".into(), g);
    let raw = post_callback(&s, "a2", None).await;
    assert!(raw.contains("\r\nlocation: /b/apple\r\n"), "{raw}");

    // A forged state is still refused on the POST.
    let s = start("/b/apple").await;
    let raw = post_callback(
        &Started {
            state: "forged".into(),
            ..s
        },
        "a3",
        None,
    )
    .await;
    assert!(
        raw.contains("\r\nlocation: /login#error=bad_state\r\n"),
        "{raw}"
    );

    srv.stop().await;
}

#[tokio::test]
async fn disabled_or_unknown_providers_are_404() {
    let (_d, db) = temp_db();
    let (_mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(Config {
        apple: None,
        ..config(&db, maddr)
    })
    .await;
    for p in ["github", "apple", "nope"] {
        assert_eq!(
            req(&srv, "GET", &format!("/auth/{p}/start"), None, None)
                .await
                .status,
            404
        );
    }
    // Google's callback is a GET; only Apple's is a POST.
    let r = req(
        &srv,
        "POST",
        "/auth/google/callback",
        None,
        Some(("application/x-www-form-urlencoded", "code=x&state=y")),
    )
    .await;
    assert_eq!(r.status, 405);
    srv.stop().await;
}

// ---- GitHub, provider failures, storage failures ----

fn github(mock: SocketAddr) -> GithubConfig {
    let base = format!("http://{mock}");
    GithubConfig {
        client_id: CLIENT_ID.into(),
        client_secret: Secret(CLIENT_SECRET.into()),
        auth_url: format!("{base}/gh/authorize"),
        token_url: format!("{base}/gh/token"),
        api_url: format!("{base}/gh/api/"),
    }
}

/// `GET /auth/{provider}/start?{query}`; returns (flow cookie, state).
async fn start_flow(
    srv: &TestServer,
    provider: &str,
    session: Option<&str>,
    query: &str,
) -> (String, String) {
    let r = req(
        srv,
        "GET",
        &format!("/auth/{provider}/start?{query}"),
        session,
        None,
    )
    .await;
    assert_eq!(r.status, 303, "{}", r.body);
    let loc = url::Url::parse(r.location.as_deref().unwrap()).unwrap();
    let state = loc
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    (r.cookie("xtt_oauth").unwrap().to_string(), state)
}

/// A GitHub sign-in whose code (see `mock_gh_token`) is `code`.
async fn github_login(srv: &TestServer, code: &str) -> Resp {
    let (flow, state) = start_flow(srv, "github", None, "next=/b/gh").await;
    req(
        srv,
        "GET",
        &format!("/auth/github/callback?code={code}&state={state}"),
        Some(&flow),
        None,
    )
    .await
}

#[tokio::test]
async fn github_sign_in() {
    let (_d, db) = temp_db();
    let (_mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(Config {
        github: Some(github(maddr)),
        ..config(&db, maddr)
    })
    .await;

    // Name and primary verified email.
    let r = github_login(&srv, "gh-ann").await;
    assert_eq!(r.location.as_deref(), Some("/b/gh"));
    let v = me(&srv, r.session().unwrap()).await;
    assert_eq!(v["user"]["display_name"], "Ann Hub");
    assert_eq!(v["user"]["email"], "ann@hub.example");
    // A blank name falls back to the login; a declined email scope leaves no email.
    let r = github_login(&srv, "gh-quiet").await;
    let v = me(&srv, r.session().unwrap()).await;
    assert_eq!(v["user"]["display_name"], "quiet");
    assert_eq!(v["user"]["email"], Value::Null);

    // The token endpoint refuses, answers nonsense or fails; `/user` fails or is nonsense.
    for code in ["gh-denied", "gh-parse", "gh-other", "gh-broken", "gh-junk"] {
        let r = github_login(&srv, code).await;
        assert_eq!(
            r.location.as_deref(),
            Some("/login#error=sign_in_failed"),
            "{code}"
        );
        assert!(r.session().is_none());
    }
    srv.stop().await;
}

/// Unreachable endpoints: GitHub's token endpoint, Google's JWKS.
#[tokio::test]
async fn unreachable_provider_endpoints() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let mut cfg = config(&db, maddr);
    cfg.github = Some(GithubConfig {
        token_url: "http://127.0.0.1:1/token".into(),
        ..github(maddr)
    });
    cfg.google.as_mut().unwrap().jwks_url = format!("http://{maddr}/missing");
    let srv = TestServer::start_with(cfg).await;

    let r = github_login(&srv, "gh-ann").await;
    assert_eq!(r.location.as_deref(), Some("/login#error=sign_in_failed"));
    let s = begin(&srv, None, "").await;
    grant(&mock, "c1", &s, "g-ann", None);
    let r = callback(&srv, &s.flow_cookie, "c1", &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/login#error=sign_in_failed"));
    // The JWKS is fetched first: the code was never spent.
    assert_eq!(mock.lock().unwrap().token_calls, 0);
    srv.stop().await;
}

#[tokio::test]
async fn bad_start_requests() {
    let (_d, db) = temp_db();
    let (_mock, maddr) = start_mock().await;
    let mut cfg = config(&db, maddr);
    cfg.apple.as_mut().unwrap().oidc.auth_url = "not a url".into();
    let srv = TestServer::start_with(cfg).await;
    let r = req(&srv, "GET", "/auth/google/start?intent=steal", None, None).await;
    assert_eq!(r.status, 400);
    let r = req(&srv, "GET", "/auth/apple/start", None, None).await;
    assert_eq!(r.status, 500);
    srv.stop().await;
}

#[tokio::test]
async fn callback_edge_cases() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(Config {
        allow_signup: false,
        ..config(&db, maddr)
    })
    .await;
    // A provider error other than a refusal, and a callback with neither code nor error.
    for query in ["error=server_error&", ""] {
        let s = begin(&srv, None, "").await;
        let r = req(
            &srv,
            "GET",
            &format!("/auth/google/callback?{query}state={}", s.state),
            Some(&s.flow_cookie),
            None,
        )
        .await;
        assert_eq!(r.location.as_deref(), Some("/login#error=provider_error"));
    }
    // Signup is closed: an unknown identity is turned away.
    let s = begin(&srv, None, "").await;
    grant(&mock, "c1", &s, "g-new", None);
    let r = callback(&srv, &s.flow_cookie, "c1", &s.state).await;
    assert_eq!(r.location.as_deref(), Some("/login#error=signup_disabled"));
    srv.stop().await;
}

/// An identity with no name and no verified email gets the provider's generic name.
#[tokio::test]
async fn nameless_identity() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;
    let s = begin(&srv, None, "").await;
    mock.lock().unwrap().grants.insert(
        "c1".into(),
        Grant {
            sub: "g-anon".into(),
            nonce: s.nonce.clone(),
            challenge: s.challenge.clone(),
            name: None,
            email: None,
        },
    );
    let r = callback(&srv, &s.flow_cookie, "c1", &s.state).await;
    let v = me(&srv, r.session().unwrap()).await;
    assert_eq!(v["user"]["display_name"], "Google user");
    assert_eq!(v["user"]["email"], Value::Null);
    srv.stop().await;
}

/// Each database step of a sign-in failing: 500, and no session.
#[tokio::test]
async fn sign_in_storage_failures() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;
    let old = dev_login(&srv, "Old").await;
    let mut n = 0;
    let mut attempt = |cookie: Option<String>| {
        n += 1;
        let (srv, mock) = (&srv, &mock);
        async move {
            let s = begin(srv, None, "").await;
            let code = format!("c{n}");
            grant(mock, &code, &s, "g-ann", None);
            let cookies = match cookie {
                Some(c) => format!("{}; {c}", s.flow_cookie),
                None => s.flow_cookie.clone(),
            };
            let r = callback(srv, &cookies, &code, &s.state).await;
            assert!(r.session().is_none());
            r.status
        }
    };
    // Replacing the browser's old session.
    fail_on(&srv, "DELETE", "sessions").await;
    assert_eq!(attempt(Some(old)).await, 500);
    exec(&srv, "DROP TRIGGER fail_DELETE_sessions").await;
    // Issuing the new one.
    fail_on(&srv, "INSERT", "sessions").await;
    assert_eq!(attempt(None).await, 500);
    exec(&srv, "DROP TRIGGER fail_INSERT_sessions").await;
    // Checking for TOTP.
    break_table(&srv, "totp").await;
    assert_eq!(attempt(None).await, 500);
    // Finding or creating the user.
    break_table(&srv, "identities").await;
    assert_eq!(attempt(None).await, 500);
    srv.stop().await;
}

#[tokio::test]
async fn link_conflicts_and_storage_failures() {
    let (_d, db) = temp_db();
    let (mock, maddr) = start_mock().await;
    let srv = TestServer::start_with(config(&db, maddr)).await;
    let ann = dev_login(&srv, "Ann").await;
    let link = |code: &'static str, sub: &'static str| {
        let (srv, mock, ann) = (&srv, &mock, ann.clone());
        async move {
            let s = begin(srv, Some(&ann), "intent=link").await;
            grant(mock, code, &s, sub, None);
            callback(srv, &s.flow_cookie, code, &s.state).await
        }
    };
    assert_eq!(link("c1", "g-ann").await.location.as_deref(), Some("/"));
    // A second Google account for the same user.
    let r = link("c2", "g-ann-2").await;
    assert_eq!(
        r.location.as_deref(),
        Some("/account#error=provider_already_linked")
    );

    break_table(&srv, "identities").await;
    assert_eq!(link("c3", "g-ann-3").await.status, 500);
    let r = req(
        &srv,
        "DELETE",
        "/api/me/identities/google",
        Some(&ann),
        None,
    )
    .await;
    assert_eq!(r.status, 500);

    // The session that began the link can't be looked up.
    let s = begin(&srv, Some(&ann), "intent=link").await;
    grant(&mock, "c4", &s, "g-ann-4", None);
    break_table(&srv, "sessions").await;
    let r = callback(&srv, &s.flow_cookie, "c4", &s.state).await;
    assert_eq!(r.status, 500);
    srv.stop().await;
}
