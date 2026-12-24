use pretty_assertions::assert_eq;
use soulcrate_core::CoreError;
use soulcrate_soulseek::{
    ATTR_BITRATE, ATTR_SAMPLE_RATE, BackoffPolicy, DistributedMessage, PeerConnType,
    PeerInitMessage, PeerMessage, PossibleParent, RoomSummaryInfo, RoomUserInfo, SearchAggregator,
    ServerMessage, SharedDirEntry, SharedFileAttr, SharedFileEntry, USER_STATUS_AWAY,
    USER_STATUS_ONLINE, WatchedUserStats, compress_zlib, decode_distributed_message,
    decode_peer_init, decode_peer_message, decode_server_message, decompress_zlib_bounded,
    encode_distributed_message, encode_peer_init, encode_peer_message, encode_server_message,
    read_frame, sanitize_remote_path,
};
use std::path::PathBuf;
use std::time::Duration;
use uuid::Uuid;

use crate::helpers::*;

#[test]
fn test_binary_codec_roundtrip_server_and_peer_messages() {
    let login = ServerMessage::Login {
        username: "alice".to_string(),
        password: "secret".to_string(),
        version: 160,
        minor_version: 1,
    };
    let encoded = encode_server_message(&login);
    let decoded = decode_server_message(&encoded).unwrap();
    assert_eq!(decoded, login);

    let search = ServerMessage::FileSearch {
        token: 42,
        query: "portishead dummy flac".to_string(),
    };
    let enc_search = encode_server_message(&search);
    assert_eq!(decode_server_message(&enc_search).unwrap(), search);

    let shares = ServerMessage::SharedFoldersFiles {
        dirs: 12,
        files: 140,
    };
    assert_eq!(
        decode_server_message(&encode_server_message(&shares)).unwrap(),
        shares
    );

    let peer_req = PeerMessage::TransferRequest {
        direction: 1,
        token: 99,
        filename: "@@music\\Portishead\\01.flac".to_string(),
        size: 32_000_000,
    };
    assert_eq!(
        decode_peer_message(&encode_peer_message(&peer_req).unwrap()).unwrap(),
        peer_req
    );

    let peer_resp = PeerMessage::TransferResponse {
        token: 99,
        allowed: true,
        size: Some(32_000_000),
        reason: None,
    };
    assert_eq!(
        decode_peer_message(&encode_peer_message(&peer_resp).unwrap()).unwrap(),
        peer_resp
    );
}

#[test]
fn test_exponential_backoff_schedule_and_cap() {
    let policy = BackoffPolicy::new(Duration::from_millis(100), Duration::from_secs(2));
    assert_eq!(policy.delay_for_attempt(0), Duration::from_millis(100));
    assert_eq!(policy.delay_for_attempt(1), Duration::from_millis(200));
    assert_eq!(policy.delay_for_attempt(2), Duration::from_millis(400));
    assert_eq!(policy.delay_for_attempt(10), Duration::from_secs(2));
}

