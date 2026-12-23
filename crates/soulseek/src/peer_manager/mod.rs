use crate::antileech::AntiLeecher;
use crate::protocol::{
    FrameReader, PeerConnType, PeerInitMessage, PeerMessage, PossibleParent, ServerMessage,
    decode_peer_message, encode_peer_init, encode_peer_message, write_frame,
};
use crate::search::SearchAggregator;
use crate::session::{PeerAddressWaiters, normalize_username};
use crate::shares::{SharedIndex, UploadQueue};
use soulcrate_core::{CoreError, CoreResult, EventBus};
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify, RwLock, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

mod connections;
mod distributed;
mod messages;
mod runtime;

pub use runtime::NegotiatedFileTransfer;

use connections::{
    accept_incoming_peer, connect_runtime_peer, dispatch_file_stream, handle_peer_stream,
};
use distributed::{
    handle_distributed_stream, process_distributed_search, respond_to_distributed_search,
    serve_distributed_stream,
};
use messages::encode_local_shares_frame;
use runtime::{
    DISTRIBUTED_CONNECT_TIMEOUT, DISTRIBUTED_PIERCE_TIMEOUT, INCOMING_DIAL_TIMEOUT, PeerRuntime,
};

/// Manages inbound/outbound peer TCP connections, `PeerInit` / `PierceFirewall` NAT
/// traversal, `P`/`F`/`D` connection routing and peer message dispatching.
pub struct PeerManager {
    runtime: PeerRuntime,
    listen_port: Arc<Mutex<Option<u16>>>,
    shared_counts: Arc<Mutex<(u32, u32)>>,
}

impl PeerManager {
    /// Creates a manager with the anti-leecher filter disabled.
    #[must_use]
    pub fn new(bus: EventBus, search_aggregator: Arc<Mutex<SearchAggregator>>) -> Self {
        Self::with_anti_leecher(bus, search_aggregator, Arc::new(AntiLeecher::disabled()))
    }

