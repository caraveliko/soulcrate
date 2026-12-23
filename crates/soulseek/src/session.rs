//! Soulseek server session lifecycle: login, keepalive, dispatch and reconnection.

use crate::config::SoulseekClientConfig;
use crate::peer_manager::PeerManager;
use crate::protocol::{
    FrameReader, PeerConnType, RoomUserInfo, ServerMessage, USER_STATUS_OFFLINE,
    decode_server_message, encode_server_message, read_frame, write_frame,
};
use soulcrate_core::{
    AppEvent, CoreError, CoreResult, EventBus, LibraryRepository, SoulseekContact,
    SoulseekCredentials, SoulseekRoom, SoulseekRoomSummary, SoulseekRoomUser,
};
use soulcrate_db::SqliteDb;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// Pending `GetPeerAddress` requests keyed by lowercase username.
pub(crate) type PeerAddressWaiters =
    Arc<Mutex<HashMap<String, Vec<oneshot::Sender<Option<SocketAddr>>>>>>;

/// Details extracted from a successful `LoginResponse`.
#[derive(Debug, Clone)]
pub(crate) struct LoginInfo {
    pub motd: String,
    pub ip: [u8; 4],
    pub is_supporter: bool,
}

/// Normalizes a Soulseek username for use as a case-insensitive map key.
#[must_use]
pub(crate) fn normalize_username(username: &str) -> String {
    username.trim().to_ascii_lowercase()
}

/// Connects to the Soulseek server, performs the `Login` exchange and returns the
/// authenticated stream together with the parsed login details.
pub(crate) async fn open_server_session(
    creds: &SoulseekCredentials,
    config: &SoulseekClientConfig,
) -> CoreResult<(TcpStream, LoginInfo)> {
    let server_addr = creds.server_addr.trim();
    if server_addr.is_empty() {
        return Err(CoreError::InvalidInput(
            "Soulseek server address cannot be empty".to_string(),
        ));
    }
    if creds.username.trim().is_empty() {
        return Err(CoreError::InvalidInput(
            "Soulseek username cannot be empty".to_string(),
        ));
    }

    let mut stream = tokio::time::timeout(config.connect_timeout, TcpStream::connect(server_addr))
        .await
        .map_err(|_| {
            CoreError::Network(format!(
                "timeout connecting to Soulseek server {server_addr}"
            ))
        })??;
    let _ = stream.set_nodelay(true);

    let login = ServerMessage::Login {
        username: creds.username.trim().to_string(),
        password: creds.password.clone(),
        version: config.client_version,
        minor_version: config.client_minor_version,
    };
    write_frame(&mut stream, &encode_server_message(&login)).await?;

    let ack_bytes = tokio::time::timeout(config.login_timeout, read_frame(&mut stream))
        .await
        .map_err(|_| {
            CoreError::Network("timeout waiting for Soulseek login response".to_string())
        })??
        .ok_or_else(|| {
            CoreError::Network("Soulseek server closed the connection during login".to_string())
        })?;

    match decode_server_message(&ack_bytes)? {
        ServerMessage::LoginResponse {
            success: true,
            greeting,
            ip,
            is_supporter,
            ..
        } => Ok((
            stream,
            LoginInfo {
                motd: greeting,
                ip,
                is_supporter,
            },
        )),
        ServerMessage::LoginResponse {
            success: false,
            greeting,
            detail,
            ..
        } => {
            let mut message = format!("Soulseek login rejected: {greeting}");
            if let Some(detail) = detail
                && !detail.is_empty()
            {
                message.push_str(" (");
                message.push_str(&detail);
                message.push(')');
            }
            Err(CoreError::Network(message))
        }
        other => Err(CoreError::Network(format!(
            "unexpected response during Soulseek login: {other:?}"
        ))),
    }
}
/// Shared state used by the background session supervisor.
pub(crate) struct SessionContext {
    pub bus: EventBus,
    pub db: SqliteDb,
    pub config: Arc<SoulseekClientConfig>,
    pub peer_manager: Arc<PeerManager>,
    pub outbound: Arc<Mutex<Option<mpsc::Sender<ServerMessage>>>>,
    pub peer_address_waiters: PeerAddressWaiters,
    pub creds: SoulseekCredentials,
    pub listener_port: u16,
    pub cancel: CancellationToken,
    /// One-shot signal used by `connect()` to know the outbound channel is installed.
    pub ready: Mutex<Option<oneshot::Sender<()>>>,
}