#[test]
#[allow(clippy::too_many_lines)]
fn test_extended_server_and_distributed_messages_roundtrip() {
    let msgs = vec![
        ServerMessage::GetPeerAddress {
            username: "bob".to_string(),
        },
        ServerMessage::GetPeerAddressResponse {
            username: "bob".to_string(),
            ip: [192, 168, 1, 50],
            port: 2234,
            obfuscated_port: None,
        },
        ServerMessage::GetUserStatus {
            username: "bob".to_string(),
        },
        ServerMessage::GetUserStatusResponse {
            username: "bob".to_string(),
            status: 2,
            privileged: true,
        },
        ServerMessage::ConnectToPeer {
            token: 777,
            username: "bob".to_string(),
            conn_type: "P".to_string(),
        },
        ServerMessage::ConnectToPeerIncoming {
            username: "bob".to_string(),
            conn_type: "F".to_string(),
            ip: [10, 0, 0, 5],
            port: 2235,
            token: 888,
            privileged: false,
        },
        ServerMessage::Ping,
        ServerMessage::GetUserStats {
            username: "bob".to_string(),
        },
        ServerMessage::GetUserStatsResponse {
            username: "bob".to_string(),
            avg_speed: 1_200_000,
            upload_num: 42,
            files: 3500,
            dirs: 280,
        },
        ServerMessage::Relogged,
        ServerMessage::HaveNoParent { flag: true },
        ServerMessage::ParentMinSpeed { speed: 500_000 },
        ServerMessage::ParentSpeedRatio { ratio: 10 },
        ServerMessage::BranchLevel { level: 3 },
        ServerMessage::BranchRoot {
            username: "root_peer".to_string(),
        },
        ServerMessage::CantConnectToPeer {
            token: 999,
            username: "bob".to_string(),
        },
        ServerMessage::WatchUser {
            username: "bob".to_string(),
        },
        ServerMessage::WatchUserResponse {
            username: "bob".to_string(),
            exists: true,
            stats: Some(WatchedUserStats {
                status: 2,
                upload_speed: 1_500_000,
                upload_num: 7,
                files: 320,
                folders: 24,
                country_code: "ES".to_string(),
            }),
        },
        ServerMessage::WatchUserResponse {
            username: "ghost".to_string(),
            exists: false,
            stats: None,
        },
        ServerMessage::UnwatchUser {
            username: "bob".to_string(),
        },
        ServerMessage::SetStatus {
            status: USER_STATUS_ONLINE,
        },
        ServerMessage::SetStatus {
            status: USER_STATUS_AWAY,
        },
        ServerMessage::MessageUser {
            username: "bob".to_string(),
            message: "hola, ¿qué tal?".to_string(),
        },
        ServerMessage::PrivateMessage {
            message_id: 42,
            timestamp: 1_700_000_000,
            username: "bob".to_string(),
            message: "hey there".to_string(),
            is_new_message: true,
        },
        ServerMessage::MessageAcked { message_id: 42 },
        ServerMessage::SayChatroom {
            room: "TestRoom".to_string(),
            message: "hello room".to_string(),
        },
        ServerMessage::ChatroomMessage {
            room: "TestRoom".to_string(),
            username: "bob".to_string(),
            message: "hi everyone".to_string(),
        },
        ServerMessage::JoinRoom {
            room: "TestRoom".to_string(),
            room_type: 0,
        },
        ServerMessage::JoinRoomResponse {
            room: "TestRoom".to_string(),
            users: vec![
                RoomUserInfo {
                    username: "bob".to_string(),
                    status: 2,
                    upload_speed: 500_000,
                    upload_num: 4,
                    files: 120,
                    folders: 10,
                    slots_full: false,
                    country_code: "ES".to_string(),
                },
                RoomUserInfo {
                    username: "alice".to_string(),
                    status: 1,
                    upload_speed: 0,
                    upload_num: 0,
                    files: 0,
                    folders: 0,
                    slots_full: true,
                    country_code: String::new(),
                },
            ],
            owner: None,
            operators: Vec::new(),
        },
        ServerMessage::JoinRoomResponse {
            room: "PrivateRoom".to_string(),
            users: vec![RoomUserInfo {
                username: "owner".to_string(),
                status: 2,
                upload_speed: 100,
                upload_num: 0,
                files: 1,
                folders: 1,
                slots_full: false,
                country_code: String::new(),
            }],
            owner: Some("owner".to_string()),
            operators: vec!["op1".to_string(), "op2".to_string()],
        },
        ServerMessage::LeaveRoom {
            room: "TestRoom".to_string(),
        },
        ServerMessage::UserJoinedRoom {
            room: "TestRoom".to_string(),
            user: RoomUserInfo {
                username: "carol".to_string(),
                status: 2,
                upload_speed: 250_000,
                upload_num: 1,
                files: 33,
                folders: 5,
                slots_full: false,
                country_code: "FR".to_string(),
            },
        },
        ServerMessage::UserLeftRoom {
            room: "TestRoom".to_string(),
            username: "carol".to_string(),
        },
        ServerMessage::RoomListRequest,
        ServerMessage::RoomListResponse {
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
            owned_private: vec![RoomSummaryInfo {
                name: "MyPrivate".to_string(),
                users: 3,
            }],
            member_private: Vec::new(),
            operators: vec!["admin".to_string()],
        },
        ServerMessage::EmbeddedMessage {
            distributed_code: 3,
            payload: vec![1, 2, 3, 4],
        },
        ServerMessage::RoomSearch {
            room: "TestRoom".to_string(),
            token: 123,
            query: "bela flac".to_string(),
        },
        ServerMessage::SendUploadSpeed { speed: 1_500_000 },
        ServerMessage::AcceptChildren { accept: true },
        ServerMessage::PossibleParents {
            parents: vec![
                PossibleParent {
                    username: "parent_one".to_string(),
                    ip: [192, 168, 1, 10],
                    port: 2234,
                },
                PossibleParent {
                    username: "parent_two".to_string(),
                    ip: [10, 0, 0, 2],
                    port: 2242,
                },
            ],
        },
        ServerMessage::PossibleParents {
            parents: Vec::new(),
        },
    ];

    for m in msgs {
        let encoded = encode_server_message(&m);
        let decoded = decode_server_message(&encoded).unwrap();
        assert_eq!(decoded, m);
    }

    let dist_msgs = vec![
        DistributedMessage::Ping,
        DistributedMessage::Search {
            unknown: 0,
            username: "carol".to_string(),
            token: 12345,
            query: "bauhaus gothic rock flac".to_string(),
        },
        DistributedMessage::BranchLevel { level: 2 },
        DistributedMessage::BranchRoot {
            username: "root_peer".to_string(),
        },
    ];
    for dm in dist_msgs {
        assert_eq!(
            decode_distributed_message(&encode_distributed_message(&dm)).unwrap(),
            dm
        );
    }
}

