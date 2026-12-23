use super::types::{
    CODE_ACCEPT_CHILDREN, CODE_BRANCH_LEVEL, CODE_BRANCH_ROOT, CODE_CANT_CONNECT_TO_PEER,
    CODE_CONNECT_TO_PEER, CODE_EMBEDDED_MESSAGE, CODE_FILE_SEARCH, CODE_GET_PEER_ADDRESS,
    CODE_GET_USER_STATS, CODE_GET_USER_STATUS, CODE_HAVE_NO_PARENT, CODE_JOIN_ROOM,
    CODE_LEAVE_ROOM, CODE_LOGIN, CODE_MESSAGE_ACKED, CODE_MESSAGE_USER, CODE_PARENT_MIN_SPEED,
    CODE_PARENT_SPEED_RATIO, CODE_PING, CODE_POSSIBLE_PARENTS, CODE_RELOGGED, CODE_ROOM_LIST,
    CODE_ROOM_SEARCH, CODE_SAY_CHATROOM, CODE_SEND_UPLOAD_SPEED, CODE_SET_STATUS,
    CODE_SET_WAIT_PORT, CODE_SHARED_FOLDERS_FILES, CODE_UNWATCH_USER, CODE_USER_JOINED_ROOM,
    CODE_USER_LEFT_ROOM, CODE_WATCH_USER, CONNECT_TO_PEER_MIN_RESPONSE_LEN,
    CONNECT_TO_PEER_OBFUSCATION_LEN, GET_PEER_ADDRESS_OBFUSCATION_LEN, PossibleParent,
    RoomSummaryInfo, RoomUserInfo, ServerMessage, WatchedUserStats,
};
use crate::protocol::codec::{
    MAX_COLLECTION_ITEMS, get_ip, get_string, get_u8_checked, get_u32_checked,
};
use bytes::Buf;
use soulcrate_core::{CoreError, CoreResult};

/// Attempts to decode a `Login` response (`success` flag + MOTD/reason). Returns
/// `Ok(None)` when the payload instead matches a `Login` request.
fn try_decode_login_response(payload: &[u8]) -> Option<ServerMessage> {
    let mut probe = payload;
    let first = *probe.first()?;
    if first > 1 {
        return None;
    }
    let success = probe.get_u8() != 0;

    let greeting = get_string(&mut probe).ok()?;

    if !success {
        let detail = if probe.is_empty() {
            None
        } else {
            let detail = get_string(&mut probe).ok()?;
            if !probe.is_empty() {
                return None;
            }
            Some(detail)
        };
        return Some(ServerMessage::LoginResponse {
            success: false,
            greeting,
            ip: [0, 0, 0, 0],
            checksum: String::new(),
            is_supporter: false,
            detail,
        });
    }

    // Success layout: ip(4) + checksum string + is_supporter(bool)
    let ip = get_ip(&mut probe, "login ip").ok()?;
    let checksum = get_string(&mut probe).ok()?;
    let is_supporter = if probe.is_empty() {
        false
    } else {
        let flag = get_u8_checked(&mut probe, "login supporter").ok()?;
        if !probe.is_empty() {
            return None;
        }
        flag != 0
    };

    Some(ServerMessage::LoginResponse {
        success: true,
        greeting,
        ip,
        checksum,
        is_supporter,
        detail: None,
    })
}

fn decode_login_request(mut payload: &[u8]) -> CoreResult<ServerMessage> {
    let username = get_string(&mut payload)?;
    let password = get_string(&mut payload)?;
    let version = get_u32_checked(&mut payload, "login version")?;
    let _checksum = get_string(&mut payload)?;
    let minor_version = if payload.remaining() >= 4 {
        payload.get_u32_le()
    } else {
        0
    };
    Ok(ServerMessage::Login {
        username,
        password,
        version,
        minor_version,
    })
}

