pub(super) const CODE_LOGIN: u32 = 1;
pub(super) const CODE_SET_WAIT_PORT: u32 = 2;
pub(super) const CODE_GET_PEER_ADDRESS: u32 = 3;
pub(super) const CODE_WATCH_USER: u32 = 5;
pub(super) const CODE_UNWATCH_USER: u32 = 6;
pub(super) const CODE_GET_USER_STATUS: u32 = 7;
pub(super) const CODE_SAY_CHATROOM: u32 = 13;
pub(super) const CODE_JOIN_ROOM: u32 = 14;
pub(super) const CODE_LEAVE_ROOM: u32 = 15;
pub(super) const CODE_USER_JOINED_ROOM: u32 = 16;
pub(super) const CODE_USER_LEFT_ROOM: u32 = 17;
pub(super) const CODE_CONNECT_TO_PEER: u32 = 18;
pub(super) const CODE_MESSAGE_USER: u32 = 22;
pub(super) const CODE_MESSAGE_ACKED: u32 = 23;
pub(super) const CODE_FILE_SEARCH: u32 = 26;
pub(super) const CODE_SET_STATUS: u32 = 28;
pub(super) const CODE_ROOM_LIST: u32 = 64;
pub(super) const CODE_EMBEDDED_MESSAGE: u32 = 93;
pub(super) const CODE_ACCEPT_CHILDREN: u32 = 100;
pub(super) const CODE_POSSIBLE_PARENTS: u32 = 102;
pub(super) const CODE_ROOM_SEARCH: u32 = 120;
pub(super) const CODE_SEND_UPLOAD_SPEED: u32 = 121;
pub(super) const CODE_PING: u32 = 32;
pub(super) const CODE_SHARED_FOLDERS_FILES: u32 = 35;
pub(super) const CODE_GET_USER_STATS: u32 = 36;
pub(super) const CODE_RELOGGED: u32 = 41;
pub(super) const CODE_HAVE_NO_PARENT: u32 = 71;
pub(super) const CODE_PARENT_MIN_SPEED: u32 = 83;
pub(super) const CODE_PARENT_SPEED_RATIO: u32 = 84;
pub(super) const CODE_BRANCH_LEVEL: u32 = 126;
pub(super) const CODE_BRANCH_ROOT: u32 = 127;
pub(super) const CODE_CANT_CONNECT_TO_PEER: u32 = 1001;

/// Size of the trailing obfuscation fields on `ConnectToPeer` responses
/// (`uint32 obfuscation type` + `uint32 obfuscated port`).
pub(super) const CONNECT_TO_PEER_OBFUSCATION_LEN: usize = 8;
/// Minimum payload of a `ConnectToPeer` response excluding obfuscation fields
/// (ip + port + token + privileged).
pub(super) const CONNECT_TO_PEER_MIN_RESPONSE_LEN: usize = 13;
/// Size of the trailing obfuscation fields on `GetPeerAddress` responses
/// (`uint32 obfuscation type` + `uint16 obfuscated port`).
pub(super) const GET_PEER_ADDRESS_OBFUSCATION_LEN: usize = 6;

/// Computes the login checksum: lowercase hex MD5 of `username + password`.
#[must_use]
pub fn login_checksum(username: &str, password: &str) -> String {
    format!("{:x}", md5::compute(format!("{username}{password}")))
}

/// Presence and stats included in a `WatchUser` response.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchedUserStats {
    /// `0` offline, `1` away, `2` online.
    pub status: u32,
    pub upload_speed: u32,
    pub upload_num: u32,
    pub files: u32,
    pub folders: u32,
    pub country_code: String,
}

/// A user entry of a chat room (`JoinRoom` response / `UserJoinedRoom`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoomUserInfo {
    pub username: String,
    pub status: u32,
    pub upload_speed: u32,
    pub upload_num: u32,
    pub files: u32,
    pub folders: u32,
    pub slots_full: bool,
    pub country_code: String,
}

/// A room entry of the server room directory (`RoomList`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoomSummaryInfo {
    pub name: String,
    pub users: u32,
}

/// A candidate distributed-network parent advertised by the server (`PossibleParents`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PossibleParent {
    pub username: String,
    pub ip: [u8; 4],
    pub port: u32,
}

