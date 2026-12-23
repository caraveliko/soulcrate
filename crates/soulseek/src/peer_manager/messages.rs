use crate::antileech::{ShareAccessDecision, SharedLibraryStats};
use crate::protocol::{PeerMessage, decode_peer_message, encode_peer_message};
use soulcrate_core::{AppEvent, CoreError, CoreResult};
use std::time::Duration;

use super::connections::send_peer_frame;
use super::runtime::{PeerFrameReader, PeerFrameSender, PeerRuntime};

#[allow(clippy::too_many_lines)]
pub(super) async fn handle_peer_message(
    msg: PeerMessage,
    peer_username: &str,
    runtime: &PeerRuntime,
    reader: &mut PeerFrameReader,
    out_tx: &PeerFrameSender,
) {
    match msg {
        PeerMessage::FileSearchResponse {
            username,
            token,
            files,
            free_slots,
            avg_speed,
            queue_length,
            ..
        } => {
            let effective_user = if username.is_empty() {
                peer_username
            } else {
                username.as_str()
            };
            if !files.is_empty() {
                let stats = SharedLibraryStats::from_search_files(&files);
                runtime
                    .anti_leecher
                    .record_search_evidence(effective_user, stats);
            }
            let ingested = runtime.search_aggregator.lock().await.ingest_response(
                token,
                effective_user,
                &files,
                free_slots,
                avg_speed,
                queue_length,
            );
            if let Some((search_id, count)) = ingested
                && count > 0
            {
                runtime
                    .bus
                    .publish(AppEvent::SearchResultsReceived { search_id, count });
            }
        }
        PeerMessage::SharesRequest => {
            let cached = runtime
                .shared_index
                .read()
                .await
                .cached_shares_frame()
                .to_vec();
            // If we share nothing there is nothing to protect: answer directly without
            // probing the peer.
            let allowed = if cached.is_empty() {
                false
            } else {
                ensure_peer_is_sharer(reader, out_tx, peer_username, runtime).await
            };
            let frame = if allowed && !cached.is_empty() {
                cached
            } else {
                match encode_peer_message(&PeerMessage::SharesResponse {
                    dirs: Vec::new(),
                    private_dirs: Vec::new(),
                }) {
                    Ok(frame) => frame,
                    Err(_) => return,
                }
            };
            send_peer_frame(out_tx, frame).await;
        }
        PeerMessage::QueueUpload { filename } => {
            let is_shared = runtime
                .shared_index
                .read()
                .await
                .resolve_virtual_path(&filename)
                .is_some();
            let response = if !is_shared {
                encode_peer_message(&PeerMessage::UploadDenied {
                    filename,
                    reason: "File not shared.".to_string(),
                })
            } else if ensure_peer_is_sharer(reader, out_tx, peer_username, runtime).await {
                let place = runtime
                    .upload_queue
                    .lock()
                    .await
                    .enqueue(peer_username, &filename);
                runtime.upload_notify.notify_one();
                encode_peer_message(&PeerMessage::PlaceInQueueResponse { filename, place })
            } else {
                encode_peer_message(&PeerMessage::UploadDenied {
                    filename,
                    reason: "File not shared.".to_string(),
                })
            };
            if let Ok(frame) = response {
                send_peer_frame(out_tx, frame).await;
            }
        }
        PeerMessage::PlaceInQueueRequest { filename } => {
            let place = runtime
                .upload_queue
                .lock()
                .await
                .place_in_queue(peer_username, &filename);
            let response = match place {
                Some(place) => {
                    if ensure_peer_is_sharer(reader, out_tx, peer_username, runtime).await {
                        encode_peer_message(&PeerMessage::PlaceInQueueResponse { filename, place })
                    } else {
                        encode_peer_message(&PeerMessage::UploadDenied {
                            filename,
                            reason: "File not shared.".to_string(),
                        })
                    }
                }
                None => encode_peer_message(&PeerMessage::UploadDenied {
                    filename,
                    reason: "Not in queue.".to_string(),
                }),
            };
            if let Ok(frame) = response {
                send_peer_frame(out_tx, frame).await;
            }
        }
        PeerMessage::UserInfoRequest => {
            let queue_len = runtime
                .upload_queue
                .lock()
                .await
                .len()
                .try_into()
                .unwrap_or(u32::MAX);
            let description = runtime.profile_description.read().await.clone();
            let response = encode_peer_message(&PeerMessage::UserInfoResponse {
                description,
                has_picture: false,
                total_uploads: queue_len,
                queue_size: queue_len,
                has_free_slots: true,
            });
            if let Ok(frame) = response {
                send_peer_frame(out_tx, frame).await;
            }
        }
        PeerMessage::TransferRequest {
            direction,
            token,
            filename,
            ..
        } => {
            // Remote-initiated downloads are served through QueueUpload; reject other
            // directions cleanly so the peer does not wait forever.
            tracing::debug!(
                %peer_username,
                direction,
                %filename,
                "rejecting peer-initiated transfer request"
            );
            let response = encode_peer_message(&PeerMessage::TransferResponse {
                token,
                allowed: false,
                size: None,
                reason: Some("Cancelled".to_string()),
            });
            if let Ok(frame) = response {
                send_peer_frame(out_tx, frame).await;
            }
        }
        PeerMessage::TransferResponse {
            token,
            allowed,
            size,
            reason,
        } => {
            let waiter = runtime
                .transfer_response_waiters
                .lock()
                .await
                .remove(&token);
            if let Some(waiter) = waiter {
                let _ = waiter.send(PeerMessage::TransferResponse {
                    token,
                    allowed,
                    size,
                    reason,
                });
            } else {
                tracing::debug!(
                    %peer_username,
                    token,
                    allowed,
                    reason = ?reason,
                    "unsolicited TransferResponse"
                );
            }
        }
        PeerMessage::PlaceInQueueResponse { filename, place } => {
            tracing::debug!(%peer_username, %filename, place, "peer queue position");
        }
        PeerMessage::UploadDenied { filename, reason } => {
            tracing::debug!(%peer_username, %filename, %reason, "peer denied upload");
        }
        PeerMessage::UploadFailed { filename } => {
            tracing::debug!(%peer_username, %filename, "peer reported upload failure");
        }
        other => {
            tracing::trace!(%peer_username, message = ?other, "unhandled peer message");
        }
    }
}

