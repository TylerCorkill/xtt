//! Accounts: dev login, `/api/me`, logout, CSRF Origin check, closed signup.

mod common;

use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use xtt_server::Config;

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

/// Raw HTTP/1.1 request with `Host: <addr>`; `origin` and `cookie` headers when given.
async fn req(
    srv: &TestServer,
    method: &str,
    path: &str,
    origin: Option<&str>,
    cookie: Option<&str>,
    json: Option<&str>,
) -> Resp {
    let mut s = TcpStream::connect(srv.addr).await.unwrap();
    let mut r = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        srv.addr
    );
    if let Some(o) = origin {
        r += &format!("Origin: {o}\r\n");
    }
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

#[tokio::test]
async fn dev_login_me_logout() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let origin = format!("http://{}", srv.addr);
    let o = Some(origin.as_str());

    assert_eq!(
        req(&srv, "GET", "/api/me", None, None, None).await.status,
        401
    );

    let login = req(
        &srv,
        "POST",
        "/auth/dev",
        o,
        None,
        Some(r#"{"name":"Ann"}"#),
    )
    .await;
    assert_eq!(login.status, 204);
    let cookie = login.set_cookie.expect("session cookie");
    assert!(cookie.starts_with("xtt_session="));

    let me = req(&srv, "GET", "/api/me", None, Some(&cookie), None).await;
    assert_eq!(me.status, 200);
    let v: serde_json::Value = serde_json::from_str(&me.body).unwrap();
    assert_eq!(v["user"]["display_name"], "Ann");
    assert_eq!(v["providers"][0]["provider"], "dev");
    assert_eq!(v["enabled_providers"][0], "dev");
    assert_eq!(v["totp"], false);

    // Signing in again as the same name reuses the user.
    let again = req(
        &srv,
        "POST",
        "/auth/dev",
        o,
        None,
        Some(r#"{"name":"Ann"}"#),
    )
    .await;
    let me2 = req(
        &srv,
        "GET",
        "/api/me",
        None,
        again.set_cookie.as_deref(),
        None,
    )
    .await;
    let v2: serde_json::Value = serde_json::from_str(&me2.body).unwrap();
    assert_eq!(v2["user"]["id"], v["user"]["id"]);

    let out = req(&srv, "POST", "/auth/logout", o, Some(&cookie), None).await;
    assert_eq!(out.status, 204);
    assert_eq!(out.set_cookie.as_deref(), Some("xtt_session="));
    assert_eq!(
        req(&srv, "GET", "/api/me", None, Some(&cookie), None)
            .await
            .status,
        401
    );

    srv.stop().await;
}

#[tokio::test]
async fn foreign_or_missing_origin_is_forbidden() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let body = Some(r#"{"name":"Ann"}"#);

    let evil = req(
        &srv,
        "POST",
        "/auth/dev",
        Some("https://evil.example"),
        None,
        body,
    )
    .await;
    assert_eq!(evil.status, 403);
    assert!(evil.set_cookie.is_none());
    assert_eq!(
        req(&srv, "POST", "/auth/dev", None, None, body)
            .await
            .status,
        403
    );
    assert_eq!(
        req(
            &srv,
            "POST",
            "/auth/logout",
            Some("https://evil.example"),
            None,
            None
        )
        .await
        .status,
        403
    );

    srv.stop().await;
}

#[tokio::test]
async fn closed_signup_refuses_new_users_but_not_existing_ones() {
    let (_d, db) = temp_db();
    // Open: Ann signs up.
    let srv = TestServer::start_with(config(&db)).await;
    let origin = format!("http://{}", srv.addr);
    let r = req(
        &srv,
        "POST",
        "/auth/dev",
        Some(&origin),
        None,
        Some(r#"{"name":"Ann"}"#),
    )
    .await;
    assert_eq!(r.status, 204);
    srv.stop().await;

    // Closed (e.g. `XTT_ALLOW_SIGNUP=0` after a restart).
    let srv = TestServer::start_with(Config {
        allow_signup: false,
        ..config(&db)
    })
    .await;
    let origin = format!("http://{}", srv.addr);
    let o = Some(origin.as_str());

    let cfg = req(&srv, "GET", "/api/auth/config", None, None, None).await;
    let v: serde_json::Value = serde_json::from_str(&cfg.body).unwrap();
    assert_eq!(v["allow_signup"], false);

    let bob = req(
        &srv,
        "POST",
        "/auth/dev",
        o,
        None,
        Some(r#"{"name":"Bob"}"#),
    )
    .await;
    assert_eq!(bob.status, 403);
    assert!(bob.body.contains("signup_disabled"));
    assert!(bob.set_cookie.is_none());

    let ann = req(
        &srv,
        "POST",
        "/auth/dev",
        o,
        None,
        Some(r#"{"name":"Ann"}"#),
    )
    .await;
    assert_eq!(ann.status, 204);
    let me = req(
        &srv,
        "GET",
        "/api/me",
        None,
        ann.set_cookie.as_deref(),
        None,
    )
    .await;
    assert_eq!(me.status, 200);

    srv.stop().await;
}

#[tokio::test]
async fn dev_login_route_is_absent_unless_enabled() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;
    let origin = format!("http://{}", srv.addr);
    let r = req(
        &srv,
        "POST",
        "/auth/dev",
        Some(&origin),
        None,
        Some(r#"{"name":"Ann"}"#),
    )
    .await;
    assert!(r.set_cookie.is_none());
    assert_ne!(r.status, 204);
    srv.stop().await;
}
