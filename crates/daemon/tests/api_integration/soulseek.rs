use pretty_assertions::assert_eq;
use soulcrate_core::{EventBus, SoulseekCredentials};
use soulcrate_daemon::build_router;
use soulcrate_db::SqliteDb;
use soulcrate_soulseek::protocol::{
    ServerMessage, WatchedUserStats, decode_server_message, encode_server_message, read_frame,
    write_frame,
};
use tokio::net::TcpListener;
use uuid::Uuid;

use crate::common::*;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_soulseek_http_endpoints() {
    let mock_server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_server.local_addr().unwrap();

    let server_task = tokio::spawn(async move {
        if let Ok((mut socket, _)) = mock_server.accept().await
            && let Ok(Some(frame)) = read_frame(&mut socket).await
            && let Ok(ServerMessage::Login { .. }) = decode_server_message(&frame)
        {
            let resp = encode_server_message(&ServerMessage::LoginResponse {
                success: true,
                greeting: "Welcome to MockSlsk".to_string(),
                ip: [127, 0, 0, 1],
                checksum: String::new(),
                is_supporter: false,
                detail: None,
            });
            let _ = write_frame(&mut socket, &resp).await;
            while let Ok(Some(_)) = read_frame(&mut socket).await {}
        }
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state(db, bus);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });

    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let initial_status: serde_json::Value = client
        .get(format!("{base}/api/soulseek/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(initial_status["connected"], false);
    assert_eq!(initial_status["away"], false);
    assert_eq!(initial_status["shared_dirs"].as_array().unwrap().len(), 0);

    let connect_res = client
        .post(format!("{base}/api/soulseek/connect"))
        .json(&SoulseekCredentials {
            server_addr: mock_addr.to_string(),
            username: "tester".to_string(),
            password: "secret".to_string(),
            listen_port: 0,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(connect_res.status(), reqwest::StatusCode::NO_CONTENT);

    let connected_status: serde_json::Value = client
        .get(format!("{base}/api/soulseek/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(connected_status["connected"], true);
    assert!(connected_status["listen_port"].as_u64().is_some());

    let anti_status: serde_json::Value = client
        .get(format!("{base}/api/soulseek/anti-leecher"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let mut anti_settings = anti_status["settings"].clone();
    anti_settings["min_shared_files"] = serde_json::json!(5);
    anti_settings["allowlist"] = serde_json::json!(["friend"]);
    let updated_anti: serde_json::Value = client
        .put(format!("{base}/api/soulseek/anti-leecher"))
        .json(&anti_settings)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(updated_anti["settings"]["min_shared_files"], 5);
    assert_eq!(updated_anti["settings"]["allowlist"][0], "friend");

    let room_search: serde_json::Value = client
        .post(format!("{base}/api/soulseek/rooms/TestRoom/search"))
        .json(&serde_json::json!({ "query": "bela" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(room_search["search_id"].as_str().is_some());

    let search_res: serde_json::Value = client
        .post(format!("{base}/api/soulseek/search"))
        .json(&serde_json::json!({ "query": "Boards of Canada" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let search_id = search_res["search_id"].as_str().unwrap();

    let results: serde_json::Value = client
        .get(format!("{base}/api/soulseek/search/{search_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(results.as_array().unwrap().len(), 0);

    let download_ids: Vec<Uuid> = client
        .post(format!("{base}/api/soulseek/download"))
        .json(&serde_json::json!({
            "username": "peer_a",
            "files": ["Music\\Album\\01.flac"],
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(download_ids.len(), 1);

    let cancel_res = client
        .post(format!(
            "{base}/api/soulseek/downloads/{}/cancel",
            download_ids[0]
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(cancel_res.status(), reqwest::StatusCode::NO_CONTENT);

    let disconnect_res = client
        .post(format!("{base}/api/soulseek/disconnect"))
        .send()
        .await
        .unwrap();
    assert_eq!(disconnect_res.status(), reqwest::StatusCode::NO_CONTENT);

    let final_status: serde_json::Value = client
        .get(format!("{base}/api/soulseek/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(final_status["connected"], false);

    server_task.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_soulseek_contacts_and_chat_http_endpoints() {
    let mock_server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_server.local_addr().unwrap();
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::channel::<String>(16);

    let server_task = tokio::spawn(async move {
        if let Ok((mut socket, _)) = mock_server.accept().await
            && let Ok(Some(frame)) = read_frame(&mut socket).await
            && let Ok(ServerMessage::Login { .. }) = decode_server_message(&frame)
        {
            let resp = encode_server_message(&ServerMessage::LoginResponse {
                success: true,
                greeting: "Welcome to MockSlsk".to_string(),
                ip: [127, 0, 0, 1],
                checksum: String::new(),
                is_supporter: false,
                detail: None,
            });
            let _ = write_frame(&mut socket, &resp).await;
            while let Ok(Some(frame)) = read_frame(&mut socket).await {
                match decode_server_message(&frame) {
                    Ok(ServerMessage::WatchUser { username }) => {
                        let _ = cmd_tx.send(format!("watch:{username}")).await;
                        let resp = encode_server_message(&ServerMessage::WatchUserResponse {
                            username,
                            exists: true,
                            stats: Some(WatchedUserStats {
                                status: 2,
                                upload_speed: 400_000,
                                upload_num: 1,
                                files: 42,
                                folders: 7,
                                country_code: "ES".to_string(),
                            }),
                        });
                        let _ = write_frame(&mut socket, &resp).await;
                    }
                    Ok(ServerMessage::UnwatchUser { username }) => {
                        let _ = cmd_tx.send(format!("unwatch:{username}")).await;
                    }
                    Ok(ServerMessage::MessageUser { username, message }) => {
                        let _ = cmd_tx.send(format!("msg:{username}:{message}")).await;
                        let resp = encode_server_message(&ServerMessage::PrivateMessage {
                            message_id: 55,
                            timestamp: 1_700_000_000,
                            username,
                            message: "reply!".to_string(),
                            is_new_message: true,
                        });
                        let _ = write_frame(&mut socket, &resp).await;
                    }
                    Ok(ServerMessage::MessageAcked { message_id }) => {
                        let _ = cmd_tx.send(format!("ack:{message_id}")).await;
                    }
                    Ok(ServerMessage::SetStatus { status }) => {
                        let _ = cmd_tx.send(format!("status:{status}")).await;
                    }
                    _ => {}
                }
            }
        }
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state(db, bus);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let connect_res = client
        .post(format!("{base}/api/soulseek/connect"))
        .json(&SoulseekCredentials {
            server_addr: mock_addr.to_string(),
            username: "tester".to_string(),
            password: "secret".to_string(),
            listen_port: 0,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(connect_res.status(), reqwest::StatusCode::NO_CONTENT);
    let added: serde_json::Value = client
        .post(format!("{base}/api/soulseek/contacts"))
        .json(&serde_json::json!({ "username": "PeerOne" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(added["username"], "PeerOne");
    assert_eq!(cmd_rx.recv().await.unwrap(), "watch:PeerOne");

    let mut status = 0u64;
    let mut files = 0u64;
    for _ in 0..50 {
        let contacts: serde_json::Value = client
            .get(format!("{base}/api/soulseek/contacts"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(contact) = contacts.as_array().and_then(|list| list.first()) {
            status = contact["status"].as_u64().unwrap_or(0);
            files = contact["shared_files"].as_u64().unwrap_or(0);
            if status == 2 && files == 42 {
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(status, 2);
    assert_eq!(files, 42);

    let refresh = client
        .post(format!("{base}/api/soulseek/contacts/PeerOne/refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(refresh.status(), reqwest::StatusCode::NO_CONTENT);
    assert_eq!(cmd_rx.recv().await.unwrap(), "watch:PeerOne");

    let sent: serde_json::Value = client
        .post(format!("{base}/api/soulseek/chat/PeerOne"))
        .json(&serde_json::json!({ "message": "hola" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sent["direction"], "out");
    assert_eq!(cmd_rx.recv().await.unwrap(), "msg:PeerOne:hola");
    assert_eq!(cmd_rx.recv().await.unwrap(), "ack:55");

    let mut history_len = 0usize;
    for _ in 0..50 {
        let history: serde_json::Value = client
            .get(format!("{base}/api/soulseek/chat/PeerOne"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        history_len = history.as_array().map_or(0, Vec::len);
        if history_len == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(history_len, 2);

    let away = client
        .post(format!("{base}/api/soulseek/away"))
        .json(&serde_json::json!({ "away": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(away.status(), reqwest::StatusCode::NO_CONTENT);
    assert_eq!(cmd_rx.recv().await.unwrap(), "status:1");

    let removed = client
        .delete(format!("{base}/api/soulseek/contacts/PeerOne"))
        .send()
        .await
        .unwrap();
    assert_eq!(removed.status(), reqwest::StatusCode::NO_CONTENT);
    assert_eq!(cmd_rx.recv().await.unwrap(), "unwatch:PeerOne");
    let contacts_after: serde_json::Value = client
        .get(format!("{base}/api/soulseek/contacts"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(contacts_after.as_array().unwrap().len(), 0);

    let _ = client
        .post(format!("{base}/api/soulseek/disconnect"))
        .send()
        .await;
    server_task.abort();
}

/// LOTE N6b: enqueueing "the album" of a FLAC+CUE image must include the
/// sidecars (.cue/.log) next to the audio file. The UI sends audio+sidecar
/// paths in the same `files` contract; the daemon creates one download per
/// path, all sharing the batch, and never filters non-audio extensions.
#[tokio::test]
async fn test_soulseek_enqueue_album_includes_sidecars() {
    let mock_server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_server.local_addr().unwrap();

    let server_task = tokio::spawn(async move {
        if let Ok((mut socket, _)) = mock_server.accept().await
            && let Ok(Some(frame)) = read_frame(&mut socket).await
            && let Ok(ServerMessage::Login { .. }) = decode_server_message(&frame)
        {
            let resp = encode_server_message(&ServerMessage::LoginResponse {
                success: true,
                greeting: "Welcome to MockSlsk".to_string(),
                ip: [127, 0, 0, 1],
                checksum: String::new(),
                is_supporter: false,
                detail: None,
            });
            let _ = write_frame(&mut socket, &resp).await;
            while let Ok(Some(_)) = read_frame(&mut socket).await {}
        }
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(32);
    let state = make_test_state(db, bus);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, build_router(state)).await.unwrap();
    });

    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let connect_res = client
        .post(format!("{base}/api/soulseek/connect"))
        .json(&SoulseekCredentials {
            server_addr: mock_addr.to_string(),
            username: "tester".to_string(),
            password: "secret".to_string(),
            listen_port: 0,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(connect_res.status(), reqwest::StatusCode::NO_CONTENT);

    // The UI enqueues group.files + group.sidecars in a single `files` list.
    let download_ids: Vec<Uuid> = client
        .post(format!("{base}/api/soulseek/download"))
        .json(&serde_json::json!({
            "username": "image_peer",
            "files": [
                "@@flac\\Album\\image.flac",
                "@@flac\\Album\\image.cue",
                "@@flac\\Album\\image.log",
            ],
            "batch_id": "batch-sidecars",
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(download_ids.len(), 3, "the .cue/.log must also be enqueued");

    let downloads: serde_json::Value = client
        .get(format!("{base}/api/downloads"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let items = downloads.as_array().unwrap();
    assert_eq!(items.len(), 3);
    let mut paths: Vec<&str> = items
        .iter()
        .map(|d| d["remote_path"].as_str().unwrap())
        .collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        vec![
            "@@flac\\Album\\image.cue",
            "@@flac\\Album\\image.flac",
            "@@flac\\Album\\image.log",
        ]
    );
    assert!(
        items
            .iter()
            .all(|d| d["batch_id"].as_str() == Some("batch-sidecars")),
        "audio and sidecars must share the album batch"
    );

    let _ = client
        .post(format!("{base}/api/soulseek/disconnect"))
        .send()
        .await;
    server_task.abort();
}