#[test]
fn test_peer_init_and_zlib_compressed_search_shares_roundtrip() {
    let pierce = PeerInitMessage::PierceFirewall { token: 4242 };
    assert_eq!(
        decode_peer_init(&encode_peer_init(&pierce)).unwrap(),
        pierce
    );

    let init = PeerInitMessage::PeerInit {
        username: "alice".to_string(),
        conn_type: PeerConnType::Distributed,
        token: 9001,
    };
    assert_eq!(decode_peer_init(&encode_peer_init(&init)).unwrap(), init);

    let sample_file = SharedFileEntry {
        filename: "@@music\\Post-Punk\\Bauhaus\\01 - Double Dare.flac".to_string(),
        size: 28_500_000,
        ext: "flac".to_string(),
        attrs: vec![
            SharedFileAttr {
                code: ATTR_BITRATE,
                value: 950,
            },
            SharedFileAttr {
                code: ATTR_SAMPLE_RATE,
                value: 44100,
            },
        ],
    };

    let search_resp = PeerMessage::FileSearchResponse {
        username: "alice".to_string(),
        token: 55,
        files: vec![sample_file.clone()],
        free_slots: true,
        avg_speed: 2_500_000,
        queue_length: 0,
        locked_files: vec![],
    };
    let enc_search = encode_peer_message(&search_resp).unwrap();
    assert_eq!(decode_peer_message(&enc_search).unwrap(), search_resp);

    let shares_resp = PeerMessage::SharesResponse {
        dirs: vec![SharedDirEntry {
            dir_name: "@@music\\Post-Punk\\Bauhaus".to_string(),
            files: vec![sample_file],
        }],
        private_dirs: vec![],
    };
    let enc_shares = encode_peer_message(&shares_resp).unwrap();
    assert_eq!(decode_peer_message(&enc_shares).unwrap(), shares_resp);

    for pm in [
        PeerMessage::UserInfoRequest,
        PeerMessage::UserInfoResponse {
            description: "Post-Punk & Darkwave FLAC".to_string(),
            has_picture: false,
            total_uploads: 4,
            queue_size: 1,
            has_free_slots: true,
        },
        PeerMessage::QueueUpload {
            filename: "01.flac".to_string(),
        },
        PeerMessage::PlaceInQueueRequest {
            filename: "01.flac".to_string(),
        },
        PeerMessage::PlaceInQueueResponse {
            filename: "01.flac".to_string(),
            place: 3,
        },
        PeerMessage::UploadFailed {
            filename: "01.flac".to_string(),
        },
        PeerMessage::UploadDenied {
            filename: "01.flac".to_string(),
            reason: "File not shared".to_string(),
        },
    ] {
        assert_eq!(
            decode_peer_message(&encode_peer_message(&pm).unwrap()).unwrap(),
            pm
        );
    }
}

