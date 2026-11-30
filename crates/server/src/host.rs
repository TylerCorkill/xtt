//! Canonical-host enforcement (`XTT_PUBLIC_ORIGIN`).
//!
//! Hosting platforms give every app a default hostname (e.g. `<app>.fly.dev`) that
//! resolves to the same IPs as the custom domain, so it can't be turned off in DNS.
//! When a public origin is configured, requests for any other host are redirected
//! (pages) or refused (`/ws/*`, `/api/*`), and WebSocket upgrades must carry a
//! matching `Origin` so other sites can't open sockets to boards.

use crate::AppState;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// A parsed `scheme://host[:port]` origin, lowercased, without a default port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicOrigin {
    https: bool,
    authority: String,
}

impl PublicOrigin {
    /// Parses `https://xtt.me` (a trailing `/` is allowed; any other path is not).
    pub fn parse(s: &str) -> Result<Self, String> {
        let lower = s.trim().to_ascii_lowercase();
        let (https, rest) = if let Some(r) = lower.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = lower.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(format!("{s:?}: expected http:// or https://"));
        };
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        if rest.is_empty() || rest.contains(['/', '?', '#', '@']) {
            return Err(format!("{s:?}: expected scheme://host[:port] with no path"));
        }
        Ok(Self {
            https,
            authority: strip_default_port(rest, https).to_string(),
        })
    }

    pub fn origin(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        format!("{scheme}://{}", self.authority)
    }

    fn host_matches(&self, host: &str) -> bool {
        strip_default_port(host.trim(), self.https).eq_ignore_ascii_case(&self.authority)
    }

    fn origin_matches(&self, origin: &str) -> bool {
        match Self::parse(origin) {
            Ok(o) => o == *self,
            Err(_) => false,
        }
    }
}

fn strip_default_port(authority: &str, https: bool) -> &str {
    let default = if https { ":443" } else { ":80" };
    authority.strip_suffix(default).unwrap_or(authority)
}

/// What to do with a request, given the configured public origin.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// 301 to this absolute URL.
    Redirect(String),
    Reject(StatusCode),
}

/// Pure decision logic (unit-tested below; the middleware just feeds it headers).
pub fn check(
    public: &PublicOrigin,
    method: &Method,
    host: Option<&str>,
    origin: Option<&str>,
    path_and_query: &str,
) -> Verdict {
    let path = path_and_query.split('?').next().unwrap_or("");
    // Platform health checks don't send the public host.
    if path == "/healthz" {
        return Verdict::Allow;
    }
    let is_app_endpoint = path.starts_with("/ws/") || path.starts_with("/api/");

    if !host.is_some_and(|h| public.host_matches(h)) {
        return if !is_app_endpoint && (method == Method::GET || method == Method::HEAD) {
            Verdict::Redirect(format!("{}{path_and_query}", public.origin()))
        } else {
            Verdict::Reject(StatusCode::MISDIRECTED_REQUEST)
        };
    }

    // Browsers always send Origin on WebSocket handshakes; non-browser clients may omit it
    // (and could forge it anyway), so only a present, mismatched Origin is refused.
    if path.starts_with("/ws/") && origin.is_some_and(|o| !public.origin_matches(o)) {
        return Verdict::Reject(StatusCode::FORBIDDEN);
    }
    Verdict::Allow
}

pub async fn enforce(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let Some(public) = state.config().public_origin.as_ref() else {
        return next.run(req).await;
    };
    let headers = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| req.uri().authority().map(|a| a.as_str()));
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let pq = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/");

    match check(public, req.method(), host, origin, pq) {
        Verdict::Allow => next.run(req).await,
        Verdict::Redirect(to) => match HeaderValue::try_from(to) {
            Ok(loc) => (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, loc)]).into_response(),
            Err(_) => StatusCode::BAD_REQUEST.into_response(),
        },
        Verdict::Reject(code) => {
            tracing::debug!(?host, ?origin, path = pq, %code, "rejected by host check");
            code.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xtt() -> PublicOrigin {
        PublicOrigin::parse("https://xtt.me").unwrap()
    }

    fn get(host: Option<&str>, origin: Option<&str>, pq: &str) -> Verdict {
        check(&xtt(), &Method::GET, host, origin, pq)
    }

    #[test]
    fn parse_normalizes_and_rejects_paths() {
        assert_eq!(xtt().origin(), "https://xtt.me");
        assert_eq!(PublicOrigin::parse("HTTPS://XTT.me/").unwrap(), xtt());
        assert_eq!(PublicOrigin::parse("https://xtt.me:443").unwrap(), xtt());
        assert_eq!(
            PublicOrigin::parse("http://127.0.0.1:8081")
                .unwrap()
                .origin(),
            "http://127.0.0.1:8081"
        );
        assert!(PublicOrigin::parse("xtt.me").is_err());
        assert!(PublicOrigin::parse("https://xtt.me/app").is_err());
        assert!(PublicOrigin::parse("https://").is_err());
    }

    #[test]
    fn canonical_host_is_allowed() {
        assert_eq!(get(Some("xtt.me"), None, "/b/abc"), Verdict::Allow);
        assert_eq!(get(Some("XTT.ME:443"), None, "/"), Verdict::Allow);
        assert_eq!(
            get(Some("xtt.me"), Some("https://xtt.me"), "/ws/abc"),
            Verdict::Allow
        );
    }

    #[test]
    fn other_hosts_redirect_pages_keeping_path_and_query() {
        assert_eq!(
            get(Some("xtt.fly.dev"), None, "/b/abc?x=1"),
            Verdict::Redirect("https://xtt.me/b/abc?x=1".into())
        );
        assert_eq!(
            get(Some("www.xtt.me"), None, "/"),
            Verdict::Redirect("https://xtt.me/".into())
        );
        assert_eq!(
            get(None, None, "/"),
            Verdict::Redirect("https://xtt.me/".into())
        );
    }

    #[test]
    fn other_hosts_are_refused_for_ws_api_and_writes() {
        let misdirected = Verdict::Reject(StatusCode::MISDIRECTED_REQUEST);
        assert_eq!(get(Some("xtt.fly.dev"), None, "/ws/abc"), misdirected);
        assert_eq!(
            get(Some("xtt.fly.dev"), None, "/api/boards/abc/export"),
            misdirected
        );
        assert_eq!(
            check(&xtt(), &Method::POST, Some("xtt.fly.dev"), None, "/"),
            misdirected
        );
    }

    #[test]
    fn healthz_is_allowed_on_any_host() {
        assert_eq!(
            get(Some("172.19.0.2:8080"), None, "/healthz"),
            Verdict::Allow
        );
        assert_eq!(get(None, None, "/healthz"), Verdict::Allow);
    }

    #[test]
    fn ws_requires_matching_origin_when_present() {
        let forbidden = Verdict::Reject(StatusCode::FORBIDDEN);
        assert_eq!(
            get(Some("xtt.me"), Some("https://evil.example"), "/ws/abc"),
            forbidden
        );
        assert_eq!(
            get(Some("xtt.me"), Some("http://xtt.me"), "/ws/abc"),
            forbidden
        );
        assert_eq!(get(Some("xtt.me"), Some("null"), "/ws/abc"), forbidden);
        // Non-browser clients without Origin are allowed.
        assert_eq!(get(Some("xtt.me"), None, "/ws/abc"), Verdict::Allow);
        // Origin only matters for the socket.
        assert_eq!(
            get(Some("xtt.me"), Some("https://evil.example"), "/b/abc"),
            Verdict::Allow
        );
    }
}
