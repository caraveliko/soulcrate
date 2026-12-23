use crate::antileech::AntiLeecher;
use crate::protocol::{FrameReader, PeerMessage, ServerMessage};
use crate::search::SearchAggregator;
use crate::session::PeerAddressWaiters;
use crate::shares::{SharedIndex, UploadQueue};
use soulcrate_core::EventBus;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::net::tcp::OwnedReadHalf;
use tokio::sync::{Mutex, Notify, RwLock, mpsc, oneshot};

/// Outbound frame channel of an established peer `P` connection.
pub(super) type PeerFrameSender = mpsc::Sender<Vec<u8>>;
/// Cancel-safe frame reader for an established peer `P` connection.
pub(super) type PeerFrameReader = FrameReader<OwnedReadHalf>;

/// Timeout for receiving the peer-init handshake on an accepted connection.
pub(super) const PEER_INIT_TIMEOUT: Duration = Duration::from_secs(15);
/// Timeout for receiving `FileTransferInit` after an `F` connection is established.
pub(super) const FILE_INIT_TIMEOUT: Duration = Duration::from_secs(20);
/// Timeout for dialing a peer when acting on a `ConnectToPeer` request.
pub(super) const INCOMING_DIAL_TIMEOUT: Duration = Duration::from_secs(8);
/// Timeouts used when answering a distributed search directly to the origin user.
pub(super) const DISTRIBUTED_ADDRESS_TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const DISTRIBUTED_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const DISTRIBUTED_PIERCE_TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const DISTRIBUTED_RESPONSE_TIMEOUT: Duration = Duration::from_secs(6);
/// Maximum number of local results returned per distributed search.
pub(super) const DISTRIBUTED_MAX_RESULTS: usize = 20;

/// Result of a successful download negotiation with a peer: an already authenticated
/// `F` stream whose `FileTransferInit` token has been consumed.
#[derive(Debug)]
pub struct NegotiatedFileTransfer {
    pub stream: TcpStream,
    pub token: u32,
    pub file_size: u64,
    pub remote_path: String,
}

/// Shared handles used by all background peer tasks.
#[derive(Clone)]
pub(super) struct PeerRuntime {
    pub(super) bus: EventBus,
    pub(super) search_aggregator: Arc<Mutex<SearchAggregator>>,
    pub(super) shared_index: Arc<RwLock<SharedIndex>>,
    pub(super) upload_queue: Arc<Mutex<UploadQueue>>,
    pub(super) pierce_waiters: Arc<Mutex<HashMap<u32, oneshot::Sender<TcpStream>>>>,
    pub(super) file_waiters: Arc<Mutex<HashMap<u32, oneshot::Sender<TcpStream>>>>,
    pub(super) anti_leecher: Arc<AntiLeecher>,
    /// Outbound frame channels of connected peers (`P`), keyed by lowercase username.
    pub(super) peer_outbound: Arc<Mutex<HashMap<String, (u64, PeerFrameSender)>>>,
    /// Waiters for `TransferResponse` messages keyed by transfer token.
    pub(super) transfer_response_waiters: Arc<Mutex<HashMap<u32, oneshot::Sender<PeerMessage>>>>,
    /// Wakes the upload manager when new upload work is queued.
    pub(super) upload_notify: Arc<Notify>,
    pub(super) next_conn_id: Arc<AtomicU64>,
    /// Outbound frame channels of accepted distributed (`D`) child connections and the
    /// connection to our adopted distributed parent.
    pub(super) distributed_children: Arc<Mutex<HashMap<u64, PeerFrameSender>>>,
    /// Connection id of the adopted distributed parent, if any.
    pub(super) distributed_parent: Arc<Mutex<Option<u64>>>,
    /// Our current distributed branch level (0 when acting as a branch root).
    pub(super) distributed_branch_level: Arc<AtomicU32>,
    /// Username of the root of our distributed branch.
    pub(super) distributed_branch_root: Arc<Mutex<Option<String>>>,
    /// Recently processed distributed searches `(username:token)` for loop dedupe.
    pub(super) distributed_seen: Arc<Mutex<VecDeque<(String, Instant)>>>,
    /// Serialises concurrent parent-adoption attempts.
    pub(super) distributed_adopting: Arc<AtomicBool>,
    /// Profile description answered to peer `UserInfoRequest` messages.
    pub(super) profile_description: Arc<RwLock<String>>,
    /// Shared server session handles (used to answer distributed searches).
    pub(super) outbound_tx: Arc<Mutex<Option<mpsc::Sender<ServerMessage>>>>,
    pub(super) peer_address_waiters: PeerAddressWaiters,
    pub(super) local_username: Arc<Mutex<Option<String>>>,
    pub(super) next_connect_token: Arc<AtomicU32>,
}

impl PeerRuntime {
    pub(super) fn next_token(&self) -> u32 {
        let token = self.next_connect_token.fetch_add(1, Ordering::SeqCst);
        if token == 0 {
            self.next_connect_token.fetch_add(1, Ordering::SeqCst)
        } else {
            token
        }
    }
}
