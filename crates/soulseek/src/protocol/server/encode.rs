use super::types::{
    CODE_ACCEPT_CHILDREN, CODE_BRANCH_LEVEL, CODE_BRANCH_ROOT, CODE_CANT_CONNECT_TO_PEER,
    CODE_CONNECT_TO_PEER, CODE_EMBEDDED_MESSAGE, CODE_FILE_SEARCH, CODE_GET_PEER_ADDRESS,
    CODE_GET_USER_STATS, CODE_GET_USER_STATUS, CODE_HAVE_NO_PARENT, CODE_JOIN_ROOM,
    CODE_LEAVE_ROOM, CODE_LOGIN, CODE_MESSAGE_ACKED, CODE_MESSAGE_USER, CODE_PARENT_MIN_SPEED,
    CODE_PARENT_SPEED_RATIO, CODE_PING, CODE_POSSIBLE_PARENTS, CODE_RELOGGED, CODE_ROOM_LIST,
    CODE_ROOM_SEARCH, CODE_SAY_CHATROOM, CODE_SEND_UPLOAD_SPEED, CODE_SET_STATUS,
    CODE_SET_WAIT_PORT, CODE_SHARED_FOLDERS_FILES, CODE_UNWATCH_USER, CODE_USER_JOINED_ROOM,
    CODE_USER_LEFT_ROOM, CODE_WATCH_USER, RoomSummaryInfo, RoomUserInfo, ServerMessage,
    login_checksum,
};
use crate::protocol::codec::{put_ip, put_string};
use bytes::{BufMut, BytesMut};

