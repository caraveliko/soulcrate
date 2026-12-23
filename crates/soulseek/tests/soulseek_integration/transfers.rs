use pretty_assertions::assert_eq;
use soulcrate_core::{
    AppEvent, DownloadStatus, EventBus, LibraryRepository, SoulseekClient, SoulseekCredentials,
    UploadStatus,
};
use soulcrate_db::SharedFileAudioMeta;
use soulcrate_db::SqliteDb;
use soulcrate_soulseek::{
    ATTR_BIT_DEPTH, ATTR_BITRATE, ATTR_DURATION, ATTR_SAMPLE_RATE, AntiLeecherConfig,
    BackoffPolicy, NativeSoulseekClient, PeerConnType, PeerInitMessage, PeerManager, PeerMessage,
    SearchAggregator, ServerMessage, SharedDirEntry, SharedFileAttr, SharedFileEntry, SharedIndex,
    SoulseekClientConfig, TRANSFER_DIRECTION_UPLOAD, TransferScheduler, TransferSchedulerConfig,
    decode_peer_init, decode_peer_message, decode_server_message, download_from_peer_addr,
    encode_peer_init, encode_peer_message, encode_server_message, read_frame,
    scan_shared_directories, write_frame,
};
use std::collections::HashMap;
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::helpers::*;

#[tokio::test]
async fn test_tcp_login_search_and_clean_cancellation() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server_task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let frame1 = read_frame(&mut socket).await.unwrap().unwrap();
        let msg1 = decode_server_message(&frame1).unwrap();
        assert!(matches!(msg1, ServerMessage::Login { .. }));

        let ack = ServerMessage::LoginResponse {
            success: true,
            greeting: "Welcome to SoulCrate Mock".to_string(),
            ip: [127, 0, 0, 1],
            checksum: "0123456789abcdef0123456789abcdef".to_string(),
            is_supporter: false,
            detail: None,
        };
        write_frame(&mut socket, &encode_server_message(&ack))
            .await
            .unwrap();

        loop {
            let frame = read_frame(&mut socket).await.unwrap().unwrap();
            match decode_server_message(&frame).unwrap() {
                ServerMessage::FileSearch { query, .. } => {
                    assert_eq!(query, "portishead flac");
                    break;
                }
                ServerMessage::SetWaitPort { .. }
                | ServerMessage::HaveNoParent { .. }
                | ServerMessage::AcceptChildren { .. }
                | ServerMessage::SetStatus { .. }
                | ServerMessage::SharedFoldersFiles { .. }
                | ServerMessage::Ping => {}
                other => panic!("expected FileSearch, got {other:?}"),
            }
        }
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let mut rx = bus.subscribe();
    let client = NativeSoulseekClient::new(db, bus);
    let cancel = CancellationToken::new();

    client
        .connect(
            SoulseekCredentials {
                server_addr: addr.to_string(),
                username: "tester".to_string(),
                password: "pw".to_string(),
                listen_port: 2234,
            },
            cancel.clone(),
        )
        .await
        .unwrap();

    let _search_id = client.search("portishead flac").await.unwrap();
    server_task.await.unwrap();

    cancel.cancel();
    tokio::time::sleep(Duration::from_millis(50)).await;
    client.disconnect().await.unwrap();

    let mut saw_connected = false;
    let mut saw_disconnected = false;
    while let Ok(ev) = rx.try_recv() {
        if let AppEvent::SoulseekConnectionChanged { connected, .. } = ev {
            if connected {
                saw_connected = true;
            } else {
                saw_disconnected = true;
            }
        }
    }
    assert!(saw_connected);
    assert!(saw_disconnected);
}

#[tokio::test]
async fn test_resumable_peer_download_with_part_file_and_offset() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let total_len = flac_bytes.len() as u64;
    let initial_offset: usize = 4096;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_addr = listener.local_addr().unwrap();

    let server_bytes = flac_bytes.clone();
    let peer_task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        // FileTransferInit: the uploader sends the 4-byte token first...
        socket.write_all(&42u32.to_le_bytes()).await.unwrap();
        // ...and the downloader replies with the 8-byte LE resume offset.
        let mut offset_buf = [0u8; 8];
        socket.read_exact(&mut offset_buf).await.unwrap();
        let offset = usize::try_from(u64::from_le_bytes(offset_buf)).unwrap();
        assert_eq!(offset, initial_offset);
        socket.write_all(&server_bytes[offset..]).await.unwrap();
        socket.shutdown().await.unwrap();
    });

    let dir = TempDir::new().unwrap();
    let dst_path = dir.path().join("01 - Track.flac");
    let part_path = dir.path().join("01 - Track.flac.soulcrate.part");
    std::fs::write(&part_path, &flac_bytes[..initial_offset]).unwrap();

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let dl_id = Uuid::new_v4();

    download_from_peer_addr(
        dl_id,
        Some("batch-p2p".to_string()),
        "peer_user",
        "@@music\\01.flac",
        peer_addr,
        42,
        total_len,
        &dst_path,
        &db,
        &bus,
        CancellationToken::new(),
    )
    .await
    .unwrap();

    peer_task.await.unwrap();

    assert!(dst_path.exists());
    assert!(!part_path.exists());
    assert_eq!(std::fs::read(&dst_path).unwrap(), flac_bytes);

    let record = db.get_download(dl_id).await.unwrap().unwrap();
    assert_eq!(record.status, DownloadStatus::Staging);
    assert_eq!(record.downloaded_bytes, i64::try_from(total_len).unwrap());
}