    /// Creates a manager using the given anti-leecher policy.
    #[must_use]
    pub fn with_anti_leecher(
        bus: EventBus,
        search_aggregator: Arc<Mutex<SearchAggregator>>,
        anti_leecher: Arc<AntiLeecher>,
    ) -> Self {
        Self::with_session(
            bus,
            search_aggregator,
            anti_leecher,
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(HashMap::new())),
            Arc::new(Mutex::new(None)),
        )
    }

    /// Creates a manager sharing the client's server session handles so it can answer
    /// distributed search requests on the client's behalf.
    #[must_use]
    pub fn with_session(
        bus: EventBus,
        search_aggregator: Arc<Mutex<SearchAggregator>>,
        anti_leecher: Arc<AntiLeecher>,
        outbound_tx: Arc<Mutex<Option<mpsc::Sender<ServerMessage>>>>,
        peer_address_waiters: PeerAddressWaiters,
        local_username: Arc<Mutex<Option<String>>>,
    ) -> Self {
        Self {
            runtime: PeerRuntime {
                bus,
                search_aggregator,
                shared_index: Arc::new(RwLock::new(SharedIndex::new())),
                upload_queue: Arc::new(Mutex::new(UploadQueue::new())),
                pierce_waiters: Arc::new(Mutex::new(HashMap::new())),
                file_waiters: Arc::new(Mutex::new(HashMap::new())),
                anti_leecher,
                peer_outbound: Arc::new(Mutex::new(HashMap::new())),
                transfer_response_waiters: Arc::new(Mutex::new(HashMap::new())),
                upload_notify: Arc::new(Notify::new()),
                next_conn_id: Arc::new(AtomicU64::new(1)),
                distributed_children: Arc::new(Mutex::new(HashMap::new())),
                distributed_parent: Arc::new(Mutex::new(None)),
                distributed_branch_level: Arc::new(AtomicU32::new(0)),
                distributed_branch_root: Arc::new(Mutex::new(None)),
                distributed_seen: Arc::new(Mutex::new(VecDeque::new())),
                distributed_adopting: Arc::new(AtomicBool::new(false)),
                profile_description: Arc::new(RwLock::new("SoulCrate 2026".to_string())),
                outbound_tx,
                peer_address_waiters,
                local_username,
                next_connect_token: Arc::new(AtomicU32::new(10_000)),
            },
            listen_port: Arc::new(Mutex::new(None)),
            shared_counts: Arc::new(Mutex::new((0, 0))),
        }
    }

    #[must_use]
    pub fn anti_leecher(&self) -> Arc<AntiLeecher> {
        Arc::clone(&self.runtime.anti_leecher)
    }

    #[must_use]
    pub fn shared_index(&self) -> Arc<RwLock<SharedIndex>> {
        Arc::clone(&self.runtime.shared_index)
    }

    #[must_use]
    pub fn upload_queue(&self) -> Arc<Mutex<UploadQueue>> {
        Arc::clone(&self.runtime.upload_queue)
    }

    pub async fn listen_port(&self) -> Option<u16> {
        *self.listen_port.lock().await
    }

    pub async fn shared_counts(&self) -> (u32, u32) {
        *self.shared_counts.lock().await
    }

    /// Records the number of shared folders/files advertised to the server.
    pub async fn set_shared_counts(&self, dirs: u32, files: u32) {
        *self.shared_counts.lock().await = (dirs, files);
    }

    /// Notifier used to wake the upload manager when new uploads are queued.
    #[must_use]
    pub fn upload_notify(&self) -> Arc<Notify> {
        Arc::clone(&self.runtime.upload_notify)
    }

    /// Sets the profile description returned in `UserInfoResponse` messages.
    pub async fn set_profile_description(&self, description: String) {
        *self.runtime.profile_description.write().await = description;
    }

    /// Drops active distributed connections and clears tree state (used on disconnect and
    /// before a fresh login so stale parent/children do not leak across sessions).
    pub async fn reset_distributed_state(&self) {
        let mut children = self.runtime.distributed_children.lock().await;
        children.clear();
        drop(children);
        *self.runtime.distributed_parent.lock().await = None;
        self.runtime
            .distributed_branch_level
            .store(0, Ordering::SeqCst);
        *self.runtime.distributed_branch_root.lock().await = None;
        self.runtime.distributed_seen.lock().await.clear();
    }

    /// Attempts to adopt a distributed-network parent from a server `PossibleParents`
    /// message, connecting to up to three candidates. The first candidate that sends a
    /// `DistribSearch` becomes our parent.
    pub async fn handle_possible_parents(
        &self,
        parents: Vec<PossibleParent>,
        server_tx: &mpsc::Sender<ServerMessage>,
    ) {
        let runtime = &self.runtime;
        if parents.is_empty() || runtime.distributed_parent.lock().await.is_some() {
            return;
        }
        if runtime.distributed_adopting.swap(true, Ordering::SeqCst) {
            return;
        }
        let local = runtime.local_username.lock().await.clone();
        let Some(local) = local else {
            runtime.distributed_adopting.store(false, Ordering::SeqCst);
            return;
        };
        let mut attempts = 0usize;
        for parent in parents {
            if attempts >= 3 || runtime.distributed_parent.lock().await.is_some() {
                break;
            }
            if parent.username.trim().is_empty()
                || normalize_username(&parent.username) == normalize_username(&local)
            {
                continue;
            }
            let addr = u16::try_from(parent.port)
                .ok()
                .filter(|port| *port > 0)
                .filter(|_| parent.ip != [0, 0, 0, 0])
                .map(|port| SocketAddr::from((parent.ip, port)));
            let Some(addr) = addr else {
                continue;
            };
            attempts += 1;
            match connect_runtime_peer(
                runtime,
                &local,
                &parent.username,
                Some(addr),
                PeerConnType::Distributed,
                DISTRIBUTED_CONNECT_TIMEOUT,
                DISTRIBUTED_PIERCE_TIMEOUT,
                server_tx,
            )
            .await
            {
                Ok(stream) => {
                    tracing::debug!(
                        parent = %parent.username,
                        %addr,
                        "connected to possible distributed parent"
                    );
                    let runtime_clone = runtime.clone();
                    tokio::spawn(serve_distributed_stream(
                        stream,
                        parent.username,
                        runtime_clone,
                        true,
                    ));
                }
                Err(error) => {
                    tracing::debug!(
                        parent = %parent.username,
                        error = %error,
                        "could not connect to possible distributed parent"
                    );
                }
            }
        }
        runtime.distributed_adopting.store(false, Ordering::SeqCst);
    }

    /// Sends a peer message over the active `P` connection to `username`.
    pub async fn send_peer_message(&self, username: &str, message: &PeerMessage) -> CoreResult<()> {
        let frame = encode_peer_message(message)?;
        let sender = {
            let outbound = self.runtime.peer_outbound.lock().await;
            outbound
                .get(&normalize_username(username))
                .map(|(_, tx)| tx.clone())
        };
        let Some(sender) = sender else {
            return Err(CoreError::Network(format!(
                "peer {username} is not connected"
            )));
        };
        sender
            .send(frame)
            .await
            .map_err(|_| CoreError::Network(format!("peer {username} connection closed")))
    }

    /// Registers a one-shot waiter for a `TransferResponse` carrying `token`.
    pub async fn register_transfer_response_waiter(
        &self,
        token: u32,
    ) -> oneshot::Receiver<PeerMessage> {
        let (tx, rx) = oneshot::channel();
        self.runtime
            .transfer_response_waiters
            .lock()
            .await
            .insert(token, tx);
        rx
    }

    pub async fn cancel_transfer_response_waiter(&self, token: u32) {
        let _ = self
            .runtime
            .transfer_response_waiters
            .lock()
            .await
            .remove(&token);
    }

    /// Waits for the `TransferResponse` matching `token`, honouring the timeout.
    pub async fn await_transfer_response(
        &self,
        token: u32,
        rx: oneshot::Receiver<PeerMessage>,
        timeout: Duration,
    ) -> CoreResult<PeerMessage> {
        let result = tokio::time::timeout(timeout, rx).await;
        let outcome = match result {
            Ok(Ok(message)) => Ok(message),
            Ok(Err(_)) => Err(CoreError::Network(format!(
                "transfer response waiter dropped for token {token}"
            ))),
            Err(_) => Err(CoreError::Network(format!(
                "timeout waiting for TransferResponse (token {token})"
            ))),
        };
        if outcome.is_err() {
            self.cancel_transfer_response_waiter(token).await;
        }
        outcome
    }

    /// Opens the `F` connection for an upload we initiate: tries a direct `PeerInit` to
    /// `peer_addr`, falling back to an indirect `ConnectToPeer` where the downloader
    /// pierces back to our listener.
    #[allow(clippy::too_many_arguments)]
    pub async fn open_outgoing_file_stream(
        &self,
        local_username: &str,
        remote_username: &str,
        peer_addr: Option<SocketAddr>,
        token: u32,
        direct_timeout: Duration,
        pierce_timeout: Duration,
        server_tx: &mpsc::Sender<ServerMessage>,
    ) -> CoreResult<TcpStream> {
        if let Some(addr) = peer_addr
            && let Ok(Ok(mut stream)) =
                tokio::time::timeout(direct_timeout, TcpStream::connect(addr)).await
        {
            let _ = stream.set_nodelay(true);
            let init = encode_peer_init(&PeerInitMessage::PeerInit {
                username: local_username.to_string(),
                conn_type: PeerConnType::File,
                token: 0,
            });
            if write_frame(&mut stream, &init).await.is_ok() {
                tracing::debug!(
                    peer = %remote_username,
                    %addr,
                    token,
                    "direct upload file connection established"
                );
                return Ok(stream);
            }
        }

        let (tx, rx) = oneshot::channel();
        self.runtime.pierce_waiters.lock().await.insert(token, tx);
        if server_tx
            .send(ServerMessage::ConnectToPeer {
                token,
                username: remote_username.to_string(),
                conn_type: PeerConnType::File.as_str().to_string(),
            })
            .await
            .is_err()
        {
            self.runtime.pierce_waiters.lock().await.remove(&token);
            return Err(CoreError::Network(
                "soulseek server outbound channel closed".to_string(),
            ));
        }
        match tokio::time::timeout(pierce_timeout, rx).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                tracing::debug!(
                    peer = %remote_username,
                    token,
                    "indirect upload file connection established"
                );
                Ok(stream)
            }
            Ok(Err(_)) => Err(CoreError::Network(
                "pierce firewall waiter dropped".to_string(),
            )),
            Err(_) => {
                self.runtime.pierce_waiters.lock().await.remove(&token);
                Err(CoreError::Network(format!(
                    "NAT traversal timeout waiting for {remote_username}"
                )))
            }
        }
    }

    /// Starts the inbound TCP listener for direct (`PeerInit`) and indirect
    /// (`PierceFirewall`) peer connections.
    pub async fn start_listener(
        &self,
        bind_addr: SocketAddr,
        cancel: CancellationToken,
    ) -> CoreResult<u16> {
        let listener = TcpListener::bind(bind_addr).await?;
        let port = listener.local_addr()?.port();
        *self.listen_port.lock().await = Some(port);

        let runtime = self.runtime.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = cancel.cancelled() => break,
                    accept_res = listener.accept() => {
                        let Ok((stream, remote)) = accept_res else {
                            continue;
                        };
                        tracing::debug!(%remote, "accepted incoming Soulseek peer connection");
                        let runtime = runtime.clone();
                        tokio::spawn(async move {
                            accept_incoming_peer(stream, runtime).await;
                        });
                    }
                }
            }
            tracing::debug!("Soulseek peer listener stopped");
        });

        Ok(port)
    }

    /// Handles a server `ConnectToPeer` response by dialing the peer and sending
    /// `PierceFirewall` with the provided token.
    pub async fn handle_incoming_connect_request(
        &self,
        username: String,
        conn_type: PeerConnType,
        ip: [u8; 4],
        port: u32,
        token: u32,
    ) -> CoreResult<()> {
        let port_u16 = u16::try_from(port)
            .map_err(|_| CoreError::Network(format!("invalid peer port {port}")))?;
        let addr = SocketAddr::from((ip, port_u16));

        let mut stream = tokio::time::timeout(INCOMING_DIAL_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| CoreError::Network(format!("peer connect timeout to {addr}")))??;
        let _ = stream.set_nodelay(true);

        let pierce = encode_peer_init(&PeerInitMessage::PierceFirewall { token });
        write_frame(&mut stream, &pierce).await?;

        let runtime = self.runtime.clone();
        match conn_type {
            PeerConnType::Peer => {
                tokio::spawn(handle_peer_stream(stream, username, runtime));
            }
            PeerConnType::File => {
                tokio::spawn(dispatch_file_stream(stream, username, runtime));
            }
            PeerConnType::Distributed => {
                tokio::spawn(handle_distributed_stream(stream, username, runtime));
            }
        }
        Ok(())
    }

    /// Connects to a peer using direct TCP first (if `peer_addr` is known) and falls back
    /// to NAT traversal (`ConnectToPeer` -> inbound `PierceFirewall`).
    #[allow(clippy::too_many_arguments)]
    pub async fn connect_peer_dual(
        &self,
        local_username: &str,
        remote_username: &str,
        peer_addr: Option<SocketAddr>,
        conn_type: PeerConnType,
        server_tx: &mpsc::Sender<ServerMessage>,
        direct_timeout: Duration,
        pierce_timeout: Duration,
    ) -> CoreResult<TcpStream> {
        connect_runtime_peer(
            &self.runtime,
            local_username,
            remote_username,
            peer_addr,
            conn_type,
            direct_timeout,
            pierce_timeout,
            server_tx,
        )
        .await
    }

    /// Answers a targeted search (`UserSearch`/`RoomSearch` delivered by the server as a
    /// `FileSearch` with a username) directly to the requesting user.
    pub async fn respond_to_search(&self, username: &str, token: u32, query: &str) {
        respond_to_distributed_search(&self.runtime, username, token, query).await;
    }

    /// Handles a distributed search embedded in a server `EmbeddedMessage` (we are a branch
    /// root): forwards it to our distributed children and answers it from our shares.
    pub async fn handle_embedded_distributed_message(&self, distributed_code: u8, payload: &[u8]) {
        // Distributed code 3 = DistribSearch.
        if distributed_code != 3 {
            return;
        }
        let mut raw = Vec::with_capacity(payload.len() + 1);
        raw.push(distributed_code);
        raw.extend_from_slice(payload);
        process_distributed_search(&self.runtime, &raw, None).await;
    }

    /// Fails any pending connection (NAT traversal or file transfer) tied to `token`.
    pub async fn fail_pending_connection(&self, token: u32) {
        let _ = self.runtime.pierce_waiters.lock().await.remove(&token);
        let _ = self.runtime.file_waiters.lock().await.remove(&token);
    }

    /// Registers a one-shot waiter for an incoming `F` connection carrying `token`.
    pub async fn register_file_waiter(&self, token: u32) -> oneshot::Receiver<TcpStream> {
        let (tx, rx) = oneshot::channel();
        self.runtime.file_waiters.lock().await.insert(token, tx);
        rx
    }

    pub async fn cancel_file_waiter(&self, token: u32) {
        let _ = self.runtime.file_waiters.lock().await.remove(&token);
    }

    /// Waits for the `F` connection matching `token`, honouring cancellation and timeout.
    pub async fn await_file_stream(
        &self,
        token: u32,
        rx: oneshot::Receiver<TcpStream>,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> CoreResult<TcpStream> {
        let result = tokio::select! {
            () = cancel.cancelled() => Err(CoreError::Network("download cancelled".to_string())),
            outcome = tokio::time::timeout(timeout, rx) => match outcome {
                Ok(Ok(stream)) => Ok(stream),
                Ok(Err(_)) => Err(CoreError::Network(format!(
                    "file connection waiter dropped for token {token}"
                ))),
                Err(_) => Err(CoreError::Network(format!(
                    "timeout waiting for file connection (token {token})"
                ))),
            },
        };
        if result.is_err() {
            self.cancel_file_waiter(token).await;
        }
        result
    }

    /// Requests the shared file list of a peer over an already-established `P` stream.
    pub async fn request_shares(
        &self,
        stream: TcpStream,
        timeout: Duration,
    ) -> CoreResult<Vec<crate::protocol::SharedDirEntry>> {
        let (reader, mut writer) = stream.into_split();
        let mut frames = FrameReader::new(reader);
        let request = encode_peer_message(&PeerMessage::SharesRequest)?;
        write_frame(&mut writer, &request).await?;

        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let frame = tokio::time::timeout_at(deadline, frames.next_frame())
                .await
                .map_err(|_| {
                    CoreError::Network("timeout waiting for shares response".to_string())
                })?;
            let Some(payload) = frame? else {
                return Err(CoreError::Network(
                    "peer closed connection before sending shares".to_string(),
                ));
            };
            match decode_peer_message(&payload)? {
                PeerMessage::SharesResponse { dirs, .. } => return Ok(dirs),
                PeerMessage::SharesRequest => {
                    // The peer may be running its own anti-leech probe/browse at the same
                    // time; answering avoids a mutual timeout.
                    if let Ok(frame) = encode_local_shares_frame(&self.runtime).await {
                        let _ = write_frame(&mut writer, &frame).await;
                    }
                }
                other => {
                    tracing::debug!(message = ?other, "ignoring peer message while waiting for shares");
                }
            }
        }
    }

    /// Negotiates a download with a peer over an established `P` stream:
    /// sends `QueueUpload`, waits for `TransferRequest`, accepts it with
    /// `TransferResponse` and finally yields the `F` data stream.
    pub async fn request_download_over_peer_stream(
        &self,
        stream: TcpStream,
        remote_path: &str,
        queue_timeout: Duration,
        file_timeout: Duration,
        cancel: &CancellationToken,
    ) -> CoreResult<NegotiatedFileTransfer> {
        let (reader, mut writer) = stream.into_split();
        let mut frames = FrameReader::new(reader);
        let queue = encode_peer_message(&PeerMessage::QueueUpload {
            filename: remote_path.to_string(),
        })?;
        write_frame(&mut writer, &queue).await?;

        let deadline = tokio::time::Instant::now() + queue_timeout;
        loop {
            let frame = tokio::select! {
                () = cancel.cancelled() => {
                    return Err(CoreError::Network("download cancelled".to_string()));
                }
                res = tokio::time::timeout_at(deadline, frames.next_frame()) => {
                    res.map_err(|_| {
                        CoreError::Network("timeout waiting for peer TransferRequest".to_string())
                    })?
                }
            };
            let Some(payload) = frame? else {
                return Err(CoreError::Network(
                    "peer closed the connection while queued".to_string(),
                ));
            };

            match decode_peer_message(&payload)? {
                PeerMessage::TransferRequest {
                    direction,
                    token,
                    filename,
                    size,
                } => {
                    if direction != crate::protocol::TRANSFER_DIRECTION_UPLOAD {
                        tracing::debug!(direction, "ignoring unexpected TransferRequest direction");
                        continue;
                    }
                    let rx = self.register_file_waiter(token).await;
                    let response = encode_peer_message(&PeerMessage::TransferResponse {
                        token,
                        allowed: true,
                        size: None,
                        reason: None,
                    })?;
                    if let Err(error) = write_frame(&mut writer, &response).await {
                        self.cancel_file_waiter(token).await;
                        return Err(error);
                    }
                    let file_stream = self
                        .await_file_stream(token, rx, file_timeout, cancel)
                        .await?;
                    return Ok(NegotiatedFileTransfer {
                        stream: file_stream,
                        token,
                        file_size: size,
                        remote_path: if filename.is_empty() {
                            remote_path.to_string()
                        } else {
                            filename
                        },
                    });
                }
                PeerMessage::UploadDenied { reason, .. } => {
                    return Err(CoreError::Network(format!(
                        "peer denied the download: {reason}"
                    )));
                }
                PeerMessage::UploadFailed { .. } => {
                    return Err(CoreError::Network(
                        "peer reported an upload failure".to_string(),
                    ));
                }
                PeerMessage::PlaceInQueueResponse { place, .. } => {
                    tracing::debug!(place, remote_path, "queued at peer");
                }
                PeerMessage::SharesRequest => {
                    if let Ok(frame) = encode_local_shares_frame(&self.runtime).await {
                        let _ = write_frame(&mut writer, &frame).await;
                    }
                }
                other => {
                    tracing::debug!(message = ?other, "ignoring peer message during download negotiation");
                }
            }
        }
    }
}
