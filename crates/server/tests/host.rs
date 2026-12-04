//! `XTT_PUBLIC_ORIGIN`: other hosts are redirected/refused; WS Origin must match.

mod common;

use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use xtt_server::host::PublicOrigin;

async fn start(db: &std::path::Path) -> TestServer {
    TestServer::start_with(xtt_server::Config {
        public_origin: Some(PublicOrigin::parse("https://xtt.me").unwrap()),
        ..test_config(db)
    })
    .await
}

/// Raw GET with a chosen Host; returns (status, Location header).
async fn get_as(srv: &TestServer, host: &str, path: &str) -> (u16, Option<String>) {
    let mut s = TcpStream::connect(srv.addr).await.unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf);
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    let location = text
        .lines()
        .find_map(|l| l.strip_prefix("location: ").map(str::to_string));
    (status, location)
}

async fn ws_status(srv: &TestServer, host: &str, origin: Option<&str>) -> u16 {
    let mut req = srv.ws_url("board1").into_client_request().unwrap();
    req.headers_mut().insert("host", host.parse().unwrap());
    if let Some(o) = origin {
        req.headers_mut().insert("origin", o.parse().unwrap());
    }
    match tokio_tungstenite::connect_async(req).await {
        Ok((_, resp)) => resp.status().as_u16(),
        Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => resp.status().as_u16(),
        Err(e) => panic!("ws connect: {e}"),
    }
}

#[tokio::test]
async fn fly_dev_pages_redirect_and_app_endpoints_are_refused() {
    let (_d, db) = temp_db();
    let srv = start(&db).await;

    assert_eq!(
        get_as(&srv, "xtt.fly.dev", "/b/abc?x=1").await,
        (301, Some("https://xtt.me/b/abc?x=1".into()))
    );
    assert_eq!(
        get_as(&srv, "xtt.fly.dev", "/api/boards/abc/export")
            .await
            .0,
        421
    );
    assert_eq!(get_as(&srv, "xtt.fly.dev", "/healthz").await.0, 200);
    assert_eq!(
        ws_status(&srv, "xtt.fly.dev", Some("https://xtt.fly.dev")).await,
        421
    );

    srv.stop().await;
}

#[tokio::test]
async fn canonical_host_works_and_ws_origin_is_checked() {
    let (_d, db) = temp_db();
    let srv = start(&db).await;

    assert_eq!(
        get_as(&srv, "xtt.me", "/api/boards/abc/export").await.0,
        200
    );
    assert_eq!(ws_status(&srv, "xtt.me", Some("https://xtt.me")).await, 101);
    assert_eq!(ws_status(&srv, "xtt.me", None).await, 101);
    assert_eq!(
        ws_status(&srv, "xtt.me", Some("https://evil.example")).await,
        403
    );

    srv.stop().await;
}

#[tokio::test]
async fn unset_public_origin_allows_any_host() {
    let (_d, db) = temp_db();
    let srv = TestServer::start(&db).await;

    assert_eq!(
        get_as(&srv, "xtt.fly.dev", "/api/boards/abc/export")
            .await
            .0,
        200
    );
    assert_eq!(
        ws_status(&srv, "xtt.fly.dev", Some("https://evil.example")).await,
        101
    );

    srv.stop().await;
}

/// An HTTP/1.0 request may carry no Host at all: it's treated like a wrong host.
#[tokio::test]
async fn request_without_a_host() {
    let (_d, db) = temp_db();
    let srv = start(&db).await;
    let mut s = TcpStream::connect(srv.addr).await.unwrap();
    s.write_all(b"GET /b/abc HTTP/1.0\r\n\r\n").await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf);
    assert!(text.starts_with("HTTP/1.0 301"), "{text}");
    assert!(text.contains("location: https://xtt.me/b/abc"), "{text}");
    srv.stop().await;
}