#[must_use]
#[allow(clippy::too_many_lines)]
pub fn encode_server_message(msg: &ServerMessage) -> Vec<u8> {
    let mut buf = BytesMut::with_capacity(64);
    match msg {
        ServerMessage::Login {
            username,
            password,
            version,
            minor_version,
        } => {
            buf.put_u32_le(CODE_LOGIN);
            put_string(&mut buf, username);
            put_string(&mut buf, password);
            buf.put_u32_le(*version);
            put_string(&mut buf, &login_checksum(username, password));
            buf.put_u32_le(*minor_version);
        }
        ServerMessage::LoginResponse {
            success,
            greeting,
            ip,
            checksum,
            is_supporter,
            detail,
        } => {
            buf.put_u32_le(CODE_LOGIN);
            buf.put_u8(u8::from(*success));
            put_string(&mut buf, greeting);
            if *success {
                put_ip(&mut buf, *ip);
                put_string(&mut buf, checksum);
                buf.put_u8(u8::from(*is_supporter));
            } else if let Some(detail) = detail {
                put_string(&mut buf, detail);
            }
        }
        ServerMessage::SetWaitPort { port } => {
            buf.put_u32_le(CODE_SET_WAIT_PORT);
            buf.put_u32_le(*port);
        }
        ServerMessage::WatchUser { username } => {
            buf.put_u32_le(CODE_WATCH_USER);
            put_string(&mut buf, username);
        }
        ServerMessage::WatchUserResponse {
            username,
            exists,
            stats,
        } => {
            buf.put_u32_le(CODE_WATCH_USER);
            put_string(&mut buf, username);
            buf.put_u8(u8::from(*exists));
            if *exists {
                let stats = stats.clone().unwrap_or_default();
                buf.put_u32_le(stats.status);
                buf.put_u32_le(stats.upload_speed);
                buf.put_u32_le(stats.upload_num);
                buf.put_u32_le(0); // unknown / obsolete
                buf.put_u32_le(stats.files);
                buf.put_u32_le(stats.folders);
                if !stats.country_code.is_empty() {
                    put_string(&mut buf, &stats.country_code);
                }
            }
        }
        ServerMessage::UnwatchUser { username } => {
            buf.put_u32_le(CODE_UNWATCH_USER);
            put_string(&mut buf, username);
        }
        ServerMessage::SetStatus { status } => {
            buf.put_u32_le(CODE_SET_STATUS);
            buf.put_u32_le(*status);
        }
        ServerMessage::MessageUser { username, message } => {
            buf.put_u32_le(CODE_MESSAGE_USER);
            put_string(&mut buf, username);
            put_string(&mut buf, message);
        }
        ServerMessage::PrivateMessage {
            message_id,
            timestamp,
            username,
            message,
            is_new_message,
        } => {
            buf.put_u32_le(CODE_MESSAGE_USER);
            buf.put_u32_le(*message_id);
            buf.put_u32_le(*timestamp);
            put_string(&mut buf, username);
            put_string(&mut buf, message);
            buf.put_u8(u8::from(*is_new_message));
        }
        ServerMessage::MessageAcked { message_id } => {
            buf.put_u32_le(CODE_MESSAGE_ACKED);
            buf.put_u32_le(*message_id);
        }
        ServerMessage::SayChatroom { room, message } => {
            buf.put_u32_le(CODE_SAY_CHATROOM);
            put_string(&mut buf, room);
            put_string(&mut buf, message);
        }
        ServerMessage::ChatroomMessage {
            room,
            username,
            message,
        } => {
            buf.put_u32_le(CODE_SAY_CHATROOM);
            put_string(&mut buf, room);
            put_string(&mut buf, username);
            put_string(&mut buf, message);
        }
        ServerMessage::JoinRoom { room, room_type } => {
            buf.put_u32_le(CODE_JOIN_ROOM);
            put_string(&mut buf, room);
            buf.put_u32_le(*room_type);
        }
        ServerMessage::JoinRoomResponse {
            room,
            users,
            owner,
            operators,
        } => {
            buf.put_u32_le(CODE_JOIN_ROOM);
            put_string(&mut buf, room);
            put_room_users(&mut buf, users);
            if let Some(owner) = owner {
                put_string(&mut buf, owner);
                put_string_list(&mut buf, operators);
            }
        }
        ServerMessage::LeaveRoom { room } => {
            buf.put_u32_le(CODE_LEAVE_ROOM);
            put_string(&mut buf, room);
        }
        ServerMessage::UserJoinedRoom { room, user } => {
            buf.put_u32_le(CODE_USER_JOINED_ROOM);
            put_string(&mut buf, room);
            put_string(&mut buf, &user.username);
            buf.put_u32_le(user.status);
            buf.put_u32_le(user.upload_speed);
            buf.put_u32_le(user.upload_num);
            buf.put_u32_le(0); // unknown / obsolete
            buf.put_u32_le(user.files);
            buf.put_u32_le(user.folders);
            buf.put_u32_le(u32::from(user.slots_full));
            put_string(&mut buf, &user.country_code);
        }
        ServerMessage::UserLeftRoom { room, username } => {
            buf.put_u32_le(CODE_USER_LEFT_ROOM);
            put_string(&mut buf, room);
            put_string(&mut buf, username);
        }
        ServerMessage::RoomListRequest => {
            buf.put_u32_le(CODE_ROOM_LIST);
        }
        ServerMessage::RoomListResponse {
            rooms,
            owned_private,
            member_private,
            operators,
        } => {
            buf.put_u32_le(CODE_ROOM_LIST);
            put_room_stats(&mut buf, rooms);
            put_room_stats(&mut buf, owned_private);
            put_room_stats(&mut buf, member_private);
            put_string_list(&mut buf, operators);
        }
        ServerMessage::EmbeddedMessage {
            distributed_code,
            payload,
        } => {
            buf.put_u32_le(CODE_EMBEDDED_MESSAGE);
            buf.put_u8(*distributed_code);
            buf.put_slice(payload);
        }
        ServerMessage::GetPeerAddress { username } => {
            buf.put_u32_le(CODE_GET_PEER_ADDRESS);
            put_string(&mut buf, username);
        }
        ServerMessage::GetPeerAddressResponse {
            username,
            ip,
            port,
            obfuscated_port,
        } => {
            buf.put_u32_le(CODE_GET_PEER_ADDRESS);
            put_string(&mut buf, username);
            put_ip(&mut buf, *ip);
            buf.put_u32_le(*port);
            if let Some(obfuscated_port) = obfuscated_port {
                buf.put_u32_le(0); // obfuscation type: none
                buf.put_u16_le(*obfuscated_port);
            }
        }
        ServerMessage::GetUserStatus { username } => {
            buf.put_u32_le(CODE_GET_USER_STATUS);
            put_string(&mut buf, username);
        }
        ServerMessage::GetUserStatusResponse {
            username,
            status,
            privileged,
        } => {
            buf.put_u32_le(CODE_GET_USER_STATUS);
            put_string(&mut buf, username);
            buf.put_u32_le(*status);
            buf.put_u8(u8::from(*privileged));
        }
        ServerMessage::ConnectToPeer {
            token,
            username,
            conn_type,
        } => {
            buf.put_u32_le(CODE_CONNECT_TO_PEER);
            buf.put_u32_le(*token);
            put_string(&mut buf, username);
            put_string(&mut buf, conn_type);
        }
        ServerMessage::ConnectToPeerIncoming {
            username,
            conn_type,
            ip,
            port,
            token,
            privileged,
        } => {
            buf.put_u32_le(CODE_CONNECT_TO_PEER);
            put_string(&mut buf, username);
            put_string(&mut buf, conn_type);
            put_ip(&mut buf, *ip);
            buf.put_u32_le(*port);
            buf.put_u32_le(*token);
            buf.put_u8(u8::from(*privileged));
            buf.put_u32_le(0); // obfuscation type: none
            buf.put_u32_le(0); // obfuscated port: none
        }
        ServerMessage::FileSearch { token, query } => {
            buf.put_u32_le(CODE_FILE_SEARCH);
            buf.put_u32_le(*token);
            put_string(&mut buf, query);
        }
        ServerMessage::UserSearch {
            username,
            token,
            query,
        } => {
            buf.put_u32_le(CODE_FILE_SEARCH);
            put_string(&mut buf, username);
            buf.put_u32_le(*token);
            put_string(&mut buf, query);
        }
        ServerMessage::Ping => {
            buf.put_u32_le(CODE_PING);
        }
        ServerMessage::SharedFoldersFiles { dirs, files } => {
            buf.put_u32_le(CODE_SHARED_FOLDERS_FILES);
            buf.put_u32_le(*dirs);
            buf.put_u32_le(*files);
        }
        ServerMessage::GetUserStats { username } => {
            buf.put_u32_le(CODE_GET_USER_STATS);
            put_string(&mut buf, username);
        }
        ServerMessage::GetUserStatsResponse {
            username,
            avg_speed,
            upload_num,
            files,
            dirs,
        } => {
            buf.put_u32_le(CODE_GET_USER_STATS);
            put_string(&mut buf, username);
            buf.put_u32_le(*avg_speed);
            buf.put_u32_le(*upload_num);
            buf.put_u32_le(0); // unknown / obsolete upload number
            buf.put_u32_le(*files);
            buf.put_u32_le(*dirs);
        }
        ServerMessage::Relogged => {
            buf.put_u32_le(CODE_RELOGGED);
        }
        ServerMessage::RoomSearch { room, token, query } => {
            buf.put_u32_le(CODE_ROOM_SEARCH);
            put_string(&mut buf, room);
            buf.put_u32_le(*token);
            put_string(&mut buf, query);
        }
        ServerMessage::SendUploadSpeed { speed } => {
            buf.put_u32_le(CODE_SEND_UPLOAD_SPEED);
            buf.put_u32_le(*speed);
        }
        ServerMessage::AcceptChildren { accept } => {
            buf.put_u32_le(CODE_ACCEPT_CHILDREN);
            buf.put_u8(u8::from(*accept));
        }
        ServerMessage::PossibleParents { parents } => {
            buf.put_u32_le(CODE_POSSIBLE_PARENTS);
            buf.put_u32_le(u32::try_from(parents.len()).unwrap_or(u32::MAX));
            for parent in parents {
                put_string(&mut buf, &parent.username);
                put_ip(&mut buf, parent.ip);
                buf.put_u32_le(parent.port);
            }
        }
        ServerMessage::HaveNoParent { flag } => {
            buf.put_u32_le(CODE_HAVE_NO_PARENT);
            buf.put_u8(u8::from(*flag));
        }
        ServerMessage::ParentMinSpeed { speed } => {
            buf.put_u32_le(CODE_PARENT_MIN_SPEED);
            buf.put_u32_le(*speed);
        }
        ServerMessage::ParentSpeedRatio { ratio } => {
            buf.put_u32_le(CODE_PARENT_SPEED_RATIO);
            buf.put_u32_le(*ratio);
        }
        ServerMessage::BranchLevel { level } => {
            buf.put_u32_le(CODE_BRANCH_LEVEL);
            buf.put_u32_le(*level);
        }
        ServerMessage::BranchRoot { username } => {
            buf.put_u32_le(CODE_BRANCH_ROOT);
            put_string(&mut buf, username);
        }
        ServerMessage::CantConnectToPeer { token, username } => {
            buf.put_u32_le(CODE_CANT_CONNECT_TO_PEER);
            buf.put_u32_le(*token);
            put_string(&mut buf, username);
        }
        ServerMessage::Unknown { code, payload } => {
            buf.put_u32_le(*code);
            buf.put_slice(payload);
        }
    }
    buf.to_vec()
}

