//! Board management for owners: visibility, invite links, members and deletion.
//!
//! * `GET /api/boards?page=&limit=&filter=&q=` — boards I own or am a member of, a page
//!   at a time, last edited first.
//! * `GET /api/boards/{id}` — my role, the title, the visibility and the owner.
//! * `GET /api/boards/{id}/thumbnail` — an SVG preview (`thumbnail.rs`), same access as
//!   export.
//! * `PATCH /api/boards/{id} {visibility?, title?}`, `DELETE /api/boards/{id}` (owner).
//! * `GET /api/boards/{id}/members`, `DELETE /api/boards/{id}/members/{user}` (owner).
//! * `GET|POST /api/boards/{id}/invites`, `DELETE /api/boards/{id}/invites/{invite}` (owner).
//! * `POST /api/invites/{token}/accept` (signed in) — become a member; returns the board id.
//!
//! Every management endpoint answers 401 when signed out and 403 to anyone but the owner,
//! including for boards nobody owns, so it doesn't reveal which private boards exist.
//!
//! An invite link (`/i/{token}`) holds 32 random bytes; the DB stores only their sha256,
//! whose hex is the invite's id in the API. A link works for any number of people until
//! it expires ([`INVITE_TTL`]) or is revoked, and redeeming it grants permanent
//! membership. Redeeming happens only on POST, so link previews can't redeem a token.
//!
//! The board actor holds the live ACL, so after each write that changes access these
//! endpoints send it `AclChanged` (it reloads and closes peers no longer allowed) — or, for
//! a delete, hand the whole delete to the actor so no write of its own lands afterwards.

use super::session::{MaybeUser, RequireUser, Token, now_secs};
use crate::AppState;
use crate::acl::{self, Acl, Denied, UserId, Visibility};
use crate::board::{self, BoardCmd, ThumbnailSource};
use crate::validate::valid_board_id;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use tokio::sync::oneshot;

/// How long an invite link works: 7 days.
pub const INVITE_TTL: i64 = 7 * 24 * 3600;

/// Boards per page of `GET /api/boards`: the default and the most a client may ask for.
pub const PAGE_SIZE: u32 = 12;
pub const MAX_PAGE_SIZE: u32 = 100;
/// Longest board title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;
/// Longest search string, in characters.
const MAX_QUERY_CHARS: usize = 100;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/boards", get(list_boards))
        .route(
            "/api/boards/{id}",
            get(board_info).patch(set_visibility).delete(delete_board),
        )
        .route("/api/boards/{id}/thumbnail", get(thumbnail))
        .route("/api/boards/{id}/members", get(list_members))
        .route("/api/boards/{id}/members/{user}", delete(remove_member))
        .route("/api/boards/{id}/invites", get(list_invites).post(create_invite))
        .route("/api/boards/{id}/invites/{invite}", delete(revoke_invite))
        .route("/api/invites/{token}/accept", post(accept_invite))
}

fn error(status: StatusCode, slug: &str) -> Response {
    (status, Json(json!({ "error": slug }))).into_response()
}