#[test]
fn test_security_zip_bomb_and_path_traversal_defense() {
    // 1. Zip-bomb defense: 512 KiB of zeros compressed, decompressed with 32 KiB cap -> PolicyViolation
    let bomb_raw = vec![0u8; 512 * 1024];
    let bomb_compressed = compress_zlib(&bomb_raw).unwrap();
    let res = decompress_zlib_bounded(&bomb_compressed, 32 * 1024);
    assert!(matches!(res, Err(CoreError::PolicyViolation(_))));

    // 2. Path traversal & OS-unsafe path rejection
    let base = PathBuf::from("/tmp/soulcrate_staging");
    for bad in [
        "",
        "@@music\\..\\..\\etc\\passwd",
        "../secret.flac",
        "/etc/passwd",
        "C:\\Windows\\System32\\cmd.exe",
        "track\0.flac",
    ] {
        assert!(
            matches!(
                sanitize_remote_path(bad, &base),
                Err(CoreError::PolicyViolation(_))
            ),
            "expected PolicyViolation for {bad:?}"
        );
    }

    // 3. Valid Windows Soulseek path resolves safely under base_dir
    let safe = sanitize_remote_path("@@music\\Post-Punk\\Bauhaus\\01 - Bela.flac", &base).unwrap();
    assert_eq!(
        safe,
        base.join("Post-Punk")
            .join("Bauhaus")
            .join("01 - Bela.flac")
    );
}

#[tokio::test]
async fn test_adversarial_truncated_and_oversized_frames_fail_cleanly() {
    assert!(decode_server_message(&[1, 0, 0]).is_err());
    assert!(decode_peer_message(&[40, 0, 0, 0, 1]).is_err());
    assert!(decode_peer_init(&[99]).is_err());
    assert!(decode_distributed_message(&[3, 0, 0]).is_err());

    // Oversized frame header (> 16 MiB) must be rejected without allocating
    let mut cursor = std::io::Cursor::new((32_u32 * 1024 * 1024).to_le_bytes().to_vec());
    let err = read_frame(&mut cursor).await.unwrap_err();
    assert!(matches!(err, CoreError::Network(_)));
}

#[test]
fn test_search_aggregator_groups_and_ranks_albums() {
    let mut agg = SearchAggregator::new();
    let search_id = Uuid::new_v4();
    agg.register_search(10, search_id);

    // Peer 1: MP3, queued, slower
    agg.ingest_response(
        10,
        "mp3_peer",
        &[SharedFileEntry {
            filename: "@@mp3\\Bauhaus\\01.mp3".to_string(),
            size: 8_000_000,
            ext: "mp3".to_string(),
            attrs: vec![],
        }],
        false,
        100_000,
        12,
    );

    // Peer 2: FLAC album (3 tracks), free slots, fast
    agg.ingest_response(
        10,
        "flac_peer",
        &[
            SharedFileEntry {
                filename: "@@flac\\Bauhaus - In The Flat Field\\01.flac".to_string(),
                size: 25_000_000,
                ext: "flac".to_string(),
                attrs: vec![],
            },
            SharedFileEntry {
                filename: "@@flac\\Bauhaus - In The Flat Field\\02.flac".to_string(),
                size: 24_000_000,
                ext: "flac".to_string(),
                attrs: vec![],
            },
            SharedFileEntry {
                filename: "@@flac\\Bauhaus - In The Flat Field\\03.flac".to_string(),
                size: 26_000_000,
                ext: "flac".to_string(),
                attrs: vec![],
            },
        ],
        true,
        2_000_000,
        0,
    );

    let results = agg.get_results(search_id);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].username, "flac_peer");
    // All-FLAC group → lossless («all» semantics, LOTE N6b); no sidecars were offered.
    assert!(results[0].is_lossless);
    assert_eq!(results[0].files.len(), 3);
    assert_eq!(results[0].sidecars.len(), 0);
    assert!(results[0].score > results[1].score);
    // All-MP3 group → not lossless.
    assert_eq!(results[1].username, "mp3_peer");
    assert!(!results[1].is_lossless);
    assert_eq!(results[1].files.len(), 1);
    assert_eq!(results[1].sidecars.len(), 0);
}

#[test]
fn test_real_soulseek_server_login_response_decodes() {
    // Exact bytes captured from server.slsknet.org:2242 after a Login request:
    // code 1 | success=1 | motd="" | ip (u32 LE) | checksum "664f...1b7f" | supporter=0
    let payload = hex_bytes(
        "01000000 01 00000000 66eddf57 20000000 \
         3636346632373836336238366433353732383237306463623833313331623766 00",
    );
    assert_eq!(payload.len(), 50);

    let decoded = decode_server_message(&payload).unwrap();
    assert_eq!(
        decoded,
        ServerMessage::LoginResponse {
            success: true,
            greeting: String::new(),
            ip: [87, 223, 237, 102],
            checksum: "664f27863b86d35728270dcb83131b7f".to_string(),
            is_supporter: false,
            detail: None,
        }
    );
}