fn decode_connect_to_peer(mut payload: &[u8]) -> CoreResult<ServerMessage> {
    // Response layout (`ConnectToPeerIncoming`): username, conn_type, ip, port, token,
    // privileged, [obfuscation type, obfuscated port].
    let mut probe = payload;
    let incoming = match (get_string(&mut probe), get_string(&mut probe)) {
        (Ok(username), Ok(conn_type))
            if probe.remaining() == CONNECT_TO_PEER_MIN_RESPONSE_LEN
                || probe.remaining()
                    >= CONNECT_TO_PEER_MIN_RESPONSE_LEN + CONNECT_TO_PEER_OBFUSCATION_LEN =>
        {
            let ip = get_ip(&mut probe, "ConnectToPeer ip")?;
            let port = get_u32_checked(&mut probe, "ConnectToPeer port")?;
            let token = get_u32_checked(&mut probe, "ConnectToPeer token")?;
            let privileged = get_u8_checked(&mut probe, "ConnectToPeer privileged")? != 0;
            Some(ServerMessage::ConnectToPeerIncoming {
                username,
                conn_type,
                ip,
                port,
                token,
                privileged,
            })
        }
        _ => None,
    };
    if let Some(msg) = incoming {
        return Ok(msg);
    }

    let token = get_u32_checked(&mut payload, "ConnectToPeer token")?;
    let username = get_string(&mut payload)?;
    let conn_type = get_string(&mut payload)?;
    Ok(ServerMessage::ConnectToPeer {
        token,
        username,
        conn_type,
    })
}

fn decode_file_search(mut payload: &[u8]) -> CoreResult<ServerMessage> {
    // Request layout: token, query.
    let mut probe = payload;
    if let (Ok(token), Ok(query)) = (
        get_u32_checked(&mut probe, "FileSearch token"),
        get_string(&mut probe),
    ) && probe.is_empty()
    {
        return Ok(ServerMessage::FileSearch { token, query });
    }

    // Server-driven search (`UserSearch`/`RoomSearch`): username, token, query.
    let username = get_string(&mut payload)?;
    let token = get_u32_checked(&mut payload, "UserSearch token")?;
    let query = get_string(&mut payload)?;
    Ok(ServerMessage::UserSearch {
        username,
        token,
        query,
    })
}

fn decode_watch_user(mut payload: &[u8]) -> CoreResult<ServerMessage> {
    let username = get_string(&mut payload)?;
    if payload.is_empty() {
        return Ok(ServerMessage::WatchUser { username });
    }
    let exists = get_u8_checked(&mut payload, "WatchUser exists")? != 0;
    if !exists {
        return Ok(ServerMessage::WatchUserResponse {
            username,
            exists: false,
            stats: None,
        });
    }
    let status = get_u32_checked(&mut payload, "WatchUser status")?;
    let upload_speed = get_u32_checked(&mut payload, "WatchUser upload speed")?;
    let upload_num = get_u32_checked(&mut payload, "WatchUser upload number")?;
    let _unknown = get_u32_checked(&mut payload, "WatchUser unknown")?;
    let files = get_u32_checked(&mut payload, "WatchUser files")?;
    let folders = get_u32_checked(&mut payload, "WatchUser folders")?;
    let country_code = if payload.remaining() >= 4 {
        get_string(&mut payload).unwrap_or_default()
    } else {
        String::new()
    };
    Ok(ServerMessage::WatchUserResponse {
        username,
        exists: true,
        stats: Some(WatchedUserStats {
            status,
            upload_speed,
            upload_num,
            files,
            folders,
            country_code,
        }),
    })
}

fn get_string_list(payload: &mut &[u8]) -> CoreResult<Vec<String>> {
    let count = get_u32_checked(payload, "string list count")? as usize;
    if count > MAX_COLLECTION_ITEMS {
        return Err(CoreError::Network(format!(
            "string list count {count} exceeds maximum"
        )));
    }
    let mut items = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        items.push(get_string(payload)?);
    }
    Ok(items)
}

fn get_room_users(payload: &mut &[u8]) -> CoreResult<Vec<RoomUserInfo>> {
    let count = get_u32_checked(payload, "room user count")? as usize;
    if count > MAX_COLLECTION_ITEMS {
        return Err(CoreError::Network(format!(
            "room user count {count} exceeds maximum"
        )));
    }
    let mut usernames = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        usernames.push(get_string(payload)?);
    }
    let mut users: Vec<RoomUserInfo> = usernames
        .into_iter()
        .map(|username| RoomUserInfo {
            username,
            ..RoomUserInfo::default()
        })
        .collect();

    let status_count = get_u32_checked(payload, "room status count")? as usize;
    for user in users.iter_mut().take(status_count) {
        user.status = get_u32_checked(payload, "room user status")?;
    }
    let user_stats_count = get_u32_checked(payload, "room stats count")? as usize;
    for user in users.iter_mut().take(user_stats_count) {
        user.upload_speed = get_u32_checked(payload, "room user upload speed")?;
        user.upload_num = get_u32_checked(payload, "room user upload number")?;
        let _unknown = get_u32_checked(payload, "room user unknown")?;
        user.files = get_u32_checked(payload, "room user files")?;
        user.folders = get_u32_checked(payload, "room user folders")?;
    }
    let slots_count = get_u32_checked(payload, "room slots count")? as usize;
    for user in users.iter_mut().take(slots_count) {
        user.slots_full = get_u32_checked(payload, "room user slots full")? != 0;
    }
    let country_count = get_u32_checked(payload, "room country count")? as usize;
    for user in users.iter_mut().take(country_count) {
        user.country_code = get_string(payload)?;
    }
    Ok(users)
}