fn internal(e: sqlx::Error) -> Response {
    tracing::error!(error = %e, "board management query failed");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

fn denied(d: Denied) -> Response {
    let status = match d {
        Denied::SignInRequired => StatusCode::UNAUTHORIZED,
        Denied::Forbidden => StatusCode::FORBIDDEN,
    };
    error(status, d.slug())
}

/// Why [`owned`] refused.
enum NotOwner {
    BadId,
    Forbidden,
    /// Already logged.
    Db,
}

impl IntoResponse for NotOwner {
    fn into_response(self) -> Response {
        match self {
            NotOwner::BadId => error(StatusCode::BAD_REQUEST, "invalid_board_id"),
            NotOwner::Forbidden => denied(Denied::Forbidden),
            NotOwner::Db => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }
}

/// The board's ACL if `user` owns it (400 bad id, 403 otherwise).
async fn owned(state: &AppState, id: &str, user: UserId) -> Result<Acl, NotOwner> {
    if !valid_board_id(id) {
        return Err(NotOwner::BadId);
    }
    match state.store().board_acl(id).await {
        Ok(Some(acl)) if acl.owner == user => Ok(acl),
        Ok(_) => Err(NotOwner::Forbidden),
        Err(e) => {
            tracing::error!(error = %e, "board ACL query failed");
            Err(NotOwner::Db)
        }
    }
}

/// Tell the board's running actor (if any) to reload its ACL. Awaited before the HTTP
/// response, so a join the client makes next is decided against the new ACL. With no
/// actor running, the next one loads the new ACL from the DB.
async fn acl_changed(state: &AppState, id: &str) {
    if let Some(board) = state.registry().get(id) {
        let _ = board.send(BoardCmd::AclChanged).await;
    }
}

fn role(acl: &Acl, user: Option<UserId>) -> &'static str {
    match user {
        Some(u) if u == acl.owner => "owner",
        Some(u) if acl.members.contains(&u) => "member",
        _ => "none",
    }
}

#[derive(Deserialize)]
struct ListParams {
    page: Option<u32>,
    limit: Option<u32>,
    /// `all` (default), `owned` (boards I own) or `shared` (boards I'm a member of).
    filter: Option<String>,
    /// Case-insensitive substring of the title or id.
    q: Option<String>,
}

/// `GET /api/boards?page=1&limit=12&filter=all|owned|shared&q=` → `{boards: [{id, title,
/// role, visibility, owner: {id, display_name}, since, created_at, edited_at}], total, page,
/// limit}`, last edited first (a board never edited counts as edited when created).
/// `since` is when the board was created (owner) or I joined (member); `title` is null
/// for an untitled board. `page` starts at 1; past the end, `boards` is empty.
async fn list_boards(
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
    Query(p): Query<ListParams>,
) -> Response {
    let limit = p.limit.unwrap_or(PAGE_SIZE).clamp(1, MAX_PAGE_SIZE);
    let page = p.page.unwrap_or(1).max(1);
    let role = match p.filter.as_deref().unwrap_or("all") {
        "all" => "",
        "owned" => "owner",
        "shared" => "member",
        _ => return error(StatusCode::BAD_REQUEST, "invalid_filter"),
    };
    let q: String = p.q.unwrap_or_default().trim().to_lowercase().chars().take(MAX_QUERY_CHARS).collect();
    // My boards (owned, then joined) with role and `since`; filtered by role and search.
    const MINE: &str = "WITH mine AS (
            SELECT board_id, 'owner' AS role, created_at AS since FROM boards WHERE owner_id = ?1
            UNION ALL
            SELECT m.board_id, 'member', m.added_at FROM board_members m
              JOIN boards b ON b.board_id = m.board_id
             WHERE m.user_id = ?1 AND b.owner_id != ?1
        )";
    const WHERE: &str = "WHERE (?2 = '' OR mine.role = ?2)
           AND (?3 = '' OR instr(lower(COALESCE(b.title, '')), ?3) > 0 OR instr(lower(b.board_id), ?3) > 0)";
    let pool = state.store().pool();
    let total: sqlx::Result<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "{MINE} SELECT COUNT(*) FROM mine JOIN boards b ON b.board_id = mine.board_id {WHERE}"
    )))
    .bind(s.user.id)
    .bind(role)
    .bind(&q)
    .fetch_one(pool)
    .await;
    let total = match total {
        Ok(t) => t,
        Err(e) => return internal(e),
    };
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{MINE} SELECT b.board_id, mine.role, b.visibility, b.owner_id, u.display_name, mine.since,
                b.title, b.created_at, COALESCE(b.edited_at, b.created_at) AS edited
           FROM mine JOIN boards b ON b.board_id = mine.board_id JOIN users u ON u.id = b.owner_id
           {WHERE}
          ORDER BY edited DESC, b.board_id
          LIMIT ?4 OFFSET ?5"
    )))
    .bind(s.user.id)
    .bind(role)
    .bind(&q)
    .bind(limit as i64)
    .bind((page as i64 - 1) * limit as i64)
    .fetch_all(pool)
    .await;
    let rows = match rows {
        Ok(r) => r,
        Err(e) => return internal(e),
    };
    let boards: Result<Vec<_>, sqlx::Error> = rows
        .iter()
        .map(|r| {
            Ok(json!({
                "id": r.try_get::<String, _>(0)?,
                "role": r.try_get::<String, _>(1)?,
                "visibility": Visibility::parse(&r.try_get::<String, _>(2)?).as_str(),
                "owner": { "id": r.try_get::<i64, _>(3)?, "display_name": r.try_get::<String, _>(4)? },
                "since": r.try_get::<i64, _>(5)?,
                "title": r.try_get::<Option<String>, _>(6)?,
                "created_at": r.try_get::<i64, _>(7)?,
                "edited_at": r.try_get::<i64, _>(8)?,
            }))
        })
        .collect();
    match boards {
        Ok(b) => Json(json!({ "boards": b, "total": total, "page": page, "limit": limit })).into_response(),
        Err(e) => internal(e),
    }
}

