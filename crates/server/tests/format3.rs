//! A board saved in format 3 (before elbow arrows) opened by this server.

mod common;

use common::{TestServer, join};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use xtt_doc::{ElementKind, Routing};
use xtt_protocol::{ServerMsg, Sync};

/// Written by the protocol 4 code.
const V3: &[u8] = include_bytes!("fixtures/snapshot-v3.bin");

#[tokio::test]
async fn a_format_3_board_opens_with_every_element_equal_and_its_arrows_straight() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("v3.db");
    // A server run creates the schema; the board is then seeded as format 3 left it.
    TestServer::start(&db).await.stop().await;
    let pool = SqlitePoolOptions::new()
        .connect_with(SqliteConnectOptions::new().filename(&db))
        .await
        .unwrap();
    sqlx::query("INSERT INTO snapshots (board_id, seq, bytes, format) VALUES ('old', 5, ?, 3)")
        .bind(V3)
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    // The unit tests in `legacy.rs` hold this decode to the document the fixture was made from.
    let want = xtt_server::legacy::decode_snapshot(3, V3).unwrap().snapshot();
    // Twice: the first open rewrites the snapshot, the second reads what it wrote.
    for client in [1, 2] {
        let srv = TestServer::start(&db).await;
        let (_c, welcome) = join(&srv, "old", client, "reader").await;
        let ServerMsg::Welcome { seq, sync: Sync::Snapshot(got), .. } = welcome else {
            panic!("expected a snapshot, got {welcome:?}");
        };
        assert_eq!(seq, 5);
        assert_eq!(got, want);
        let arrows: Vec<_> = got.iter().filter(|e| e.kind == ElementKind::Arrow).collect();
        assert_eq!(arrows.len(), 2);
        for a in arrows {
            assert_eq!(a.routing, Routing::Straight);
            assert!(a.waypoints.is_empty());
        }
        srv.stop().await;
    }
}
