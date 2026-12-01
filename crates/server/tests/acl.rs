//! Board ownership and access enforcement on the WebSocket and export paths, with
//! dev-login sessions.

mod common;

use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use xtt_protocol::{ClientMsg, ErrorCode, PROTOCOL_VERSION, ServerMsg};
use xtt_server::Config;
use xtt_server::acl::Visibility;

fn config(db: &std::path::Path) -> Config {
    Config {
        dev_login: true,
        secret_key: Some([7; 32]),
        ..test_config(db)
    }
}

/// Raw HTTP/1.1 request; returns (status, `name=value` of any Set-Cookie, body).
async fn http(
    srv: &TestServer,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    json: Option<&str>,
) -> (u16, Option<String>, String) {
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
    let set_cookie = head.lines().find_map(|l| {
        l.strip_prefix("set-cookie: ")
            .and_then(|v| v.split(';').next())
            .map(str::to_string)
    });
    (
        head.split(' ').nth(1).unwrap().parse().unwrap(),
        set_cookie,
        body.to_string(),
    )
}

/// Sign in as `name` with dev login; returns the session cookie (`xtt_session=...`).
async fn login(srv: &TestServer, name: &str) -> String {
    let (status, cookie, body) = http(
        srv,
        "POST",
        "/auth/dev",
        None,
        Some(&format!(r#"{{"name":"{name}"}}"#)),
    )
    .await;
    assert_eq!(status, 204, "dev login: {body}");
    cookie.expect("session cookie")
}

async fn connect(srv: &TestServer, board: &str, cookie: Option<&str>) -> Client {
    match cookie {
        Some(c) => Client::connect_with_cookie(&srv.ws_url(board), c).await,
        None => srv.connect(board).await,
    }
}

async fn send_hello(c: &mut Client, board: &str, client_id: u64, name: &str) {
    c.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: board.into(),
        client_id,
        name: name.into(),
        last_seq: None,
    })
    .await;
}

/// Join and expect a Welcome.
async fn join_as(srv: &TestServer, board: &str, cookie: Option<&str>, client_id: u64) -> (Client, ServerMsg) {
    let mut c = connect(srv, board, cookie).await;
    let w = c.hello(board, client_id, "", None).await;
    (c, w)
}

/// Read the outcome of a Hello: Ok on Welcome, else the Error code and close code.
async fn outcome(c: &mut Client) -> Result<(), (ErrorCode, Option<u16>)> {
    match c.recv().await {
        ServerMsg::Welcome { .. } => Ok(()),
        ServerMsg::Error { code, .. } => Err((code, c.expect_close().await)),
        m => panic!("unexpected {m:?}"),
    }
}

/// Join and expect a refusal: returns the Error code and close code.
async fn refused(srv: &TestServer, board: &str, cookie: Option<&str>, client_id: u64) -> (ErrorCode, Option<u16>) {
    let mut c = connect(srv, board, cookie).await;
    send_hello(&mut c, board, client_id, "").await;
    outcome(&mut c).await.expect_err("expected a refusal")
}

const SIGN_IN: (ErrorCode, Option<u16>) = (ErrorCode::SignInRequired, Some(4401));
const FORBIDDEN: (ErrorCode, Option<u16>) = (ErrorCode::Forbidden, Some(4403));

async fn owner_row(srv: &TestServer, board: &str) -> Option<(i64, String)> {
    sqlx::query_as("SELECT owner_id, visibility FROM boards WHERE board_id = ?")
        .bind(board)
        .fetch_optional(srv.state.store().pool())
        .await
        .unwrap()
}

async fn user_id(srv: &TestServer, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE display_name = ?")
        .bind(name)
        .fetch_one(srv.state.store().pool())
        .await
        .unwrap()
}

fn peer_names(welcome: &ServerMsg) -> Vec<String> {
    let ServerMsg::Welcome { peers, .. } = welcome else {
        panic!("{welcome:?}")
    };
    peers.iter().map(|p| p.name.clone()).collect()
}

#[tokio::test]
async fn anonymous_new_board_is_public_and_unowned() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;

    let (mut anon, _) = join_as(&srv, "anon", None, 1).await;
    anon.send(&ClientMsg::Ops {
        batch_id: 1,
        ops: vec![rect(1, 1, 0.0)],
    })
    .await;
    assert!(matches!(anon.recv().await, ServerMsg::Ack { .. }));
    assert_eq!(owner_row(&srv, "anon").await, None);

    // A signed-in user joining while it's occupied doesn't claim it.
    let (a, _) = join_as(&srv, "anon", Some(&alice), 2).await;
    anon.close().await;
    a.close().await;
    assert_eq!(owner_row(&srv, "anon").await, None);
    srv.stop().await;
}