fn get_room_stats(payload: &mut &[u8]) -> CoreResult<Vec<RoomSummaryInfo>> {
    let count = get_u32_checked(payload, "room stats count")? as usize;
    if count > MAX_COLLECTION_ITEMS {
        return Err(CoreError::Network(format!(
            "room stats count {count} exceeds maximum"
        )));
    }
    let mut names = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        names.push(get_string(payload)?);
    }
    let mut rooms: Vec<RoomSummaryInfo> = names
        .into_iter()
        .map(|name| RoomSummaryInfo { name, users: 0 })
        .collect();
    let users_count = get_u32_checked(payload, "room directory users count")? as usize;
    for room in rooms.iter_mut().take(users_count) {
        room.users = get_u32_checked(payload, "room directory users")?;
    }
    Ok(rooms)
}

fn decode_say_chatroom(payload: &[u8]) -> CoreResult<ServerMessage> {
    // Received chat-room message: room, username, message.
    let mut probe = payload;
    if let (Ok(room), Ok(username), Ok(message)) = (
        get_string(&mut probe),
        get_string(&mut probe),
        get_string(&mut probe),
    ) && probe.is_empty()
    {
        return Ok(ServerMessage::ChatroomMessage {
            room,
            username,
            message,
        });
    }
    let mut rest = payload;
    let room = get_string(&mut rest)?;
    let message = get_string(&mut rest)?;
    Ok(ServerMessage::SayChatroom { room, message })
}

fn decode_join_room(payload: &[u8]) -> ServerMessage {
    let raw = payload.to_vec();
    let mut cursor = payload;
    let Ok(room) = get_string(&mut cursor) else {
        return ServerMessage::Unknown {
            code: CODE_JOIN_ROOM,
            payload: raw,
        };
    };
    if cursor.len() == 4 {
        let room_type = u32::from_le_bytes([cursor[0], cursor[1], cursor[2], cursor[3]]);
        return ServerMessage::JoinRoom { room, room_type };
    }
    let parsed = (|| -> CoreResult<(Vec<RoomUserInfo>, Option<String>, Vec<String>)> {
        let users = get_room_users(&mut cursor)?;
        let (owner, operators) = if cursor.remaining() >= 4 {
            let owner = get_string(&mut cursor)?;
            let operators = get_string_list(&mut cursor)?;
            (Some(owner), operators)
        } else {
            (None, Vec::new())
        };
        Ok((users, owner, operators))
    })();
    match parsed {
        Ok((users, owner, operators)) => ServerMessage::JoinRoomResponse {
            room,
            users,
            owner,
            operators,
        },
        Err(_) => ServerMessage::Unknown {
            code: CODE_JOIN_ROOM,
            payload: raw,
        },
    }
}

fn decode_user_joined_room(payload: &[u8]) -> CoreResult<ServerMessage> {
    let raw = payload.to_vec();
    let mut cursor = payload;
    let parsed = (|| -> CoreResult<ServerMessage> {
        let room = get_string(&mut cursor)?;
        let username = get_string(&mut cursor)?;
        let status = get_u32_checked(&mut cursor, "UserJoinedRoom status")?;
        let upload_speed = get_u32_checked(&mut cursor, "UserJoinedRoom upload speed")?;
        let upload_num = get_u32_checked(&mut cursor, "UserJoinedRoom upload number")?;
        let _unknown = get_u32_checked(&mut cursor, "UserJoinedRoom unknown")?;
        let files = get_u32_checked(&mut cursor, "UserJoinedRoom files")?;
        let folders = get_u32_checked(&mut cursor, "UserJoinedRoom folders")?;
        let slots_full = get_u32_checked(&mut cursor, "UserJoinedRoom slots full")? != 0;
        let country_code = if cursor.remaining() >= 4 {
            get_string(&mut cursor).unwrap_or_default()
        } else {
            String::new()
        };
        Ok(ServerMessage::UserJoinedRoom {
            room,
            user: RoomUserInfo {
                username,
                status,
                upload_speed,
                upload_num,
                files,
                folders,
                slots_full,
                country_code,
            },
        })
    })();
    parsed.or(Ok(ServerMessage::Unknown {
        code: CODE_USER_JOINED_ROOM,
        payload: raw,
    }))
}

