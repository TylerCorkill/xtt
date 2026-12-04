//! Per-provider halves of the OAuth flow: the authorization URL to send the browser to,
//! and turning the callback's `code` into a verified identity.
//!
//! * GitHub: plain OAuth2 (`oauth2`), then `/user` and `/user/emails` for the subject and
//!   the primary verified email.
//! * Google and Apple: OpenID Connect (`openidconnect`). The id_token's signature is checked
//!   against the provider's JWKS (fetched per sign-in, so key rotation needs no restart),
//!   along with issuer, audience, expiry and our nonce.
//! * Apple's client secret is an ES256 JWT signed per request with the `.p8` key, and its
//!   callback is a form POST (`response_mode=form_post`).

use crate::config::{AppleConfig, Config, GithubConfig, OidcConfig};
use anyhow::{Context, anyhow, bail};
use oauth2::basic::BasicClient;
use openidconnect::core::{CoreAuthenticationFlow, CoreClient, CoreJsonWebKeySet};
use openidconnect::reqwest;
use openidconnect::{
    AuthType, AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, IssuerUrl,
    JsonWebKeySetUrl, Nonce, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenUrl,
};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use std::time::Duration;

/// Longest display name kept from a provider, in chars.
pub const MAX_NAME_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Github,
    Google,
    Apple,
}

impl Provider {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "github" => Some(Self::Github),
            "google" => Some(Self::Google),
            "apple" => Some(Self::Apple),
            _ => None,
        }
    }

    /// As stored in `identities.provider`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Google => "google",
            Self::Apple => "apple",
        }
    }

    pub fn enabled(self, cfg: &Config) -> bool {
        match self {
            Self::Github => cfg.github.is_some(),
            Self::Google => cfg.google.is_some(),
            Self::Apple => cfg.apple.is_some(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Github => "GitHub",
            Self::Google => "Google",
            Self::Apple => "Apple",
        }
    }

    /// Apple posts its callback cross-site, so its flow cookie must be `SameSite=None`.
    pub fn form_post(self) -> bool {
        self == Self::Apple
    }
}

/// What a provider vouched for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderIdentity {
    /// Stable account id at the provider (`identities.subject`).
    pub subject: String,
    /// Only a verified address.
    pub email: Option<String>,
    pub name: Option<String>,
}

/// Fresh per-flow secrets, kept in the sealed flow cookie until the callback.
pub struct FlowSecrets {
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
}

/// Outbound HTTP for token exchanges, JWKS and the GitHub API. Redirects are not followed
/// (an OAuth endpoint has no reason to redirect, and following one invites SSRF).
fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .user_agent("xtt")
            .build()
            .expect("reqwest client")
    })
}

fn redirect_url(cfg: &Config, p: Provider) -> anyhow::Result<RedirectUrl> {
    let base = cfg
        .auth_base_url()
        .context("no XTT_AUTH_BASE_URL")?
        .origin();
    Ok(RedirectUrl::new(format!(
        "{base}/auth/{}/callback",
        p.name()
    ))?)
}

/// A `CoreClient` with auth and token endpoints set (a macro: the client's full type, with
/// its endpoint-state parameters, is unwieldy to name).
macro_rules! oidc_client {
    ($o:expr, $jwks:expr) => {
        CoreClient::new(
            ClientId::new($o.client_id.clone()),
            IssuerUrl::new($o.issuer.clone())?,
            $jwks,
        )
        .set_auth_uri(AuthUrl::new($o.auth_url.clone())?)
        .set_token_uri(TokenUrl::new($o.token_url.clone())?)
        // Both Google and Apple accept the secret in the form body.
        .set_auth_type(AuthType::RequestBody)
    };
}

