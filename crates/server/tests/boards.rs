//! Board management (accounts phase 5): visibility, invite links, members and deletion,
//! with live enforcement on connected sockets.

mod common;

use common::*;
use serde_json::Value;
use xtt_protocol::{ClientMsg, ErrorCode, PROTOCOL_VERSION, ServerMsg, Sync};
use xtt_server::Config;

fn config(db: &std::path::Path) -> Config {
    Config {
        dev_login: true,
        secret_key: Some([7; 32]),
        ..test_config(db)
    }
}

const SIGN_IN: (ErrorCode, Option<u16>) = (ErrorCode::SignInRequired, Some(4401));
const FORBIDDEN: (ErrorCode, Option<u16>) = (ErrorCode::Forbidden, Some(4403));

async fn connect(srv: &TestServer, board: &str, cookie: Option<&str>) -> Client {
    match cookie {
        Some(c) => Client::connect_with_cookie(&srv.ws_url(board), c).await,
        None => srv.connect(board).await,
    }
}

async fn join_as(srv: &TestServer, board: &str, cookie: Option<&str>, client_id: u64) -> (Client, ServerMsg) {
    let mut c = connect(srv, board, cookie).await;
    let w = c.hello(board, client_id, "", None).await;
    (c, w)
}

/// Join and expect a refusal: the Error code and close code.
async fn refused(srv: &TestServer, board: &str, cookie: Option<&str>, client_id: u64) -> (ErrorCode, Option<u16>) {
    let mut c = connect(srv, board, cookie).await;
    c.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        board_id: board.into(),
        client_id,
        name: String::new(),
        last_seq: None,
    })
    .await;
    match c.recv().await {
        ServerMsg::Error { code, .. } => (code, c.expect_close().await),
        m => panic!("expected a refusal, got {m:?}"),
    }
}

/// A live connection is closed by the server: skip anything else queued, then return the
/// Error code and close code.
async fn kicked(c: &mut Client) -> (ErrorCode, Option<u16>) {
    loop {
        match c.try_recv().await {
            Some(ServerMsg::Error { code, .. }) => return (code, c.expect_close().await),
            Some(_) => continue,
            None => panic!("closed without an Error"),
        }
    }
}

/// Send one rectangle and wait for its Ack (skipping other traffic).
async fn draw(c: &mut Client, client_id: u64, batch_id: u64) {
    c.send(&ClientMsg::Ops {
        batch_id,
        ops: vec![rect(client_id, batch_id, 0.0)],
    })
    .await;
    loop {
        if let ServerMsg::Ack { batch_id: b, .. } = c.recv().await
            && b == batch_id
        {
            return;
        }
    }
}

fn json(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"))
}

/// Signed-in `cookie` claims `board` (private) by joining it empty, then leaves.
async fn claim(srv: &TestServer, board: &str, cookie: &str) {
    join_as(srv, board, Some(cookie), 900).await.0.close().await;
}

/// Owner creates an invite; returns (invite id, token).
async fn invite(srv: &TestServer, board: &str, owner: &str) -> (String, String) {
    let (s, _, body) = http(srv, "POST", &format!("/api/boards/{board}/invites"), Some(owner), None).await;
    assert_eq!(s, 201, "{body}");
    let v = json(&body);
    let url = v["url"].as_str().unwrap();
    let token = url.strip_prefix("/i/").expect("url is /i/{token}").to_string();
    (v["id"].as_str().unwrap().to_string(), token)
}

async fn accept(srv: &TestServer, token: &str, cookie: Option<&str>) -> (u16, String) {
    let (s, _, body) = http(srv, "POST", &format!("/api/invites/{token}/accept"), cookie, None).await;
    (s, body)
}

async fn user_id(srv: &TestServer, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE display_name = ?")
        .bind(name)
        .fetch_one(srv.state.store().pool())
        .await
        .unwrap()
}

