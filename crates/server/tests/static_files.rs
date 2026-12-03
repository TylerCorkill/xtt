//! Static client delivery: precompressed variants and Cache-Control policy.

mod common;

use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const WASM: &str = "/_astro/xtt_client_bg.CMji29P4.wasm";
const CSS: &str = "/_astro/Icon.AlDG9Kr8.css";
const JS: &str = "/_astro/index.astro_astro_type_script_index_0_lang.BQNHQOUB.js";

/// A web dir shaped like the Astro build after `scripts/dist-web.sh`.
fn web_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let assets = p.join("_astro");
    std::fs::create_dir_all(&assets).unwrap();
    let asset = |path: &str| p.join(path.trim_start_matches('/'));
    std::fs::write(p.join("index.html"), "<html>index</html>").unwrap();
    std::fs::write(p.join("index.html.br"), "BR-INDEX").unwrap();
    std::fs::write(p.join("index.html.gz"), "GZ-INDEX").unwrap();
    std::fs::write(p.join("style.css"), "body{}").unwrap();
    for page in ["login", "account", "boards", "invite"] {
        std::fs::write(
            p.join(format!("{page}.html")),
            format!("<html>{page}</html>"),
        )
        .unwrap();
    }
    std::fs::write(p.join("login.html.br"), "BR-LOGIN").unwrap();
    std::fs::write(asset(WASM), "\0asm").unwrap();
    std::fs::write(asset(&format!("{WASM}.br")), "BR-WASM").unwrap();
    std::fs::write(asset(CSS), "body{}").unwrap();
    std::fs::write(asset(JS), "init()").unwrap();
    // Not content-hashed, so it must not be cached forever even under /_astro.
    std::fs::write(assets.join("notes.txt"), "hi").unwrap();
    dir
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Resp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

async fn get(srv: &TestServer, path: &str, accept_encoding: Option<&str>) -> Resp {
    let mut s = TcpStream::connect(srv.addr).await.unwrap();
    let ae = accept_encoding
        .map(|v| format!("Accept-Encoding: {v}\r\n"))
        .unwrap_or_default();
    let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{ae}Connection: close\r\n\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let mut lines = head.lines();
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    Resp {
        status,
        headers,
        body: body.to_string(),
    }
}

async fn start(web: &std::path::Path, db: &std::path::Path) -> TestServer {
    TestServer::start_with(xtt_server::Config {
        web_dir: web.to_path_buf(),
        ..test_config(db)
    })
    .await
}

#[tokio::test]
async fn precompressed_variants_follow_accept_encoding() {
    let (_d, db) = temp_db();
    let web = web_dir();
    let srv = start(web.path(), &db).await;

    for path in ["/", "/b/board1", "/index.html", "/unknown/route"] {
        let r = get(&srv, path, Some("gzip, br")).await;
        assert_eq!((r.status, r.body.as_str()), (200, "BR-INDEX"), "{path}");
        assert_eq!(r.header("content-encoding"), Some("br"), "{path}");
        assert_eq!(r.header("vary"), Some("accept-encoding"), "{path}");

        let r = get(&srv, path, Some("gzip")).await;
        assert_eq!(r.body, "GZ-INDEX", "{path}");
        assert_eq!(r.header("content-encoding"), Some("gzip"), "{path}");

        let r = get(&srv, path, None).await;
        assert_eq!(r.body, "<html>index</html>", "{path}");
        assert_eq!(r.header("content-encoding"), None, "{path}");
    }

    let r = get(&srv, WASM, Some("br")).await;
    assert_eq!((r.status, r.body.as_str()), (200, "BR-WASM"));
    assert_eq!(r.header("content-type"), Some("application/wasm"));
    // No .gz sibling: falls back to identity.
    let r = get(&srv, "/style.css", Some("gzip, br")).await;
    assert_eq!((r.body.as_str(), r.header("content-encoding")), ("body{}", None));
    srv.stop().await;
}

#[tokio::test]
async fn account_pages_have_their_own_routes() {
    let (_d, db) = temp_db();
    let web = web_dir();
    let srv = start(web.path(), &db).await;
    for (path, body) in [
        ("/login", "<html>login</html>"),
        ("/login?next=/b/x", "<html>login</html>"),
        ("/account", "<html>account</html>"),
        ("/boards", "<html>boards</html>"),
        ("/i/sometoken", "<html>invite</html>"),
    ] {
        let r = get(&srv, path, None).await;
        assert_eq!((r.status, r.body.as_str()), (200, body), "{path}");
        assert_eq!(r.header("cache-control"), Some("no-cache"), "{path}");
    }
    let r = get(&srv, "/login", Some("br")).await;
    assert_eq!(r.body, "BR-LOGIN");
    srv.stop().await;
}

#[tokio::test]
async fn hashed_assets_are_immutable_everything_else_revalidates() {
    let (_d, db) = temp_db();
    let web = web_dir();
    let srv = start(web.path(), &db).await;
    let immutable = Some("public, max-age=31536000, immutable");

    for path in [WASM, CSS, JS] {
        let r = get(&srv, path, None).await;
        assert_eq!((r.status, r.header("cache-control")), (200, immutable), "{path}");
    }

    for path in [
        "/",
        "/b/board1",
        "/index.html",
        "/style.css",
        "/unknown/route",
        "/_astro/notes.txt",
    ] {
        let r = get(&srv, path, None).await;
        assert_eq!(r.status, 200, "{path}");
        assert_eq!(r.header("cache-control"), Some("no-cache"), "{path}");
    }

    // A stale hash 404s (never index.html served as immutable).
    for path in ["/_astro/xtt_client_bg.Zz9Yy8Xx.wasm", "/_astro/"] {
        let r = get(&srv, path, None).await;
        assert_eq!(r.status, 404, "{path}");
        assert_eq!(r.header("cache-control"), Some("no-cache"), "{path}");
    }

    // Healthz and the API are untouched by the static cache policy.
    let r = get(&srv, "/healthz", None).await;
    assert_eq!((r.status, r.header("cache-control")), (200, None));
    srv.stop().await;
}

#[test]
fn hashed_asset_paths() {
    use xtt_server::http::is_hashed_asset;
    assert!(is_hashed_asset(WASM));
    assert!(is_hashed_asset(CSS));
    assert!(is_hashed_asset(JS));
    assert!(is_hashed_asset("/_astro/dom.Dq1k-i_C.js"));
    assert!(!is_hashed_asset("/_astro/xtt_client.js"));
    assert!(!is_hashed_asset("/_astro/dom.Dq1kyiD.js")); // hash too short
    assert!(!is_hashed_asset("/_astro/dom.Dq1kyiD!.js"));
    assert!(!is_hashed_asset("/_astro/.Dq1kyiDC.js"));
    assert!(!is_hashed_asset("/_astro/sub/dom.Dq1kyiDC.js"));
    assert!(!is_hashed_asset("/_astro/"));
    assert!(!is_hashed_asset("/_astrox/dom.Dq1kyiDC.js"));
    assert!(!is_hashed_asset("/pkg/0123456789abcdef/xtt_client.js"));
    assert!(!is_hashed_asset("/style.css"));
}