/// The provider URL to send the browser to.
pub fn authorize_url(cfg: &Config, p: Provider, s: &FlowSecrets) -> anyhow::Result<String> {
    let redirect = redirect_url(cfg, p)?;
    let challenge = PkceCodeChallenge::from_code_verifier_sha256(&PkceCodeVerifier::new(
        s.pkce_verifier.clone(),
    ));
    let state = s.state.clone();
    let url = match p {
        Provider::Github => {
            let g = cfg.github.as_ref().context("github off")?;
            BasicClient::new(ClientId::new(g.client_id.clone()))
                .set_auth_uri(AuthUrl::new(g.auth_url.clone())?)
                .set_redirect_uri(redirect)
                .authorize_url(|| CsrfToken::new(state))
                .add_scope(Scope::new("read:user".into()))
                .add_scope(Scope::new("user:email".into()))
                .set_pkce_challenge(challenge)
                .url()
                .0
        }
        Provider::Google | Provider::Apple => {
            let (o, scopes): (&OidcConfig, &[&str]) = match p {
                Provider::Google => (
                    cfg.google.as_ref().context("google off")?,
                    &["email", "profile"],
                ),
                _ => (
                    &cfg.apple.as_ref().context("apple off")?.oidc,
                    &["name", "email"],
                ),
            };
            let nonce = s.nonce.clone();
            let client =
                oidc_client!(o, CoreJsonWebKeySet::new(Vec::new())).set_redirect_uri(redirect);
            let mut req = client
                .authorize_url(
                    CoreAuthenticationFlow::AuthorizationCode,
                    || CsrfToken::new(state),
                    || Nonce::new(nonce),
                )
                .set_pkce_challenge(challenge);
            for sc in scopes {
                req = req.add_scope(Scope::new((*sc).into()));
            }
            if p.form_post() {
                // Required by Apple whenever name or email scopes are requested.
                req = req.add_extra_param("response_mode", "form_post");
            }
            req.url().0
        }
    };
    Ok(url.into())
}

/// Exchange the callback's `code` and verify who it belongs to.
pub async fn exchange(
    cfg: &Config,
    p: Provider,
    code: String,
    pkce_verifier: String,
    nonce: &str,
) -> anyhow::Result<ProviderIdentity> {
    let redirect = redirect_url(cfg, p)?;
    match p {
        Provider::Github => {
            let g = cfg.github.as_ref().context("github off")?;
            github(g, redirect, code, pkce_verifier).await
        }
        Provider::Google => {
            let o = cfg.google.as_ref().context("google off")?;
            oidc(
                o,
                o.client_secret.0.clone(),
                redirect,
                code,
                pkce_verifier,
                nonce,
            )
            .await
        }
        Provider::Apple => {
            let a = cfg.apple.as_ref().context("apple off")?;
            let secret = apple_client_secret(a, crate::accounts::session::now_secs())?;
            oidc(&a.oidc, secret, redirect, code, pkce_verifier, nonce).await
        }
    }
}

async fn oidc(
    o: &OidcConfig,
    client_secret: String,
    redirect: RedirectUrl,
    code: String,
    pkce_verifier: String,
    nonce: &str,
) -> anyhow::Result<ProviderIdentity> {
    let jwks = CoreJsonWebKeySet::fetch_async(&JsonWebKeySetUrl::new(o.jwks_url.clone())?, http())
        .await
        .map_err(|e| anyhow!("JWKS fetch failed: {e}"))?;
    let client = oidc_client!(o, jwks)
        .set_client_secret(ClientSecret::new(client_secret))
        .set_redirect_uri(redirect);
    let token = client
        .exchange_code(AuthorizationCode::new(code))
        .set_pkce_verifier(PkceCodeVerifier::new(pkce_verifier))
        .request_async(http())
        .await
        .map_err(|e| anyhow!("token exchange failed: {}", describe_token_error(&e)))?;
    use openidconnect::TokenResponse;
    let id_token = token.id_token().context("token response has no id_token")?;
    let claims = id_token
        .claims(&client.id_token_verifier(), &Nonce::new(nonce.to_string()))
        .map_err(|e| anyhow!("id_token rejected: {e}"))?;
    let email = match (claims.email(), claims.email_verified()) {
        (Some(e), Some(true)) => Some(e.as_str().to_string()),
        _ => None,
    };
    Ok(ProviderIdentity {
        subject: claims.subject().as_str().to_string(),
        email,
        name: claims
            .name()
            .and_then(|n| n.get(None))
            .map(|n| n.as_str().to_string()),
    })
}

fn describe_token_error<RE: std::error::Error + 'static, T: oauth2::ErrorResponse + 'static>(
    e: &oauth2::RequestTokenError<RE, T>,
) -> String {
    match e {
        oauth2::RequestTokenError::ServerResponse(r) => format!("{r}"),
        oauth2::RequestTokenError::Request(r) => format!("request: {r}"),
        oauth2::RequestTokenError::Parse(p, _) => format!("parse: {p}"),
        oauth2::RequestTokenError::Other(o) => o.clone(),
    }
}