/// `GET /api/boards/{id}` → `{id, owned, role, title, visibility, owner}`. `role` is
/// `owner|member|none`; an unowned board is `{owned: false, title: null, visibility:
/// "public", owner: null}`. A private board answers only its owner and members (401/403 like a join).
async fn board_info(
    Path(id): Path<String>,
    State(state): State<AppState>,
    MaybeUser(session): MaybeUser,
) -> Response {
    if !valid_board_id(&id) {
        return error(StatusCode::BAD_REQUEST, "invalid_board_id");
    }
    let user = session.filter(|s| !s.mfa_pending).map(|s| s.user.id);
    let acl = match state.store().board_acl(&id).await {
        Ok(a) => a,
        Err(e) => return internal(e),
    };
    let Some(acl) = acl else {
        // Unowned boards off: answer only someone who could claim it (signed in).
        if !state.config().allow_unowned_boards && user.is_none() {
            return denied(Denied::SignInRequired);
        }
        return Json(json!({
            "id": id, "owned": false, "role": "none", "title": null,
            "visibility": Visibility::Public.as_str(), "owner": null,
        }))
        .into_response();
    };
    if let Err(d) = acl::decide(Some(&acl), user, 0, false, true).as_read() {
        return denied(d);
    }
    let owner_name = match display_name(&state, acl.owner).await {
        Ok(n) => n,
        Err(e) => return internal(e),
    };
    let title = match board_title(&state, &id).await {
        Ok(t) => t,
        Err(e) => return internal(e),
    };
    Json(json!({
        "id": id,
        "owned": true,
        "role": role(&acl, user),
        "title": title,
        "visibility": acl.visibility.as_str(),
        "owner": { "id": acl.owner, "display_name": owner_name },
    }))
    .into_response()
}

async fn display_name(state: &AppState, user: UserId) -> sqlx::Result<String> {
    sqlx::query_scalar("SELECT display_name FROM users WHERE id = ?")
        .bind(user)
        .fetch_one(state.store().pool())
        .await
}

async fn board_title(state: &AppState, id: &str) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT title FROM boards WHERE board_id = ?")
        .bind(id)
        .fetch_one(state.store().pool())
        .await
}

#[derive(Deserialize)]
struct UpdateBoard {
    visibility: Option<String>,
    title: Option<String>,
}

/// A title as stored: trimmed, None when empty. Err for one that's too long or holds
/// control characters.
fn clean_title(t: &str) -> Result<Option<String>, ()> {
    let t = t.trim();
    if t.chars().count() > MAX_TITLE_CHARS || t.chars().any(char::is_control) {
        return Err(());
    }
    Ok((!t.is_empty()).then(|| t.to_string()))
}