/// Clears the outbound channel, publishing `SoulseekConnectionChanged { connected: false }`
/// only if a connection was actually established.
pub(crate) async fn clear_outbound(
    outbound: &Mutex<Option<mpsc::Sender<ServerMessage>>>,
    bus: &EventBus,
) {
    let had_sender = outbound.lock().await.take().is_some();
    if had_sender {
        bus.publish(AppEvent::SoulseekConnectionChanged {
            connected: false,
            username: None,
        });
    }
}

/// Starts the background supervisor that drives `stream` (an authenticated connection)
/// and reconnects with exponential backoff until `cancel` is triggered.
pub(crate) fn spawn_supervisor(ctx: SessionContext, stream: TcpStream) {
    tokio::spawn(async move {
        run(ctx, stream).await;
    });
}

enum DisconnectReason {
    Cancelled,
    Relogged,
    Io(String),
}

async fn run(ctx: SessionContext, initial_stream: TcpStream) {
    let mut next_stream = Some(initial_stream);
    let mut reconnect_attempt = 0u32;

    loop {
        if ctx.cancel.is_cancelled() {
            break;
        }

        let stream = if let Some(stream) = next_stream.take() {
            stream
        } else {
            let Some(backoff) = ctx.config.reconnect else {
                break;
            };
            let delay = backoff.delay_for_attempt(reconnect_attempt);
            reconnect_attempt = reconnect_attempt.saturating_add(1);
            tokio::select! {
                () = ctx.cancel.cancelled() => break,
                () = tokio::time::sleep(delay) => {}
            }
            match open_server_session(&ctx.creds, &ctx.config).await {
                Ok((stream, info)) => {
                    tracing::info!(
                        user = %ctx.creds.username,
                        motd = %info.motd,
                        supporter = info.is_supporter,
                        "reconnected to Soulseek server"
                    );
                    stream
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Soulseek reconnect attempt failed");
                    continue;
                }
            }
        };

        let reason = serve_connected(&ctx, stream).await;
        clear_outbound(&ctx.outbound, &ctx.bus).await;

        if ctx.cancel.is_cancelled() {
            break;
        }
        match reason {
            DisconnectReason::Cancelled => break,
            DisconnectReason::Relogged => {
                tracing::warn!("Soulseek session relogged from another location");
                if ctx.config.reconnect.is_none() {
                    break;
                }
            }
            DisconnectReason::Io(error) => {
                tracing::warn!(error = %error, "Soulseek server connection lost");
                if ctx.config.reconnect.is_none() {
                    break;
                }
            }
        }
    }

    clear_outbound(&ctx.outbound, &ctx.bus).await;
}
async fn send_post_login_handshake(
    writer: &mut OwnedWriteHalf,
    ctx: &SessionContext,
) -> CoreResult<()> {
    let wait_port = ServerMessage::SetWaitPort {
        port: u32::from(ctx.listener_port),
    };
    write_frame(writer, &encode_server_message(&wait_port)).await?;

    // Ask the server for distributed parent candidates and advertise that we accept
    // distributed children; adoption is automatic when `PossibleParents` arrives.
    let have_no_parent = ServerMessage::HaveNoParent { flag: true };
    write_frame(writer, &encode_server_message(&have_no_parent)).await?;
    let accept_children = ServerMessage::AcceptChildren { accept: true };
    write_frame(writer, &encode_server_message(&accept_children)).await?;

    // Restore our persisted away status on every (re)connection.
    if ctx
        .db
        .get_app_setting("soulseek_away")
        .await
        .ok()
        .flatten()
        .is_some_and(|value| value.trim() == "1")
    {
        let status = ServerMessage::SetStatus {
            status: crate::protocol::USER_STATUS_AWAY,
        };
        write_frame(writer, &encode_server_message(&status)).await?;
    }

    let (dirs, files) = ctx.peer_manager.shared_counts().await;
    if dirs > 0 || files > 0 {
        let shared = ServerMessage::SharedFoldersFiles { dirs, files };
        write_frame(writer, &encode_server_message(&shared)).await?;
    }
    Ok(())
}

