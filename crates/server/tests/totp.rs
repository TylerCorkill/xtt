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
    let (full, codes, _) = enrolled_with_secret(srv, name).await;
    (full, codes)
}

/// [`enrolled`], plus the TOTP secret. The code for the current step is used up.
async fn enrolled_with_secret(srv: &TestServer, name: &str) -> (String, Vec<String>, Vec<u8>) {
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
    (full, codes, secret)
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

fn secret_of(setup: &Resp) -> Vec<u8> {
    totp_rs::Secret::try_from_base32(setup.json()["secret"].as_str().unwrap())
        .unwrap()
        .to_vec()
}

/// Database failures while checking or changing TOTP answer 500. None of them counts as
/// a wrong code.
#[tokio::test]
async fn storage_failures_answer_500() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let (full, recovery, secret) = enrolled_with_secret(&srv, "Ann").await;
    let next = code_at(&secret, step_now() + 1);
    let pending = login(&srv, "Ann").await.set_cookie.unwrap();

    // Enabling again is refused before anything is checked.
    let again = code(&srv, "/api/me/totp/enable", &full, &next).await;
    assert_eq!(
        (again.status, again.error().as_str()),
        (409, "totp_enabled")
    );

    // Claiming the TOTP step, or the recovery code.
    fail_on(&srv, "UPDATE", "totp").await;
    assert_eq!(code(&srv, "/auth/2fa", &pending, &next).await.status, 500);
    exec(&srv, "DROP TRIGGER fail_UPDATE_totp").await;
    fail_on(&srv, "UPDATE", "recovery_codes").await;
    let r = code(&srv, "/auth/2fa", &pending, &recovery[0]).await;
    assert_eq!(r.status, 500);
    exec(&srv, "DROP TRIGGER fail_UPDATE_recovery_codes").await;

    // Swapping the pending session for a full one. The pending one goes first, so the
    // failure leaves Ann signed out rather than half in.
    fail_on(&srv, "INSERT", "sessions").await;
    assert_eq!(code(&srv, "/auth/2fa", &pending, &next).await.status, 500);
    exec(&srv, "DROP TRIGGER fail_INSERT_sessions").await;
    let r = code(&srv, "/auth/2fa", &pending, &recovery[0]).await;
    assert_eq!(r.status, 401);
    let pending = login(&srv, "Ann").await.set_cookie.unwrap();

    // Revoking the session after the last wrong code.
    fail_on(&srv, "DELETE", "sessions").await;
    for _ in 0..4 {
        let r = code(&srv, "/auth/2fa", &pending, "000000").await;
        assert_eq!(r.status, 403);
    }
    let r = code(&srv, "/auth/2fa", &pending, "000000").await;
    assert_eq!(r.status, 500);
    exec(&srv, "DROP TRIGGER fail_DELETE_sessions").await;

    // Removing the TOTP (the recovery code is used up first).
    fail_on(&srv, "DELETE", "totp").await;
    let r = code(&srv, "/api/me/totp/disable", &full, &recovery[1]).await;
    assert_eq!(r.status, 500);
    exec(&srv, "DROP TRIGGER fail_DELETE_totp").await;

    // No TOTP table at all.
    break_table(&srv, "totp").await;
    assert_eq!(login(&srv, "Ann").await.status, 500);
    let setup = req(&srv, "POST", "/api/me/totp/setup", Some(&full), None).await;
    assert_eq!(setup.status, 500);
    let r = code(&srv, "/api/me/totp/enable", &full, &next).await;
    assert_eq!(r.status, 500);
    let r = code(&srv, "/api/me/totp/disable", &full, &recovery[2]).await;
    assert_eq!(r.status, 500);
    srv.stop().await;
}

#[tokio::test]
async fn second_factor_lookup_failures() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let (full, recovery) = enrolled(&srv, "Bob").await;
    let pending = login(&srv, "Bob").await.set_cookie.unwrap();

    // The pending session outlived the TOTP, and can't be cleaned up.
    let r = code(&srv, "/api/me/totp/disable", &full, &recovery[0]).await;
    assert_eq!(r.status, 204);
    fail_on(&srv, "DELETE", "sessions").await;
    let r = code(&srv, "/auth/2fa", &pending, &recovery[1]).await;
    assert_eq!(r.status, 500);
    exec(&srv, "DROP TRIGGER fail_DELETE_sessions").await;

    // A TOTP row that can't be read.
    let (_, recovery) = enrolled(&srv, "Cy").await;
    let pending = login(&srv, "Cy").await.set_cookie.unwrap();
    break_table(&srv, "totp").await;
    let r = code(&srv, "/auth/2fa", &pending, &recovery[0]).await;
    assert_eq!(r.status, 500);

    break_table(&srv, "sessions").await;
    let r = code(&srv, "/auth/2fa", &pending, &recovery[0]).await;
    assert_eq!(r.status, 500);
    srv.stop().await;
}