#[derive(Deserialize)]
struct GithubUser {
    id: u64,
    login: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct GithubEmail {
    email: String,
    primary: bool,
    verified: bool,
}

async fn github(
    g: &GithubConfig,
    redirect: RedirectUrl,
    code: String,
    pkce_verifier: String,
) -> anyhow::Result<ProviderIdentity> {
    use oauth2::TokenResponse;
    let client = BasicClient::new(ClientId::new(g.client_id.clone()))
        .set_client_secret(ClientSecret::new(g.client_secret.0.clone()))
        .set_token_uri(TokenUrl::new(g.token_url.clone())?)
        .set_redirect_uri(redirect);
    let token = client
        .exchange_code(AuthorizationCode::new(code))
        .set_pkce_verifier(PkceCodeVerifier::new(pkce_verifier))
        .request_async(http())
        .await
        .map_err(|e| anyhow!("token exchange failed: {}", describe_token_error(&e)))?;
    let access = token.access_token().secret();
    let api = g.api_url.trim_end_matches('/');
    let user: GithubUser = github_get(&format!("{api}/user"), access).await?;
    // Needs the `user:email` scope; a user can decline it, so this is best-effort.
    let email = match github_get::<Vec<GithubEmail>>(&format!("{api}/user/emails"), access).await {
        Ok(list) => list
            .into_iter()
            .find(|e| e.primary && e.verified)
            .map(|e| e.email),
        Err(e) => {
            tracing::debug!(error = %e, "github /user/emails failed");
            None
        }
    };
    Ok(ProviderIdentity {
        subject: user.id.to_string(),
        email,
        name: Some(
            user.name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(user.login),
        ),
    })
}

async fn github_get<T: serde::de::DeserializeOwned>(url: &str, token: &str) -> anyhow::Result<T> {
    let r = http()
        .get(url)
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;
    if !r.status().is_success() {
        bail!("GET {url}: {}", r.status());
    }
    Ok(serde_json::from_slice(&r.bytes().await?)?)
}

/// The `.p8` key as a signing key (checked at startup by `Config::validate`).
pub fn apple_signing_key(
    a: &AppleConfig,
) -> jsonwebtoken::errors::Result<jsonwebtoken::EncodingKey> {
    jsonwebtoken::EncodingKey::from_ec_pem(a.key_pem.0.as_bytes())
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct AppleSecretClaims {
    pub iss: String,
    pub iat: i64,
    pub exp: i64,
    pub aud: String,
    pub sub: String,
}

/// Apple's `client_secret`: an ES256 JWT from the team, about the Services ID, signed with
/// the `.p8` key named by `kid`. Kept short-lived since one is made per sign-in.
pub fn apple_client_secret(a: &AppleConfig, now: i64) -> anyhow::Result<String> {
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::ES256);
    header.kid = Some(a.key_id.clone());
    let claims = AppleSecretClaims {
        iss: a.team_id.clone(),
        iat: now,
        exp: now + 300,
        aud: "https://appleid.apple.com".into(),
        sub: a.oidc.client_id.clone(),
    };
    let key = apple_signing_key(a)?;
    let jwt = jsonwebtoken::encode(&header, &claims, &key)?;
    Ok(jwt)
}

/// Apple posts `user={"name":{"firstName":..,"lastName":..},"email":..}` on the first
/// sign-in only. Returns the full name, if any.
pub fn apple_user_name(user_json: &str) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Name {
        first_name: Option<String>,
        last_name: Option<String>,
    }
    #[derive(Deserialize)]
    struct User {
        name: Option<Name>,
    }
    let n = serde_json::from_str::<User>(user_json).ok()?.name?;
    let full = [n.first_name, n.last_name]
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!full.is_empty()).then_some(full)
}