async fn serve_connected(ctx: &SessionContext, stream: TcpStream) -> DisconnectReason {
    // Fresh session: drop any stale distributed tree connections from a previous login.
    ctx.peer_manager.reset_distributed_state().await;
    let (reader, mut writer) = stream.into_split();
    let mut frames = FrameReader::new(reader);

    if let Err(error) = send_post_login_handshake(&mut writer, ctx).await {
        return DisconnectReason::Io(error.to_string());
    }

    let (tx, mut rx) = mpsc::channel::<ServerMessage>(64);
    *ctx.outbound.lock().await = Some(tx.clone());
    // (Re)subscribe to status updates of every user in the added-users list and rejoin
    // persisted chat rooms before signalling readiness, so callers observe a consistent
    // initial session state (and avoid racing with immediate watch/join calls).
    if let Ok(contacts) = ctx.db.list_soulseek_contacts().await {
        for contact in contacts {
            let _ = tx.try_send(ServerMessage::WatchUser {
                username: contact.username,
            });
        }
    }
    if let Ok(room_names) = ctx.db.list_soulseek_joined_room_names().await {
        for room in room_names {
            let _ = tx.try_send(ServerMessage::JoinRoom { room, room_type: 0 });
        }
    }

    ctx.bus.publish(AppEvent::SoulseekConnectionChanged {
        connected: true,
        username: Some(ctx.creds.username.clone()),
    });
    if let Some(ready) = ctx.ready.lock().await.take() {
        let _ = ready.send(());
    }

    let mut keepalive = tokio::time::interval(ctx.config.keepalive_interval);
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    keepalive.tick().await; // consume the immediate first tick

    loop {
        tokio::select! {
            () = ctx.cancel.cancelled() => return DisconnectReason::Cancelled,
            _ = keepalive.tick() => {
                if let Err(error) = write_frame(
                    &mut writer,
                    &encode_server_message(&ServerMessage::Ping),
                ).await {
                    return DisconnectReason::Io(error.to_string());
                }
            }
            maybe_out = rx.recv() => {
                let Some(message) = maybe_out else {
                    return DisconnectReason::Io("outbound channel closed".to_string());
                };
                if let Err(error) = write_frame(
                    &mut writer,
                    &encode_server_message(&message),
                ).await {
                    return DisconnectReason::Io(error.to_string());
                }
            }
            frame = frames.next_frame() => {
                match frame {
                    Ok(Some(payload)) => match decode_server_message(&payload) {
                        Ok(message) => {
                            if let Some(reason) =
                                dispatch_server_message(ctx, message, &tx).await
                            {
                                return reason;
                            }
                        }
                        Err(error) => {
                            tracing::debug!(error = %error, "failed to decode Soulseek server message");
                        }
                    },
                    Ok(None) => return DisconnectReason::Io("server closed the connection".to_string()),
                    Err(error) => return DisconnectReason::Io(error.to_string()),
                }
            }
        }
    }
}
fn room_user_from_info(info: RoomUserInfo) -> SoulseekRoomUser {
    SoulseekRoomUser {
        username: info.username,
        status: info.status,
        upload_speed: info.upload_speed,
        shared_files: info.files,
        shared_folders: info.folders,
        slots_full: info.slots_full,
        country_code: info.country_code,
    }
}