/// `PATCH /api/boards/{id} {visibility?: "private"|"public", title?: string}` (owner) →
/// `{visibility, title}`. An empty title makes the board untitled (`title: null`). Making a
/// board private closes live connections of everyone but the owner and members.
async fn set_visibility(
    Path(id): Path<String>,
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
    Json(body): Json<UpdateBoard>,
) -> Response {
    let v = match body.visibility.as_deref() {
        None => None,
        Some("private") => Some(Visibility::Private),
        Some("public") => Some(Visibility::Public),
        Some(_) => return error(StatusCode::BAD_REQUEST, "invalid_visibility"),
    };
    let title = match body.title.as_deref().map(clean_title) {
        None => None,
        Some(Ok(t)) => Some(t),
        Some(Err(())) => return error(StatusCode::BAD_REQUEST, "invalid_title"),
    };
    if v.is_none() && title.is_none() {
        return error(StatusCode::BAD_REQUEST, "nothing_to_change");
    }
    let acl = match owned(&state, &id, s.user.id).await {
        Ok(a) => a,
        Err(r) => return r.into_response(),
    };
    let pool = state.store().pool();
    if let Some(t) = &title {
        if let Err(e) = sqlx::query("UPDATE boards SET title = ? WHERE board_id = ?")
            .bind(t)
            .bind(&id)
            .execute(pool)
            .await
        {
            return internal(e);
        }
        tracing::info!(board_id = %id, "title changed");
    }
    if let Some(v) = v {
        if let Err(e) = sqlx::query("UPDATE boards SET visibility = ? WHERE board_id = ?")
            .bind(v.as_str())
            .bind(&id)
            .execute(pool)
            .await
        {
            return internal(e);
        }
        tracing::info!(board_id = %id, visibility = v.as_str(), "visibility changed");
        acl_changed(&state, &id).await;
    }
    let title = match title {
        Some(t) => t,
        None => match board_title(&state, &id).await {
            Ok(t) => t,
            Err(e) => return internal(e),
        },
    };
    let v = v.unwrap_or(acl.visibility);
    Json(json!({ "visibility": v.as_str(), "title": title })).into_response()
}

/// `GET /api/boards/{id}/thumbnail` → `image/svg+xml` (`thumbnail.rs`), 204 for a board
/// with nothing on it, 404 for an unowned board (only owned boards are listed, so only
/// they keep thumbnails; the answer is the same whether or not it has data). Access is
/// decided like export: the running actor's ACL, otherwise the DB's (401/403).
///
/// The stored SVG is redrawn when the board actor snapshots, and here when the running
/// actor is ahead of it; a board never drawn (older than thumbnails) is drawn from the DB
/// on first request. `ETag` is the board seq it was drawn at; `Cache-Control: private,
/// no-cache`, so every use revalidates (and re-checks access) but a 304 is cheap.
async fn thumbnail(
    Path(id): Path<String>,
    State(state): State<AppState>,
    MaybeUser(session): MaybeUser,
    headers: HeaderMap,
) -> Response {
    if !valid_board_id(&id) {
        return error(StatusCode::BAD_REQUEST, "invalid_board_id");
    }
    let user = session.filter(|s| !s.mfa_pending).map(|s| s.user.id);
    let store = state.store();
    let acl = match store.board_acl(&id).await {
        Ok(Some(a)) => a,
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found"),
        Err(e) => return internal(e),
    };
    let stored = match store.thumbnail(&id).await {
        Ok(t) => t,
        Err(e) => return internal(e),
    };
    let have = stored.as_ref().map(|(seq, _)| *seq);
    // The running actor decides access and says whether the stored one is current.
    let mut live = None;
    if let Some(board) = state.registry().get(&id) {
        let (reply, rx) = oneshot::channel();
        if board.send(BoardCmd::Thumbnail { user, have, reply }).await.is_ok()
            && let Ok(res) = rx.await
        {
            match res {
                Ok(src) => live = Some(src),
                Err(d) => return denied(d),
            }
        }
    }
    if live.is_none()
        && let Err(d) = acl::decide(Some(&acl), user, 0, false, true).as_read()
    {
        return denied(d);
    }
    let (seq, svg) = match (live, stored) {
        (Some(ThumbnailSource::Doc { seq, doc }), _) => match draw(&state, &id, seq, doc).await {
            Some(svg) => (seq, svg),
            None => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        },
        (_, Some(stored)) => stored,
        (_, None) => {
            // Never drawn: draw what's in the DB.
            let m = match board::load(store, &id, 0, 0).await {
                Ok(m) => m,
                Err(e) => {
                    tracing::error!(board_id = %id, error = %e, "thumbnail load failed");
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
            };
            match draw(&state, &id, m.seq, m.doc).await {
                Some(svg) => (m.seq, svg),
                None => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
    };
    let etag = format!("\"{seq}\"");
    let mut res = if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag))
    {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        match svg {
            Some(svg) => ([(header::CONTENT_TYPE, "image/svg+xml")], svg).into_response(),
            None => StatusCode::NO_CONTENT.into_response(),
        }
    };
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // Opened on its own (not as an <img>), the SVG still can't run or load anything.
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
    );
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    res
}