fn put_string_list(buf: &mut BytesMut, items: &[String]) {
    buf.put_u32_le(u32::try_from(items.len()).unwrap_or(u32::MAX));
    for item in items {
        put_string(buf, item);
    }
}

fn put_room_users(buf: &mut BytesMut, users: &[RoomUserInfo]) {
    let count = u32::try_from(users.len()).unwrap_or(u32::MAX);
    buf.put_u32_le(count);
    for user in users {
        put_string(buf, &user.username);
    }
    buf.put_u32_le(count);
    for user in users {
        buf.put_u32_le(user.status);
    }
    buf.put_u32_le(count);
    for user in users {
        buf.put_u32_le(user.upload_speed);
        buf.put_u32_le(user.upload_num);
        buf.put_u32_le(0); // unknown / obsolete
        buf.put_u32_le(user.files);
        buf.put_u32_le(user.folders);
    }
    buf.put_u32_le(count);
    for user in users {
        buf.put_u32_le(u32::from(user.slots_full));
    }
    buf.put_u32_le(count);
    for user in users {
        put_string(buf, &user.country_code);
    }
}

fn put_room_stats(buf: &mut BytesMut, rooms: &[RoomSummaryInfo]) {
    let count = u32::try_from(rooms.len()).unwrap_or(u32::MAX);
    buf.put_u32_le(count);
    for room in rooms {
        put_string(buf, &room.name);
    }
    buf.put_u32_le(count);
    for room in rooms {
        buf.put_u32_le(room.users);
    }
}