/// Messages exchanged with the Soulseek server (both directions).
///
/// Some message codes double as request and response (`Login`/`LoginResponse`,
/// `GetPeerAddress`, `ConnectToPeer`, ...). The decoder distinguishes them by validating
/// the payload against each documented layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerMessage {
    Login {
        username: String,
        password: String,
        version: u32,
        minor_version: u32,
    },
    LoginResponse {
        success: bool,
        /// MOTD on success, rejection reason on failure.
        greeting: String,
        /// Our public IPv4 address as network-order octets.
        ip: [u8; 4],
        /// MD5 hex digest of the password chosen by the server.
        checksum: String,
        is_supporter: bool,
        /// Extra detail sent for `INVALIDUSERNAME` rejections.
        detail: Option<String>,
    },
    SetWaitPort {
        port: u32,
    },
    /// Subscribes us to status changes of `username` (added-users list).
    WatchUser {
        username: String,
    },
    /// Server response to `WatchUser`.
    WatchUserResponse {
        username: String,
        exists: bool,
        stats: Option<WatchedUserStats>,
    },
    UnwatchUser {
        username: String,
    },
    /// Sets our own status (`1` away, `2` online).
    SetStatus {
        status: u32,
    },
    /// Sends a private chat message to `username`.
    MessageUser {
        username: String,
        message: String,
    },
    /// Private chat message received from the server.
    PrivateMessage {
        message_id: u32,
        timestamp: u32,
        username: String,
        message: String,
        is_new_message: bool,
    },
    /// Acknowledges receipt of a private message.
    MessageAcked {
        message_id: u32,
    },
    /// Sends a message to a chat room.
    SayChatroom {
        room: String,
        message: String,
    },
    /// A chat-room message received from the server.
    ChatroomMessage {
        room: String,
        username: String,
        message: String,
    },
    /// Requests joining (or creating) a chat room.
    JoinRoom {
        room: String,
        room_type: u32,
    },
    /// Server response with the room user list (and owner/operators for private rooms).
    JoinRoomResponse {
        room: String,
        users: Vec<RoomUserInfo>,
        owner: Option<String>,
        operators: Vec<String>,
    },
    /// Leaves a chat room (sent by us and echoed by the server).
    LeaveRoom {
        room: String,
    },
    UserJoinedRoom {
        room: String,
        user: RoomUserInfo,
    },
    UserLeftRoom {
        room: String,
        username: String,
    },
    /// Requests the public room directory.
    RoomListRequest,
    RoomListResponse {
        rooms: Vec<RoomSummaryInfo>,
        owned_private: Vec<RoomSummaryInfo>,
        member_private: Vec<RoomSummaryInfo>,
        operators: Vec<String>,
    },
    /// Server-embedded distributed network message (server code 93).
    EmbeddedMessage {
        distributed_code: u8,
        payload: Vec<u8>,
    },
    GetPeerAddress {
        username: String,
    },
    GetPeerAddressResponse {
        username: String,
        ip: [u8; 4],
        port: u32,
        obfuscated_port: Option<u16>,
    },
    GetUserStatus {
        username: String,
    },
    GetUserStatusResponse {
        username: String,
        status: u32,
        privileged: bool,
    },
    ConnectToPeer {
        token: u32,
        username: String,
        conn_type: String,
    },
    ConnectToPeerIncoming {
        username: String,
        conn_type: String,
        ip: [u8; 4],
        port: u32,
        token: u32,
        privileged: bool,
    },
    FileSearch {
        token: u32,
        query: String,
    },
    /// Server-driven search request (`UserSearch` / `RoomSearch`).
    UserSearch {
        username: String,
        token: u32,
        query: String,
    },
    Ping,
    SharedFoldersFiles {
        dirs: u32,
        files: u32,
    },
    GetUserStats {
        username: String,
    },
    GetUserStatsResponse {
        username: String,
        avg_speed: u32,
        upload_num: u32,
        files: u32,
        dirs: u32,
    },
    Relogged,
    HaveNoParent {
        flag: bool,
    },
    /// Searches the shares of users who joined a chat room (server code 120).
    RoomSearch {
        room: String,
        token: u32,
        query: String,
    },
    /// Reports the average speed of a finished upload to the server (server code 121).
    SendUploadSpeed {
        speed: u32,
    },
    /// Tells the server whether we are willing to accept distributed child nodes.
    AcceptChildren {
        accept: bool,
    },
    /// List of candidate distributed parents sent by the server (server code 102).
    PossibleParents {
        parents: Vec<PossibleParent>,
    },
    ParentMinSpeed {
        speed: u32,
    },
    ParentSpeedRatio {
        ratio: u32,
    },
    BranchLevel {
        level: u32,
    },
    BranchRoot {
        username: String,
    },
    CantConnectToPeer {
        token: u32,
        username: String,
    },
    Unknown {
        code: u32,
        payload: Vec<u8>,
    },
}
