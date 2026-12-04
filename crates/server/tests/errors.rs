//! Server-side failures behind the HTTP API: a query that fails answers 500 (or, for
//! best-effort housekeeping, is logged and skipped) rather than hanging or panicking. The
//! database is broken on purpose: a table renamed away, a trigger that refuses a write, or
//! a row that doesn't decode.

mod common;

use common::*;
use serde_json::Value;
use std::time::Duration;
use xtt_server::Config;

fn config(db: &std::path::Path) -> Config {
    Config {
        dev_login: true,
        secret_key: Some([7; 32]),
        // Boards with nobody on them stop right away, so requests hit the database.
        board_idle_evict: Duration::ZERO,
        ..test_config(db)
    }
}

async fn server() -> (tempfile::TempDir, TestServer) {
    let (dir, db) = temp_db();
    (dir, TestServer::start_with(config(&db)).await)
}

fn json(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"))
}

async fn status(
    srv: &TestServer,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<&str>,
) -> u16 {
    http(srv, method, path, cookie, body).await.0
}

/// `cookie` claims `board` (private) by joining it empty, then leaves; returns once the
/// board's actor has stopped.
async fn owned_board(srv: &TestServer, board: &str, cookie: &str) {
    let mut c = Client::connect_with_cookie(&srv.ws_url(board), cookie).await;
    c.hello(board, 77, "", None).await;
    c.close().await;
    stopped(srv, board).await;
}

async fn stopped(srv: &TestServer, board: &str) {
    let reg = srv.state.registry().clone();
    let board = board.to_string();
    eventually(move || reg.get(&board).is_none()).await;
}

// ---- accounts ----

