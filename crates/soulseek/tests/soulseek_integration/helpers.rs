use pretty_assertions::assert_eq;
use soulcrate_soulseek::{DistributedMessage, decode_distributed_message, read_frame};
use std::path::PathBuf;
use std::time::Duration;

pub(crate) fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

pub(crate) async fn read_until_distributed_search(
    stream: &mut tokio::net::TcpStream,
) -> DistributedMessage {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), read_frame(stream))
            .await
            .expect("timed out waiting for distributed search")
            .unwrap()
            .unwrap();
        let message = decode_distributed_message(&frame).unwrap();
        if matches!(message, DistributedMessage::Search { .. }) {
            return message;
        }
    }
}

pub(crate) fn hex_bytes(hex: &str) -> Vec<u8> {
    let cleaned: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
    assert_eq!(cleaned.len() % 2, 0, "hex string must have an even length");
    cleaned
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

pub(crate) fn push_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&u32::try_from(s.len()).unwrap().to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
}

pub(crate) fn push_wire_ip(buf: &mut Vec<u8>, ip: [u8; 4]) {
    buf.extend_from_slice(&u32::from_be_bytes(ip).to_le_bytes());
}
