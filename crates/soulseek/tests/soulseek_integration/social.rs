use pretty_assertions::assert_eq;
use soulcrate_core::{AppEvent, EventBus, SoulseekClient, SoulseekCredentials};
use soulcrate_db::SqliteDb;
use soulcrate_soulseek::{
    AntiLeecherConfig, NativeSoulseekClient, RoomSummaryInfo, RoomUserInfo, ServerMessage,
    SoulseekClientConfig, USER_STATUS_AWAY, WatchedUserStats, decode_server_message,
    encode_server_message, read_frame, write_frame,
};
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_chat_rooms_join_send_and_directory() {
    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::channel::<String>(32);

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
            match decode_server_message(&frame) {
                Ok(ServerMessage::JoinRoom { room, room_type }) => {
                    let _ = cmd_tx.send(format!("join:{room}:{room_type}")).await;
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::JoinRoomResponse {
                            room: room.clone(),
                            users: vec![
                                RoomUserInfo {
                                    username: "bob".to_string(),
                                    status: 2,
                                    upload_speed: 400_000,
                                    upload_num: 1,
                                    files: 10,
                                    folders: 2,
                                    slots_full: false,
                                    country_code: "ES".to_string(),
                                },
                                RoomUserInfo {
                                    username: "alice".to_string(),
                                    status: 2,
                                    upload_speed: 100_000,
                                    upload_num: 0,
                                    files: 5,
                                    folders: 1,
                                    slots_full: true,
                                    country_code: "FR".to_string(),
                                },
                            ],
                            owner: None,
                            operators: Vec::new(),
                        }),
                    )
                    .await
                    .unwrap();
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::UserJoinedRoom {
                            room,
                            user: RoomUserInfo {
                                username: "carol".to_string(),
                                status: 2,
                                upload_speed: 1,
                                upload_num: 0,
                                files: 3,
                                folders: 1,
                                slots_full: false,
                                country_code: String::new(),
                            },
                        }),
                    )
                    .await
                    .unwrap();
                }
                Ok(ServerMessage::SayChatroom { room, message }) => {
                    let _ = cmd_tx.send(format!("say:{room}:{message}")).await;
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::ChatroomMessage {
                            room: room.clone(),
                            username: "local_user".to_string(),
                            message,
                        }),
                    )
                    .await
                    .unwrap();
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::ChatroomMessage {
                            room,
                            username: "alice".to_string(),
                            message: "hello!".to_string(),
                        }),
                    )
                    .await
                    .unwrap();
                }
                Ok(ServerMessage::LeaveRoom { room }) => {
                    let _ = cmd_tx.send(format!("leave:{room}")).await;
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::LeaveRoom { room }),
                    )
                    .await
                    .unwrap();
                }
                Ok(ServerMessage::RoomListRequest) => {
                    let _ = cmd_tx.send("roomlist".to_string()).await;
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::RoomListResponse {
                            rooms: vec![
                                RoomSummaryInfo {
                                    name: "TestRoom".to_string(),
                                    users: 42,
                                },
                                RoomSummaryInfo {
                                    name: "Lobby".to_string(),
                                    users: 900,
                                },
                            ],
                            owned_private: Vec::new(),
                            member_private: Vec::new(),
                            operators: Vec::new(),
                        }),
                    )
                    .await
                    .unwrap();
                }
                _ => {}
            }
        }
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let config = SoulseekClientConfig {
        reconnect: None,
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

    client.join_room("TestRoom").await.unwrap();
    assert_eq!(cmd_rx.recv().await.unwrap(), "join:TestRoom:0");

    let mut room = None;
    for _ in 0..50 {
        let rooms = client.list_rooms().await.unwrap();
        if let Some(found) = rooms.into_iter().find(|r| r.name == "TestRoom")
            && found.users.len() == 3
        {
            room = Some(found);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let room = room.expect("joined room with three users");
    assert!(
        room.users
            .iter()
            .any(|u| u.username == "bob" && u.status == 2 && u.shared_files == 10)
    );
    assert!(room.users.iter().any(|u| u.username == "carol"));

    let sent = client
        .send_room_message("TestRoom", "hi room")
        .await
        .unwrap();
    assert!(sent.from_self);
    assert_eq!(sent.message, "hi room");
    assert_eq!(cmd_rx.recv().await.unwrap(), "say:TestRoom:hi room");

    let mut history = Vec::new();
    for _ in 0..50 {
        history = client.room_history("TestRoom", 50).await.unwrap();
        if history.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(history.len(), 2, "expected echoed and incoming messages");
    assert!(history[0].from_self);
    assert_eq!(history[0].username, "local_user");
    assert_eq!(history[0].message, "hi room");
    assert!(!history[1].from_self);
    assert_eq!(history[1].username, "alice");
    assert_eq!(history[1].message, "hello!");

    client.refresh_room_directory().await.unwrap();
    assert_eq!(cmd_rx.recv().await.unwrap(), "roomlist");
    let mut directory = Vec::new();
    for _ in 0..50 {
        directory = client.list_room_directory().await.unwrap();
        if directory.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(directory.len(), 2);
    assert_eq!(directory[0].name, "Lobby");
    assert_eq!(directory[0].users, 900);
    assert_eq!(directory[1].name, "TestRoom");

    client.leave_room("TestRoom").await.unwrap();
    assert_eq!(cmd_rx.recv().await.unwrap(), "leave:TestRoom");
    assert_eq!(client.list_rooms().await.unwrap(), Vec::new());

    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn test_contacts_watch_and_private_chat_roundtrip() {
    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let (srv_tx, mut srv_rx) = tokio::sync::mpsc::channel::<String>(16);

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
            match decode_server_message(&frame) {
                Ok(ServerMessage::WatchUser { username }) => {
                    let _ = srv_tx.send(format!("watch:{username}")).await;
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::WatchUserResponse {
                            username,
                            exists: true,
                            stats: Some(WatchedUserStats {
                                status: 2,
                                upload_speed: 512_000,
                                upload_num: 3,
                                files: 42,
                                folders: 7,
                                country_code: "ES".to_string(),
                            }),
                        }),
                    )
                    .await
                    .unwrap();
                }
                Ok(ServerMessage::UnwatchUser { username }) => {
                    let _ = srv_tx.send(format!("unwatch:{username}")).await;
                }
                Ok(ServerMessage::MessageUser { username, message }) => {
                    let _ = srv_tx.send(format!("msg:{username}:{message}")).await;
                    write_frame(
                        &mut sock,
                        &encode_server_message(&ServerMessage::PrivateMessage {
                            message_id: 77,
                            timestamp: 1_700_000_000,
                            username,
                            message: "hey!".to_string(),
                            is_new_message: true,
                        }),
                    )
                    .await
                    .unwrap();
                }
                Ok(ServerMessage::MessageAcked { message_id }) => {
                    let _ = srv_tx.send(format!("ack:{message_id}")).await;
                }
                Ok(ServerMessage::SetStatus { status }) => {
                    let _ = srv_tx.send(format!("status:{status}")).await;
                }
                _ => {}
            }
        }
    });

    let db = SqliteDb::connect_in_memory().await.unwrap();
    let bus = EventBus::new(64);
    let mut events = bus.subscribe();
    let config = SoulseekClientConfig {
        reconnect: None,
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

    // Add contact -> WatchUser + presence update.
    let contact = client.add_contact("PeerOne").await.unwrap();
    assert_eq!(contact.username, "PeerOne");
    assert_eq!(srv_rx.recv().await.unwrap(), "watch:PeerOne");

    let mut online = None;
    for _ in 0..50 {
        let contacts = client.list_contacts().await.unwrap();
        if let Some(found) = contacts
            .into_iter()
            .find(|c| c.username == "PeerOne" && c.status == 2 && c.shared_files == 42)
        {
            online = Some(found);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let online = online.expect("contact should become online with stats");
    assert_eq!(online.shared_folders, 7);
    assert_eq!(online.avg_speed_bps, 512_000);

    // refresh_contact sends another WatchUser.
    client.refresh_contact("PeerOne").await.unwrap();
    assert_eq!(srv_rx.recv().await.unwrap(), "watch:PeerOne");

    // Send private message and receive reply (acknowledged).
    let sent = client
        .send_private_message("PeerOne", "hola!")
        .await
        .unwrap();
    assert_eq!(sent.direction, "out");
    assert_eq!(srv_rx.recv().await.unwrap(), "msg:PeerOne:hola!");
    assert_eq!(srv_rx.recv().await.unwrap(), "ack:77");

    let mut history = Vec::new();
    for _ in 0..50 {
        history = client.chat_history("PeerOne", 50).await.unwrap();
        if history.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(history.len(), 2, "expected outgoing and incoming messages");
    assert_eq!(history[0].direction, "out");
    assert_eq!(history[0].message, "hola!");
    assert_eq!(history[1].direction, "in");
    assert_eq!(history[1].message, "hey!");

    let mut saw_incoming_event = false;
    while let Ok(ev) = events.try_recv() {
        if let AppEvent::SoulseekPrivateMessage {
            username,
            message,
            from_self,
            ..
        } = ev
            && username == "PeerOne"
            && message == "hey!"
            && !from_self
        {
            saw_incoming_event = true;
        }
    }
    assert!(
        saw_incoming_event,
        "expected incoming private message event"
    );

    // Away status.
    client.set_away(true).await.unwrap();
    assert_eq!(
        srv_rx.recv().await.unwrap(),
        format!("status:{USER_STATUS_AWAY}")
    );

    // Remove contact -> UnwatchUser + empty list.
    client.remove_contact("PeerOne").await.unwrap();
    assert_eq!(srv_rx.recv().await.unwrap(), "unwatch:PeerOne");
    assert!(
        client.list_contacts().await.unwrap().is_empty(),
        "contact list should be empty after removal"
    );

    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}

#[tokio::test]
async fn test_room_search_sends_server_message() {
    let server_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let (room_search_tx, mut room_search_rx) = tokio::sync::mpsc::channel::<ServerMessage>(4);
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
            if let Ok(ServerMessage::RoomSearch { .. }) = decode_server_message(&frame) {
                let _ = room_search_tx
                    .send(decode_server_message(&frame).unwrap())
                    .await;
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
    let search_id = client.room_search("TestRoom", "bela flac").await.unwrap();
    assert_ne!(search_id, Uuid::nil());
    let message = tokio::time::timeout(Duration::from_secs(5), room_search_rx.recv())
        .await
        .expect("timed out waiting for RoomSearch")
        .expect("RoomSearch channel closed");
    match message {
        ServerMessage::RoomSearch { room, token, query } => {
            assert_eq!(room, "TestRoom");
            assert_ne!(token, 0);
            assert_eq!(query, "bela flac");
        }
        other => panic!("expected RoomSearch, got {other:?}"),
    }
    cancel.cancel();
    client.disconnect().await.unwrap();
    server_task.abort();
}