/// Turning TOTP on: a code for no current step is refused, and a failed write of the
/// recovery codes leaves it off.
#[tokio::test]
async fn enable_refuses_wrong_codes_and_rolls_back() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let full = login(&srv, "Di").await.set_cookie.unwrap();
    let secret = secret_of(&req(&srv, "POST", "/api/me/totp/setup", Some(&full), None).await);
    let now = step_now();
    let valid: Vec<String> = (now - 2..=now + 2).map(|s| code_at(&secret, s)).collect();
    let wrong = (0..1_000_000)
        .map(|n| format!("{n:06}"))
        .find(|c| !valid.contains(c))
        .unwrap();
    let r = code(&srv, "/api/me/totp/enable", &full, &wrong).await;
    assert_eq!((r.status, r.error().as_str()), (403, "invalid_code"));

    fail_on(&srv, "INSERT", "recovery_codes").await;
    let r = code(&srv, "/api/me/totp/enable", &full, &code_at(&secret, now)).await;
    assert_eq!(r.status, 500);
    let me = req(&srv, "GET", "/api/me", Some(&full), None).await;
    assert_eq!(me.json()["totp"], false);
    srv.stop().await;
}

/// Two enables racing: the one whose write lands second is told TOTP is already on.
#[tokio::test]
async fn enable_racing_another_enable() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let full = login(&srv, "Ed").await.set_cookie.unwrap();
    let secret = secret_of(&req(&srv, "POST", "/api/me/totp/setup", Some(&full), None).await);

    // Hold the write lock, so this enable reads the row (not on yet), then waits to write.
    let mut lock = hold_write_lock(&srv).await;
    let srv = std::sync::Arc::new(srv);
    let racer = {
        let (srv, full) = (srv.clone(), full.clone());
        let c = code_at(&secret, step_now());
        tokio::spawn(async move { code(&srv, "/api/me/totp/enable", &full, &c).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    // The other enable commits first.
    sqlx::query("UPDATE totp SET enabled = 1")
        .execute(&mut *lock)
        .await
        .unwrap();
    release(lock).await;
    let r = racer.await.unwrap();
    assert_eq!((r.status, r.error().as_str()), (409, "totp_enabled"));
    std::sync::Arc::into_inner(srv).unwrap().stop().await;
}

/// Without `XTT_SECRET_KEY`, or with a different one, stored secrets can't be opened:
/// TOTP answers 500 rather than letting anyone through.
#[tokio::test]
async fn secrets_need_the_same_key() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let (full, _, secret) = enrolled_with_secret(&srv, "Fay").await;
    let gil = login(&srv, "Gil").await.set_cookie.unwrap();
    let gil_secret = secret_of(&req(&srv, "POST", "/api/me/totp/setup", Some(&gil), None).await);
    srv.stop().await;

    let srv = TestServer::start_with(Config {
        secret_key: Some([8; 32]),
        ..config(&db)
    })
    .await;
    let pending = login(&srv, "Fay").await.set_cookie.unwrap();
    let next = code_at(&secret, step_now() + 1);
    assert_eq!(code(&srv, "/auth/2fa", &pending, &next).await.status, 500);
    let gil_code = code_at(&gil_secret, step_now());
    let r = code(&srv, "/api/me/totp/enable", &gil, &gil_code).await;
    assert_eq!(r.status, 500);
    srv.stop().await;

    // No sign-in method, so no key: existing sessions still work, TOTP doesn't.
    let srv = TestServer::start(&db).await;
    let setup = req(&srv, "POST", "/api/me/totp/setup", Some(&gil), None).await;
    assert_eq!(setup.status, 500);
    let r = code(&srv, "/api/me/totp/disable", &full, &next).await;
    assert_eq!(r.status, 500);
    srv.stop().await;
}