#[test]
fn test_login_rejection_with_detail_and_obfuscation_fields_decode() {
    // Login rejection: code 1 | success=0 | reason | optional detail.
    let mut payload = Vec::new();
    payload.extend_from_slice(&1u32.to_le_bytes());
    payload.push(0);
    push_str(&mut payload, "INVALIDUSERNAME");
    push_str(&mut payload, "Nick too long.");
    assert_eq!(
        decode_server_message(&payload).unwrap(),
        ServerMessage::LoginResponse {
            success: false,
            greeting: "INVALIDUSERNAME".to_string(),
            ip: [0, 0, 0, 0],
            checksum: String::new(),
            is_supporter: false,
            detail: Some("Nick too long.".to_string()),
        }
    );

    // GetPeerAddress response including obfuscation type + u16 obfuscated port.
    let mut peer_addr = Vec::new();
    peer_addr.extend_from_slice(&3u32.to_le_bytes());
    push_str(&mut peer_addr, "bob");
    push_wire_ip(&mut peer_addr, [10, 0, 0, 5]);
    peer_addr.extend_from_slice(&2234u32.to_le_bytes());
    peer_addr.extend_from_slice(&0u32.to_le_bytes());
    peer_addr.extend_from_slice(&2235u16.to_le_bytes());
    assert_eq!(
        decode_server_message(&peer_addr).unwrap(),
        ServerMessage::GetPeerAddressResponse {
            username: "bob".to_string(),
            ip: [10, 0, 0, 5],
            port: 2234,
            obfuscated_port: Some(2235),
        }
    );

    // ConnectToPeer response including trailing u32 obfuscation fields.
    let mut connect = Vec::new();
    connect.extend_from_slice(&18u32.to_le_bytes());
    push_str(&mut connect, "bob");
    push_str(&mut connect, "F");
    push_wire_ip(&mut connect, [192, 168, 1, 9]);
    connect.extend_from_slice(&2234u32.to_le_bytes());
    connect.extend_from_slice(&777u32.to_le_bytes());
    connect.push(1);
    connect.extend_from_slice(&0u32.to_le_bytes());
    connect.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        decode_server_message(&connect).unwrap(),
        ServerMessage::ConnectToPeerIncoming {
            username: "bob".to_string(),
            conn_type: "F".to_string(),
            ip: [192, 168, 1, 9],
            port: 2234,
            token: 777,
            privileged: true,
        }
    );

    // CantConnectToPeer from the server carries only the token.
    let mut cant = Vec::new();
    cant.extend_from_slice(&1001u32.to_le_bytes());
    cant.extend_from_slice(&99u32.to_le_bytes());
    assert_eq!(
        decode_server_message(&cant).unwrap(),
        ServerMessage::CantConnectToPeer {
            token: 99,
            username: String::new(),
        }
    );
}

#[test]
fn test_search_aggregator_deduplicates_same_peer_and_folder() {
    let mut agg = SearchAggregator::new();
    let search_id = Uuid::new_v4();
    agg.register_search(7, search_id);

    let entry = SharedFileEntry {
        filename: "@@music\\Bauhaus\\01.flac".to_string(),
        size: 10_000_000,
        ext: "flac".to_string(),
        attrs: vec![],
    };
    let (_, first) = agg
        .ingest_response(7, "peer_x", std::slice::from_ref(&entry), false, 100_000, 5)
        .unwrap();
    assert_eq!(first, 1);
    // Same peer answers again with better slots: the group must be replaced, not duplicated.
    let (_, second) = agg
        .ingest_response(7, "peer_x", &[entry], true, 500_000, 0)
        .unwrap();
    assert_eq!(second, 1);

    let results = agg.get_results(search_id);
    assert_eq!(results.len(), 1);
    assert!(results[0].free_slots);
    assert_eq!(results[0].avg_speed_bps, 500_000);
}

