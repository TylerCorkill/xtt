//! Account queries. All times are unix seconds.

use serde::Serialize;
use sqlx::{Row, SqlitePool};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct User {
    pub id: i64,
    pub display_name: String,
    pub email: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Identity {
    pub provider: String,
    pub email: Option<String>,
}

/// Outcome of signing in with a provider identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignIn {
    /// The identity was already linked to this user.
    Existing(i64),
    /// A new user was created and the identity linked to it.
    Created(i64),
    /// The identity is unknown and account creation is disabled.
    SignupClosed,
}

/// The user an identity is linked to, if any.
pub async fn identity_user(
    pool: &SqlitePool,
    provider: &str,
    subject: &str,
) -> sqlx::Result<Option<i64>> {
    sqlx::query("SELECT user_id FROM identities WHERE provider = ? AND subject = ?")
        .bind(provider)
        .bind(subject)
        .fetch_optional(pool)
        .await?
        .map(|r| r.try_get(0))
        .transpose()
}

/// Find the user linked to `(provider, subject)`, or create one when `allow_signup`.
pub async fn sign_in_identity(
    pool: &SqlitePool,
    provider: &str,
    subject: &str,
    display_name: &str,
    email: Option<&str>,
    allow_signup: bool,
    now: i64,
) -> sqlx::Result<SignIn> {
    if let Some(id) = identity_user(pool, provider, subject).await? {
        return Ok(SignIn::Existing(id));
    }
    if !allow_signup {
        return Ok(SignIn::SignupClosed);
    }
    let mut tx = pool.begin().await?;
    let id: i64 = sqlx::query(
        "INSERT INTO users (display_name, email, created_at) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(display_name)
    .bind(email)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?
    .try_get(0)?;
    let linked = sqlx::query(
        "INSERT INTO identities (provider, subject, user_id, email) VALUES (?, ?, ?, ?)
         ON CONFLICT (provider, subject) DO NOTHING",
    )
    .bind(provider)
    .bind(subject)
    .bind(id)
    .bind(email)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if linked == 0 {
        // A concurrent sign-in with the same identity won; use its user.
        tx.rollback().await?;
        return match identity_user(pool, provider, subject).await? {
            Some(id) => Ok(SignIn::Existing(id)),
            None => Err(sqlx::Error::RowNotFound),
        };
    }
    tx.commit().await?;
    Ok(SignIn::Created(id))
}

/// Outcome of linking an identity to a signed-in user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Linked,
    /// Already linked to this same user; nothing changed.
    AlreadyYours,
    /// The identity belongs to another user.
    OwnedByOther,
    /// The user already has a different identity at this provider.
    ProviderTaken,
}

