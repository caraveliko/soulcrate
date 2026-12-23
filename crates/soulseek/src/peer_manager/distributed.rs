use crate::antileech::ShareAccessDecision;
use crate::protocol::{
    DistributedMessage, FrameReader, PeerConnType, PeerMessage, ServerMessage,
    decode_distributed_message, encode_distributed_message, encode_peer_message, write_frame,
};
use crate::session::{normalize_username, request_peer_address_via};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use super::connections::connect_runtime_peer;
use super::runtime::{
    DISTRIBUTED_ADDRESS_TIMEOUT, DISTRIBUTED_CONNECT_TIMEOUT, DISTRIBUTED_MAX_RESULTS,
    DISTRIBUTED_PIERCE_TIMEOUT, DISTRIBUTED_RESPONSE_TIMEOUT, PeerFrameSender, PeerRuntime,
};

pub(super) async fn process_distributed_search(
    runtime: &PeerRuntime,
    raw: &[u8],
    exclude_child: Option<u64>,
) {
    let Ok(DistributedMessage::Search {
        username,
        token,
        query,
        ..
    }) = decode_distributed_message(raw)
    else {
        return;
    };
    // Distributed searches loop through the tree; skip duplicates seen recently.
    let key = format!("{}:{token}", normalize_username(&username));
    {
        let mut seen = runtime.distributed_seen.lock().await;
        let now = Instant::now();
        seen.retain(|(_, at)| now.duration_since(*at) < Duration::from_secs(120));
        if seen.iter().any(|(existing, _)| existing == &key) {
            return;
        }
        seen.push_back((key, now));
        if seen.len() > 512 {
            seen.pop_front();
        }
    }
    forward_distributed_search(runtime, raw, exclude_child).await;
    respond_to_distributed_search(runtime, &username, token, &query).await;
}

pub(super) async fn forward_distributed_search(
    runtime: &PeerRuntime,
    raw_payload: &[u8],
    exclude_child: Option<u64>,
) {
    let senders: Vec<PeerFrameSender> = {
        let children = runtime.distributed_children.lock().await;
        children
            .iter()
            .filter(|(id, _)| Some(**id) != exclude_child)
            .map(|(_, tx)| tx.clone())
            .collect()
    };
    for tx in senders {
        let _ = tx.send(raw_payload.to_vec()).await;
    }
}

pub(super) async fn handle_distributed_stream(
    stream: TcpStream,
    peer_username: String,
    runtime: PeerRuntime,
) {
    serve_distributed_stream(stream, peer_username, runtime, false).await;
}