/// LOTE N6b regression: the old «any» semantics labelled a group with 1 FLAC +
/// 2 MP3 as lossless. Now a group is lossless only when ALL its audio files are.
#[test]
fn test_search_aggregator_mixed_group_is_not_lossless() {
    let mut agg = SearchAggregator::new();
    let search_id = Uuid::new_v4();
    agg.register_search(11, search_id);

    let file = |name: &str, ext: &str, size: u64| SharedFileEntry {
        filename: name.to_string(),
        size,
        ext: ext.to_string(),
        attrs: vec![],
    };

    // Mixed group: 1 FLAC + 2 MP3 in the same folder.
    agg.ingest_response(
        11,
        "peer_mix",
        &[
            file("@@music\\Mixed\\01.flac", "flac", 30_000_000),
            file("@@music\\Mixed\\02.mp3", "mp3", 8_000_000),
            file("@@music\\Mixed\\03.mp3", "mp3", 9_000_000),
        ],
        true,
        1_000_000,
        0,
    );
    // Control group: all FLAC, same peer/slots/speed.
    agg.ingest_response(
        11,
        "peer_mix",
        &[
            file("@@music\\FlacOnly\\01.flac", "flac", 30_000_000),
            file("@@music\\FlacOnly\\02.flac", "flac", 28_000_000),
        ],
        true,
        1_000_000,
        0,
    );

    let results = agg.get_results(search_id);
    assert_eq!(results.len(), 2);
    let mixed = results
        .iter()
        .find(|g| g.folder == "@@music/Mixed")
        .unwrap();
    let flac_only = results
        .iter()
        .find(|g| g.folder == "@@music/FlacOnly")
        .unwrap();
    assert_eq!(mixed.files.len(), 3);
    assert!(
        !mixed.is_lossless,
        "mixed FLAC+MP3 group must NOT be lossless"
    );
    assert!(flac_only.is_lossless);
    // The lossless bonus (+40) must rank the all-FLAC group above the mixed one.
    assert!(flac_only.score > mixed.score);
    assert_eq!(results[0].folder, "@@music/FlacOnly");
}

/// LOTE N6b: non-audio files (`.cue`, `.log`, `.m3u`, covers) of the same
/// (username, folder) are kept as `sidecars` of the audio group instead of
/// being dropped, so enqueueing "the album" does not lose e.g. the CUE of a
/// FLAC image. Scoring/size/`is_lossless` keep using ONLY the audio files.
#[test]
fn test_search_aggregator_keeps_sidecars_per_group() {
    let mut agg = SearchAggregator::new();
    let search_id = Uuid::new_v4();
    agg.register_search(12, search_id);

    let file = |name: &str, ext: &str, size: u64| SharedFileEntry {
        filename: name.to_string(),
        size,
        ext: ext.to_string(),
        attrs: vec![],
    };

    let (_, added) = agg
        .ingest_response(
            12,
            "image_peer",
            &[
                file("@@flac\\Album\\image.flac", "flac", 400_000_000),
                file("@@flac\\Album\\image.log", "log", 4_000),
                file("@@flac\\Album\\image.cue", "cue", 2_000),
                // Sidecar in a folder WITHOUT audio: no group to attach to → dropped.
                file("@@flac\\NoAudio\\extra.m3u", "m3u", 100),
            ],
            true,
            2_000_000,
            0,
        )
        .unwrap();
    assert_eq!(added, 1, "only the folder with audio becomes a group");

    let results = agg.get_results(search_id);
    assert_eq!(results.len(), 1);
    let group = &results[0];
    // Audio untouched: only the image, lossless, size counts ONLY the audio file.
    assert_eq!(group.files.len(), 1);
    assert_eq!(group.files[0].path, "@@flac\\Album\\image.flac");
    assert!(group.is_lossless);
    assert_eq!(group.total_size_bytes, 400_000_000);
    // Sidecars of the same folder, sorted by path.
    let sidecar_paths: Vec<&str> = group.sidecars.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(
        sidecar_paths,
        vec!["@@flac\\Album\\image.cue", "@@flac\\Album\\image.log"]
    );

    // A response with only non-audio files adds no groups (sidecars never create one).
    let (_, added) = agg
        .ingest_response(
            12,
            "image_peer",
            &[file("@@flac\\OtroAlbum\\cover.jpg", "jpg", 50_000)],
            true,
            2_000_000,
            0,
        )
        .unwrap();
    assert_eq!(added, 0);

    // The same peer re-answers for the folder: the freshest group wins, sidecars included.
    agg.ingest_response(
        12,
        "image_peer",
        &[
            file("@@flac\\Album\\image.flac", "flac", 400_000_000),
            file("@@flac\\Album\\image-v2.cue", "cue", 2_100),
        ],
        true,
        2_000_000,
        0,
    );
    let results = agg.get_results(search_id);
    assert_eq!(results.len(), 1);
    let paths: Vec<&str> = results[0]
        .sidecars
        .iter()
        .map(|s| s.path.as_str())
        .collect();
    assert_eq!(paths, vec!["@@flac\\Album\\image-v2.cue"]);
}