#[tokio::test]
async fn account_routes_fail_closed() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;

    assert_eq!(
        status(&srv, "POST", "/auth/dev", None, Some(r#"{"name":"  "}"#)).await,
        400
    );
    let long = format!(r#"{{"name":"{}"}}"#, "x".repeat(65));
    assert_eq!(
        status(&srv, "POST", "/auth/dev", None, Some(&long)).await,
        400
    );

    // Expired-session cleanup is housekeeping: a failure doesn't stop the sign-in.
    fail_on(&srv, "DELETE", "sessions").await;
    assert_eq!(
        status(&srv, "POST", "/auth/dev", None, Some(r#"{"name":"Bob"}"#)).await,
        204
    );
    // Replacing the browser's old session is not.
    assert_eq!(
        status(
            &srv,
            "POST",
            "/auth/dev",
            Some(&ann),
            Some(r#"{"name":"Bob"}"#)
        )
        .await,
        500
    );
    assert_eq!(
        status(&srv, "POST", "/auth/logout", Some(&ann), None).await,
        500
    );
    exec(&srv, "DROP TRIGGER fail_DELETE_sessions").await;

    fail_on(&srv, "INSERT", "sessions").await;
    assert_eq!(
        status(&srv, "POST", "/auth/dev", None, Some(r#"{"name":"Ann"}"#)).await,
        500
    );
    exec(&srv, "DROP TRIGGER fail_INSERT_sessions").await;

    break_table(&srv, "totp").await;
    assert_eq!(status(&srv, "GET", "/api/me", Some(&ann), None).await, 500);
    assert_eq!(
        status(&srv, "POST", "/auth/dev", None, Some(r#"{"name":"Ann"}"#)).await,
        500
    );

    break_table(&srv, "identities").await;
    assert_eq!(status(&srv, "GET", "/api/me", Some(&ann), None).await, 500);
    assert_eq!(
        status(&srv, "POST", "/auth/dev", None, Some(r#"{"name":"Cy"}"#)).await,
        500
    );

    // Every signed-in route needs the session lookup.
    break_table(&srv, "sessions").await;
    assert_eq!(status(&srv, "GET", "/api/me", Some(&ann), None).await, 500);
    assert_eq!(
        status(&srv, "GET", "/api/auth/config", Some(&ann), None).await,
        500
    );
    // Signed out, nothing is looked up.
    assert_eq!(
        status(&srv, "GET", "/api/auth/config", None, None).await,
        200
    );
    srv.stop().await;
}

// ---- board management ----

#[tokio::test]
async fn management_rejects_bad_ids_and_unknown_invites() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "b1", &ann).await;
    for (method, path) in [
        ("PATCH", "/api/boards/bad.id"),
        ("GET", "/api/boards/bad.id"),
        ("GET", "/api/boards/bad.id/members"),
    ] {
        let (s, _, body) = http(&srv, method, path, Some(&ann), Some(r#"{"title":"x"}"#)).await;
        assert_eq!(
            (s, json(&body)["error"].as_str()),
            (400, Some("invalid_board_id")),
            "{method} {path}"
        );
    }
    for invite in ["zz", "00ff"] {
        let (s, _, body) = http(
            &srv,
            "DELETE",
            &format!("/api/boards/b1/invites/{invite}"),
            Some(&ann),
            None,
        )
        .await;
        assert_eq!(
            (s, json(&body)["error"].as_str()),
            (404, Some("invite_not_found"))
        );
    }
    srv.stop().await;
}

/// With no actor running, a visibility change just updates the row; the next actor loads it.
#[tokio::test]
async fn visibility_change_with_no_live_board() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "b1", &ann).await;
    let (s, _, body) = http(
        &srv,
        "PATCH",
        "/api/boards/b1",
        Some(&ann),
        Some(r#"{"visibility":"public"}"#),
    )
    .await;
    assert_eq!(
        (s, json(&body)["visibility"].as_str()),
        (200, Some("public"))
    );
    assert!(srv.state.registry().get("b1").is_none());
    let (mut c, _) = join(&srv, "b1", 5, "anon").await;
    c.send(&xtt_protocol::ClientMsg::Ping(1)).await;
    srv.stop().await;
}

#[tokio::test]
async fn management_queries_fail_with_500() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "b1", &ann).await;
    let patch = |body: &'static str| {
        let (srv, ann) = (&srv, ann.clone());
        async move { status(srv, "PATCH", "/api/boards/b1", Some(&ann), Some(body)).await }
    };

    fail_on(&srv, "INSERT", "board_invites").await;
    assert_eq!(
        status(&srv, "POST", "/api/boards/b1/invites", Some(&ann), None).await,
        500
    );
    exec(&srv, "DROP TRIGGER fail_INSERT_board_invites").await;
    // Pruning dead links is housekeeping.
    fail_on(&srv, "DELETE", "board_invites").await;
    let (s, _, body) = http(&srv, "POST", "/api/boards/b1/invites", Some(&ann), None).await;
    assert_eq!(s, 201);
    let invite = json(&body);
    let accept = format!(
        "/api{}/accept",
        invite["url"].as_str().unwrap().replace("/i/", "/invites/")
    );
    fail_on(&srv, "UPDATE", "board_invites").await;
    let id = invite["id"].as_str().unwrap();
    assert_eq!(
        status(
            &srv,
            "DELETE",
            &format!("/api/boards/b1/invites/{id}"),
            Some(&ann),
            None
        )
        .await,
        500
    );

    exec(
        &srv,
        "INSERT INTO users (id, display_name, created_at) VALUES (12345, 'M', 0)",
    )
    .await;
    exec(
        &srv,
        "INSERT INTO board_members (board_id, user_id, added_at) VALUES ('b1', 12345, 0)",
    )
    .await;
    fail_on(&srv, "DELETE", "board_members").await;
    assert_eq!(
        status(
            &srv,
            "DELETE",
            "/api/boards/b1/members/12345",
            Some(&ann),
            None
        )
        .await,
        500
    );

    fail_on(&srv, "UPDATE", "boards").await;
    assert_eq!(patch(r#"{"title":"T"}"#).await, 500);
    assert_eq!(patch(r#"{"visibility":"public"}"#).await, 500);
    exec(&srv, "DROP TRIGGER fail_UPDATE_boards").await;

    // A title that isn't text doesn't decode.
    exec(&srv, "UPDATE boards SET title = x'ff'").await;
    assert_eq!(patch(r#"{"visibility":"public"}"#).await, 500);
    assert_eq!(status(&srv, "GET", "/api/boards/b1", None, None).await, 500);
    exec(&srv, "UPDATE boards SET title = NULL, edited_at = 'soon'").await;
    assert_eq!(
        status(&srv, "GET", "/api/boards", Some(&ann), None).await,
        500
    );

    exec(&srv, "UPDATE board_members SET added_at = 'later'").await;
    assert_eq!(
        status(&srv, "GET", "/api/boards/b1/members", Some(&ann), None).await,
        500
    );

    break_table(&srv, "board_invites").await;
    assert_eq!(
        status(&srv, "GET", "/api/boards/b1/invites", Some(&ann), None).await,
        500
    );
    assert_eq!(status(&srv, "POST", &accept, Some(&ann), None).await, 500);

    break_table(&srv, "board_thumbnails").await;
    assert_eq!(
        status(&srv, "GET", "/api/boards/b1/thumbnail", Some(&ann), None).await,
        500
    );

    // Needs the ACL: every owner check fails.
    break_table(&srv, "board_members").await;
    assert_eq!(patch(r#"{"title":"T"}"#).await, 500);
    assert_eq!(
        status(&srv, "GET", "/api/boards/b1", Some(&ann), None).await,
        500
    );
    assert_eq!(
        status(&srv, "GET", "/api/boards/b1/thumbnail", Some(&ann), None).await,
        500
    );

    break_table(&srv, "boards").await;
    assert_eq!(
        status(&srv, "GET", "/api/boards", Some(&ann), None).await,
        500
    );
    srv.stop().await;
}

/// The owner's name is looked up for a public board's info; anonymous readers don't
/// need the users table otherwise.
#[tokio::test]
async fn board_info_owner_lookup_fails() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "b1", &ann).await;
    assert_eq!(
        status(
            &srv,
            "PATCH",
            "/api/boards/b1",
            Some(&ann),
            Some(r#"{"visibility":"public"}"#)
        )
        .await,
        200
    );
    break_table(&srv, "users").await;
    assert_eq!(status(&srv, "GET", "/api/boards/b1", None, None).await, 500);
    srv.stop().await;
}

#[tokio::test]
async fn invite_acceptance_write_fails() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    let bob = login(&srv, "Bob").await;
    owned_board(&srv, "b1", &ann).await;
    let (s, _, body) = http(&srv, "POST", "/api/boards/b1/invites", Some(&ann), None).await;
    assert_eq!(s, 201);
    let url = json(&body)["url"].as_str().unwrap().to_string();
    fail_on(&srv, "INSERT", "board_members").await;
    let path = format!("/api{}/accept", url.replace("/i/", "/invites/"));
    assert_eq!(status(&srv, "POST", &path, Some(&bob), None).await, 500);
    srv.stop().await;
}

/// A board whose stored data doesn't load: reads answer 500, and a delete gives up after
/// its retries (each fresh actor fails to load) rather than spinning.
#[tokio::test]
async fn unloadable_board() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "b1", &ann).await;
    corrupt_snapshot(&srv, "b1").await;
    let (s, _, body) = http(&srv, "GET", "/api/boards/b1/export", Some(&ann), None).await;
    assert_eq!((s, body.as_str()), (500, "load failed"));
    assert_eq!(
        status(&srv, "GET", "/api/boards/b1/thumbnail", Some(&ann), None).await,
        500
    );
    assert_eq!(
        status(&srv, "DELETE", "/api/boards/b1", Some(&ann), None).await,
        503
    );
    srv.stop().await;
}

#[tokio::test]
async fn delete_failure_is_reported() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "b1", &ann).await;
    fail_on(&srv, "DELETE", "boards").await;
    assert_eq!(
        status(&srv, "DELETE", "/api/boards/b1", Some(&ann), None).await,
        500
    );
    srv.stop().await;
}

/// Storing a freshly drawn thumbnail is best-effort: the drawing is still served.
#[tokio::test]
async fn thumbnail_store_failure_still_serves_it() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "b1", &ann).await;
    fail_on(&srv, "INSERT", "board_thumbnails").await;
    assert_eq!(
        status(&srv, "GET", "/api/boards/b1/thumbnail", Some(&ann), None).await,
        204
    );
    srv.stop().await;
}

/// Once shutdown has begun, no new board actors start.
#[tokio::test]
async fn no_boards_after_shutdown_begins() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "b1", &ann).await;
    srv.state.registry().shutdown_all().await;
    assert!(srv.state.registry().get_or_spawn("b1").is_none());
    assert_eq!(
        status(&srv, "DELETE", "/api/boards/b1", Some(&ann), None).await,
        503
    );
    srv.stop().await;
}

/// Housekeeping that fails (expired sessions, dead invite links) is logged; the request
/// it rides on still succeeds.
#[tokio::test]
async fn failed_housekeeping_is_skipped() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "inv", &ann).await;
    exec(&srv, "UPDATE sessions SET expires_at = 0").await;
    fail_on(&srv, "DELETE", "sessions").await;
    let ann = login(&srv, "Ann").await;

    let path = "/api/boards/inv/invites";
    assert_eq!(status(&srv, "POST", path, Some(&ann), None).await, 201);
    exec(&srv, "UPDATE board_invites SET revoked = 1").await;
    fail_on(&srv, "DELETE", "board_invites").await;
    assert_eq!(status(&srv, "POST", path, Some(&ann), None).await, 201);
    srv.stop().await;
}

/// A thumbnail asked of a board that's busy deleting itself: the actor stops without
/// answering, and the endpoint falls back to what's stored. A second delete queued behind
/// the first gets the same answer.
#[tokio::test]
async fn requests_queued_behind_a_delete() {
    let (_d, srv) = server().await;
    let ann = login(&srv, "Ann").await;
    owned_board(&srv, "q", &ann).await;
    // Keep the actor running.
    let mut c = Client::connect_with_cookie(&srv.ws_url("q"), &ann).await;
    c.hello("q", 1, "", None).await;

    let lock = hold_write_lock(&srv).await;
    let srv = std::sync::Arc::new(srv);
    let req = |method: &'static str, path: &'static str| {
        let (srv, ann) = (srv.clone(), ann.clone());
        tokio::spawn(async move { http(&srv, method, path, Some(&ann), None).await.0 })
    };
    let first = req("DELETE", "/api/boards/q");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let thumb = req("GET", "/api/boards/q/thumbnail");
    let second = req("DELETE", "/api/boards/q");
    tokio::time::sleep(Duration::from_millis(100)).await;
    release(lock).await;
    assert_eq!(first.await.unwrap(), 204);
    assert_eq!(second.await.unwrap(), 204);
    // Owned and readable when asked, nothing stored: no thumbnail.
    assert_eq!(thumb.await.unwrap(), 204);
    let Ok(srv) = std::sync::Arc::try_unwrap(srv) else {
        panic!("server still shared")
    };
    srv.stop().await;
}