/// Draw `doc` on a blocking thread and store it (a no-op if the board lost its owner
/// meanwhile). None if the drawing task failed.
async fn draw(state: &AppState, id: &str, seq: u64, doc: xtt_doc::Document) -> Option<Option<String>> {
    let svg = tokio::task::spawn_blocking(move || crate::thumbnail::render(doc.visible_sorted()))
        .await
        .ok()?;
    if let Err(e) = state.store().put_thumbnail(id, seq, svg.as_deref()).await {
        tracing::warn!(board_id = %id, error = %e, "thumbnail write failed");
    }
    Some(svg)
}

/// `DELETE /api/boards/{id}` (owner) → 204. Closes every live connection (4403) and
/// deletes the board's ops, snapshots, members, invites and ownership; the id then loads
/// as a new, empty, unowned board.
async fn delete_board(
    Path(id): Path<String>,
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
) -> Response {
    if let Err(r) = owned(&state, &id, s.user.id).await {
        return r.into_response();
    }
    // The actor does the delete, so none of its queued writes lands after it. Spawn one if
    // needed; retry if the one we found was stopping.
    for _ in 0..3 {
        let Some(board) = state.registry().get_or_spawn(&id) else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let (reply, rx) = oneshot::channel();
        if board.send(BoardCmd::Delete { reply }).await.is_err() {
            continue;
        }
        match rx.await {
            Ok(true) => {
                tracing::info!(board_id = %id, user = s.user.id, "board deleted by owner");
                return StatusCode::NO_CONTENT.into_response();
            }
            Ok(false) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            Err(_) => continue,
        }
    }
    StatusCode::SERVICE_UNAVAILABLE.into_response()
}

/// `GET /api/boards/{id}/members` (owner) → `{owner: {id, display_name}, members: [{id,
/// display_name, added_at}]}`, members oldest first.
async fn list_members(
    Path(id): Path<String>,
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
) -> Response {
    let acl = match owned(&state, &id, s.user.id).await {
        Ok(a) => a,
        Err(r) => return r.into_response(),
    };
    let rows = sqlx::query(
        "SELECT u.id, u.display_name, m.added_at FROM board_members m JOIN users u ON u.id = m.user_id
          WHERE m.board_id = ? ORDER BY m.added_at, u.id",
    )
    .bind(&id)
    .fetch_all(state.store().pool())
    .await;
    let rows = match rows {
        Ok(r) => r,
        Err(e) => return internal(e),
    };
    let members: Result<Vec<_>, sqlx::Error> = rows
        .iter()
        .map(|r| {
            Ok(json!({
                "id": r.try_get::<i64, _>(0)?,
                "display_name": r.try_get::<String, _>(1)?,
                "added_at": r.try_get::<i64, _>(2)?,
            }))
        })
        .collect();
    let members = match members {
        Ok(m) => m,
        Err(e) => return internal(e),
    };
    Json(json!({
        "owner": { "id": acl.owner, "display_name": s.user.display_name },
        "members": members,
    }))
    .into_response()
}

