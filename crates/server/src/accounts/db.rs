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