/// A display name fit to store: control characters dropped, whitespace trimmed, capped.
pub fn clean_name(name: &str) -> Option<String> {
    let s: String = name.chars().filter(|c| !c.is_control()).collect();
    let s: String = s.trim().chars().take(MAX_NAME_CHARS).collect();
    let s = s.trim_end().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Secret;

    // Throwaway P-256 key, used only by this test.
    const TEST_P8: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgOx655DhpD29jtmZk
4Rupt3YL9tOVgP6vm/ZGgE30fWmhRANCAATFsEL3mnRI2Or/0ETOwlNAqv4tTt4A
b90a3Whw469pxzI39kgV0TfUO6qNy0e7j72VHF6B3+vutL2WorRIPsuj
-----END PRIVATE KEY-----
";
    const TEST_PUB: &str = "-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAExbBC95p0SNjq/9BEzsJTQKr+LU7e
AG/dGt1ocOOvaccyN/ZIFdE31DuqjctHu4+9lRxegd/r7rS9lqK0SD7Low==
-----END PUBLIC KEY-----
";

    fn apple() -> AppleConfig {
        AppleConfig {
            oidc: OidcConfig::apple("me.xtt.web".into()),
            team_id: "TEAM123".into(),
            key_id: "KEY456".into(),
            key_pem: Secret(TEST_P8.into()),
        }
    }

    #[test]
    fn apple_client_secret_is_an_es256_jwt() {
        let now = crate::accounts::session::now_secs();
        let jwt = apple_client_secret(&apple(), now).unwrap();
        let header = jsonwebtoken::decode_header(&jwt).unwrap();
        assert_eq!(header.alg, jsonwebtoken::Algorithm::ES256);
        assert_eq!(header.kid.as_deref(), Some("KEY456"));
        let mut v = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::ES256);
        v.set_audience(&["https://appleid.apple.com"]);
        v.set_issuer(&["TEAM123"]);
        let key = jsonwebtoken::DecodingKey::from_ec_pem(TEST_PUB.as_bytes()).unwrap();
        let c = jsonwebtoken::decode::<AppleSecretClaims>(&jwt, &key, &v)
            .unwrap()
            .claims;
        assert_eq!(c.sub, "me.xtt.web");
        assert_eq!(c.iat, now);
        assert!(c.exp > now);
    }

    #[test]
    fn bad_apple_key_is_refused() {
        let mut a = apple();
        a.key_pem = Secret("not a key".into());
        assert!(apple_signing_key(&a).is_err());
        assert!(apple_client_secret(&a, 0).is_err());
    }

    #[test]
    fn labels_name_the_provider() {
        let labels = [Provider::Github, Provider::Google, Provider::Apple].map(Provider::label);
        assert_eq!(labels, ["GitHub", "Google", "Apple"]);
    }

    #[test]
    fn apple_name_from_first_sign_in() {
        assert_eq!(
            apple_user_name(r#"{"name":{"firstName":"Ann","lastName":"Lee"},"email":"x@privaterelay.appleid.com"}"#)
                .as_deref(),
            Some("Ann Lee")
        );
        assert_eq!(
            apple_user_name(r#"{"name":{"firstName":" Ann "}}"#).as_deref(),
            Some("Ann")
        );
        assert_eq!(apple_user_name(r#"{"email":"x@y"}"#), None);
        assert_eq!(apple_user_name("garbage"), None);
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  Ann\u{0}\n Lee ").as_deref(), Some("Ann Lee"));
        assert_eq!(clean_name(" \t "), None);
        assert_eq!(clean_name(&"x".repeat(100)).unwrap().len(), MAX_NAME_CHARS);
    }

    #[test]
    fn authorize_urls_carry_state_nonce_and_pkce() {
        let cfg = Config {
            secret_key: Some([0; 32]),
            auth_base_url: Some(crate::host::PublicOrigin::parse("https://xtt.me").unwrap()),
            github: Some(GithubConfig::new("gh-id".into(), "s".into())),
            google: Some(OidcConfig::google("g-id".into(), "s".into())),
            apple: Some(apple()),
            ..Default::default()
        };
        let s = FlowSecrets {
            state: "st".into(),
            nonce: "no".into(),
            pkce_verifier: "v".repeat(43),
        };
        for p in [Provider::Github, Provider::Google, Provider::Apple] {
            let u = url::Url::parse(&authorize_url(&cfg, p, &s).unwrap()).unwrap();
            let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
            assert_eq!(q["state"], "st");
            assert_eq!(q["code_challenge_method"], "S256");
            assert_eq!(
                q["redirect_uri"],
                format!("https://xtt.me/auth/{}/callback", p.name())
            );
            assert_eq!(q.contains_key("nonce"), p != Provider::Github);
            assert_eq!(
                q.get("response_mode").map(String::as_str),
                (p == Provider::Apple).then_some("form_post")
            );
        }
    }
}