#[tokio::test]
async fn existing_anonymous_board_stays_public_when_a_signed_in_user_joins() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let (mut anon, _) = join_as(&srv, "old", None, 1).await;
    anon.send(&ClientMsg::Ops {
        batch_id: 1,
        ops: vec![rect(1, 1, 0.0)],
    })
    .await;
    assert!(matches!(anon.recv().await, ServerMsg::Ack { .. }));
    anon.close().await;
    srv.stop().await;

    // Fresh process: the board has data, so a lone signed-in joiner can't claim it.
    let srv = TestServer::start_with(config(&db)).await;
    let (a, _) = join_as(&srv, "old", Some(&alice), 2).await;
    assert_eq!(owner_row(&srv, "old").await, None);
    let (b, _) = join_as(&srv, "old", None, 3).await;
    a.close().await;
    b.close().await;
    srv.stop().await;
}

#[tokio::test]
async fn signed_in_join_claims_a_new_board_as_private() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;

    let (a1, _) = join_as(&srv, "mine", Some(&alice), 1).await;
    // The Welcome is released only once the claim is durable.
    assert_eq!(
        owner_row(&srv, "mine").await,
        Some((user_id(&srv, "alice").await, Visibility::Private.as_str().into()))
    );

    assert_eq!(refused(&srv, "mine", None, 2).await, SIGN_IN);
    assert_eq!(refused(&srv, "mine", Some(&bob), 3).await, FORBIDDEN);

    // The owner gets back in, and an empty Hello name defaults to the account name.
    let (a2, w) = join_as(&srv, "mine", Some(&alice), 4).await;
    assert_eq!(peer_names(&w), vec!["alice".to_string()]);
    a1.close().await;
    a2.close().await;
    srv.stop().await;

    // Still private after a restart (ACL loaded from the DB), even once nobody is on it.
    let srv = TestServer::start_with(config(&db)).await;
    assert_eq!(refused(&srv, "mine", None, 5).await, SIGN_IN);
    assert_eq!(refused(&srv, "mine", Some(&bob), 6).await, FORBIDDEN);
    join_as(&srv, "mine", Some(&alice), 7).await.0.close().await;
    srv.stop().await;
}

#[tokio::test]
async fn concurrent_signed_in_joins_of_an_empty_board_make_exactly_one_owner() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    for round in 0..10 {
        let board = format!("race-{round}");
        let mut a = connect(&srv, &board, Some(&alice)).await;
        let mut b = connect(&srv, &board, Some(&bob)).await;
        tokio::join!(send_hello(&mut a, &board, 1, ""), send_hello(&mut b, &board, 2, ""));
        let (ra, rb) = tokio::join!(outcome(&mut a), outcome(&mut b));
        let owner = match (ra, rb) {
            (Ok(()), Err(e)) => {
                assert_eq!(e, FORBIDDEN);
                "alice"
            }
            (Err(e), Ok(())) => {
                assert_eq!(e, FORBIDDEN);
                "bob"
            }
            other => panic!("expected exactly one owner, got {other:?}"),
        };
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM boards WHERE board_id = ?")
            .bind(&board)
            .fetch_one(srv.state.store().pool())
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            owner_row(&srv, &board).await.unwrap().0,
            user_id(&srv, owner).await
        );
    }
    srv.stop().await;
}

#[tokio::test]
async fn export_respects_the_acl() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    let path = "/api/boards/priv/export";

    let (mut a, _) = join_as(&srv, "priv", Some(&alice), 1).await;
    a.send(&ClientMsg::Ops {
        batch_id: 1,
        ops: vec![rect(1, 1, 0.0)],
    })
    .await;
    assert!(matches!(a.recv().await, ServerMsg::Ack { .. }));

    // From the running actor.
    let (s, _, body) = http(&srv, "GET", path, None, None).await;
    assert_eq!((s, body.as_str()), (401, r#"{"error":"sign_in_required"}"#));
    let (s, _, body) = http(&srv, "GET", path, Some(&bob), None).await;
    assert_eq!((s, body.as_str()), (403, r#"{"error":"forbidden"}"#));
    let (s, _, body) = http(&srv, "GET", path, Some(&alice), None).await;
    assert_eq!(s, 200, "{body}");
    assert!(body.contains(r#""seq":1"#), "{body}");
    a.close().await;
    srv.stop().await;

    // From the DB (no actor running).
    let srv = TestServer::start_with(config(&db)).await;
    assert_eq!(srv.state.registry().active_boards(), 0);
    assert_eq!(http(&srv, "GET", path, None, None).await.0, 401);
    assert_eq!(http(&srv, "GET", path, Some(&bob), None).await.0, 403);
    assert_eq!(http(&srv, "GET", path, Some(&alice), None).await.0, 200);
    // Unowned boards export to anyone, and exporting never claims.
    assert_eq!(http(&srv, "GET", "/api/boards/open/export", Some(&bob), None).await.0, 200);
    assert_eq!(owner_row(&srv, "open").await, None);
    srv.stop().await;
}
