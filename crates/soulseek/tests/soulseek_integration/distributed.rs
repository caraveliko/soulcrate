use pretty_assertions::assert_eq;
use soulcrate_core::{AppEvent, EventBus, SoulseekClient, SoulseekCredentials};
use soulcrate_db::SqliteDb;
use soulcrate_soulseek::protocol::FrameReader;
use soulcrate_soulseek::{
    AntiLeecherConfig, DistributedMessage, NativeSoulseekClient, PeerConnType, PeerInitMessage,
    PeerMessage, PossibleParent, ServerMessage, SharedFileEntry, SoulseekClientConfig,
    decode_distributed_message, decode_peer_init, decode_peer_message, decode_server_message,
    encode_distributed_message, encode_peer_init, encode_peer_message, encode_server_message,
    read_frame, write_frame,
};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::helpers::*;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_peer_manager_pierce_firewall_search_and_dual_connect() {
    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();

    let peer_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_addr = peer_listener.local_addr().unwrap();

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let mut rx = bus.subscribe();
    let client = NativeSoulseekClient::new(db, bus);
    let cancel = CancellationToken::new();

    // Mock server: handles Login, SetWaitPort, FileSearch -> ConnectToPeerIncoming, and ConnectToPeer -> dial back
    let server_task = tokio::spawn(async move {
        let (mut srv_sock, _) = server_listener.accept().await.unwrap();
        let f1 = read_frame(&mut srv_sock).await.unwrap().unwrap();
        assert!(matches!(
            decode_server_message(&f1).unwrap(),
            ServerMessage::Login { .. }
        ));
        write_frame(
            &mut srv_sock,
            &encode_server_message(&ServerMessage::LoginResponse {
                success: true,
                greeting: "ok".to_string(),
                ip: [127, 0, 0, 1],
                checksum: "0123456789abcdef0123456789abcdef".to_string(),
                is_supporter: false,
                detail: None,
            }),
        )
        .await
        .unwrap();

        let mut client_listen_port = 0u16;
        let _search_token = loop {
            let frame = read_frame(&mut srv_sock).await.unwrap().unwrap();
            match decode_server_message(&frame).unwrap() {
                ServerMessage::SetWaitPort { port } => {
                    client_listen_port = u16::try_from(port).unwrap();
                }
                ServerMessage::FileSearch { token, .. } => break token,
                ServerMessage::HaveNoParent { .. }
                | ServerMessage::AcceptChildren { .. }
                | ServerMessage::SetStatus { .. }
                | ServerMessage::SharedFoldersFiles { .. }
                | ServerMessage::Ping => {}
                other => panic!("expected handshake or FileSearch, got {other:?}"),
            }
        };

        // Tell client to dial peer_listener for search results via ConnectToPeerIncoming
        let [a, b, c, d] = match peer_addr.ip() {
            std::net::IpAddr::V4(v4) => v4.octets(),
            std::net::IpAddr::V6(_) => unreachable!(),
        };
        write_frame(
            &mut srv_sock,
            &encode_server_message(&ServerMessage::ConnectToPeerIncoming {
                username: "remote_peer".to_string(),
                conn_type: "P".to_string(),
                ip: [a, b, c, d],
                port: u32::from(peer_addr.port()),
                token: 777,
                privileged: false,
            }),
        )
        .await
        .unwrap();

        // Also handle ConnectToPeer from client.peer_manager().connect_peer_dual()
        loop {
            let frame = read_frame(&mut srv_sock).await.unwrap().unwrap();
            if let ServerMessage::ConnectToPeer { token, .. } =
                decode_server_message(&frame).unwrap()
            {
                let mut dial_back =
                    tokio::net::TcpStream::connect(("127.0.0.1", client_listen_port))
                        .await
                        .unwrap();
                write_frame(
                    &mut dial_back,
                    &encode_peer_init(&PeerInitMessage::PierceFirewall { token }),
                )
                .await
                .unwrap();
                break;
            }
        }
    });

    // Mock peer: accepts PierceFirewall(777) and sends zlib FileSearchResponse
    let peer_task = tokio::spawn(async move {
        let (mut p_sock, _) = peer_listener.accept().await.unwrap();
        let init_frame = read_frame(&mut p_sock).await.unwrap().unwrap();
        assert_eq!(
            decode_peer_init(&init_frame).unwrap(),
            PeerInitMessage::PierceFirewall { token: 777 }
        );
        let resp = PeerMessage::FileSearchResponse {
            username: "remote_peer".to_string(),
            token: 1,
            files: vec![SharedFileEntry {
                filename: "@@flac\\Cure\\01 - Plainsong.flac".to_string(),
                size: 30_000_000,
                ext: "flac".to_string(),
                attrs: vec![],
            }],
            free_slots: true,
            avg_speed: 1_500_000,
            queue_length: 0,
            locked_files: vec![],
        };
        write_frame(&mut p_sock, &encode_peer_message(&resp).unwrap())
            .await
            .unwrap();
    });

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

    let search_id = client.search("cure plainsong").await.unwrap();
    peer_task.await.unwrap();

    // Wait briefly for SearchResultsReceived event and verify grouped album
    let mut got_results = false;
    for _ in 0..20 {
        if !client.get_search_results(search_id).await.is_empty() {
            got_results = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(got_results, "expected search results from peer");
    let groups = client.get_search_results(search_id).await;
    assert_eq!(groups[0].username, "remote_peer");
    assert!(groups[0].is_lossless);

    let mut saw_event = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, AppEvent::SearchResultsReceived { search_id: sid, count: 1 } if sid == search_id)
        {
            saw_event = true;
        }
    }
    assert!(saw_event, "expected AppEvent::SearchResultsReceived");

    // Verify NAT-traversal connect_peer_dual fallback (no direct addr -> ConnectToPeer -> PierceFirewall)
    let (srv_tx, mut srv_rx) = tokio::sync::mpsc::channel::<ServerMessage>(8);
    let pm = client.peer_manager();
    let listen_port = client.bound_listen_port().await.unwrap();

    let dual_task = tokio::spawn(async move {
        pm.connect_peer_dual(
            "local_user",
            "nat_peer",
            None,
            PeerConnType::Peer,
            &srv_tx,
            Duration::from_millis(100),
            Duration::from_secs(2),
        )
        .await
    });

    let req = srv_rx.recv().await.unwrap();
    if let ServerMessage::ConnectToPeer { token, .. } = req {
        let mut back = tokio::net::TcpStream::connect(("127.0.0.1", listen_port))
            .await
            .unwrap();
        write_frame(
            &mut back,
            &encode_peer_init(&PeerInitMessage::PierceFirewall { token }),
        )
        .await
        .unwrap();
    } else {
        panic!("expected ConnectToPeer");
    }

    assert!(dual_task.await.unwrap().is_ok());

    cancel.cancel();
    server_task.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_distributed_search_forwarding_and_response() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Bauhaus");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::write(album_dir.join("01 - Bela.flac"), &flac_bytes).unwrap();

    let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_addr = origin_listener.local_addr().unwrap();
    let (origin_tx, mut origin_rx) = tokio::sync::mpsc::channel::<u32>(4);

    let origin_task = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut sock, _) = origin_listener.accept().await.unwrap();
            let init = decode_peer_init(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
            assert!(matches!(
                init,
                PeerInitMessage::PeerInit {
                    conn_type: PeerConnType::Peer,
                    ..
                }
            ));
            let frame = read_frame(&mut sock).await.unwrap().unwrap();
            match decode_peer_message(&frame).unwrap() {
                PeerMessage::FileSearchResponse { token, files, .. } => {
                    assert!(
                        !files.is_empty(),
                        "distributed response should carry matches"
                    );
                    assert!(
                        files
                            .iter()
                            .any(|file| file.filename.to_lowercase().contains("bela"))
                    );
                    let _ = origin_tx.send(token).await;
                }
                other => panic!("expected FileSearchResponse, got {other:?}"),
            }
        }
    });

    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let (client_port_tx, client_port_rx) = tokio::sync::oneshot::channel::<u16>();
    let (embed_tx, mut embed_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(4);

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
        let (reader, mut writer) = sock.into_split();
        let mut frames = FrameReader::new(reader);
        let mut client_port_tx = Some(client_port_tx);
        loop {
            tokio::select! {
                Some(raw) = embed_rx.recv() => {
                    write_frame(
                        &mut writer,
                        &encode_server_message(&ServerMessage::EmbeddedMessage {
                            distributed_code: 3,
                            payload: raw,
                        }),
                    )
                    .await
                    .unwrap();
                }
                frame = frames.next_frame() => {
                    let Ok(Some(frame)) = frame else {
                        break;
                    };
                    match decode_server_message(&frame) {
                        Ok(ServerMessage::SetWaitPort { port }) => {
                            if let Some(tx) = client_port_tx.take() {
                                let _ = tx.send(u16::try_from(port).unwrap());
                            }
                        }
                        Ok(ServerMessage::GetPeerAddress { username })
                            if username == "origin_user" =>
                        {
                            write_frame(
                                &mut writer,
                                &encode_server_message(&ServerMessage::GetPeerAddressResponse {
                                    username: "origin_user".to_string(),
                                    ip: [127, 0, 0, 1],
                                    port: u32::from(origin_addr.port()),
                                    obfuscated_port: None,
                                }),
                            )
                            .await
                            .unwrap();
                        }
                        _ => {}
                    }
                }
            }
        }
    });
    let staging = TempDir::new().unwrap();
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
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
    let client_port = client_port_rx.await.unwrap();
    assert_eq!(
        client
            .update_shared_index(&[dir.path().to_path_buf()])
            .await
            .unwrap(),
        1
    );

    // Two distributed child connections.
    let mut child_b = tokio::net::TcpStream::connect(("127.0.0.1", client_port))
        .await
        .unwrap();
    write_frame(
        &mut child_b,
        &encode_peer_init(&PeerInitMessage::PeerInit {
            username: "child_b".to_string(),
            conn_type: PeerConnType::Distributed,
            token: 0,
        }),
    )
    .await
    .unwrap();
    let mut child_a = tokio::net::TcpStream::connect(("127.0.0.1", client_port))
        .await
        .unwrap();
    write_frame(
        &mut child_a,
        &encode_peer_init(&PeerInitMessage::PeerInit {
            username: "child_a".to_string(),
            conn_type: PeerConnType::Distributed,
            token: 0,
        }),
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(120)).await;

    // A search from one child is forwarded to the other child and answered to the origin.
    let search_raw = encode_distributed_message(&DistributedMessage::Search {
        unknown: 49,
        username: "origin_user".to_string(),
        token: 77,
        query: "bela".to_string(),
    });
    write_frame(&mut child_a, &search_raw).await.unwrap();
    match read_until_distributed_search(&mut child_b).await {
        DistributedMessage::Search {
            username,
            token,
            query,
            ..
        } => {
            assert_eq!(username, "origin_user");
            assert_eq!(token, 77);
            assert_eq!(query, "bela");
        }
        other => panic!("expected forwarded distributed search, got {other:?}"),
    }
    let first_token = tokio::time::timeout(Duration::from_secs(5), origin_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first_token, 77);
    // An embedded search from the server (branch-root role) is also served and forwarded.
    let embedded_raw = encode_distributed_message(&DistributedMessage::Search {
        unknown: 49,
        username: "origin_user".to_string(),
        token: 88,
        query: "bela".to_string(),
    });
    embed_tx.send(embedded_raw[1..].to_vec()).await.unwrap();
    match read_until_distributed_search(&mut child_b).await {
        DistributedMessage::Search { token, query, .. } => {
            assert_eq!(token, 88);
            assert_eq!(query, "bela");
        }
        other => panic!("expected forwarded embedded search, got {other:?}"),
    }
    let second_token = tokio::time::timeout(Duration::from_secs(5), origin_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second_token, 88);

    origin_task.await.unwrap();
    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_user_search_responds_with_local_matches() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Bauhaus");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::write(album_dir.join("01 - Bela.flac"), &flac_bytes).unwrap();

    let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_addr = origin_listener.local_addr().unwrap();

    let origin_task = tokio::spawn(async move {
        let (mut sock, _) = origin_listener.accept().await.unwrap();
        let init = decode_peer_init(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(
            init,
            PeerInitMessage::PeerInit {
                conn_type: PeerConnType::Peer,
                ..
            }
        ));
        let frame = read_frame(&mut sock).await.unwrap().unwrap();
        match decode_peer_message(&frame).unwrap() {
            PeerMessage::FileSearchResponse { token, files, .. } => {
                assert_eq!(token, 42);
                assert!(
                    files
                        .iter()
                        .any(|file| file.filename.to_lowercase().contains("bela"))
                );
            }
            other => panic!("expected FileSearchResponse, got {other:?}"),
        }
    });

    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let (client_port_tx, client_port_rx) = tokio::sync::oneshot::channel::<u16>();
    let (search_tx, mut search_rx) = tokio::sync::mpsc::channel::<()>(1);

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
        let (reader, mut writer) = sock.into_split();
        let mut frames = FrameReader::new(reader);
        let mut client_port_tx = Some(client_port_tx);
        loop {
            tokio::select! {
                Some(()) = search_rx.recv() => {
                    write_frame(
                        &mut writer,
                        &encode_server_message(&ServerMessage::UserSearch {
                            username: "searcher".to_string(),
                            token: 42,
                            query: "bela".to_string(),
                        }),
                    )
                    .await
                    .unwrap();
                }
                frame = frames.next_frame() => {
                    let Ok(Some(frame)) = frame else {
                        break;
                    };
                    match decode_server_message(&frame) {
                        Ok(ServerMessage::SetWaitPort { port }) => {
                            if let Some(tx) = client_port_tx.take() {
                                let _ = tx.send(u16::try_from(port).unwrap());
                            }
                        }
                        Ok(ServerMessage::GetPeerAddress { username })
                            if username == "searcher" =>
                        {
                            write_frame(
                                &mut writer,
                                &encode_server_message(&ServerMessage::GetPeerAddressResponse {
                                    username: "searcher".to_string(),
                                    ip: [127, 0, 0, 1],
                                    port: u32::from(origin_addr.port()),
                                    obfuscated_port: None,
                                }),
                            )
                            .await
                            .unwrap();
                        }
                        _ => {}
                    }
                }
            }
        }
    });
    let staging = TempDir::new().unwrap();
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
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
    let _client_port = client_port_rx.await.unwrap();
    assert_eq!(
        client
            .update_shared_index(&[dir.path().to_path_buf()])
            .await
            .unwrap(),
        1
    );
    search_tx.send(()).await.unwrap();

    tokio::time::timeout(Duration::from_secs(5), origin_task)
        .await
        .expect("timed out waiting for UserSearch response")
        .unwrap();

    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_distributed_parent_adoption_on_possible_parents() {
    let flac_bytes = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    let dir = TempDir::new().unwrap();
    let album_dir = dir.path().join("Bauhaus");
    std::fs::create_dir_all(&album_dir).unwrap();
    std::fs::write(album_dir.join("01 - Bela.flac"), &flac_bytes).unwrap();

    let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_addr = origin_listener.local_addr().unwrap();
    let origin_task = tokio::spawn(async move {
        let (mut sock, _) = origin_listener.accept().await.unwrap();
        let init = decode_peer_init(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(
            init,
            PeerInitMessage::PeerInit {
                conn_type: PeerConnType::Peer,
                ..
            }
        ));
        let frame = read_frame(&mut sock).await.unwrap().unwrap();
        match decode_peer_message(&frame).unwrap() {
            PeerMessage::FileSearchResponse {
                username,
                token,
                files,
                ..
            } => {
                assert_eq!(username, "local_user");
                assert_eq!(token, 91);
                assert!(
                    files
                        .iter()
                        .any(|file| file.filename.to_lowercase().contains("bela"))
                );
            }
            other => panic!("expected FileSearchResponse, got {other:?}"),
        }
    });

    let parent_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let parent_addr = parent_listener.local_addr().unwrap();
    let parent_task = tokio::spawn(async move {
        let (mut sock, _) = parent_listener.accept().await.unwrap();
        let init = decode_peer_init(&read_frame(&mut sock).await.unwrap().unwrap()).unwrap();
        assert!(matches!(
            init,
            PeerInitMessage::PeerInit {
                conn_type: PeerConnType::Distributed,
                ..
            }
        ));
        write_frame(
            &mut sock,
            &encode_distributed_message(&DistributedMessage::BranchLevel { level: 2 }),
        )
        .await
        .unwrap();
        write_frame(
            &mut sock,
            &encode_distributed_message(&DistributedMessage::BranchRoot {
                username: "root_peer".to_string(),
            }),
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(40)).await;
        write_frame(
            &mut sock,
            &encode_distributed_message(&DistributedMessage::Search {
                unknown: 49,
                username: "origin_two".to_string(),
                token: 91,
                query: "bela".to_string(),
            }),
        )
        .await
        .unwrap();
        let mut buf = [0u8; 1];
        let _ = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf)).await;
    });

    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let (client_port_tx, client_port_rx) = tokio::sync::oneshot::channel::<u16>();
    let (adopted_tx, mut adopted_rx) = tokio::sync::mpsc::channel::<()>(4);
    let parent_port = parent_addr.port();
    let origin_port = origin_addr.port();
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
        let (reader, mut writer) = sock.into_split();
        let mut frames = FrameReader::new(reader);
        let mut client_port_tx = Some(client_port_tx);
        while let Ok(Some(frame)) = frames.next_frame().await {
            match decode_server_message(&frame) {
                Ok(ServerMessage::SetWaitPort { port }) => {
                    if let Some(tx) = client_port_tx.take() {
                        let _ = tx.send(u16::try_from(port).unwrap());
                    }
                }
                Ok(ServerMessage::AcceptChildren { accept: true }) => {
                    write_frame(
                        &mut writer,
                        &encode_server_message(&ServerMessage::PossibleParents {
                            parents: vec![PossibleParent {
                                username: "parent_user".to_string(),
                                ip: [127, 0, 0, 1],
                                port: u32::from(parent_port),
                            }],
                        }),
                    )
                    .await
                    .unwrap();
                }
                Ok(ServerMessage::GetPeerAddress { username }) if username == "origin_two" => {
                    write_frame(
                        &mut writer,
                        &encode_server_message(&ServerMessage::GetPeerAddressResponse {
                            username: "origin_two".to_string(),
                            ip: [127, 0, 0, 1],
                            port: u32::from(origin_port),
                            obfuscated_port: None,
                        }),
                    )
                    .await
                    .unwrap();
                }
                Ok(ServerMessage::HaveNoParent { flag: false }) => {
                    let _ = adopted_tx.send(()).await;
                }
                _ => {}
            }
        }
    });

    let staging = TempDir::new().unwrap();
    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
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
    let client_port = client_port_rx.await.unwrap();
    assert_eq!(
        client
            .update_shared_index(&[dir.path().to_path_buf()])
            .await
            .unwrap(),
        1
    );

    let mut child = tokio::net::TcpStream::connect(("127.0.0.1", client_port))
        .await
        .unwrap();
    write_frame(
        &mut child,
        &encode_peer_init(&PeerInitMessage::PeerInit {
            username: "child_c".to_string(),
            conn_type: PeerConnType::Distributed,
            token: 0,
        }),
    )
    .await
    .unwrap();

    tokio::time::timeout(Duration::from_secs(5), adopted_rx.recv())
        .await
        .expect("timed out waiting for parent adoption")
        .expect("adoption channel closed");
    tokio::time::timeout(Duration::from_secs(5), origin_task)
        .await
        .expect("timed out waiting for distributed response")
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut saw_level = false;
    let mut saw_root = false;
    let mut saw_search = false;
    while !(saw_level && saw_root && saw_search) {
        let frame = tokio::time::timeout_at(deadline, read_frame(&mut child))
            .await
            .expect("timed out waiting for child distributed frames")
            .unwrap()
            .unwrap();
        match decode_distributed_message(&frame).unwrap() {
            DistributedMessage::BranchLevel { level: 3 } => saw_level = true,
            DistributedMessage::BranchRoot { username } if username == "root_peer" => {
                saw_root = true;
            }
            DistributedMessage::Search {
                token: 91, query, ..
            } if query == "bela" => {
                saw_search = true;
            }
            _ => {}
        }
    }

    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
    parent_task.abort();
}