/// Rows for `board` in `table` (a fixed name from this file).
async fn count(srv: &TestServer, table: &'static str, board: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {table} WHERE board_id = ?");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(board)
        .fetch_one(srv.state.store().pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn invite_grants_membership_that_outlives_the_link() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    claim(&srv, "inv", &alice).await;
    assert_eq!(refused(&srv, "inv", Some(&bob), 1).await, FORBIDDEN);

    let (id, token) = invite(&srv, "inv", &alice).await;
    // Signed out: 401, and nothing redeemed.
    assert_eq!(accept(&srv, &token, None).await.0, 401);
    let (s, body) = accept(&srv, &token, Some(&bob)).await;
    assert_eq!((s, json(&body)["board_id"].as_str()), (200, Some("inv")), "{body}");
    // Redeeming again (or by the owner) is a harmless no-op.
    assert_eq!(accept(&srv, &token, Some(&bob)).await.0, 200);
    assert_eq!(accept(&srv, &token, Some(&alice)).await.0, 200);

    join_as(&srv, "inv", Some(&bob), 2).await.0.close().await;

    // bob sees it in his boards; alice sees him as a member.
    let (s, _, body) = http(&srv, "GET", "/api/boards", Some(&bob), None).await;
    assert_eq!(s, 200);
    let boards = json(&body)["boards"].clone();
    assert_eq!(boards[0]["id"], "inv", "{body}");
    assert_eq!(boards[0]["role"], "member");
    assert_eq!(boards[0]["owner"]["display_name"], "alice");
    let (_, _, body) = http(&srv, "GET", "/api/boards/inv/members", Some(&alice), None).await;
    let v = json(&body);
    assert_eq!(v["members"][0]["display_name"], "bob", "{body}");
    assert_eq!(v["owner"]["display_name"], "alice");
    let (_, _, body) = http(&srv, "GET", "/api/boards/inv", Some(&bob), None).await;
    assert_eq!(json(&body)["role"], "member", "{body}");

    // The link is revoked and the server restarts: bob still gets in, with no link.
    let path = format!("/api/boards/inv/invites/{id}");
    assert_eq!(http(&srv, "DELETE", &path, Some(&alice), None).await.0, 204);
    srv.stop().await;
    let srv = TestServer::start_with(config(&db)).await;
    join_as(&srv, "inv", Some(&bob), 3).await.0.close().await;
    srv.stop().await;
}

#[tokio::test]
async fn accepting_while_the_board_is_live_lets_the_member_straight_in() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    // The actor is running (alice is on the board) and has the old ACL in memory.
    let (a, _) = join_as(&srv, "live", Some(&alice), 1).await;
    let (_, token) = invite(&srv, "live", &alice).await;
    assert_eq!(refused(&srv, "live", Some(&bob), 2).await, FORBIDDEN);
    assert_eq!(accept(&srv, &token, Some(&bob)).await.0, 200);
    join_as(&srv, "live", Some(&bob), 3).await.0.close().await;
    a.close().await;
    srv.stop().await;
}