fn decode_room_list(payload: &[u8]) -> CoreResult<ServerMessage> {
    let raw = payload.to_vec();
    let mut cursor = payload;
    let parsed = (|| -> CoreResult<ServerMessage> {
        let rooms = get_room_stats(&mut cursor)?;
        let owned_private = get_room_stats(&mut cursor)?;
        let member_private = get_room_stats(&mut cursor)?;
        let operators = get_string_list(&mut cursor)?;
        Ok(ServerMessage::RoomListResponse {
            rooms,
            owned_private,
            member_private,
            operators,
        })
    })();
    parsed.or(Ok(ServerMessage::Unknown {
        code: CODE_ROOM_LIST,
        payload: raw,
    }))
}

fn decode_message_user(payload: &[u8]) -> CoreResult<ServerMessage> {
    // Received private message: id, timestamp, username, message, is_new.
    let mut probe = payload;
    if let (Ok(message_id), Ok(timestamp), Ok(username), Ok(message), Ok(is_new)) = (
        get_u32_checked(&mut probe, "MessageUser id"),
        get_u32_checked(&mut probe, "MessageUser timestamp"),
        get_string(&mut probe),
        get_string(&mut probe),
        get_u8_checked(&mut probe, "MessageUser is_new"),
    ) && probe.is_empty()
    {
        return Ok(ServerMessage::PrivateMessage {
            message_id,
            timestamp,
            username,
            message,
            is_new_message: is_new != 0,
        });
    }

    let mut rest = payload;
    let username = get_string(&mut rest)?;
    let message = get_string(&mut rest)?;
    Ok(ServerMessage::MessageUser { username, message })
}
#[allow(clippy::too_many_lines)]
pub fn decode_server_message(mut payload: &[u8]) -> CoreResult<ServerMessage> {
    if payload.remaining() < 4 {
        return Err(CoreError::Network("empty server frame".to_string()));
    }
    let code = payload.get_u32_le();
    match code {
        CODE_LOGIN => {
            if let Some(resp) = try_decode_login_response(payload) {
                return Ok(resp);
            }
            decode_login_request(payload)
        }
        CODE_SET_WAIT_PORT => Ok(ServerMessage::SetWaitPort {
            port: get_u32_checked(&mut payload, "SetWaitPort")?,
        }),
        CODE_WATCH_USER => decode_watch_user(payload),
        CODE_UNWATCH_USER => Ok(ServerMessage::UnwatchUser {
            username: get_string(&mut payload)?,
        }),
        CODE_MESSAGE_USER => decode_message_user(payload),
        CODE_MESSAGE_ACKED => Ok(ServerMessage::MessageAcked {
            message_id: get_u32_checked(&mut payload, "MessageAcked id")?,
        }),
        CODE_SET_STATUS => Ok(ServerMessage::SetStatus {
            status: get_u32_checked(&mut payload, "SetStatus")?,
        }),
        CODE_SAY_CHATROOM => decode_say_chatroom(payload),
        CODE_JOIN_ROOM => Ok(decode_join_room(payload)),
        CODE_LEAVE_ROOM => Ok(ServerMessage::LeaveRoom {
            room: get_string(&mut payload)?,
        }),
        CODE_USER_JOINED_ROOM => decode_user_joined_room(payload),
        CODE_USER_LEFT_ROOM => Ok(ServerMessage::UserLeftRoom {
            room: get_string(&mut payload)?,
            username: get_string(&mut payload)?,
        }),
        CODE_ROOM_LIST => {
            if payload.is_empty() {
                Ok(ServerMessage::RoomListRequest)
            } else {
                decode_room_list(payload)
            }
        }
        CODE_EMBEDDED_MESSAGE => {
            let distributed_code = get_u8_checked(&mut payload, "EmbeddedMessage code")?;
            Ok(ServerMessage::EmbeddedMessage {
                distributed_code,
                payload: payload.to_vec(),
            })
        }
        CODE_GET_PEER_ADDRESS => {
            let username = get_string(&mut payload)?;
            if payload.remaining() == 0 {
                return Ok(ServerMessage::GetPeerAddress { username });
            }
            let ip = get_ip(&mut payload, "GetPeerAddress ip")?;
            let port = get_u32_checked(&mut payload, "GetPeerAddress port")?;
            let obfuscated_port = if payload.remaining() >= GET_PEER_ADDRESS_OBFUSCATION_LEN {
                let _obfuscation = get_u32_checked(&mut payload, "GetPeerAddress obfuscation")?;
                Some(payload.get_u16_le())
            } else {
                None
            };
            Ok(ServerMessage::GetPeerAddressResponse {
                username,
                ip,
                port,
                obfuscated_port,
            })
        }
        CODE_GET_USER_STATUS => {
            let username = get_string(&mut payload)?;
            if payload.remaining() >= 5 {
                let status = payload.get_u32_le();
                let privileged = payload.get_u8() != 0;
                Ok(ServerMessage::GetUserStatusResponse {
                    username,
                    status,
                    privileged,
                })
            } else {
                Ok(ServerMessage::GetUserStatus { username })
            }
        }
        CODE_CONNECT_TO_PEER => decode_connect_to_peer(payload),
        CODE_FILE_SEARCH => decode_file_search(payload),
        CODE_PING => Ok(ServerMessage::Ping),
        CODE_SHARED_FOLDERS_FILES => {
            let dirs = get_u32_checked(&mut payload, "SharedFoldersFiles dirs")?;
            let files = get_u32_checked(&mut payload, "SharedFoldersFiles files")?;
            Ok(ServerMessage::SharedFoldersFiles { dirs, files })
        }
        CODE_GET_USER_STATS => {
            let username = get_string(&mut payload)?;
            if payload.remaining() >= 20 {
                let avg_speed = payload.get_u32_le();
                let upload_num = payload.get_u32_le();
                let _unknown = payload.get_u32_le();
                let files = payload.get_u32_le();
                let dirs = payload.get_u32_le();
                Ok(ServerMessage::GetUserStatsResponse {
                    username,
                    avg_speed,
                    upload_num,
                    files,
                    dirs,
                })
            } else {
                Ok(ServerMessage::GetUserStats { username })
            }
        }
        CODE_ROOM_SEARCH => Ok(ServerMessage::RoomSearch {
            room: get_string(&mut payload)?,
            token: get_u32_checked(&mut payload, "RoomSearch token")?,
            query: get_string(&mut payload)?,
        }),
        CODE_SEND_UPLOAD_SPEED => Ok(ServerMessage::SendUploadSpeed {
            speed: get_u32_checked(&mut payload, "SendUploadSpeed")?,
        }),
        CODE_ACCEPT_CHILDREN => Ok(ServerMessage::AcceptChildren {
            accept: get_u8_checked(&mut payload, "AcceptChildren")? != 0,
        }),
        CODE_POSSIBLE_PARENTS => {
            let count = get_u32_checked(&mut payload, "PossibleParents count")? as usize;
            crate::protocol::codec::check_collection_count(count, "PossibleParents")?;
            let mut parents = Vec::with_capacity(count);
            for _ in 0..count {
                let username = get_string(&mut payload)?;
                let ip = get_ip(&mut payload, "PossibleParents ip")?;
                let port = get_u32_checked(&mut payload, "PossibleParents port")?;
                parents.push(PossibleParent { username, ip, port });
            }
            Ok(ServerMessage::PossibleParents { parents })
        }
        CODE_RELOGGED => Ok(ServerMessage::Relogged),
        CODE_HAVE_NO_PARENT => Ok(ServerMessage::HaveNoParent {
            flag: get_u8_checked(&mut payload, "HaveNoParent")? != 0,
        }),
        CODE_PARENT_MIN_SPEED => Ok(ServerMessage::ParentMinSpeed {
            speed: get_u32_checked(&mut payload, "ParentMinSpeed")?,
        }),
        CODE_PARENT_SPEED_RATIO => Ok(ServerMessage::ParentSpeedRatio {
            ratio: get_u32_checked(&mut payload, "ParentSpeedRatio")?,
        }),
        CODE_BRANCH_LEVEL => Ok(ServerMessage::BranchLevel {
            level: get_u32_checked(&mut payload, "BranchLevel")?,
        }),
        CODE_BRANCH_ROOT => Ok(ServerMessage::BranchRoot {
            username: get_string(&mut payload)?,
        }),
        CODE_CANT_CONNECT_TO_PEER => {
            let token = get_u32_checked(&mut payload, "CantConnectToPeer token")?;
            // The server sends the token only; clients sending this message also include
            // the username, so accept it when present and complete.
            let username = if payload.remaining() >= 4 {
                let mut probe = payload;
                get_string(&mut probe)
                    .ok()
                    .filter(|_| probe.remaining() == 0)
                    .unwrap_or_default()
            } else {
                String::new()
            };
            Ok(ServerMessage::CantConnectToPeer { token, username })
        }
        other => Ok(ServerMessage::Unknown {
            code: other,
            payload: payload.to_vec(),
        }),
    }
}