fn publish_contact_status(bus: &EventBus, contact: &SoulseekContact) {
    bus.publish(AppEvent::SoulseekUserStatusChanged {
        username: contact.username.clone(),
        status: contact.status,
        privileged: contact.privileged,
        avg_speed_bps: contact.avg_speed_bps,
        shared_files: contact.shared_files,
        shared_folders: contact.shared_folders,
    });
}

#[allow(clippy::too_many_lines)]
async fn dispatch_server_message(
    ctx: &SessionContext,
    message: ServerMessage,
    outbound: &mpsc::Sender<ServerMessage>,
) -> Option<DisconnectReason> {
    match message {
        ServerMessage::Relogged => Some(DisconnectReason::Relogged),
        ServerMessage::PrivateMessage {
            message_id,
            timestamp,
            username,
            message,
            ..
        } => {
            // Acknowledge so the server stops re-delivering the message.
            let _ = outbound.try_send(ServerMessage::MessageAcked { message_id });
            match ctx
                .db
                .insert_soulseek_chat_message(&username, "in", &message, Some(message_id))
                .await
            {
                Ok(Some(stored)) => {
                    let ts = if timestamp > 0 {
                        i64::from(timestamp)
                    } else {
                        stored.timestamp.timestamp()
                    };
                    ctx.bus.publish(AppEvent::SoulseekPrivateMessage {
                        username: stored.username,
                        message: stored.message,
                        timestamp: ts,
                        from_self: false,
                    });
                }
                Ok(None) => {
                    tracing::debug!(%username, message_id, "ignoring duplicate private message");
                }
                Err(error) => {
                    tracing::warn!(%username, error = %error, "failed to persist private message");
                }
            }
            None
        }
        ServerMessage::WatchUserResponse {
            username,
            exists,
            stats,
        } => {
            let updated = if exists {
                let stats = stats.unwrap_or_default();
                ctx.db
                    .apply_soulseek_contact_update(
                        &username,
                        Some(stats.status),
                        None,
                        Some(stats.upload_speed),
                        Some(stats.files),
                        Some(stats.folders),
                    )
                    .await
            } else {
                ctx.db
                    .apply_soulseek_contact_update(
                        &username,
                        Some(USER_STATUS_OFFLINE),
                        None,
                        None,
                        None,
                        None,
                    )
                    .await
            };
            match updated {
                Ok(Some(contact)) => publish_contact_status(&ctx.bus, &contact),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%username, error = %error, "failed to update contact presence");
                }
            }
            None
        }
        ServerMessage::GetUserStatusResponse {
            username,
            status,
            privileged,
        } => {
            match ctx
                .db
                .apply_soulseek_contact_update(
                    &username,
                    Some(status),
                    Some(privileged),
                    None,
                    None,
                    None,
                )
                .await
            {
                Ok(Some(contact)) => publish_contact_status(&ctx.bus, &contact),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%username, error = %error, "failed to update contact status");
                }
            }
            if let Err(error) = ctx
                .db
                .update_soulseek_room_user_presence(&username, Some(status), None, None, None)
                .await
            {
                tracing::warn!(%username, error = %error, "failed to update room user status");
            }
            None
        }
        ServerMessage::GetUserStatsResponse {
            username,
            avg_speed,
            files,
            dirs,
            ..
        } => {
            match ctx
                .db
                .apply_soulseek_contact_update(
                    &username,
                    None,
                    None,
                    Some(avg_speed),
                    Some(files),
                    Some(dirs),
                )
                .await
            {
                Ok(Some(contact)) => publish_contact_status(&ctx.bus, &contact),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%username, error = %error, "failed to update contact stats");
                }
            }
            if let Err(error) = ctx
                .db
                .update_soulseek_room_user_presence(
                    &username,
                    None,
                    Some(avg_speed),
                    Some(files),
                    Some(dirs),
                )
                .await
            {
                tracing::warn!(%username, error = %error, "failed to update room user stats");
            }
            None
        }
        ServerMessage::JoinRoomResponse {
            room,
            users,
            owner,
            operators,
        } => {
            let users: Vec<SoulseekRoomUser> = users.into_iter().map(room_user_from_info).collect();
            if let Err(error) = ctx
                .db
                .replace_soulseek_room_users(&room, owner.as_deref(), &operators, &users)
                .await
            {
                tracing::warn!(%room, error = %error, "failed to persist joined room");
            }
            ctx.bus.publish(AppEvent::SoulseekRoomJoined {
                room: SoulseekRoom {
                    name: room,
                    owner,
                    operators,
                    users,
                },
            });
            None
        }
        ServerMessage::LeaveRoom { room } => {
            if let Err(error) = ctx.db.remove_soulseek_room(&room).await {
                tracing::warn!(%room, error = %error, "failed to remove joined room");
            }
            ctx.bus.publish(AppEvent::SoulseekRoomLeft { room });
            None
        }
        ServerMessage::UserJoinedRoom { room, user } => {
            let user = room_user_from_info(user);
            if let Err(error) = ctx.db.upsert_soulseek_room_user(&room, &user).await {
                tracing::warn!(%room, error = %error, "failed to persist room user");
            }
            ctx.bus
                .publish(AppEvent::SoulseekRoomUserJoined { room, user });
            None
        }
        ServerMessage::UserLeftRoom { room, username } => {
            if let Err(error) = ctx.db.remove_soulseek_room_user(&room, &username).await {
                tracing::warn!(%room, %username, error = %error, "failed to remove room user");
            }
            ctx.bus
                .publish(AppEvent::SoulseekRoomUserLeft { room, username });
            None
        }
        ServerMessage::ChatroomMessage {
            room,
            username,
            message,
        } => {
            let from_self = username.eq_ignore_ascii_case(&ctx.creds.username);
            match ctx
                .db
                .insert_soulseek_room_message(&room, &username, &message, from_self)
                .await
            {
                Ok(stored) => {
                    ctx.bus.publish(AppEvent::SoulseekRoomMessage {
                        room: stored.room,
                        username: stored.username,
                        message: stored.message,
                        timestamp: stored.timestamp.timestamp(),
                        from_self: stored.from_self,
                    });
                }
                Err(error) => {
                    tracing::warn!(%room, error = %error, "failed to persist room message");
                }
            }
            None
        }
        ServerMessage::GetPeerAddressResponse {
            username, ip, port, ..
        } => {
            let waiters = ctx
                .peer_address_waiters
                .lock()
                .await
                .remove(&normalize_username(&username));
            let addr = u16::try_from(port)
                .ok()
                .filter(|p| *p > 0)
                .filter(|_| ip != [0, 0, 0, 0])
                .map(|p| SocketAddr::from((ip, p)));
            if let Some(waiters) = waiters {
                for waiter in waiters {
                    let _ = waiter.send(addr);
                }
            }
            None
        }
        ServerMessage::ConnectToPeerIncoming {
            username,
            conn_type,
            ip,
            port,
            token,
            ..
        } => {
            match PeerConnType::from_str_code(&conn_type) {
                Ok(conn_type) => {
                    let peer_manager = Arc::clone(&ctx.peer_manager);
                    tokio::spawn(async move {
                        if let Err(error) = peer_manager
                            .handle_incoming_connect_request(username, conn_type, ip, port, token)
                            .await
                        {
                            tracing::debug!(
                                error = %error,
                                "incoming ConnectToPeer dial failed"
                            );
                        }
                    });
                }
                Err(error) => {
                    tracing::debug!(error = %error, "ignoring ConnectToPeer with unknown type");
                }
            }
            None
        }
        ServerMessage::CantConnectToPeer { token, username } => {
            tracing::debug!(token, %username, "peer could not be reached (CantConnectToPeer)");
            ctx.peer_manager.fail_pending_connection(token).await;
            None
        }
        ServerMessage::UserSearch {
            username,
            token,
            query,
        } => {
            tracing::debug!(%username, token, %query, "answering server-driven search");
            let peer_manager = Arc::clone(&ctx.peer_manager);
            tokio::spawn(async move {
                peer_manager
                    .respond_to_search(&username, token, &query)
                    .await;
            });
            None
        }
        ServerMessage::RoomListResponse {
            rooms,
            owned_private,
            member_private,
            ..
        } => {
            let mut merged: Vec<SoulseekRoomSummary> = Vec::new();
            let mut seen: std::collections::HashMap<String, usize> =
                std::collections::HashMap::new();
            for entry in rooms.into_iter().chain(owned_private).chain(member_private) {
                let key = normalize_username(&entry.name);
                if let Some(idx) = seen.get(&key).copied() {
                    merged[idx].users = merged[idx].users.max(entry.users);
                } else {
                    seen.insert(key, merged.len());
                    merged.push(SoulseekRoomSummary {
                        name: entry.name,
                        users: entry.users,
                    });
                }
            }
            merged.sort_by(|a, b| b.users.cmp(&a.users).then_with(|| a.name.cmp(&b.name)));
            let count = merged.len();
            if let Err(error) = ctx.db.replace_soulseek_room_directory(&merged).await {
                tracing::warn!(error = %error, "failed to persist room directory");
            }
            ctx.bus.publish(AppEvent::SoulseekRoomListUpdated { count });
            None
        }
        ServerMessage::EmbeddedMessage {
            distributed_code,
            payload,
        } => {
            let peer_manager = Arc::clone(&ctx.peer_manager);
            tokio::spawn(async move {
                peer_manager
                    .handle_embedded_distributed_message(distributed_code, &payload)
                    .await;
            });
            None
        }
        ServerMessage::PossibleParents { parents } => {
            tracing::debug!(candidates = parents.len(), "server PossibleParents");
            let peer_manager = Arc::clone(&ctx.peer_manager);
            let sender = outbound.clone();
            tokio::spawn(async move {
                peer_manager.handle_possible_parents(parents, &sender).await;
            });
            None
        }
        ServerMessage::ParentMinSpeed { speed } => {
            tracing::debug!(speed, "server ParentMinSpeed");
            None
        }
        ServerMessage::ParentSpeedRatio { ratio } => {
            tracing::debug!(ratio, "server ParentSpeedRatio");
            None
        }
        other => {
            tracing::trace!(message = ?other, "Soulseek server message");
            None
        }
    }
}

