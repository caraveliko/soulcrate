use pretty_assertions::assert_eq;
use soulcrate_core::{
    ActionApplyReport, ActionPreviewResponse, ActionRunRequest, BatchTagApplyReport,
    BatchTagInspection, BatchTagPatch, CaseMode, ConvertApplyReport, ConvertMode,
    ConvertPreviewResponse, ConvertRequest, CoverArtInfo, CoverArtOpReport, DiscogsApplyReport,
    DiscogsApplyRequest, DiscogsRelease, DiscogsSearchResult, EventBus, TagAction, TagFieldSummary,
    UndoReport,
};
use soulcrate_daemon::build_router;
use soulcrate_db::SqliteDb;
use tokio::net::TcpListener;

use crate::common::*;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_tag_editor_http_endpoints() {
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state(db, bus);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });

    let dir = tempfile::TempDir::new().unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("sample.flac");
    let track_path = dir.path().join("01 - sample.flac");
    std::fs::copy(&fixture, &track_path).unwrap();

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    unlock_writes(&client, &base).await;
    add_writable_root(&client, &base, dir.path()).await;

    let opened: BatchTagInspection = client
        .post(format!("{base}/api/tags/open-dir"))
        .json(&serde_json::json!({ "dir": dir.path(), "recursive": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(opened.files.len(), 1);

    let mut set_fields = std::collections::BTreeMap::new();
    set_fields.insert("GENRE".to_string(), "Post-Punk".to_string());
    let patch_preview: soulcrate_core::BatchTagPreview = client
        .post(format!("{base}/api/tags/apply/preview"))
        .json(&BatchTagPatch {
            file_paths: vec![track_path.clone()],
            set_fields,
            remove_fields: vec![],
        })
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(patch_preview.file_count, 1);
    let apply_report: BatchTagApplyReport = client
        .post(format!("{base}/api/tags/apply"))
        .json(&serde_json::json!({ "plan_id": patch_preview.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(apply_report.updated_files, 1);

    let inspected: BatchTagInspection = client
        .post(format!("{base}/api/tags/inspect"))
        .json(&serde_json::json!({ "file_paths": [track_path] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        inspected.common_fields.get("GENRE"),
        Some(&TagFieldSummary::Same {
            value: "Post-Punk".to_string()
        })
    );

    let conv_req = ConvertRequest {
        mode: ConvertMode::TagToTag,
        file_paths: vec![dir.path().join("01 - sample.flac")],
        pattern: "$upper(%genre%)".to_string(),
        target_field: Some("Style".to_string()),
        base_dir: None,
    };
    let preview: ConvertPreviewResponse = client
        .post(format!("{base}/api/tags/convert/preview"))
        .json(&conv_req)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        preview.items[0].set_fields.get("Style").map(String::as_str),
        Some("POST-PUNK")
    );

    let applied: ConvertApplyReport = client
        .post(format!("{base}/api/tags/convert/apply"))
        .json(&serde_json::json!({ "plan_id": preview.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(applied.applied_files, 1);

    // Actions preview + apply + undo
    let action_req = ActionRunRequest {
        file_paths: vec![dir.path().join("01 - sample.flac")],
        actions: vec![TagAction::CaseConversion {
            field: "TITLE".to_string(),
            mode: CaseMode::Upper,
        }],
    };
    let act_prev: ActionPreviewResponse = client
        .post(format!("{base}/api/tags/actions/preview"))
        .json(&action_req)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        act_prev.items[0]
            .set_fields
            .get("TITLE")
            .map(String::as_str),
        Some("TRACK ONE")
    );

    let act_app: ActionApplyReport = client
        .post(format!("{base}/api/tags/actions/apply"))
        .json(&serde_json::json!({ "plan_id": act_prev.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(act_app.applied_files, 1);

    let undo_rep: UndoReport = client
        .post(format!("{base}/api/tags/undo"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(undo_rep.restored_files, 1);

    // Cover Art import / inspect / export / remove
    let cover_src = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("cover.png");
    let cov_imp_plan: soulcrate_core::MutationPlanCreated = client
        .post(format!("{base}/api/tags/cover/import/preview"))
        .json(&serde_json::json!({
            "file_paths": [dir.path().join("01 - sample.flac")],
            "image_path": cover_src,
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let cov_imp: CoverArtOpReport = client
        .post(format!("{base}/api/tags/cover/import"))
        .json(&serde_json::json!({ "plan_id": cov_imp_plan.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cov_imp.updated_files, 1);

    let cov_insp: Option<CoverArtInfo> = client
        .post(format!("{base}/api/tags/cover/inspect"))
        .json(&serde_json::json!({ "file_path": dir.path().join("01 - sample.flac") }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(cov_insp.is_some());

    let cov_exp_plan: soulcrate_core::MutationPlanCreated = client
        .post(format!("{base}/api/tags/cover/export/preview"))
        .json(&serde_json::json!({
            "file_paths": [dir.path().join("01 - sample.flac")],
            "file_name": "Cover.png"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let cov_exp: CoverArtOpReport = client
        .post(format!("{base}/api/tags/cover/export"))
        .json(&serde_json::json!({ "plan_id": cov_exp_plan.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cov_exp.exported_paths.len(), 1);

    let cov_rem_plan: soulcrate_core::MutationPlanCreated = client
        .post(format!("{base}/api/tags/cover/remove/preview"))
        .json(&serde_json::json!({ "file_paths": [dir.path().join("01 - sample.flac")] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let cov_rem: CoverArtOpReport = client
        .post(format!("{base}/api/tags/cover/remove"))
        .json(&serde_json::json!({ "plan_id": cov_rem_plan.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cov_rem.updated_files, 1);

    // Audit history + undo by plan id restore the removed cover.
    let history: Vec<serde_json::Value> = client
        .get(format!("{base}/api/library/mutations"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        history
            .iter()
            .any(|plan| plan["id"] == cov_rem_plan.plan_id.to_string()
                && plan["status"] == "applied")
    );
    let undo_plan: serde_json::Value = client
        .post(format!(
            "{base}/api/library/mutations/{}/undo",
            cov_rem_plan.plan_id
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(undo_plan["restored_files"], 1);
    let cov_restored: Option<CoverArtInfo> = client
        .post(format!("{base}/api/tags/cover/inspect"))
        .json(&serde_json::json!({ "file_path": dir.path().join("01 - sample.flac") }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(cov_restored.is_some());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_discogs_interactive_http_endpoints() {
    let server = wiremock::MockServer::start().await;
    let cover_bytes = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("fixtures")
            .join("cover.png"),
    )
    .unwrap();

    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/database/search"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{ "id": 555, "master_id": 666, "title": "Bauhaus - In The Flat Field", "year": "1980" }]
        })))
        .mount(&server)
        .await;

    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/releases/555"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 555,
                "master_id": 666,
                "title": "In The Flat Field",
                "year": 1980,
                "country": "UK",
                "artists": [{ "name": "Bauhaus (2)" }],
                "genres": ["Rock"],
                "styles": ["Gothic Rock"],
                "labels": [{ "name": "4AD", "catno": "CAD 13" }],
                "formats": [{ "name": "Vinyl", "descriptions": ["LP", "Album"] }],
                "images": [{ "type": "primary", "uri": format!("{}/cover.png", server.uri()) }],
                "tracklist": [
                    {
                        "position": "A1",
                        "title": "Double Dare",
                        "duration": "4:54",
                        "type_": "track",
                        "extraartists": [{ "name": "Peter Murphy", "role": "Written-By" }]
                    }
                ]
            })),
        )
        .mount(&server)
        .await;

    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/cover.png"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(cover_bytes),
        )
        .mount(&server)
        .await;

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state_with_discogs(db, bus, server.uri());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });

    let dir = tempfile::TempDir::new().unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("sample.flac");
    let track_path = dir.path().join("01 - sample.flac");
    std::fs::copy(&fixture, &track_path).unwrap();

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    unlock_writes(&client, &base).await;
    add_writable_root(&client, &base, dir.path()).await;

    let hits: Vec<DiscogsSearchResult> = client
        .post(format!("{base}/api/tags/discogs/search"))
        .json(
            &serde_json::json!({ "artist": "Bauhaus", "album": "In The Flat Field", "year": 1980 }),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);

    let rel: DiscogsRelease = client
        .get(format!("{base}/api/tags/discogs/release/555"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rel.artist, "Bauhaus");

    let plan: soulcrate_core::MutationPlanCreated = client
        .post(format!("{base}/api/tags/discogs/plan"))
        .json(&DiscogsApplyRequest {
            release_id: 555,
            file_paths: vec![track_path.clone()],
            embed_cover: true,
            cover_url: None,
            use_style_as_genre: true,
        })
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let apply_rep: DiscogsApplyReport = client
        .post(format!("{base}/api/tags/discogs/apply"))
        .json(&serde_json::json!({ "plan_id": plan.plan_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(apply_rep.applied_files, 1);
    assert!(apply_rep.embedded_cover);

    let inspected: BatchTagInspection = client
        .post(format!("{base}/api/tags/inspect"))
        .json(&serde_json::json!({ "file_paths": [track_path] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        inspected.common_fields.get("GENRE"),
        Some(&TagFieldSummary::Same {
            value: "Gothic Rock".to_string()
        })
    );
    assert_eq!(
        inspected.common_fields.get("COMPOSER"),
        Some(&TagFieldSummary::Same {
            value: "Peter Murphy".to_string()
        })
    );

    let undo_rep: UndoReport = client
        .post(format!("{base}/api/tags/undo"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(undo_rep.restored_files, 1);
}
