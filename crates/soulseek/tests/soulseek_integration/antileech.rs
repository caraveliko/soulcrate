use pretty_assertions::assert_eq;
use soulcrate_core::{EventBus, LibraryRepository, SoulseekClient, SoulseekCredentials};
use soulcrate_db::SqliteDb;
use soulcrate_soulseek::{
    AntiLeecher, AntiLeecherConfig, AntiLeecherSettings, NativeSoulseekClient, PeerConnType,
    PeerInitMessage, PeerManager, PeerMessage, SearchAggregator, ServerMessage,
    ShareAccessDecision, SharedDirEntry, SharedFileEntry, SharedIndex, SoulseekClientConfig,
    USER_STATUS_AWAY, decode_peer_message, decode_server_message, encode_peer_init,
    encode_peer_message, encode_server_message, read_frame, write_frame,
};
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::helpers::*;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_anti_leecher_denies_leecher_allows_sharer_and_allowlist() {
    // Local share visible to verified peers.
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Bauhaus");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::copy(
        fixtures_dir().join("sample.flac"),
        album_dir.join("01 - Bela.flac"),
    )
    .unwrap();
    let mut idx = SharedIndex::new();
    let (dirs_count, files_count) = idx.rebuild(&[dir.path().to_path_buf()]).unwrap();
    assert_eq!(dirs_count, 1);
    assert_eq!(files_count, 1);
    let virtual_path = idx.search_local("bela", 5)[0].filename.clone();

    let bus = EventBus::new(16);
    let agg = std::sync::Arc::new(tokio::sync::Mutex::new(SearchAggregator::new()));
    let config = AntiLeecherConfig {
        enabled: true,
        min_shared_files: 1,
        min_shared_folders: 0,
        min_shared_bytes: 0,
        cache_ttl: Duration::from_secs(60),
        verify_timeout: Duration::from_millis(500),
        allowlist: std::collections::HashSet::from(["friend".to_string()]),
        blocklist: std::collections::HashSet::new(),
    };
    let anti_leecher = std::sync::Arc::new(AntiLeecher::new(config));
    let pm = PeerManager::with_anti_leecher(bus, agg, std::sync::Arc::clone(&anti_leecher));
    *pm.shared_index().write().await = idx;
    pm.set_shared_counts(
        u32::try_from(dirs_count).unwrap(),
        u32::try_from(files_count).unwrap(),
    )
    .await;

    let cancel = CancellationToken::new();
    let port = pm
        .start_listener("127.0.0.1:0".parse().unwrap(), cancel.child_token())
        .await
        .unwrap();

    // --- Leecher: probes us, shares no music -> empty shares + denied uploads ---
    let mut leecher = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    write_frame(
        &mut leecher,
        &encode_peer_init(&PeerInitMessage::PeerInit {
            username: "leech_user".to_string(),
            conn_type: PeerConnType::Peer,
            token: 0,
        }),
    )
    .await
    .unwrap();
    write_frame(
        &mut leecher,
        &encode_peer_message(&PeerMessage::SharesRequest).unwrap(),
    )
    .await
    .unwrap();

    // Our manager verifies the peer first by asking for its shares.
    let probe = decode_peer_message(&read_frame(&mut leecher).await.unwrap().unwrap()).unwrap();
    assert_eq!(probe, PeerMessage::SharesRequest);

    let leecher_shares = PeerMessage::SharesResponse {
        dirs: vec![SharedDirEntry {
            dir_name: "@@leech\\docs".to_string(),
            files: vec![SharedFileEntry {
                filename: "@@leech\\docs\\readme.txt".to_string(),
                size: 10,
                ext: String::new(),
                attrs: vec![],
            }],
        }],
        private_dirs: vec![],
    };
    write_frame(&mut leecher, &encode_peer_message(&leecher_shares).unwrap())
        .await
        .unwrap();

    match decode_peer_message(&read_frame(&mut leecher).await.unwrap().unwrap()).unwrap() {
        PeerMessage::SharesResponse { dirs, private_dirs } => {
            assert!(dirs.is_empty(), "leecher must not see our shares");
            assert!(private_dirs.is_empty(), "expected no private dirs");
        }
        other => panic!("expected empty SharesResponse, got {other:?}"),
    }
    assert_eq!(
        anti_leecher.decision("leech_user"),
        ShareAccessDecision::Deny
    );

    // Cached verdict: no new probe, immediate empty response.
    write_frame(
        &mut leecher,
        &encode_peer_message(&PeerMessage::SharesRequest).unwrap(),
    )
    .await
    .unwrap();
    match decode_peer_message(&read_frame(&mut leecher).await.unwrap().unwrap()).unwrap() {
        PeerMessage::SharesResponse { dirs, .. } => {
            assert!(dirs.is_empty(), "cached leecher verdict must stay empty");
        }
        other => panic!("expected cached empty SharesResponse, got {other:?}"),
    }

    write_frame(
        &mut leecher,
        &encode_peer_message(&PeerMessage::QueueUpload {
            filename: virtual_path.clone(),
        })
        .unwrap(),
    )
    .await
    .unwrap();
    match decode_peer_message(&read_frame(&mut leecher).await.unwrap().unwrap()).unwrap() {
        PeerMessage::UploadDenied { reason, .. } => assert_eq!(reason, "File not shared."),
        other => panic!("expected UploadDenied for leecher, got {other:?}"),
    }

    // --- Sharer: shares music -> sees our shares and can queue downloads ---
    let mut sharer = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    write_frame(
        &mut sharer,
        &encode_peer_init(&PeerInitMessage::PeerInit {
            username: "sharer_user".to_string(),
            conn_type: PeerConnType::Peer,
            token: 0,
        }),
    )
    .await
    .unwrap();
    write_frame(
        &mut sharer,
        &encode_peer_message(&PeerMessage::SharesRequest).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        decode_peer_message(&read_frame(&mut sharer).await.unwrap().unwrap()).unwrap(),
        PeerMessage::SharesRequest
    );
    let sharer_shares = PeerMessage::SharesResponse {
        dirs: vec![SharedDirEntry {
            dir_name: "@@music\\Bauhaus".to_string(),
            files: vec![SharedFileEntry {
                // `ext` empty like modern clients: must still be detected as audio.
                filename: "@@music\\Bauhaus\\01.flac".to_string(),
                size: 1000,
                ext: String::new(),
                attrs: vec![],
            }],
        }],
        private_dirs: vec![],
    };
    write_frame(&mut sharer, &encode_peer_message(&sharer_shares).unwrap())
        .await
        .unwrap();
    match decode_peer_message(&read_frame(&mut sharer).await.unwrap().unwrap()).unwrap() {
        PeerMessage::SharesResponse { dirs, .. } => {
            assert_eq!(dirs.len(), 1);
            assert_eq!(dirs[0].files[0].filename, virtual_path);
        }
        other => panic!("expected our SharesResponse for sharer, got {other:?}"),
    }
    assert_eq!(
        anti_leecher.decision("sharer_user"),
        ShareAccessDecision::Allow
    );

    write_frame(
        &mut sharer,
        &encode_peer_message(&PeerMessage::QueueUpload {
            filename: virtual_path.clone(),
        })
        .unwrap(),
    )
    .await
    .unwrap();
    match decode_peer_message(&read_frame(&mut sharer).await.unwrap().unwrap()).unwrap() {
        PeerMessage::PlaceInQueueResponse { place, .. } => assert_eq!(place, 1),
        other => panic!("expected PlaceInQueueResponse for sharer, got {other:?}"),
    }

    // --- Allowlisted peer: gets shares straight away, without being probed ---
    let mut friend = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    write_frame(
        &mut friend,
        &encode_peer_init(&PeerInitMessage::PeerInit {
            username: "Friend".to_string(),
            conn_type: PeerConnType::Peer,
            token: 0,
        }),
    )
    .await
    .unwrap();
    write_frame(
        &mut friend,
        &encode_peer_message(&PeerMessage::SharesRequest).unwrap(),
    )
    .await
    .unwrap();
    match decode_peer_message(&read_frame(&mut friend).await.unwrap().unwrap()).unwrap() {
        PeerMessage::SharesResponse { dirs, .. } => assert_eq!(dirs.len(), 1),
        other => panic!("expected direct SharesResponse for allowlisted peer, got {other:?}"),
    }

    // --- Search evidence: a peer returning audio search results is trusted ---
    let mut searcher = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    write_frame(
        &mut searcher,
        &encode_peer_init(&PeerInitMessage::PeerInit {
            username: "search_sharer".to_string(),
            conn_type: PeerConnType::Peer,
            token: 0,
        }),
    )
    .await
    .unwrap();
    let search_response = PeerMessage::FileSearchResponse {
        username: "search_sharer".to_string(),
        token: 1,
        files: vec![SharedFileEntry {
            filename: "@@music\\Bauhaus\\01.flac".to_string(),
            size: 1000,
            ext: String::new(),
            attrs: vec![],
        }],
        free_slots: true,
        avg_speed: 500_000,
        queue_length: 0,
        locked_files: vec![],
    };
    write_frame(
        &mut searcher,
        &encode_peer_message(&search_response).unwrap(),
    )
    .await
    .unwrap();
    // Give the handler a moment to ingest the search response.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        anti_leecher.decision("search_sharer"),
        ShareAccessDecision::Allow
    );
    write_frame(
        &mut searcher,
        &encode_peer_message(&PeerMessage::SharesRequest).unwrap(),
    )
    .await
    .unwrap();
    match decode_peer_message(&read_frame(&mut searcher).await.unwrap().unwrap()).unwrap() {
        PeerMessage::SharesResponse { dirs, .. } => assert_eq!(dirs.len(), 1),
        other => panic!("expected SharesResponse for search sharer, got {other:?}"),
    }

    cancel.cancel();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_connect_restores_persisted_settings_and_shares() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Bauhaus");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::write(album_dir.join("01 - Bela.flac"), &flac_bytes).unwrap();
    let share_path = dir.path().to_string_lossy().to_string();

    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let (handshake_tx, mut handshake_rx) = tokio::sync::mpsc::channel::<ServerMessage>(16);
    let server_task = tokio::spawn(async move {
        let (mut sock, _) = server_listener.accept().await.unwrap();
        assert!(matches!(
            decode_server_message(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap(),
            ServerMessage::Login { .. }
        ));
        write_frame(
            &mut sock,
            &encode_server_message(&ServerMessage::LoginResponse {
                success: true,
                greeting: "ok".to_string(),
                ip: [127, 0, 0, 1],
                checksum: String::new(),
                is_supporter: false,
                detail: None,
            }),
        )
        .await
        .unwrap();
        while let Ok(Some(frame)) = read_frame(&mut sock).await {
            if let Ok(message) = decode_server_message(&frame)
                && matches!(
                    message,
                    ServerMessage::HaveNoParent { .. }
                        | ServerMessage::AcceptChildren { .. }
                        | ServerMessage::SetStatus { .. }
                        | ServerMessage::SharedFoldersFiles { .. }
                )
            {
                let _ = handshake_tx.send(message).await;
            }
        }
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    db.set_app_setting("soulseek_shared_dirs", &share_path)
        .await
        .unwrap();
    db.set_app_setting("soulseek_away", "1").await.unwrap();
    db.set_app_setting(
        "soulseek_antileecher",
        r#"{"enabled":true,"min_shared_files":7,"min_shared_folders":1,"min_shared_bytes":0,"cache_ttl_secs":60,"verify_timeout_secs":6,"allowlist":["Friend"],"blocklist":["Enemy"]}"#,
    )
    .await
    .unwrap();

    let bus = EventBus::new(64);
    let config = SoulseekClientConfig {
        reconnect: None,
        staging_root: TempDir::new().unwrap().path().to_path_buf(),
        max_retries: 0,
        peer_address_timeout: Duration::from_secs(2),
        peer_request_timeout: Duration::from_secs(5),
        direct_peer_timeout: Duration::from_secs(2),
        anti_leecher: AntiLeecherConfig {
            enabled: false,
            ..AntiLeecherConfig::default()
        },
        ..SoulseekClientConfig::default()
    };
    let client = NativeSoulseekClient::with_config(db.clone(), bus, config);
    let cancel = CancellationToken::new();
    client
        .connect(
            SoulseekCredentials {
                server_addr: server_addr.to_string(),
                username: "local_user".to_string(),
                password: "pw".to_string(),
                listen_port: 0,
            },
            cancel.clone(),
        )
        .await
        .unwrap();

    let mut seen = Vec::new();
    let mut saw_shared = false;
    while !saw_shared {
        let message = tokio::time::timeout(Duration::from_secs(5), handshake_rx.recv())
            .await
            .expect("timed out waiting for handshake messages")
            .expect("handshake channel closed");
        saw_shared = matches!(message, ServerMessage::SharedFoldersFiles { .. });
        seen.push(message);
    }
    assert!(
        seen.iter()
            .any(|message| matches!(message, ServerMessage::HaveNoParent { flag: true }))
    );
    assert!(
        seen.iter()
            .any(|message| matches!(message, ServerMessage::AcceptChildren { accept: true }))
    );
    assert!(seen.iter().any(|message| matches!(
        message,
        ServerMessage::SetStatus { status } if *status == USER_STATUS_AWAY
    )));
    assert!(seen.iter().any(|message| matches!(
        message,
        ServerMessage::SharedFoldersFiles { dirs, files } if *files == 1 && *dirs >= 1
    )));

    let status = client.anti_leecher_status();
    assert!(status.settings.enabled);
    assert_eq!(status.settings.min_shared_files, 7);
    assert_eq!(status.settings.allowlist, vec!["friend".to_string()]);
    assert_eq!(status.settings.blocklist, vec!["enemy".to_string()]);
    assert!(client.is_away().await.unwrap());
    assert_eq!(
        client.persisted_shared_dirs().await.unwrap(),
        vec![dir.path().to_path_buf()]
    );
    {
        let index = client.peer_manager().shared_index();
        let guard = index.read().await;
        assert_eq!(guard.search_local("bela", 5).len(), 1);
    }

    let updated = client
        .update_anti_leecher(AntiLeecherSettings {
            enabled: false,
            ..status.settings
        })
        .await
        .unwrap();
    assert!(!updated.settings.enabled);
    let stored = db
        .get_app_setting("soulseek_antileecher")
        .await
        .unwrap()
        .unwrap();
    assert!(stored.contains("\"enabled\":false"));

    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}
