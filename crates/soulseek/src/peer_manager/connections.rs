use crate::protocol::{
    FrameReader, PeerConnType, PeerInitMessage, ServerMessage, decode_peer_init,
    decode_peer_message, encode_peer_init, read_frame, read_raw_u32, write_frame,
};
use crate::session::normalize_username;
use soulcrate_core::{CoreError, CoreResult};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};

use super::distributed::handle_distributed_stream;
use super::messages::handle_peer_message;
use super::runtime::{FILE_INIT_TIMEOUT, PEER_INIT_TIMEOUT, PeerFrameSender, PeerRuntime};

pub(super) async fn accept_incoming_peer(mut stream: TcpStream, runtime: PeerRuntime) {
    let _ = stream.set_nodelay(true);
    let frame = match tokio::time::timeout(PEER_INIT_TIMEOUT, read_frame(&mut stream)).await {
        Ok(Ok(Some(frame))) => frame,
        Ok(Ok(None)) => return,
        Ok(Err(error)) => {
            tracing::debug!(error = %error, "failed to read peer-init frame");
            return;
        }
        Err(_) => {
            tracing::debug!("timeout waiting for peer-init frame");
            return;
        }
    };
    let init = match decode_peer_init(&frame) {
        Ok(init) => init,
        Err(error) => {
            tracing::debug!(error = %error, "invalid peer-init frame");
            return;
        }
    };

    match init {
        PeerInitMessage::PierceFirewall { token } => {
            if let Some(tx) = runtime.pierce_waiters.lock().await.remove(&token) {
                let _ = tx.send(stream);
            } else {
                tracing::debug!(token, "PierceFirewall for unknown token");
            }
        }
        PeerInitMessage::PeerInit {
            username,
            conn_type,
            ..
        } => match conn_type {
            PeerConnType::Peer => handle_peer_stream(stream, username, runtime).await,
            PeerConnType::File => dispatch_file_stream(stream, username, runtime).await,
            PeerConnType::Distributed => handle_distributed_stream(stream, username, runtime).await,
        },
    }
}

/// Reads the uploader's `FileTransferInit` token from an `F` connection and routes the
/// stream to the download task waiting for that token.
pub(super) async fn dispatch_file_stream(
    mut stream: TcpStream,
    peer_username: String,
    runtime: PeerRuntime,
) {
    let _ = stream.set_nodelay(true);
    let token = match tokio::time::timeout(FILE_INIT_TIMEOUT, read_raw_u32(&mut stream)).await {
        Ok(Ok(token)) => token,
        Ok(Err(error)) => {
            tracing::debug!(%peer_username, error = %error, "failed to read file transfer token");
            return;
        }
        Err(_) => {
            tracing::debug!(%peer_username, "timeout waiting for file transfer token");
            return;
        }
    };
    let waiter = runtime.file_waiters.lock().await.remove(&token);
    match waiter {
        Some(tx) => {
            if tx.send(stream).is_err() {
                tracing::debug!(%peer_username, token, "file transfer waiter already dropped");
            }
        }
        None => {
            tracing::debug!(%peer_username, token, "file connection for unknown transfer token");
        }
    }
}
pub(super) async fn send_peer_frame(tx: &PeerFrameSender, frame: Vec<u8>) {
    let _ = tx.send(frame).await;
}

pub(super) async fn handle_peer_stream(
    stream: TcpStream,
    peer_username: String,
    runtime: PeerRuntime,
) {
    let _ = stream.set_nodelay(true);
    let (reader, mut writer) = stream.into_split();
    let mut frames = FrameReader::new(reader);
    let key = normalize_username(&peer_username);
    let conn_id = runtime.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(16);
    runtime
        .peer_outbound
        .lock()
        .await
        .insert(key.clone(), (conn_id, out_tx.clone()));

    let writer_task = tokio::spawn(async move {
        while let Some(frame) = out_rx.recv().await {
            if write_frame(&mut writer, &frame).await.is_err() {
                break;
            }
        }
    });

    loop {
        let Ok(Some(payload)) = frames.next_frame().await else {
            break;
        };
        let Ok(message) = decode_peer_message(&payload) else {
            continue;
        };
        handle_peer_message(message, &peer_username, &runtime, &mut frames, &out_tx).await;
    }

    {
        let mut outbound = runtime.peer_outbound.lock().await;
        if outbound.get(&key).is_some_and(|(id, _)| *id == conn_id) {
            outbound.remove(&key);
        }
    }
    drop(out_tx);
    let _ = writer_task.await;
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn connect_runtime_peer(
    runtime: &PeerRuntime,
    local_username: &str,
    remote_username: &str,
    peer_addr: Option<SocketAddr>,
    conn_type: PeerConnType,
    direct_timeout: Duration,
    pierce_timeout: Duration,
    server_tx: &mpsc::Sender<ServerMessage>,
) -> CoreResult<TcpStream> {
    if let Some(addr) = peer_addr
        && let Ok(Ok(mut stream)) =
            tokio::time::timeout(direct_timeout, TcpStream::connect(addr)).await
    {
        let _ = stream.set_nodelay(true);
        // The `PeerInit` token is always 0 in the modern protocol.
        let init = encode_peer_init(&PeerInitMessage::PeerInit {
            username: local_username.to_string(),
            conn_type,
            token: 0,
        });
        if write_frame(&mut stream, &init).await.is_ok() {
            tracing::debug!(peer = %remote_username, %addr, "direct peer connection established");
            return Ok(stream);
        }
    }

    let token = runtime.next_token();
    let (tx, rx) = oneshot::channel();
    runtime.pierce_waiters.lock().await.insert(token, tx);

    if server_tx
        .send(ServerMessage::ConnectToPeer {
            token,
            username: remote_username.to_string(),
            conn_type: conn_type.as_str().to_string(),
        })
        .await
        .is_err()
    {
        runtime.pierce_waiters.lock().await.remove(&token);
        return Err(CoreError::Network(
            "soulseek server outbound channel closed".to_string(),
        ));
    }

    match tokio::time::timeout(pierce_timeout, rx).await {
        Ok(Ok(stream)) => {
            let _ = stream.set_nodelay(true);
            tracing::debug!(peer = %remote_username, token, "indirect peer connection established");
            Ok(stream)
        }
        Ok(Err(_)) => Err(CoreError::Network(
            "pierce firewall waiter dropped".to_string(),
        )),
        Err(_) => {
            runtime.pierce_waiters.lock().await.remove(&token);
            Err(CoreError::Network(format!(
                "NAT traversal timeout waiting for {remote_username}"
            )))
        }
    }
}