#[test]
fn test_shared_library_index_scans_audio_files() {
    let dir = TempDir::new().unwrap();
    std::fs::copy(
        fixtures_dir().join("sample.flac"),
        dir.path().join("a.flac"),
    )
    .unwrap();
    std::fs::copy(fixtures_dir().join("sample.mp3"), dir.path().join("b.mp3")).unwrap();
    std::fs::write(dir.path().join("readme.txt"), b"ignore me").unwrap();

    let (dirs, files) = scan_shared_directories(&[dir.path().to_path_buf()]);
    assert_eq!(dirs, 1);
    assert_eq!(files, 2);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_shared_index_precompressed_shares_and_upload_queue() {
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Gothic Rock").join("Bauhaus");
    let ignored_dir = dir.path().join(".albumart");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::create_dir_all(&ignored_dir).unwrap();

    std::fs::copy(
        fixtures_dir().join("sample.flac"),
        album_dir.join("01 - Bela.flac"),
    )
    .unwrap();
    std::fs::copy(
        fixtures_dir().join("sample.mp3"),
        ignored_dir.join("ignored.mp3"),
    )
    .unwrap();

    let mut idx = SharedIndex::new();
    let (dirs, files) = idx.rebuild(&[dir.path().to_path_buf()]).unwrap();
    assert_eq!(dirs, 1);
    assert_eq!(files, 1);
    assert_ne!(idx.cached_shares_frame(), &[] as &[u8]);

    let local_hits = idx.search_local("bauhaus bela", 10);
    assert_eq!(local_hits.len(), 1);
    let virtual_path = local_hits[0].filename.clone();

    // Wire into PeerManager listener and test live TCP SharesRequest, QueueUpload, PlaceInQueueRequest
    let bus = EventBus::new(16);
    let agg = std::sync::Arc::new(tokio::sync::Mutex::new(SearchAggregator::new()));
    let pm = PeerManager::new(bus, agg);
    *pm.shared_index().write().await = idx;

    let cancel = CancellationToken::new();
    let port = pm
        .start_listener("127.0.0.1:0".parse().unwrap(), cancel.child_token())
        .await
        .unwrap();

    let mut peer_sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    write_frame(
        &mut peer_sock,
        &encode_peer_init(&PeerInitMessage::PeerInit {
            username: "leecher".to_string(),
            conn_type: PeerConnType::Peer,
            token: 1,
        }),
    )
    .await
    .unwrap();

    // 1. SharesRequest -> pre-compressed SharesResponse
    write_frame(
        &mut peer_sock,
        &encode_peer_message(&PeerMessage::SharesRequest).unwrap(),
    )
    .await
    .unwrap();
    let f1 = read_frame(&mut peer_sock).await.unwrap().unwrap();
    match decode_peer_message(&f1).unwrap() {
        PeerMessage::SharesResponse { dirs, .. } => {
            assert_eq!(dirs.len(), 1);
            assert_eq!(dirs[0].files[0].filename, virtual_path);
        }
        other => panic!("expected SharesResponse, got {other:?}"),
    }

    // 2. QueueUpload valid -> PlaceInQueueResponse(place=1)
    write_frame(
        &mut peer_sock,
        &encode_peer_message(&PeerMessage::QueueUpload {
            filename: virtual_path.clone(),
        })
        .unwrap(),
    )
    .await
    .unwrap();
    let f2 = read_frame(&mut peer_sock).await.unwrap().unwrap();
    assert_eq!(
        decode_peer_message(&f2).unwrap(),
        PeerMessage::PlaceInQueueResponse {
            filename: virtual_path.clone(),
            place: 1
        }
    );

    // 3. PlaceInQueueRequest -> PlaceInQueueResponse(place=1)
    write_frame(
        &mut peer_sock,
        &encode_peer_message(&PeerMessage::PlaceInQueueRequest {
            filename: virtual_path,
        })
        .unwrap(),
    )
    .await
    .unwrap();
    let f3 = read_frame(&mut peer_sock).await.unwrap().unwrap();
    assert!(matches!(
        decode_peer_message(&f3).unwrap(),
        PeerMessage::PlaceInQueueResponse { place: 1, .. }
    ));

    // 4. QueueUpload unshared -> UploadDenied
    write_frame(
        &mut peer_sock,
        &encode_peer_message(&PeerMessage::QueueUpload {
            filename: "@@fake\\nope.flac".to_string(),
        })
        .unwrap(),
    )
    .await
    .unwrap();
    let f4 = read_frame(&mut peer_sock).await.unwrap().unwrap();
    assert!(matches!(
        decode_peer_message(&f4).unwrap(),
        PeerMessage::UploadDenied { .. }
    ));

    cancel.cancel();
}

#[tokio::test]
async fn test_transfer_scheduler_retry_resume_and_bandwidth_cap() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let total_len = flac_bytes.len() as u64;
    let split_at = flac_bytes.len() / 2;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_addr = listener.local_addr().unwrap();

    let server_bytes = flac_bytes.clone();
    let peer_task = tokio::spawn(async move {
        // Attempt 1: send first half and drop early
        let (mut s1, _) = listener.accept().await.unwrap();
        s1.write_all(&77u32.to_le_bytes()).await.unwrap();
        let mut off1 = [0u8; 8];
        s1.read_exact(&mut off1).await.unwrap();
        assert_eq!(u64::from_le_bytes(off1), 0);
        s1.write_all(&server_bytes[..split_at]).await.unwrap();
        s1.shutdown().await.unwrap();
        drop(s1);

        // Attempt 2: expect resume offset == split_at and send remainder
        let (mut s2, _) = listener.accept().await.unwrap();
        s2.write_all(&77u32.to_le_bytes()).await.unwrap();
        let mut off2 = [0u8; 8];
        s2.read_exact(&mut off2).await.unwrap();
        let offset = usize::try_from(u64::from_le_bytes(off2)).unwrap();
        assert_eq!(offset, split_at);
        s2.write_all(&server_bytes[offset..]).await.unwrap();
        s2.shutdown().await.unwrap();
    });

    let staging = TempDir::new().unwrap();
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let scheduler = TransferScheduler::new(
        TransferSchedulerConfig {
            max_concurrent_downloads: 2,
            max_per_peer: 1,
            max_download_bps: Some(512 * 1024),
            max_retries: 3,
            staging_root: staging.path().to_path_buf(),
        },
        db.clone(),
        bus,
    );

    let dl_id = Uuid::new_v4();
    let dst = scheduler
        .schedule_download(
            dl_id,
            Some("batch-sched".to_string()),
            "flaky_peer",
            "@@music\\Bauhaus\\01 - Bela.flac",
            peer_addr,
            77,
            total_len,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    peer_task.await.unwrap();

    assert_eq!(dst, staging.path().join("Bauhaus").join("01 - Bela.flac"));
    assert_eq!(std::fs::read(&dst).unwrap(), flac_bytes);

    let rec = db.get_download(dl_id).await.unwrap().unwrap();
    assert_eq!(rec.status, DownloadStatus::Staging);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_browse_user_fetches_shares_over_direct_peer_connection() {
    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let peer_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_port = peer_listener.local_addr().unwrap().port();

    let server_task = tokio::spawn(async move {
        let (mut sock, _) = server_listener.accept().await.unwrap();
        let login = decode_server_message(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(login, ServerMessage::Login { .. }));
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
            if let Ok(ServerMessage::GetPeerAddress { username }) = decode_server_message(&frame)
                && username == "peer_b"
            {
                write_frame(
                    &mut sock,
                    &encode_server_message(&ServerMessage::GetPeerAddressResponse {
                        username: "peer_b".to_string(),
                        ip: [127, 0, 0, 1],
                        port: u32::from(peer_port),
                        obfuscated_port: None,
                    }),
                )
                .await
                .unwrap();
            }
        }
    });

    let peer_task = tokio::spawn(async move {
        let (mut sock, _) = peer_listener.accept().await.unwrap();
        let init = decode_peer_init(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
        match init {
            PeerInitMessage::PeerInit {
                username,
                conn_type,
                token,
            } => {
                assert_eq!(username, "local_user");
                assert_eq!(conn_type, PeerConnType::Peer);
                assert_eq!(token, 0);
            }
            other @ PeerInitMessage::PierceFirewall { .. } => {
                panic!("expected PeerInit, got {other:?}")
            }
        }
        let request = decode_peer_message(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
        assert_eq!(request, PeerMessage::SharesRequest);
        let response = PeerMessage::SharesResponse {
            dirs: vec![SharedDirEntry {
                dir_name: "@@music\\Bauhaus".to_string(),
                files: vec![SharedFileEntry {
                    filename: "@@music\\Bauhaus\\01 - Bela.flac".to_string(),
                    size: 20_000_000,
                    ext: "flac".to_string(),
                    attrs: vec![SharedFileAttr {
                        code: ATTR_BITRATE,
                        value: 950,
                    }],
                }],
            }],
            private_dirs: vec![],
        };
        write_frame(&mut sock, &encode_peer_message(&response).unwrap())
            .await
            .unwrap();
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let client = NativeSoulseekClient::new(db, bus);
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

    let tree = client.browse_user("peer_b").await.unwrap();
    assert_eq!(tree.username, "peer_b");
    assert_eq!(tree.files.len(), 1);
    assert_eq!(tree.files[0].path, "@@music\\Bauhaus\\01 - Bela.flac");
    assert_eq!(tree.files[0].bitrate_kbps, Some(950));

    cancel.cancel();
    server_task.abort();
    peer_task.await.unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_enqueue_download_negotiates_and_streams_file_end_to_end() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let expected_bytes = flac_bytes.clone();
    let total_len = flac_bytes.len() as u64;

    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let peer_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_addr = peer_listener.local_addr().unwrap();

    let (port_tx, port_rx) = tokio::sync::oneshot::channel::<u16>();

    let server_task = tokio::spawn(async move {
        let (mut sock, _) = server_listener.accept().await.unwrap();
        let login = decode_server_message(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(login, ServerMessage::Login { .. }));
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

        let mut port_tx = Some(port_tx);
        while let Ok(Some(frame)) = read_frame(&mut sock).await {
            match decode_server_message(&frame) {
                Ok(ServerMessage::SetWaitPort { port }) => {
                    if let Some(tx) = port_tx.take() {
                        let _ = tx.send(u16::try_from(port).unwrap());
                    }
                }
                Ok(ServerMessage::GetPeerAddress { username }) if username == "peer_b" => {
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::GetPeerAddressResponse {
                            username: "peer_b".to_string(),
                            ip: [127, 0, 0, 1],
                            port: u32::from(peer_addr.port()),
                            obfuscated_port: None,
                        }),
                    )
                    .await
                    .unwrap();
                }
                _ => {}
            }
        }
    });

    let peer_task = tokio::spawn(async move {
        let remote_path = "@@music\\Album\\01 - Bela.flac".to_string();
        let (mut p_sock, _) = peer_listener.accept().await.unwrap();
        let init = decode_peer_init(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(
            init,
            PeerInitMessage::PeerInit {
                conn_type: PeerConnType::Peer,
                token: 0,
                ..
            }
        ));

        let queue = decode_peer_message(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
        assert_eq!(
            queue,
            PeerMessage::QueueUpload {
                filename: remote_path.clone()
            }
        );

        write_frame(
            &mut p_sock,
            &encode_peer_message(&PeerMessage::PlaceInQueueResponse {
                filename: remote_path.clone(),
                place: 1,
            })
            .unwrap(),
        )
        .await
        .unwrap();

        let token = 4242u32;
        write_frame(
            &mut p_sock,
            &encode_peer_message(&PeerMessage::TransferRequest {
                direction: TRANSFER_DIRECTION_UPLOAD,
                token,
                filename: remote_path,
                size: total_len,
            })
            .unwrap(),
        )
        .await
        .unwrap();

        let response =
            decode_peer_message(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
        match response {
            PeerMessage::TransferResponse {
                token: got,
                allowed,
                ..
            } => {
                assert_eq!(got, token);
                assert!(allowed);
            }
            other => panic!("expected TransferResponse, got {other:?}"),
        }

        // Uploader opens the F connection to the downloader's listen port.
        let client_port = port_rx.await.unwrap();
        let mut f_sock = tokio::net::TcpStream::connect(("127.0.0.1", client_port))
            .await
            .unwrap();
        write_frame(
            &mut f_sock,
            &encode_peer_init(&PeerInitMessage::PeerInit {
                username: "peer_b".to_string(),
                conn_type: PeerConnType::File,
                token: 0,
            }),
        )
        .await
        .unwrap();
        // FileTransferInit (token) followed by the downloader's FileOffset.
        f_sock.write_all(&token.to_le_bytes()).await.unwrap();
        let mut offset_buf = [0u8; 8];
        f_sock.read_exact(&mut offset_buf).await.unwrap();
        assert_eq!(u64::from_le_bytes(offset_buf), 0);
        f_sock.write_all(&flac_bytes).await.unwrap();
        f_sock.shutdown().await.unwrap();
    });
    let staging = TempDir::new().unwrap();
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let config = SoulseekClientConfig {
        reconnect: None,
        staging_root: staging.path().to_path_buf(),
        max_retries: 0,
        peer_address_timeout: Duration::from_secs(2),
        download_queue_timeout: Duration::from_secs(5),
        file_connect_timeout: Duration::from_secs(5),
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

    let dl_id = client
        .enqueue_download(
            "peer_b",
            "@@music\\Album\\01 - Bela.flac",
            Some("batch-e2e".to_string()),
        )
        .await
        .unwrap();

    let mut status = DownloadStatus::Queued;
    for _ in 0..200 {
        if let Some(record) = db.get_download(dl_id).await.unwrap() {
            status = record.status;
            if matches!(
                status,
                DownloadStatus::Staging | DownloadStatus::Failed | DownloadStatus::Cancelled
            ) {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(status, DownloadStatus::Staging, "download did not complete");

    let staged = staging.path().join("Album").join("01 - Bela.flac");
    assert_eq!(std::fs::read(&staged).unwrap(), expected_bytes);
    let record = db.get_download(dl_id).await.unwrap().unwrap();
    assert_eq!(record.downloaded_bytes, i64::try_from(total_len).unwrap());

    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
    peer_task.await.unwrap();
}

#[tokio::test]
async fn test_client_reconnects_after_server_drop() {
    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();

    let server_task = tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut sock, _)) = server_listener.accept().await else {
                return;
            };
            let login =
                decode_server_message(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
            assert!(matches!(login, ServerMessage::Login { .. }));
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
            // Simulate a server-side drop shortly after login.
            tokio::time::sleep(Duration::from_millis(80)).await;
            drop(sock);
        }
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let mut rx = bus.subscribe();
    let config = SoulseekClientConfig {
        reconnect: Some(BackoffPolicy::new(
            Duration::from_millis(40),
            Duration::from_millis(200),
        )),
        keepalive_interval: Duration::from_secs(5),
        ..SoulseekClientConfig::default()
    };
    let client = NativeSoulseekClient::with_config(db, bus, config);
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

    let mut connected_events = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while connected_events < 2 {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Ok(AppEvent::SoulseekConnectionChanged {
                connected: true, ..
            })) => {
                connected_events += 1;
            }
            Ok(Ok(_)) => {}
            _ => break,
        }
    }
    assert_eq!(connected_events, 2, "expected automatic reconnection");
    assert!(client.is_connected().await);

    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_upload_server_serves_shared_file_to_peer() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let expected_bytes = flac_bytes.clone();
    let total_len = flac_bytes.len() as u64;

    // Local share.
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Bauhaus");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::write(album_dir.join("01 - Bela.flac"), &flac_bytes).unwrap();
    let mut idx = SharedIndex::new();
    idx.rebuild(&[dir.path().to_path_buf()]).unwrap();
    let virtual_path = idx.search_local("bela", 5)[0].filename.clone();

    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let f_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let f_port = f_listener.local_addr().unwrap().port();

    let (client_port_tx, client_port_rx) = tokio::sync::oneshot::channel::<u16>();
    let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();
    let (speed_tx, mut speed_rx) = tokio::sync::mpsc::channel::<u32>(4);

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
        let mut client_port_tx = Some(client_port_tx);
        while let Ok(Some(frame)) = read_frame(&mut sock).await {
            match decode_server_message(&frame) {
                Ok(ServerMessage::SetWaitPort { port }) => {
                    if let Some(tx) = client_port_tx.take() {
                        let _ = tx.send(u16::try_from(port).unwrap());
                    }
                }
                Ok(ServerMessage::GetPeerAddress { username }) if username == "downloader" => {
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::GetPeerAddressResponse {
                            username: "downloader".to_string(),
                            ip: [127, 0, 0, 1],
                            port: u32::from(f_port),
                            obfuscated_port: None,
                        }),
                    )
                    .await
                    .unwrap();
                }
                Ok(ServerMessage::SendUploadSpeed { speed }) => {
                    let _ = speed_tx.send(speed).await;
                }
                _ => {}
            }
        }
    });

    let downloader_task = tokio::spawn(async move {
        let client_port = client_port_rx.await.unwrap();
        go_rx.await.unwrap();
        let mut p_sock = tokio::net::TcpStream::connect(("127.0.0.1", client_port))
            .await
            .unwrap();
        write_frame(
            &mut p_sock,
            &encode_peer_init(&PeerInitMessage::PeerInit {
                username: "downloader".to_string(),
                conn_type: PeerConnType::Peer,
                token: 0,
            }),
        )
        .await
        .unwrap();
        write_frame(
            &mut p_sock,
            &encode_peer_message(&PeerMessage::QueueUpload {
                filename: virtual_path.clone(),
            })
            .unwrap(),
        )
        .await
        .unwrap();

        let queued = decode_peer_message(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(
            queued,
            PeerMessage::PlaceInQueueResponse { place: 1, .. }
        ));

        let offer = decode_peer_message(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
        let token = match offer {
            PeerMessage::TransferRequest {
                direction,
                token,
                filename,
                size,
            } => {
                assert_eq!(direction, TRANSFER_DIRECTION_UPLOAD);
                assert_eq!(filename, virtual_path);
                assert_eq!(size, total_len);
                token
            }
            other => panic!("expected TransferRequest, got {other:?}"),
        };
        write_frame(
            &mut p_sock,
            &encode_peer_message(&PeerMessage::TransferResponse {
                token,
                allowed: true,
                size: None,
                reason: None,
            })
            .unwrap(),
        )
        .await
        .unwrap();

        let (mut f_sock, _) = f_listener.accept().await.unwrap();
        let init = decode_peer_init(&read_frame(&mut f_sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(
            init,
            PeerInitMessage::PeerInit {
                conn_type: PeerConnType::File,
                token: 0,
                ..
            }
        ));
        // FileTransferInit (token) from the uploader; reply with FileOffset 0.
        let mut token_buf = [0u8; 4];
        f_sock.read_exact(&mut token_buf).await.unwrap();
        assert_eq!(u32::from_le_bytes(token_buf), token);
        f_sock.write_all(&0u64.to_le_bytes()).await.unwrap();
        let mut received = vec![0u8; usize::try_from(total_len).unwrap()];
        f_sock.read_exact(&mut received).await.unwrap();
        assert_eq!(received, expected_bytes);
        // The downloader closes the F connection to signal completion.
        f_sock.shutdown().await.unwrap();
    });

    let staging = TempDir::new().unwrap();
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let mut events = bus.subscribe();
    let config = SoulseekClientConfig {
        reconnect: None,
        staging_root: staging.path().to_path_buf(),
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
    let client = NativeSoulseekClient::with_config(db, bus, config);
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
    let shared_files = client
        .update_shared_index(&[dir.path().to_path_buf()])
        .await
        .unwrap();
    assert_eq!(shared_files, 1);
    go_tx.send(()).unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut completed = false;
    while !completed {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(AppEvent::SoulseekUploadStateChanged { status, .. }))
                if status == "completed" =>
            {
                completed = true;
            }
            _ => {}
        }
    }
    assert!(completed, "expected upload completed event");
    let reported_speed = tokio::time::timeout(Duration::from_secs(5), speed_rx.recv())
        .await
        .expect("timed out waiting for SendUploadSpeed")
        .expect("SendUploadSpeed channel closed");
    assert!(
        reported_speed > 0,
        "expected non-zero upload speed, got {reported_speed}"
    );

    downloader_task.await.unwrap();
    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_upload_history_cancellation_and_runtime_limit() {
    let total_len = 1024 * 1024usize; // 1 MiB synthetic audio file
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("BigAlbum");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::write(album_dir.join("01 - Big.flac"), vec![0u8; total_len]).unwrap();
    let mut idx = SharedIndex::new();
    idx.rebuild(&[dir.path().to_path_buf()]).unwrap();
    let virtual_path = idx.search_local("big", 5)[0].filename.clone();
    let downloader_path = virtual_path.clone();

    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let f_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let f_port = f_listener.local_addr().unwrap().port();
    let (client_port_tx, client_port_rx) = tokio::sync::oneshot::channel::<u16>();
    let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();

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
        let mut client_port_tx = Some(client_port_tx);
        while let Ok(Some(frame)) = read_frame(&mut sock).await {
            match decode_server_message(&frame) {
                Ok(ServerMessage::SetWaitPort { port }) => {
                    if let Some(tx) = client_port_tx.take() {
                        let _ = tx.send(u16::try_from(port).unwrap());
                    }
                }
                Ok(ServerMessage::GetPeerAddress { username }) if username == "downloader" => {
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::GetPeerAddressResponse {
                            username: "downloader".to_string(),
                            ip: [127, 0, 0, 1],
                            port: u32::from(f_port),
                            obfuscated_port: None,
                        }),
                    )
                    .await
                    .unwrap();
                }
                _ => {}
            }
        }
    });

    let downloader_task = tokio::spawn(async move {
        let client_port = client_port_rx.await.unwrap();
        go_rx.await.unwrap();
        let mut p_sock = tokio::net::TcpStream::connect(("127.0.0.1", client_port))
            .await
            .unwrap();
        write_frame(
            &mut p_sock,
            &encode_peer_init(&PeerInitMessage::PeerInit {
                username: "downloader".to_string(),
                conn_type: PeerConnType::Peer,
                token: 0,
            }),
        )
        .await
        .unwrap();
        write_frame(
            &mut p_sock,
            &encode_peer_message(&PeerMessage::QueueUpload {
                filename: downloader_path.clone(),
            })
            .unwrap(),
        )
        .await
        .unwrap();
        let queued = decode_peer_message(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(queued, PeerMessage::PlaceInQueueResponse { .. }));
        let offer = decode_peer_message(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
        let token = match offer {
            PeerMessage::TransferRequest { token, .. } => token,
            other => panic!("expected TransferRequest, got {other:?}"),
        };
        write_frame(
            &mut p_sock,
            &encode_peer_message(&PeerMessage::TransferResponse {
                token,
                allowed: true,
                size: None,
                reason: None,
            })
            .unwrap(),
        )
        .await
        .unwrap();
        let (mut f_sock, _) = f_listener.accept().await.unwrap();
        let _ = decode_peer_init(&read_frame(&mut f_sock).await.unwrap().unwrap()).unwrap();
        let mut token_buf = [0u8; 4];
        f_sock.read_exact(&mut token_buf).await.unwrap();
        assert_eq!(u32::from_le_bytes(token_buf), token);
        f_sock.write_all(&0u64.to_le_bytes()).await.unwrap();
        // Drain until the uploader closes the connection (cancellation).
        let mut buf = [0u8; 8192];
        let mut received = 0usize;
        loop {
            match tokio::time::timeout(Duration::from_secs(10), f_sock.read(&mut buf)).await {
                Ok(Ok(0) | Err(_)) | Err(_) => break,
                Ok(Ok(n)) => received += n,
            }
        }
        assert!(
            received > 0,
            "expected at least one chunk before cancellation"
        );
        assert!(
            received < total_len,
            "upload should be cancelled before completion"
        );
    });
    let staging = TempDir::new().unwrap();
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let mut events = bus.subscribe();
    let config = SoulseekClientConfig {
        reconnect: None,
        staging_root: staging.path().to_path_buf(),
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
    client.set_upload_limit_bps(Some(128 * 1024)).await.unwrap();
    assert_eq!(
        db.get_app_setting("soulseek_upload_limit_bps")
            .await
            .unwrap()
            .as_deref(),
        Some("131072")
    );
    assert_eq!(
        client
            .update_shared_index(&[dir.path().to_path_buf()])
            .await
            .unwrap(),
        1
    );
    go_tx.send(()).unwrap();

    // Wait until at least one chunk has been served, then cancel mid-transfer.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let mut streaming = false;
    while !streaming {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(AppEvent::SoulseekUploadProgress { uploaded_bytes, .. }))
                if uploaded_bytes > 0 =>
            {
                streaming = true;
            }
            Ok(Ok(_) | Err(_)) | Err(_) => {}
        }
    }
    assert!(streaming, "expected upload progress before cancellation");
    assert!(
        client
            .cancel_upload("downloader", &virtual_path)
            .await
            .unwrap()
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let mut cancelled = false;
    while !cancelled {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(AppEvent::SoulseekUploadStateChanged { status, .. }))
                if status == "cancelled" =>
            {
                cancelled = true;
            }
            Ok(Ok(_) | Err(_)) | Err(_) => {}
        }
    }
    assert!(cancelled, "expected upload cancelled event");
    downloader_task.await.unwrap();

    let uploads = client.list_uploads(10).await.unwrap();
    let record = uploads
        .iter()
        .find(|upload| upload.remote_path == virtual_path)
        .expect("persisted upload record");
    assert_eq!(record.username, "downloader");
    assert_eq!(record.status, UploadStatus::Cancelled);
    assert_eq!(record.total_bytes, total_len as u64);
    assert!(record.uploaded_bytes > 0);
    assert!(record.uploaded_bytes < record.total_bytes);

    client.set_upload_limit_bps(None).await.unwrap();
    assert_eq!(
        db.get_app_setting("soulseek_upload_limit_bps")
            .await
            .unwrap()
            .as_deref(),
        Some("0")
    );
    assert!(
        !client
            .cancel_upload("downloader", "does-not-exist")
            .await
            .unwrap()
    );
    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_disconnect_cancels_active_upload_and_clears_queue() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Bauhaus");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::write(album_dir.join("01 - Bela.flac"), &flac_bytes).unwrap();
    std::fs::write(album_dir.join("02 - Bela Dos.flac"), &flac_bytes).unwrap();
    let mut idx = SharedIndex::new();
    idx.rebuild(&[dir.path().to_path_buf()]).unwrap();
    let files = idx.search_local("bela", 5);
    assert_eq!(files.len(), 2);
    let path_one = files[0].filename.clone();
    let path_two = files[1].filename.clone();

    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let (client_port_tx, client_port_rx) = tokio::sync::oneshot::channel::<u16>();
    let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();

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
        let mut client_port_tx = Some(client_port_tx);
        while let Ok(Some(frame)) = read_frame(&mut sock).await {
            if let Ok(ServerMessage::SetWaitPort { port }) = decode_server_message(&frame)
                && let Some(tx) = client_port_tx.take()
            {
                let _ = tx.send(u16::try_from(port).unwrap());
            }
        }
    });

    let downloader_task = tokio::spawn(async move {
        let client_port = client_port_rx.await.unwrap();
        go_rx.await.unwrap();
        let mut p_sock = tokio::net::TcpStream::connect(("127.0.0.1", client_port))
            .await
            .unwrap();
        write_frame(
            &mut p_sock,
            &encode_peer_init(&PeerInitMessage::PeerInit {
                username: "downloader".to_string(),
                conn_type: PeerConnType::Peer,
                token: 0,
            }),
        )
        .await
        .unwrap();
        for path in [path_one, path_two] {
            write_frame(
                &mut p_sock,
                &encode_peer_message(&PeerMessage::QueueUpload { filename: path }).unwrap(),
            )
            .await
            .unwrap();
        }
        for _ in 0..2 {
            let queued =
                decode_peer_message(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
            assert!(matches!(queued, PeerMessage::PlaceInQueueResponse { .. }));
        }
        // The uploader offers the first transfer; we never answer it.
        let offer = decode_peer_message(&read_frame(&mut p_sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(offer, PeerMessage::TransferRequest { .. }));
    });
    let staging = TempDir::new().unwrap();
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let mut events = bus.subscribe();
    let config = SoulseekClientConfig {
        reconnect: None,
        staging_root: staging.path().to_path_buf(),
        max_retries: 0,
        peer_address_timeout: Duration::from_secs(2),
        peer_request_timeout: Duration::from_secs(10),
        direct_peer_timeout: Duration::from_secs(2),
        max_upload_slots: 1,
        anti_leecher: AntiLeecherConfig {
            enabled: false,
            ..AntiLeecherConfig::default()
        },
        ..SoulseekClientConfig::default()
    };
    let client = NativeSoulseekClient::with_config(db, bus, config);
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
    assert_eq!(
        client
            .update_shared_index(&[dir.path().to_path_buf()])
            .await
            .unwrap(),
        2
    );
    go_tx.send(()).unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let mut requesting = false;
    while !requesting {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(AppEvent::SoulseekUploadStateChanged { status, .. }))
                if status == "requesting" =>
            {
                requesting = true;
            }
            Ok(Ok(_) | Err(_)) | Err(_) => {}
        }
    }
    assert!(requesting, "expected upload to enter requesting state");
    assert_eq!(
        client.peer_manager().upload_queue().lock().await.len(),
        1,
        "second request should stay queued while the single slot is busy"
    );
    downloader_task.await.unwrap();

    client.disconnect().await.unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut cancelled = false;
    while !cancelled {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(AppEvent::SoulseekUploadStateChanged { status, .. }))
                if status == "cancelled" =>
            {
                cancelled = true;
            }
            Ok(Ok(_) | Err(_)) | Err(_) => {}
        }
    }
    assert!(cancelled, "disconnect should cancel the active upload");
    assert!(client.peer_manager().upload_queue().lock().await.is_empty());
    let uploads = client.list_uploads(10).await.unwrap();
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].status, UploadStatus::Cancelled);

    cancel.cancel();
    server_task.abort();
}