/// Attach `(provider, subject)` to `user_id`. Never moves an identity between users.
pub async fn link_identity(
    pool: &SqlitePool,
    user_id: i64,
    provider: &str,
    subject: &str,
    email: Option<&str>,
) -> sqlx::Result<Link> {
    match identity_user(pool, provider, subject).await? {
        Some(owner) if owner == user_id => return Ok(Link::AlreadyYours),
        Some(_) => return Ok(Link::OwnedByOther),
        None => {}
    }
    let taken = sqlx::query("SELECT 1 FROM identities WHERE user_id = ? AND provider = ?")
        .bind(user_id)
        .bind(provider)
        .fetch_optional(pool)
        .await?
        .is_some();
    if taken {
        return Ok(Link::ProviderTaken);
    }
    let inserted = sqlx::query(
        "INSERT INTO identities (provider, subject, user_id, email) VALUES (?, ?, ?, ?)
         ON CONFLICT (provider, subject) DO NOTHING",
    )
    .bind(provider)
    .bind(subject)
    .bind(user_id)
    .bind(email)
    .execute(pool)
    .await?
    .rows_affected();
    if inserted == 1 {
        return Ok(Link::Linked);
    }
    // Lost a race with another sign-in of the same identity.
    Ok(match identity_user(pool, provider, subject).await? {
        Some(owner) if owner == user_id => Link::AlreadyYours,
        _ => Link::OwnedByOther,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlink {
    Removed,
    NotLinked,
    /// Refused: it's the user's only identity, and removing it would lock them out.
    LastIdentity,
}

/// Remove the user's identity at `provider`, unless it's their last one.
pub async fn unlink_identity(
    pool: &SqlitePool,
    user_id: i64,
    provider: &str,
) -> sqlx::Result<Unlink> {
    // One statement, so two concurrent unlinks can't remove both of the last two.
    let removed = sqlx::query(
        "DELETE FROM identities WHERE user_id = ? AND provider = ?
         AND (SELECT COUNT(*) FROM identities WHERE user_id = ?) > 1",
    )
    .bind(user_id)
    .bind(provider)
    .bind(user_id)
    .execute(pool)
    .await?
    .rows_affected();
    if removed > 0 {
        return Ok(Unlink::Removed);
    }
    let linked = sqlx::query("SELECT 1 FROM identities WHERE user_id = ? AND provider = ?")
        .bind(user_id)
        .bind(provider)
        .fetch_optional(pool)
        .await?
        .is_some();
    Ok(if linked {
        Unlink::LastIdentity
    } else {
        Unlink::NotLinked
    })
}

/// Whether signing in as this user needs a TOTP code after the first factor.
pub async fn totp_enabled(pool: &SqlitePool, user_id: i64) -> sqlx::Result<bool> {
    Ok(totp(pool, user_id).await?.is_some_and(|t| t.enabled))
}

/// A user's TOTP row: set up (`enabled == false`) or on.
#[derive(Clone, Debug)]
pub struct TotpRow {
    pub secret_enc: Vec<u8>,
    pub enabled: bool,
    pub last_step: i64,
}

pub async fn totp(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Option<TotpRow>> {
    sqlx::query("SELECT secret_enc, enabled, last_step FROM totp WHERE user_id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await?
        .map(|r| {
            Ok(TotpRow {
                secret_enc: r.try_get(0)?,
                enabled: r.try_get::<i64, _>(1)? != 0,
                last_step: r.try_get(2)?,
            })
        })
        .transpose()
}

/// Store a new, not yet enabled secret, replacing an earlier unfinished setup. False (and
/// nothing changed) if TOTP is already on.
pub async fn set_pending_totp(
    pool: &SqlitePool,
    user_id: i64,
    secret_enc: &[u8],
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "INSERT INTO totp (user_id, secret_enc, enabled, last_step) VALUES (?, ?, 0, 0)
         ON CONFLICT (user_id) DO UPDATE SET secret_enc = excluded.secret_enc, last_step = 0
         WHERE totp.enabled = 0",
    )
    .bind(user_id)
    .bind(secret_enc)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Record `step` as used if it's later than the last one. False means it was already used
/// (or is older), so the code must be refused.
pub async fn claim_totp_step(pool: &SqlitePool, user_id: i64, step: i64) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "UPDATE totp SET last_step = ? WHERE user_id = ? AND enabled = 1 AND last_step < ?",
    )
    .bind(step)
    .bind(user_id)
    .bind(step)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Turn on a set-up TOTP with its first code's `step`, replacing any recovery codes with
/// `recovery_hashes`. False if it wasn't pending or `step` was already used.
pub async fn enable_totp(
    pool: &SqlitePool,
    user_id: i64,
    step: i64,
    recovery_hashes: &[[u8; 32]],
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let n = sqlx::query(
        "UPDATE totp SET enabled = 1, last_step = ?
         WHERE user_id = ? AND enabled = 0 AND last_step < ?",
    )
    .bind(step)
    .bind(user_id)
    .bind(step)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query("DELETE FROM recovery_codes WHERE user_id = ?")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    for h in recovery_hashes {
        sqlx::query("INSERT INTO recovery_codes (user_id, code_hash) VALUES (?, ?)")
            .bind(user_id)
            .bind(&h[..])
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Mark an unused recovery code used; false if the user has no such unused code.
pub async fn use_recovery_code(
    pool: &SqlitePool,
    user_id: i64,
    code_hash: &[u8; 32],
    now: i64,
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "UPDATE recovery_codes SET used_at = ?
         WHERE user_id = ? AND code_hash = ? AND used_at IS NULL",
    )
    .bind(now)
    .bind(user_id)
    .bind(&code_hash[..])
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Remove the user's TOTP and recovery codes.
pub async fn disable_totp(pool: &SqlitePool, user_id: i64) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for q in [
        "DELETE FROM totp WHERE user_id = ?",
        "DELETE FROM recovery_codes WHERE user_id = ?",
    ] {
        sqlx::query(q).bind(user_id).execute(&mut *tx).await?;
    }
    tx.commit().await
}

pub async fn identities(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<Identity>> {
    let rows = sqlx::query(
        "SELECT provider, email FROM identities WHERE user_id = ? ORDER BY provider, subject",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(Identity {
                provider: r.try_get(0)?,
                email: r.try_get(1)?,
            })
        })
        .collect()
}

/// A session row joined with its user.
#[derive(Clone, Debug)]
pub struct SessionRow {
    pub user: User,
    pub mfa_pending: bool,
    pub expires_at: i64,
    pub last_seen: i64,
}

pub async fn insert_session(
    pool: &SqlitePool,
    token_hash: &[u8],
    user_id: i64,
    mfa_pending: bool,
    now: i64,
    expires_at: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, mfa_pending, created_at, expires_at, last_seen)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(token_hash)
    .bind(user_id)
    .bind(mfa_pending as i64)
    .bind(now)
    .bind(expires_at)
    .bind(now)
    .execute(pool)
    .await
    .map(|_| ())
}

pub async fn session(pool: &SqlitePool, token_hash: &[u8]) -> sqlx::Result<Option<SessionRow>> {
    let Some(r) = sqlx::query(
        "SELECT u.id, u.display_name, u.email, s.mfa_pending, s.expires_at, s.last_seen
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ?",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    Ok(Some(SessionRow {
        user: User {
            id: r.try_get(0)?,
            display_name: r.try_get(1)?,
            email: r.try_get(2)?,
        },
        mfa_pending: r.try_get::<i64, _>(3)? != 0,
        expires_at: r.try_get(4)?,
        last_seen: r.try_get(5)?,
    }))
}

/// Record activity and slide the expiry forward.
pub async fn touch_session(
    pool: &SqlitePool,
    token_hash: &[u8],
    now: i64,
    expires_at: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE sessions SET last_seen = ?, expires_at = ? WHERE token_hash = ?")
        .bind(now)
        .bind(expires_at)
        .bind(token_hash)
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn delete_session(pool: &SqlitePool, token_hash: &[u8]) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(token_hash)
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn delete_expired_sessions(pool: &SqlitePool, now: i64) -> sqlx::Result<u64> {
    sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
        .bind(now)
        .execute(pool)
        .await
        .map(|r| r.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[tokio::test]
    async fn signup_creates_once_and_closed_signup_still_lets_existing_users_in() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db")).await.unwrap();
        let pool = store.pool();

        let a = sign_in_identity(pool, "dev", "ann", "Ann", None, true, 1)
            .await
            .unwrap();
        let SignIn::Created(id) = a else {
            panic!("{a:?}")
        };
        assert_eq!(
            sign_in_identity(pool, "dev", "ann", "Ann", None, true, 2)
                .await
                .unwrap(),
            SignIn::Existing(id)
        );
        assert_eq!(
            sign_in_identity(pool, "dev", "ann", "Ann", None, false, 3)
                .await
                .unwrap(),
            SignIn::Existing(id)
        );
        assert_eq!(
            sign_in_identity(pool, "dev", "bob", "Bob", None, false, 4)
                .await
                .unwrap(),
            SignIn::SignupClosed
        );
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(identities(pool, id).await.unwrap()[0].provider, "dev");
        store.close().await;
    }

    #[tokio::test]
    async fn link_and_unlink() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db")).await.unwrap();
        let pool = store.pool();
        let SignIn::Created(ann) = sign_in_identity(pool, "dev", "ann", "Ann", None, true, 1)
            .await
            .unwrap()
        else {
            panic!()
        };
        let SignIn::Created(bob) = sign_in_identity(pool, "google", "g-bob", "Bob", None, true, 1)
            .await
            .unwrap()
        else {
            panic!()
        };

        // Can't unlink the only identity.
        assert_eq!(
            unlink_identity(pool, ann, "dev").await.unwrap(),
            Unlink::LastIdentity
        );
        assert_eq!(
            link_identity(pool, ann, "google", "g-bob", None)
                .await
                .unwrap(),
            Link::OwnedByOther
        );
        assert_eq!(
            link_identity(pool, ann, "google", "g-ann", Some("a@x"))
                .await
                .unwrap(),
            Link::Linked
        );
        assert_eq!(
            link_identity(pool, ann, "google", "g-ann", None)
                .await
                .unwrap(),
            Link::AlreadyYours
        );
        assert_eq!(
            link_identity(pool, ann, "google", "g-ann-2", None)
                .await
                .unwrap(),
            Link::ProviderTaken
        );
        assert_eq!(
            identity_user(pool, "google", "g-bob").await.unwrap(),
            Some(bob)
        );

        assert_eq!(
            unlink_identity(pool, ann, "github").await.unwrap(),
            Unlink::NotLinked
        );
        assert_eq!(
            unlink_identity(pool, ann, "dev").await.unwrap(),
            Unlink::Removed
        );
        assert_eq!(
            unlink_identity(pool, ann, "google").await.unwrap(),
            Unlink::LastIdentity
        );
        assert_eq!(identities(pool, ann).await.unwrap().len(), 1);
        store.close().await;
    }

    #[tokio::test]
    async fn foreign_keys_are_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db")).await.unwrap();
        assert!(
            insert_session(store.pool(), &[1; 32], 999, false, 0, 10)
                .await
                .is_err()
        );
        store.close().await;
    }
}