#[tokio::test]
async fn expired_revoked_and_unknown_invites_are_rejected() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    claim(&srv, "x", &alice).await;

    let (revoked_id, revoked) = invite(&srv, "x", &alice).await;
    let (expired_id, expired) = invite(&srv, "x", &alice).await;
    let (live_id, _) = invite(&srv, "x", &alice).await;
    let path = format!("/api/boards/x/invites/{revoked_id}");
    assert_eq!(http(&srv, "DELETE", &path, Some(&alice), None).await.0, 204);
    assert_eq!(http(&srv, "DELETE", &path, Some(&alice), None).await.0, 404, "already revoked");
    sqlx::query("UPDATE board_invites SET expires_at = 1 WHERE board_id = 'x' AND hex(token_hash) = upper(?)")
        .bind(&expired_id)
        .execute(srv.state.store().pool())
        .await
        .unwrap();

    let (s, body) = accept(&srv, &revoked, Some(&bob)).await;
    assert_eq!((s, body.as_str()), (410, r#"{"error":"invite_revoked"}"#));
    let (s, body) = accept(&srv, &expired, Some(&bob)).await;
    assert_eq!((s, body.as_str()), (410, r#"{"error":"invite_expired"}"#));
    let unknown = "A".repeat(43);
    let (s, body) = accept(&srv, &unknown, Some(&bob)).await;
    assert_eq!((s, body.as_str()), (404, r#"{"error":"invite_not_found"}"#));
    assert_eq!(accept(&srv, "garbage", Some(&bob)).await.0, 404);
    assert_eq!(refused(&srv, "x", Some(&bob), 1).await, FORBIDDEN);

    // Only the live one is listed.
    let (_, _, body) = http(&srv, "GET", "/api/boards/x/invites", Some(&alice), None).await;
    let v = json(&body);
    let ids: Vec<&str> = v["invites"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec![live_id.as_str()], "{body}");
    srv.stop().await;
}

#[tokio::test]
async fn removing_a_member_kicks_their_live_socket() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    let (mut a, _) = join_as(&srv, "rm", Some(&alice), 1).await;
    let (_, token) = invite(&srv, "rm", &alice).await;
    assert_eq!(accept(&srv, &token, Some(&bob)).await.0, 200);
    let (mut b, _) = join_as(&srv, "rm", Some(&bob), 2).await;

    let bob_id = user_id(&srv, "bob").await;
    let path = format!("/api/boards/rm/members/{bob_id}");
    assert_eq!(http(&srv, "DELETE", &path, Some(&alice), None).await.0, 204);
    assert_eq!(kicked(&mut b).await, FORBIDDEN);
    assert_eq!(refused(&srv, "rm", Some(&bob), 3).await, FORBIDDEN);
    assert_eq!(http(&srv, "DELETE", &path, Some(&alice), None).await.0, 404);
    let alice_id = user_id(&srv, "alice").await;
    let own = format!("/api/boards/rm/members/{alice_id}");
    assert_eq!(http(&srv, "DELETE", &own, Some(&alice), None).await.0, 400);

    // The owner is unaffected.
    draw(&mut a, 1, 1).await;
    a.close().await;
    srv.stop().await;
}

#[tokio::test]
async fn making_a_board_private_kicks_live_non_members() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let carol = login(&srv, "carol").await;
    let (mut a, _) = join_as(&srv, "vis", Some(&alice), 1).await;

    let patch = |v: &'static str| {
        let alice = alice.clone();
        let srv = &srv;
        async move {
            let body = format!(r#"{{"visibility":"{v}"}}"#);
            http(srv, "PATCH", "/api/boards/vis", Some(&alice), Some(&body)).await
        }
    };
    let (s, _, body) = patch("public").await;
    assert_eq!((s, body.as_str()), (200, r#"{"title":null,"visibility":"public"}"#));
    let (s, _, body) = http(&srv, "GET", "/api/boards/vis", None, None).await;
    assert_eq!(s, 200);
    assert_eq!(json(&body)["visibility"], "public");
    assert_eq!(json(&body)["role"], "none");

    let (mut c, _) = join_as(&srv, "vis", Some(&carol), 2).await;
    let (mut anon, _) = join_as(&srv, "vis", None, 3).await;
    assert_eq!(patch("private").await.0, 200);
    assert_eq!(kicked(&mut c).await, FORBIDDEN);
    assert_eq!(kicked(&mut anon).await, SIGN_IN);
    assert_eq!(refused(&srv, "vis", Some(&carol), 4).await, FORBIDDEN);
    assert_eq!(http(&srv, "GET", "/api/boards/vis", Some(&carol), None).await.0, 403);
    draw(&mut a, 1, 1).await;

    assert_eq!(patch("secret").await.0, 400);
    a.close().await;
    srv.stop().await;
}

#[tokio::test]
async fn non_owners_get_403_on_every_management_endpoint() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    let carol = login(&srv, "carol").await;
    claim(&srv, "own", &alice).await;
    let (invite_id, token) = invite(&srv, "own", &alice).await;
    assert_eq!(accept(&srv, &token, Some(&bob)).await.0, 200);
    let bob_id = user_id(&srv, "bob").await;
    // An unowned board has no owner to manage it.
    join_as(&srv, "open", None, 1).await.0.close().await;

    let vis = Some(r#"{"visibility":"public"}"#);
    for board in ["own", "open"] {
        let endpoints = [
            ("PATCH", format!("/api/boards/{board}"), vis),
            ("DELETE", format!("/api/boards/{board}"), None),
            ("GET", format!("/api/boards/{board}/members"), None),
            ("DELETE", format!("/api/boards/{board}/members/{bob_id}"), None),
            ("GET", format!("/api/boards/{board}/invites"), None),
            ("POST", format!("/api/boards/{board}/invites"), None),
            ("DELETE", format!("/api/boards/{board}/invites/{invite_id}"), None),
        ];
        for (method, path, body) in &endpoints {
            for (who, cookie) in [("member", &bob), ("stranger", &carol), ("owner-elsewhere", &alice)] {
                if board == "own" && who == "owner-elsewhere" {
                    continue;
                }
                let (s, _, resp) = http(&srv, method, path, Some(cookie), *body).await;
                assert_eq!(s, 403, "{who} {method} {path}: {resp}");
            }
            assert_eq!(http(&srv, method, path, None, *body).await.0, 401, "anon {method} {path}");
        }
    }
    // Nothing changed.
    assert_eq!(count(&srv, "boards", "own").await, 1);
    assert_eq!(count(&srv, "board_members", "own").await, 1);
    let (_, _, body) = http(&srv, "GET", "/api/boards/own", Some(&alice), None).await;
    assert_eq!(json(&body)["visibility"], "private");
    assert_eq!(json(&body)["role"], "owner");
    srv.stop().await;
}

#[tokio::test]
async fn deleting_a_board_closes_its_sockets_and_it_loads_empty() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    let (mut a, _) = join_as(&srv, "del", Some(&alice), 1).await;
    let (_, token) = invite(&srv, "del", &alice).await;
    assert_eq!(accept(&srv, &token, Some(&bob)).await.0, 200);
    let (mut b, _) = join_as(&srv, "del", Some(&bob), 2).await;
    for i in 1..=3 {
        draw(&mut a, 1, i).await;
    }

    assert_eq!(http(&srv, "DELETE", "/api/boards/del", Some(&alice), None).await.0, 204);
    assert_eq!(kicked(&mut a).await, FORBIDDEN);
    assert_eq!(kicked(&mut b).await, FORBIDDEN);
    for t in ["boards", "board_members", "board_invites", "ops", "snapshots"] {
        assert_eq!(count(&srv, t, "del").await, 0, "{t}");
    }
    // Gone from alice's list; the id now loads as a new, empty, unowned board.
    let (_, _, body) = http(&srv, "GET", "/api/boards", Some(&alice), None).await;
    assert_eq!(json(&body)["boards"], serde_json::json!([]));
    let (c, w) = join_as(&srv, "del", None, 3).await;
    let ServerMsg::Welcome { seq, sync, .. } = w else { unreachable!() };
    assert_eq!(seq, 0);
    assert!(matches!(sync, Sync::Snapshot(ref e) if e.is_empty()), "{sync:?}");
    c.close().await;
    let (s, _, body) = http(&srv, "GET", "/api/boards/del", None, None).await;
    assert_eq!((s, json(&body)["owned"].as_bool()), (200, Some(false)));
    srv.stop().await;

    // Deleting a board with no actor running (fresh process) works too, and survives a
    // restart.
    let srv = TestServer::start_with(config(&db)).await;
    let (mut a, _) = join_as(&srv, "cold", Some(&alice), 4).await;
    draw(&mut a, 4, 1).await;
    a.close().await;
    srv.stop().await;
    let srv = TestServer::start_with(config(&db)).await;
    assert_eq!(srv.state.registry().active_boards(), 0);
    assert_eq!(http(&srv, "DELETE", "/api/boards/cold", Some(&alice), None).await.0, 204);
    srv.stop().await;
    let srv = TestServer::start_with(config(&db)).await;
    let (_, w) = join_as(&srv, "cold", None, 5).await;
    assert!(matches!(w, ServerMsg::Welcome { seq: 0, .. }), "{w:?}");
    srv.stop().await;
}

/// Raw GET with extra request headers; returns (status, lowercased head, body).
async fn get_with(srv: &TestServer, path: &str, cookie: Option<&str>, extra: &[(&str, &str)]) -> (u16, String, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(srv.addr).await.unwrap();
    let mut r = format!("GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n", srv.addr);
    if let Some(c) = cookie {
        r += &format!("Cookie: {c}\r\n");
    }
    for (k, v) in extra {
        r += &format!("{k}: {v}\r\n");
    }
    r += "\r\n";
    s.write_all(r.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    (head.split(' ').nth(1).unwrap().parse().unwrap(), head.to_lowercase(), body.to_string())
}

/// The `etag` header from a lowercased head.
fn etag(head: &str) -> Option<String> {
    head.lines().find_map(|l| l.strip_prefix("etag: ").map(str::to_string))
}

/// Ids of `GET /api/boards{query}`, plus `total`.
async fn list(srv: &TestServer, cookie: &str, query: &str) -> (Vec<String>, i64) {
    let (s, _, body) = http(srv, "GET", &format!("/api/boards{query}"), Some(cookie), None).await;
    assert_eq!(s, 200, "{query}: {body}");
    let v = json(&body);
    let ids = v["boards"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap().to_string()).collect();
    (ids, v["total"].as_i64().unwrap())
}

async fn set_edited(srv: &TestServer, board: &str, at: i64) {
    sqlx::query("UPDATE boards SET edited_at = ? WHERE board_id = ?")
        .bind(at)
        .bind(board)
        .execute(srv.state.store().pool())
        .await
        .unwrap();
}

async fn patch_board(srv: &TestServer, board: &str, cookie: &str, body: &str) -> (u16, String) {
    let (s, _, body) = http(srv, "PATCH", &format!("/api/boards/{board}"), Some(cookie), Some(body)).await;
    (s, body)
}

#[tokio::test]
async fn boards_list_is_paged_last_edited_first() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    for b in ["p0", "p1", "p2", "p3", "p4"] {
        claim(&srv, b, &alice).await;
    }
    // Drawing records when the board was last edited.
    let (mut c, _) = join_as(&srv, "p2", Some(&alice), 1).await;
    draw(&mut c, 1, 1).await;
    c.close().await;
    let edited: Option<i64> = sqlx::query_scalar("SELECT edited_at FROM boards WHERE board_id = 'p2'")
        .fetch_one(srv.state.store().pool())
        .await
        .unwrap();
    assert!(edited.is_some());
    // A fixed order: p3, p1, p4, p0, p2 (most recent first).
    for (b, at) in [("p3", 500), ("p1", 400), ("p4", 300), ("p0", 200), ("p2", 100)] {
        set_edited(&srv, b, at).await;
    }

    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(list(&srv, &alice, "?limit=2").await, (ids(&["p3", "p1"]), 5));
    assert_eq!(list(&srv, &alice, "?limit=2&page=2").await, (ids(&["p4", "p0"]), 5));
    assert_eq!(list(&srv, &alice, "?limit=2&page=3").await, (ids(&["p2"]), 5));
    assert_eq!(list(&srv, &alice, "?limit=2&page=4").await, (ids(&[]), 5));
    let (_, _, body) = http(&srv, "GET", "/api/boards", Some(&alice), None).await;
    let v = json(&body);
    assert_eq!((v["page"].as_i64(), v["limit"].as_i64()), (Some(1), Some(12)), "{body}");
    assert_eq!(v["boards"][0]["title"], Value::Null);
    assert_eq!(v["boards"][0]["edited_at"], 500);
    assert_eq!(http(&srv, "GET", "/api/boards?filter=nope", Some(&alice), None).await.0, 400);
    assert_eq!(http(&srv, "GET", "/api/boards", None, None).await.0, 401);

    // bob joins p4 through an invite: shared with him, not owned.
    let (_, token) = invite(&srv, "p4", &alice).await;
    assert_eq!(accept(&srv, &token, Some(&bob)).await.0, 200);
    claim(&srv, "bobs", &bob).await;
    set_edited(&srv, "bobs", 50).await;
    assert_eq!(list(&srv, &bob, "").await, (ids(&["p4", "bobs"]), 2));
    assert_eq!(list(&srv, &bob, "?filter=shared").await, (ids(&["p4"]), 1));
    assert_eq!(list(&srv, &bob, "?filter=owned").await, (ids(&["bobs"]), 1));
    assert_eq!(list(&srv, &alice, "?filter=shared").await, (ids(&[]), 0));

    // Renaming (owner only) shows in the list, in board info and in search.
    let (s, body) = patch_board(&srv, "p0", &alice, r#"{"title":"  Q3 Roadmap "}"#).await;
    assert_eq!((s, json(&body)["title"].as_str()), (200, Some("Q3 Roadmap")), "{body}");
    assert_eq!(json(&body)["visibility"], "private");
    assert_eq!(patch_board(&srv, "p4", &bob, r#"{"title":"mine now"}"#).await.0, 403);
    assert_eq!(patch_board(&srv, "p0", &alice, r#"{"title":"bad\u0007"}"#).await.0, 400);
    assert_eq!(patch_board(&srv, "p0", &alice, "{}").await.0, 400);
    assert_eq!(list(&srv, &alice, "?q=roadmap").await, (ids(&["p0"]), 1));
    assert_eq!(list(&srv, &alice, "?q=P1").await, (ids(&["p1"]), 1));
    assert_eq!(list(&srv, &alice, "?q=zzz").await, (ids(&[]), 0));
    let (_, _, body) = http(&srv, "GET", "/api/boards/p0", Some(&alice), None).await;
    assert_eq!(json(&body)["title"], "Q3 Roadmap");
    // An empty title makes it untitled again.
    let (_, body) = patch_board(&srv, "p0", &alice, r#"{"title":""}"#).await;
    assert_eq!(json(&body)["title"], Value::Null);
    srv.stop().await;
}

#[tokio::test]
async fn thumbnails_follow_board_access() {
    let (_d, db) = temp_db();
    let srv = TestServer::start_with(config(&db)).await;
    let alice = login(&srv, "alice").await;
    let bob = login(&srv, "bob").await;
    let path = "/api/boards/th/thumbnail";

    // Empty owned board: nothing to show.
    claim(&srv, "th", &alice).await;
    assert_eq!(get_with(&srv, path, Some(&alice), &[]).await.0, 204);

    // Drawn on, with the actor running: drawn from the live document.
    let (mut a, _) = join_as(&srv, "th", Some(&alice), 1).await;
    draw(&mut a, 1, 1).await;
    let (s, head, body) = get_with(&srv, path, Some(&alice), &[]).await;
    assert_eq!(s, 200, "{body}");
    assert!(head.contains("content-type: image/svg+xml"), "{head}");
    assert!(head.contains("cache-control: private, no-cache"), "{head}");
    assert!(head.contains("content-security-policy: default-src 'none'"), "{head}");
    assert!(body.starts_with("<svg") && body.contains("<rect"), "{body}");
    let tag = etag(&head).expect("etag");
    assert_eq!(get_with(&srv, path, Some(&alice), &[("If-None-Match", &tag)]).await.0, 304);

    // Private: signed out 401, a stranger 403, even with a matching ETag.
    assert_eq!(get_with(&srv, path, None, &[]).await.0, 401);
    assert_eq!(get_with(&srv, path, Some(&bob), &[]).await.0, 403);
    assert_eq!(get_with(&srv, path, Some(&bob), &[("If-None-Match", &tag)]).await.0, 403);

    // A member may see it; so may anyone once it's public.
    let (_, token) = invite(&srv, "th", &alice).await;
    assert_eq!(accept(&srv, &token, Some(&bob)).await.0, 200);
    assert_eq!(get_with(&srv, path, Some(&bob), &[]).await.0, 200);
    assert_eq!(patch_board(&srv, "th", &alice, r#"{"visibility":"public"}"#).await.0, 200);
    assert_eq!(get_with(&srv, path, None, &[]).await.0, 200);
    assert_eq!(patch_board(&srv, "th", &alice, r#"{"visibility":"private"}"#).await.0, 200);

    // A new edit makes the stored one stale: a new ETag.
    draw(&mut a, 1, 2).await;
    let (s, head, _) = get_with(&srv, path, Some(&alice), &[("If-None-Match", &tag)]).await;
    assert_eq!(s, 200);
    assert_ne!(etag(&head), Some(tag));
    a.close().await;

    // Unowned boards keep no thumbnail, data or not.
    let (mut c, _) = join_as(&srv, "free", None, 2).await;
    draw(&mut c, 2, 1).await;
    c.close().await;
    assert_eq!(get_with(&srv, "/api/boards/free/thumbnail", None, &[]).await.0, 404);
    assert_eq!(get_with(&srv, "/api/boards/nothing/thumbnail", Some(&alice), &[]).await.0, 404);
    assert_eq!(get_with(&srv, "/api/boards/bad%20id/thumbnail", Some(&alice), &[]).await.0, 400);
    srv.stop().await;

    // No actor (fresh process): the one stored at shutdown, with the same access rules.
    let srv = TestServer::start_with(config(&db)).await;
    assert_eq!(count(&srv, "board_thumbnails", "th").await, 1);
    let (s, _, body) = get_with(&srv, path, Some(&alice), &[]).await;
    assert!(s == 200 && body.contains("<rect"), "{s} {body}");
    assert_eq!(get_with(&srv, path, None, &[]).await.0, 401);
    assert_eq!(srv.state.registry().active_boards(), 0, "a thumbnail doesn't load the board");

    // A board never drawn (from before thumbnails) is drawn from the DB on first use.
    sqlx::query("DELETE FROM board_thumbnails").execute(srv.state.store().pool()).await.unwrap();
    let (s, _, body) = get_with(&srv, path, Some(&bob), &[]).await;
    assert!(s == 200 && body.contains("<rect"), "{s} {body}");
    assert_eq!(count(&srv, "board_thumbnails", "th").await, 1);

    // Deleting the board deletes its thumbnail.
    assert_eq!(http(&srv, "DELETE", "/api/boards/th", Some(&alice), None).await.0, 204);
    assert_eq!(count(&srv, "board_thumbnails", "th").await, 0);
    srv.stop().await;
}