#[test]
fn test_shared_index_attributes_roundtrip() {
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Bauhaus");
    std::fs::create_dir_all(&album_dir).unwrap();
    let file_path = album_dir.join("01 - Bela.flac");
    std::fs::write(&file_path, b"not-really-flac").unwrap();
    let mut attrs = HashMap::new();
    attrs.insert(
        file_path.to_string_lossy().to_string(),
        SharedFileAudioMeta {
            bitrate_kbps: Some(1411),
            duration_secs: Some(321),
            sample_rate_hz: Some(44100),
            bit_depth: Some(24),
        },
    );
    let mut index = SharedIndex::new();
    let (dirs, files) = index
        .rebuild_with_attrs(&[dir.path().to_path_buf()], &attrs)
        .unwrap();
    assert_eq!((dirs, files), (1, 1));
    let matches = index.search_local("bela", 5);
    assert_eq!(matches.len(), 1);
    let entry = &matches[0];
    assert_eq!(entry.attr(ATTR_BITRATE), Some(1411));
    assert_eq!(entry.attr(ATTR_DURATION), Some(321));
    assert_eq!(entry.attr(ATTR_SAMPLE_RATE), Some(44100));
    assert_eq!(entry.attr(ATTR_BIT_DEPTH), Some(24));
    // The pre-compressed SharesResponse frame must preserve the attributes on the wire.
    let decoded = decode_peer_message(index.cached_shares_frame()).unwrap();
    match decoded {
        PeerMessage::SharesResponse { dirs, .. } => {
            let wire_entry = &dirs[0].files[0];
            assert_eq!(wire_entry.attr(ATTR_BITRATE), Some(1411));
            assert_eq!(wire_entry.attr(ATTR_DURATION), Some(321));
            assert_eq!(wire_entry.attr(ATTR_SAMPLE_RATE), Some(44100));
            assert_eq!(wire_entry.attr(ATTR_BIT_DEPTH), Some(24));
        }
        other => panic!("expected SharesResponse, got {other:?}"),
    }
}