/// Serves an established `D` connection. `parent_candidate` marks outbound connections to
/// `PossibleParents` candidates: the first candidate that sends a `DistribSearch` together
/// with branch info is adopted as our parent.
pub(super) async fn serve_distributed_stream(
    stream: TcpStream,
    peer_username: String,
    runtime: PeerRuntime,
    parent_candidate: bool,
) {
    let _ = stream.set_nodelay(true);
    let (reader, mut writer) = stream.into_split();
    let mut frames = FrameReader::new(reader);
    let conn_id = runtime.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(32);
    runtime
        .distributed_children
        .lock()
        .await
        .insert(conn_id, out_tx.clone());

    if !parent_candidate {
        let level = runtime.distributed_branch_level.load(Ordering::SeqCst);
        let frame = encode_distributed_message(&DistributedMessage::BranchLevel { level });
        let _ = out_tx.send(frame).await;
        let root = {
            let known = runtime.distributed_branch_root.lock().await.clone();
            match known {
                Some(root) => Some(root),
                None => runtime.local_username.lock().await.clone(),
            }
        };
        if let Some(root) = root {
            let frame =
                encode_distributed_message(&DistributedMessage::BranchRoot { username: root });
            let _ = out_tx.send(frame).await;
        }
    }
    // Keep only the channel registered in `distributed_children`; dropping the local
    // handle lets `reset_distributed_state` close this stream cleanly.
    drop(out_tx);

    loop {
        tokio::select! {
            outgoing = out_rx.recv() => {
                match outgoing {
                    Some(frame) => {
                        if write_frame(&mut writer, &frame).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            incoming = frames.next_frame() => {
                let Ok(Some(payload)) = incoming else {
                    break;
                };
                match decode_distributed_message(&payload) {
                    Ok(DistributedMessage::Search { username, token, query, .. }) => {
                        tracing::debug!(%peer_username, search_user = %username, token, %query, "distributed search received");
                        if parent_candidate {
                            adopt_distributed_parent(&runtime, conn_id, &peer_username).await;
                        }
                        process_distributed_search(&runtime, &payload, Some(conn_id)).await;
                    }
                    Ok(DistributedMessage::BranchLevel { level }) if parent_candidate => {
                        let our_level = level.saturating_add(1);
                        runtime.distributed_branch_level.store(our_level, Ordering::SeqCst);
                        let root = {
                            let known = runtime.distributed_branch_root.lock().await.clone();
                            known.unwrap_or_else(|| peer_username.clone())
                        };
                        broadcast_branch_info(&runtime, conn_id, our_level, &root).await;
                    }
                    Ok(DistributedMessage::BranchRoot { username }) if parent_candidate => {
                        *runtime.distributed_branch_root.lock().await = Some(username.clone());
                        let level = runtime.distributed_branch_level.load(Ordering::SeqCst);
                        broadcast_branch_info(&runtime, conn_id, level, &username).await;
                    }
                    Ok(message) => {
                        tracing::trace!(%peer_username, ?message, "distributed message");
                    }
                    Err(error) => {
                        tracing::debug!(%peer_username, error = %error, "invalid distributed message");
                    }
                }
            }
        }
    }

    runtime.distributed_children.lock().await.remove(&conn_id);
    let was_parent = {
        let mut parent = runtime.distributed_parent.lock().await;
        if *parent == Some(conn_id) {
            *parent = None;
            true
        } else {
            false
        }
    };
    if was_parent {
        runtime.distributed_branch_level.store(0, Ordering::SeqCst);
        *runtime.distributed_branch_root.lock().await = None;
        if let Some(tx) = runtime.outbound_tx.lock().await.clone() {
            let _ = tx.try_send(ServerMessage::HaveNoParent { flag: true });
        }
        tracing::debug!(parent = %peer_username, "distributed parent connection lost");
    }
}

pub(super) async fn adopt_distributed_parent(
    runtime: &PeerRuntime,
    conn_id: u64,
    parent_username: &str,
) {
    let mut parent = runtime.distributed_parent.lock().await;
    if parent.is_some() {
        return;
    }
    *parent = Some(conn_id);
    drop(parent);
    if runtime.distributed_branch_root.lock().await.is_none() {
        *runtime.distributed_branch_root.lock().await = Some(parent_username.to_string());
        if runtime.distributed_branch_level.load(Ordering::SeqCst) == 0 {
            runtime.distributed_branch_level.store(1, Ordering::SeqCst);
        }
    }
    if let Some(tx) = runtime.outbound_tx.lock().await.clone() {
        let _ = tx.try_send(ServerMessage::HaveNoParent { flag: false });
    }
    tracing::info!(parent = %parent_username, "adopted distributed parent");
}

pub(super) async fn broadcast_branch_info(
    runtime: &PeerRuntime,
    exclude_child: u64,
    level: u32,
    root: &str,
) {
    let senders: Vec<PeerFrameSender> = {
        let children = runtime.distributed_children.lock().await;
        children
            .iter()
            .filter(|(id, _)| **id != exclude_child)
            .map(|(_, tx)| tx.clone())
            .collect()
    };
    let frame = encode_distributed_message(&DistributedMessage::BranchLevel { level });
    send_to_children(&senders, frame).await;
    let frame = encode_distributed_message(&DistributedMessage::BranchRoot {
        username: root.to_string(),
    });
    send_to_children(&senders, frame).await;
}

pub(super) async fn send_to_children(senders: &[PeerFrameSender], frame: Vec<u8>) {
    for tx in senders {
        let _ = tx.send(frame.clone()).await;
    }
}

/// Answers a distributed search directly to the origin user over a `P` connection by
/// sending a `FileSearchResponse` with our local matches.
pub(super) async fn respond_to_distributed_search(
    runtime: &PeerRuntime,
    origin_username: &str,
    token: u32,
    query: &str,
) {
    let origin = origin_username.trim();
    if origin.is_empty() || query.trim().is_empty() {
        return;
    }
    let files = runtime
        .shared_index
        .read()
        .await
        .search_local(query, DISTRIBUTED_MAX_RESULTS);
    if files.is_empty() {
        return;
    }
    if matches!(
        runtime.anti_leecher.decision(origin),
        ShareAccessDecision::Deny
    ) {
        tracing::debug!(peer = %origin, "anti-leech: skipping distributed search response");
        return;
    }
    let local_username = runtime.local_username.lock().await.clone();
    let Some(local_username) = local_username else {
        return;
    };
    if normalize_username(&local_username) == normalize_username(origin) {
        return;
    }
    let sender = runtime.outbound_tx.lock().await.clone();
    let Some(sender) = sender else {
        return;
    };
    let peer_addr = request_peer_address_via(
        &runtime.peer_address_waiters,
        &sender,
        origin,
        DISTRIBUTED_ADDRESS_TIMEOUT,
    )
    .await
    .ok();
    match connect_runtime_peer(
        runtime,
        &local_username,
        origin,
        peer_addr,
        PeerConnType::Peer,
        DISTRIBUTED_CONNECT_TIMEOUT,
        DISTRIBUTED_PIERCE_TIMEOUT,
        &sender,
    )
    .await
    {
        Ok(mut stream) => {
            let response = PeerMessage::FileSearchResponse {
                username: local_username,
                token,
                files,
                free_slots: true,
                avg_speed: 0,
                queue_length: 0,
                locked_files: Vec::new(),
            };
            if let Ok(frame) = encode_peer_message(&response) {
                let _ = tokio::time::timeout(
                    DISTRIBUTED_RESPONSE_TIMEOUT,
                    write_frame(&mut stream, &frame),
                )
                .await;
            }
            tracing::debug!(peer = %origin, token, "sent distributed search response");
        }
        Err(error) => {
            tracing::debug!(peer = %origin, error = %error, "could not connect to distributed search origin");
        }
    }
}