/// Ensures the peer is a verified sharer before granting access to our library.
pub(super) async fn ensure_peer_is_sharer(
    reader: &mut PeerFrameReader,
    out_tx: &PeerFrameSender,
    peer_username: &str,
    runtime: &PeerRuntime,
) -> bool {
    match runtime.anti_leecher.decision(peer_username) {
        ShareAccessDecision::Allow => true,
        ShareAccessDecision::Deny => {
            tracing::info!(
                %peer_username,
                "anti-leech: denying access to our library (peer does not share music)"
            );
            false
        }
        ShareAccessDecision::Unknown => {
            let timeout = runtime.anti_leecher.config().verify_timeout;
            match probe_peer_shares(reader, out_tx, runtime, timeout).await {
                Ok(stats) => {
                    let allowed = runtime
                        .anti_leecher
                        .record_verification(peer_username, Some(stats));
                    tracing::info!(
                        %peer_username,
                        shared_files = stats.audio_files,
                        shared_folders = stats.folders,
                        shared_bytes = stats.total_bytes,
                        allowed,
                        "anti-leech: verified peer shares"
                    );
                    allowed
                }
                Err(error) => {
                    let allowed = runtime
                        .anti_leecher
                        .record_verification(peer_username, None);
                    tracing::info!(
                        %peer_username,
                        error = %error,
                        allowed,
                        "anti-leech: could not verify peer shares"
                    );
                    allowed
                }
            }
        }
    }
}

/// Sends a `SharesRequest` to the peer on the current `P` connection and waits for its
/// `SharesResponse`, returning the audio-file statistics of the peer's shares.
pub(super) async fn probe_peer_shares(
    reader: &mut PeerFrameReader,
    out_tx: &PeerFrameSender,
    runtime: &PeerRuntime,
    timeout: Duration,
) -> CoreResult<SharedLibraryStats> {
    let request = encode_peer_message(&PeerMessage::SharesRequest)?;
    send_peer_frame(out_tx, request).await;

    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let frame = tokio::time::timeout_at(deadline, reader.next_frame())
            .await
            .map_err(|_| {
                CoreError::Network(
                    "timeout waiting for peer shares during anti-leech verification".to_string(),
                )
            })?;
        let Some(payload) = frame? else {
            return Err(CoreError::Network(
                "peer closed the connection while sharing its file list".to_string(),
            ));
        };
        match decode_peer_message(&payload)? {
            PeerMessage::SharesResponse { dirs, private_dirs } => {
                return Ok(SharedLibraryStats::from_dirs(&dirs, &private_dirs));
            }
            PeerMessage::SharesRequest => {
                // The peer is also verifying/browsing us (e.g. another SoulCrate client).
                // Answering lets both sides complete the mutual verification handshake
                // instead of deadlocking until the probe timeout.
                if let Ok(frame) = encode_local_shares_frame(runtime).await {
                    send_peer_frame(out_tx, frame).await;
                }
            }
            other => {
                tracing::debug!(?other, "ignoring peer message while probing shares");
            }
        }
    }
}

/// Returns our pre-compressed `SharesResponse` frame (or an empty one when nothing is
/// shared).
pub(super) async fn encode_local_shares_frame(runtime: &PeerRuntime) -> CoreResult<Vec<u8>> {
    let cached = runtime
        .shared_index
        .read()
        .await
        .cached_shares_frame()
        .to_vec();
    if cached.is_empty() {
        encode_peer_message(&PeerMessage::SharesResponse {
            dirs: Vec::new(),
            private_dirs: Vec::new(),
        })
    } else {
        Ok(cached)
    }
}