/// Sends `GetPeerAddress` and waits for the matching response.
pub(crate) async fn request_peer_address_via(
    waiters: &PeerAddressWaiters,
    sender: &mpsc::Sender<ServerMessage>,
    username: &str,
    timeout: Duration,
) -> CoreResult<SocketAddr> {
    let trimmed = username.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(
            "Soulseek username cannot be empty".to_string(),
        ));
    }
    let key = normalize_username(trimmed);

    let (tx, rx) = oneshot::channel();
    waiters
        .lock()
        .await
        .entry(key.clone())
        .or_default()
        .push(tx);

    if sender
        .send(ServerMessage::GetPeerAddress {
            username: trimmed.to_string(),
        })
        .await
        .is_err()
    {
        waiters.lock().await.remove(&key);
        return Err(CoreError::Network(
            "soulseek outbound channel closed".to_string(),
        ));
    }

    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(Some(addr))) => Ok(addr),
        Ok(Ok(None)) => Err(CoreError::Network(format!(
            "peer {username} is offline or has no reachable address"
        ))),
        Ok(Err(_)) => Err(CoreError::Network(
            "peer address waiter dropped".to_string(),
        )),
        Err(_) => {
            let mut map = waiters.lock().await;
            if let Some(list) = map.get_mut(&key) {
                list.retain(|w| !w.is_closed());
                if list.is_empty() {
                    map.remove(&key);
                }
            }
            Err(CoreError::Network(format!(
                "timeout requesting peer address for {username}"
            )))
        }
    }
}
