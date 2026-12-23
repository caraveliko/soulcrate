use super::codec::{get_string, get_u8_checked, get_u32_checked, put_string};
use bytes::{BufMut, BytesMut};
use soulcrate_core::CoreResult;

const CODE_PING: u8 = 0;
const CODE_SEARCH: u8 = 3;
const CODE_BRANCH_LEVEL: u8 = 4;
const CODE_BRANCH_ROOT: u8 = 5;

/// Messages exchanged on a distributed-network (`D`) peer connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DistributedMessage {
    Ping,
    /// Distributed search query propagated through the tree.
    Search {
        unknown: u32,
        username: String,
        token: u32,
        query: String,
    },
    BranchLevel {
        level: u32,
    },
    BranchRoot {
        username: String,
    },
    Unknown {
        code: u8,
        payload: Vec<u8>,
    },
}

#[must_use]
pub fn encode_distributed_message(msg: &DistributedMessage) -> Vec<u8> {
    let mut buf = BytesMut::with_capacity(64);
    match msg {
        DistributedMessage::Ping => buf.put_u8(CODE_PING),
        DistributedMessage::Search {
            unknown,
            username,
            token,
            query,
        } => {
            buf.put_u8(CODE_SEARCH);
            buf.put_u32_le(*unknown);
            put_string(&mut buf, username);
            buf.put_u32_le(*token);
            put_string(&mut buf, query);
        }
        DistributedMessage::BranchLevel { level } => {
            buf.put_u8(CODE_BRANCH_LEVEL);
            buf.put_u32_le(*level);
        }
        DistributedMessage::BranchRoot { username } => {
            buf.put_u8(CODE_BRANCH_ROOT);
            put_string(&mut buf, username);
        }
        DistributedMessage::Unknown { code, payload } => {
            buf.put_u8(*code);
            buf.put_slice(payload);
        }
    }
    buf.to_vec()
}

pub fn decode_distributed_message(mut payload: &[u8]) -> CoreResult<DistributedMessage> {
    let code = get_u8_checked(&mut payload, "distributed code")?;
    match code {
        CODE_PING => Ok(DistributedMessage::Ping),
        CODE_SEARCH => {
            let unknown = get_u32_checked(&mut payload, "DistributedSearch unknown")?;
            let username = get_string(&mut payload)?;
            let token = get_u32_checked(&mut payload, "DistributedSearch token")?;
            let query = get_string(&mut payload)?;
            Ok(DistributedMessage::Search {
                unknown,
                username,
                token,
                query,
            })
        }
        CODE_BRANCH_LEVEL => Ok(DistributedMessage::BranchLevel {
            level: get_u32_checked(&mut payload, "DistributedBranchLevel")?,
        }),
        CODE_BRANCH_ROOT => Ok(DistributedMessage::BranchRoot {
            username: get_string(&mut payload)?,
        }),
        other => Ok(DistributedMessage::Unknown {
            code: other,
            payload: payload.to_vec(),
        }),
    }
}
