//! TOTP: enable → sign in again → pending session is signed out everywhere → `/auth/2fa`;
//! recovery codes, lockout, disable.

mod common;

use common::*;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use xtt_protocol::{ClientMsg, ErrorCode, PROTOCOL_VERSION, ServerMsg};
use xtt_server::Config;
use xtt_server::accounts::totp::code_at;

fn config(db: &std::path::Path) -> Config {
    Config {
        dev_login: true,
        secret_key: Some([7; 32]),
        ..test_config(db)
    }
}

struct Resp {
    status: u16,
    set_cookie: Option<String>,
    body: String,
}

impl Resp {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
    fn error(&self) -> String {
        self.json()["error"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }
}

/// Raw HTTP/1.1 request with a same-site `Origin`, and the cookie and JSON body if given.
async fn req(
    srv: &TestServer,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    json: Option<&str>,
) -> Resp {
    let mut s = TcpStream::connect(srv.addr).await.unwrap();
    let mut r = format!(
        "{method} {path} HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nConnection: close\r\n",
        srv.addr
    );
    if let Some(c) = cookie {
        r += &format!("Cookie: {c}\r\n");
    }
    let body = json.unwrap_or("");
    if json.is_some() {
        r += "Content-Type: application/json\r\n";
    }
    r += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
    s.write_all(r.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    Resp {
        status: head.split(' ').nth(1).unwrap().parse().unwrap(),
        set_cookie: head.lines().find_map(|l| {
            l.strip_prefix("set-cookie: ")
                .and_then(|v| v.split(';').next())
                .map(str::to_string)
        }),
        body: body.to_string(),
    }
}

async fn login(srv: &TestServer, name: &str) -> Resp {
    req(
        srv,
        "POST",
        "/auth/dev",
        None,
        Some(&format!(r#"{{"name":"{name}"}}"#)),
    )
    .await
}

async fn code(srv: &TestServer, path: &str, cookie: &str, code: &str) -> Resp {
    req(
        srv,
        "POST",
        path,
        Some(cookie),
        Some(&format!(r#"{{"code":"{code}"}}"#)),
    )
    .await
}

fn step_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 30
}

/// Join `board`; Ok on Welcome, else the error code and close code.
async fn join(srv: &TestServer, board: &str, cookie: &str) -> Result<(), (ErrorCode, Option<u16>)> {
    let mut c = Client::connect_with_cookie(&srv.ws_url(board), cookie).await;
    c.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: board.into(),
        client_id: 1,
        name: String::new(),
        last_seq: None,
    })
    .await;
    let r = match c.recv().await {
        ServerMsg::Welcome { .. } => Ok(()),
        ServerMsg::Error { code, .. } => Err((code, c.expect_close().await)),
        m => panic!("unexpected {m:?}"),
    };
    c.close().await;
    r
}

#[tokio::test]
async fn enable_then_sign_in_with_second_factor() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;

    let first = login(&srv, "Ann").await;
    assert_eq!(first.status, 204);
    let full = first.set_cookie.unwrap();
    // Ann claims a private board while fully signed in.
    join(&srv, "annsboard", &full).await.unwrap();

    // Enable needs a setup first.
    let r = code(&srv, "/api/me/totp/enable", &full, "000000").await;
    assert_eq!((r.status, r.error().as_str()), (409, "setup_required"));

    let setup = req(&srv, "POST", "/api/me/totp/setup", Some(&full), None).await;
    assert_eq!(setup.status, 200, "{}", setup.body);
    let v = setup.json();
    let uri = v["otpauth_uri"].as_str().unwrap();
    assert!(uri.starts_with("otpauth://totp/xtt:Ann?"), "{uri}");
    assert!(v["qr_svg"].as_str().unwrap().contains("<svg"));
    let secret = totp_rs::Secret::try_from_base32(v["secret"].as_str().unwrap())
        .unwrap()
        .to_vec();
    assert_eq!(secret.len(), 20);
    // Set up but not on yet.
    let me = req(&srv, "GET", "/api/me", Some(&full), None).await;
    assert_eq!(me.json()["totp"], false);

    let wrong = code(&srv, "/api/me/totp/enable", &full, "abc").await;
    assert_eq!(
        (wrong.status, wrong.error().as_str()),
        (403, "invalid_code")
    );
    let now = step_now();
    let enabled = code(&srv, "/api/me/totp/enable", &full, &code_at(&secret, now)).await;
    assert_eq!(enabled.status, 200, "{}", enabled.body);
    let recovery: Vec<String> =
        serde_json::from_value(enabled.json()["recovery_codes"].clone()).unwrap();
    assert_eq!(recovery.len(), 10);
    let me = req(&srv, "GET", "/api/me", Some(&full), None).await;
    assert_eq!(me.json()["totp"], true);
    // A second setup can't replace the enabled secret.
    let again = req(&srv, "POST", "/api/me/totp/setup", Some(&full), None).await;
    assert_eq!(
        (again.status, again.error().as_str()),
        (409, "totp_enabled")
    );

    // Sign in again: first factor only.
    let second = login(&srv, "Ann").await;
    assert_eq!(second.status, 200);
    assert_eq!(second.json()["mfa_required"], true);
    let pending = second.set_cookie.unwrap();

    // `/api/auth/config` says the session waits on a code (and names no user).
    let cfg = req(&srv, "GET", "/api/auth/config", Some(&pending), None).await;
    assert_eq!(cfg.status, 200);
    assert_eq!(cfg.json()["mfa_pending"], true);
    assert_eq!(cfg.json()["user"], Value::Null);
    let cfg = req(&srv, "GET", "/api/auth/config", Some(&full), None).await;
    assert_eq!(cfg.json()["mfa_pending"], false);
    assert_eq!(cfg.json()["user"]["display_name"], "Ann");

    // Pending counts as signed out: API, account routes, WebSocket.
    assert_eq!(
        req(&srv, "GET", "/api/me", Some(&pending), None)
            .await
            .status,
        401
    );
    assert_eq!(
        req(&srv, "POST", "/api/me/totp/setup", Some(&pending), None)
            .await
            .status,
        401
    );
    assert_eq!(
        join(&srv, "annsboard", &pending).await,
        Err((ErrorCode::SignInRequired, Some(4401)))
    );
    // `/auth/2fa` needs a pending session.
    let r = code(&srv, "/auth/2fa", &full, "000000").await;
    assert_eq!((r.status, r.error().as_str()), (409, "not_pending"));

    // The code used to enable can't be replayed.
    let replay = code(&srv, "/auth/2fa", &pending, &code_at(&secret, now)).await;
    assert_eq!(
        (replay.status, replay.error().as_str()),
        (403, "invalid_code")
    );

    let ok = code(&srv, "/auth/2fa", &pending, &code_at(&secret, now + 1)).await;
    assert_eq!(ok.status, 204, "{}", ok.body);
    let upgraded = ok.set_cookie.unwrap();
    assert_ne!(upgraded, pending);
    let me = req(&srv, "GET", "/api/me", Some(&upgraded), None).await;
    assert_eq!(me.status, 200);
    assert_eq!(me.json()["user"]["display_name"], "Ann");
    join(&srv, "annsboard", &upgraded).await.unwrap();
    // The pending cookie is gone, not upgraded in place.
    assert_eq!(
        code(&srv, "/auth/2fa", &pending, "000000").await.status,
        401
    );

    srv.stop().await;
}

/// Enable TOTP for `name`; returns (full session cookie, recovery codes).
async fn enrolled(srv: &TestServer, name: &str) -> (String, Vec<String>) {
    let full = login(srv, name).await.set_cookie.unwrap();
    let setup = req(srv, "POST", "/api/me/totp/setup", Some(&full), None).await;
    let secret = totp_rs::Secret::try_from_base32(setup.json()["secret"].as_str().unwrap())
        .unwrap()
        .to_vec();
    let enabled = code(
        srv,
        "/api/me/totp/enable",
        &full,
        &code_at(&secret, step_now()),
    )
    .await;
    let codes = serde_json::from_value(enabled.json()["recovery_codes"].clone()).unwrap();
    (full, codes)
}

#[tokio::test]
async fn recovery_codes_lockout_and_disable() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let (full, recovery) = enrolled(&srv, "Bob").await;

    // A recovery code works once, in any case and with spaces for dashes.
    let pending = login(&srv, "Bob").await.set_cookie.unwrap();
    let ok = code(
        &srv,
        "/auth/2fa",
        &pending,
        &recovery[0].to_uppercase().replace('-', " "),
    )
    .await;
    assert_eq!(ok.status, 204, "{}", ok.body);
    let pending = login(&srv, "Bob").await.set_cookie.unwrap();
    let reused = code(&srv, "/auth/2fa", &pending, &recovery[0]).await;
    assert_eq!(
        (reused.status, reused.error().as_str()),
        (403, "invalid_code")
    );

    // That was one wrong code; four more revoke the pending session.
    for _ in 0..3 {
        assert_eq!(
            code(&srv, "/auth/2fa", &pending, "000000").await.status,
            403
        );
    }
    let locked = code(&srv, "/auth/2fa", &pending, "000000").await;
    assert_eq!(
        (locked.status, locked.error().as_str()),
        (401, "locked_out")
    );
    assert_eq!(locked.set_cookie.as_deref(), Some("xtt_session="));
    // Even a good code is too late now.
    let late = code(&srv, "/auth/2fa", &pending, &recovery[1]).await;
    assert_eq!((late.status, late.error().as_str()), (401, "not_signed_in"));

    // Disable with a recovery code from the full session; then sign-in is one step again.
    let bad = code(&srv, "/api/me/totp/disable", &full, "nope").await;
    assert_eq!(bad.status, 403);
    let off = code(&srv, "/api/me/totp/disable", &full, &recovery[1]).await;
    assert_eq!(off.status, 204, "{}", off.body);
    let me = req(&srv, "GET", "/api/me", Some(&full), None).await;
    assert_eq!(me.json()["totp"], false);
    let again = code(&srv, "/api/me/totp/disable", &full, &recovery[2]).await;
    assert_eq!(
        (again.status, again.error().as_str()),
        (409, "totp_not_enabled")
    );
    assert_eq!(login(&srv, "Bob").await.status, 204);

    srv.stop().await;
}

#[tokio::test]
async fn pending_session_left_over_after_disable_is_refused() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let (full, recovery) = enrolled(&srv, "Cy").await;
    let pending = login(&srv, "Cy").await.set_cookie.unwrap();
    assert_eq!(
        code(&srv, "/api/me/totp/disable", &full, &recovery[0])
            .await
            .status,
        204
    );
    let r = code(&srv, "/auth/2fa", &pending, &recovery[1]).await;
    assert_eq!((r.status, r.error().as_str()), (401, "not_signed_in"));
    srv.stop().await;
}