/// `DELETE /api/boards/{id}/members/{user}` (owner) → 204; 404 if not a member, 400 for
/// the owner. Closes the removed member's live connections unless the board is public.
async fn remove_member(
    Path((id, member)): Path<(String, i64)>,
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
) -> Response {
    let acl = match owned(&state, &id, s.user.id).await {
        Ok(a) => a,
        Err(r) => return r.into_response(),
    };
    if member == acl.owner {
        return error(StatusCode::BAD_REQUEST, "cannot_remove_owner");
    }
    let r = sqlx::query("DELETE FROM board_members WHERE board_id = ? AND user_id = ?")
        .bind(&id)
        .bind(member)
        .execute(state.store().pool())
        .await;
    match r {
        Ok(r) if r.rows_affected() == 0 => error(StatusCode::NOT_FOUND, "not_a_member"),
        Ok(_) => {
            tracing::info!(board_id = %id, member, "member removed");
            acl_changed(&state, &id).await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => internal(e),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// `GET /api/boards/{id}/invites` (owner) → `{invites: [{id, created_at, expires_at}]}`:
/// the live (unexpired, unrevoked) links, newest first. The link itself is shown only
/// once, when created.
async fn list_invites(
    Path(id): Path<String>,
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
) -> Response {
    if let Err(r) = owned(&state, &id, s.user.id).await {
        return r.into_response();
    }
    let rows = sqlx::query(
        "SELECT token_hash, created_at, expires_at FROM board_invites
          WHERE board_id = ? AND revoked = 0 AND expires_at > ? ORDER BY created_at DESC",
    )
    .bind(&id)
    .bind(now_secs())
    .fetch_all(state.store().pool())
    .await;
    let rows = match rows {
        Ok(r) => r,
        Err(e) => return internal(e),
    };
    let invites: Result<Vec<_>, sqlx::Error> = rows
        .iter()
        .map(|r| {
            Ok(json!({
                "id": hex(&r.try_get::<Vec<u8>, _>(0)?),
                "created_at": r.try_get::<i64, _>(1)?,
                "expires_at": r.try_get::<i64, _>(2)?,
            }))
        })
        .collect();
    match invites {
        Ok(i) => Json(json!({ "invites": i })).into_response(),
        Err(e) => internal(e),
    }
}

/// `POST /api/boards/{id}/invites` (owner) → 201 `{id, url: "/i/{token}", created_at,
/// expires_at}`.
async fn create_invite(
    Path(id): Path<String>,
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
) -> Response {
    if let Err(r) = owned(&state, &id, s.user.id).await {
        return r.into_response();
    }
    let pool = state.store().pool();
    let now = now_secs();
    let token = Token::generate();
    let hash = token.hash();
    let r = sqlx::query(
        "INSERT INTO board_invites (token_hash, board_id, created_by, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&hash[..])
    .bind(&id)
    .bind(s.user.id)
    .bind(now)
    .bind(now + INVITE_TTL)
    .execute(pool)
    .await;
    if let Err(e) = r {
        return internal(e);
    }
    // Housekeeping: links that can never be redeemed again.
    if let Err(e) = sqlx::query("DELETE FROM board_invites WHERE expires_at <= ? OR revoked != 0")
        .bind(now)
        .execute(pool)
        .await
    {
        tracing::warn!(error = %e, "invite cleanup failed");
    }
    tracing::info!(board_id = %id, "invite created");
    (
        StatusCode::CREATED,
        Json(json!({
            "id": hex(&hash),
            "url": format!("/i/{}", token.encode()),
            "created_at": now,
            "expires_at": now + INVITE_TTL,
        })),
    )
        .into_response()
}

/// `DELETE /api/boards/{id}/invites/{invite}` (owner) → 204, or 404 if there's no such
/// live invite on this board. Members who already redeemed it stay members.
async fn revoke_invite(
    Path((id, invite)): Path<(String, String)>,
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
) -> Response {
    if let Err(r) = owned(&state, &id, s.user.id).await {
        return r.into_response();
    }
    let Some(hash) = unhex(&invite).filter(|h| h.len() == 32) else {
        return error(StatusCode::NOT_FOUND, "invite_not_found");
    };
    let r = sqlx::query("UPDATE board_invites SET revoked = 1 WHERE token_hash = ? AND board_id = ? AND revoked = 0")
        .bind(hash)
        .bind(&id)
        .execute(state.store().pool())
        .await;
    match r {
        Ok(r) if r.rows_affected() == 0 => error(StatusCode::NOT_FOUND, "invite_not_found"),
        Ok(_) => {
            tracing::info!(board_id = %id, "invite revoked");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => internal(e),
    }
}

/// `POST /api/invites/{token}/accept` (signed in) → `{board_id}`, after adding me as a
/// member (a no-op for the owner or an existing member). 404 `invite_not_found` for an
/// unknown token, 410 `invite_expired` / `invite_revoked`.
async fn accept_invite(
    Path(token): Path<String>,
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
) -> Response {
    let Some(token) = Token::decode(&token) else {
        return error(StatusCode::NOT_FOUND, "invite_not_found");
    };
    let pool = state.store().pool();
    let now = now_secs();
    let row = sqlx::query(
        "SELECT i.board_id, i.expires_at, i.revoked, b.owner_id FROM board_invites i
           JOIN boards b ON b.board_id = i.board_id WHERE i.token_hash = ?",
    )
    .bind(&token.hash()[..])
    .fetch_optional(pool)
    .await;
    let row = match row {
        Ok(Some(r)) => r,
        Ok(None) => return error(StatusCode::NOT_FOUND, "invite_not_found"),
        Err(e) => return internal(e),
    };
    let parsed: sqlx::Result<(String, i64, i64, i64)> =
        (|| Ok((row.try_get(0)?, row.try_get(1)?, row.try_get(2)?, row.try_get(3)?)))();
    let (board_id, expires_at, revoked, owner) = match parsed {
        Ok(p) => p,
        Err(e) => return internal(e),
    };
    if revoked != 0 {
        return error(StatusCode::GONE, "invite_revoked");
    }
    if now >= expires_at {
        return error(StatusCode::GONE, "invite_expired");
    }
    if s.user.id != owner {
        let r = sqlx::query("INSERT OR IGNORE INTO board_members (board_id, user_id, added_at) VALUES (?, ?, ?)")
            .bind(&board_id)
            .bind(s.user.id)
            .bind(now)
            .execute(pool)
            .await;
        match r {
            Ok(r) if r.rows_affected() > 0 => {
                tracing::info!(board_id = %board_id, user = s.user.id, "invite accepted");
                acl_changed(&state, &board_id).await;
            }
            Ok(_) => {}
            Err(e) => return internal(e),
        }
    }
    Json(json!({ "board_id": board_id })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_and_checked() {
        assert_eq!(clean_title("  Roadmap  "), Ok(Some("Roadmap".into())));
        assert_eq!(clean_title("   "), Ok(None));
        assert_eq!(clean_title("a\u{7}b"), Err(()));
        assert_eq!(clean_title(&"é".repeat(MAX_TITLE_CHARS)).map(|t| t.is_some()), Ok(true));
        assert_eq!(clean_title(&"é".repeat(MAX_TITLE_CHARS + 1)), Err(()));
    }

    #[test]
    fn hex_round_trips() {
        let h = Token::generate().hash();
        assert_eq!(unhex(&hex(&h)).unwrap(), h);
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
        assert_eq!(unhex("é1"), None);
    }
}
