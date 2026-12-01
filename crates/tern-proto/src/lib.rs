//! Wire types for the Tern mesh. Every message that crosses a node boundary
//! is defined here, and only here.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Bump when any wire type changes incompatibly.
pub const PROTO_VERSION: u16 = 1;

/// Hard cap on a frame payload, so a peer can't make us allocate gigabytes.
pub const MAX_FRAME_LEN: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Capability {
    Container,
    Wasm,
    Agent,
    LlamaRpc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub proto_version: u16,
    pub node_name: String,
    pub os: String,
    pub capabilities: Vec<Capability>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuStats {
    pub name: String,
    pub util_percent: u32,
    pub vram_free_mb: u64,
    pub vram_total_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Heartbeat {
    pub cpu_percent: f32,
    pub ram_free_mb: u64,
    pub ram_total_mb: u64,
    pub gpu: Option<GpuStats>,
    pub idle_secs: Option<u64>,
}

/// Messages exchanged between nodes. Append new variants at the END only:
/// postcard encodes the variant by index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Message {
    Hello(Hello),
    Heartbeat(Heartbeat),
}

/// Requests from the `tern` CLI to its local daemon (local socket only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalRequest {
    ListNodes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeStatus {
    /// The node answering the request.
    SelfNode,
    Online,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeInfo {
    pub name: String,
    pub os: String,
    pub status: NodeStatus,
    pub heartbeat: Option<Heartbeat>,
    pub last_seen_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LocalResponse {
    Nodes(Vec<NodeInfo>),
}

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("frame too large: {0} bytes (max {MAX_FRAME_LEN})")]
    FrameTooLarge(usize),
    #[error("frame truncated or length mismatch")]
    BadLength,
    #[error("postcard: {0}")]
    Codec(#[from] postcard::Error),
}

/// Encode any wire value as `u32 big-endian length` + postcard bytes.
pub fn encode_frame<T: Serialize>(msg: &T) -> Result<Vec<u8>, ProtoError> {
    let payload = postcard::to_stdvec(msg)?;
    if payload.len() > MAX_FRAME_LEN {
        return Err(ProtoError::FrameTooLarge(payload.len()));
    }
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Validate a 4-byte header and return the payload length that follows.
/// Stream readers call this, then read exactly that many bytes.
pub fn parse_header(header: [u8; 4]) -> Result<usize, ProtoError> {
    let len = u32::from_be_bytes(header) as usize;
    if len > MAX_FRAME_LEN {
        return Err(ProtoError::FrameTooLarge(len));
    }
    Ok(len)
}

/// Decode a payload (without the length prefix).
pub fn decode_payload<T: for<'a> Deserialize<'a>>(payload: &[u8]) -> Result<T, ProtoError> {
    Ok(postcard::from_bytes(payload)?)
}

/// Decode one complete frame (header + payload).
pub fn decode_frame<T: for<'a> Deserialize<'a>>(frame: &[u8]) -> Result<T, ProtoError> {
    let header: [u8; 4] = frame
        .get(..4)
        .and_then(|h| h.try_into().ok())
        .ok_or(ProtoError::BadLength)?;
    let len = parse_header(header)?;
    if frame.len() != 4 + len {
        return Err(ProtoError::BadLength);
    }
    decode_payload(&frame[4..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(m: Message) {
        let f = encode_frame(&m).unwrap();
        assert_eq!(
            u32::from_be_bytes(f[..4].try_into().unwrap()) as usize,
            f.len() - 4
        );
        assert_eq!(decode_frame::<Message>(&f).unwrap(), m);
    }

    #[test]
    fn hello_roundtrip() {
        roundtrip(Message::Hello(Hello {
            proto_version: PROTO_VERSION,
            node_name: "a".into(),
            os: "ubuntu".into(),
            capabilities: vec![Capability::Agent, Capability::Container],
        }));
    }

    #[test]
    fn heartbeat_roundtrip() {
        roundtrip(Message::Heartbeat(Heartbeat {
            cpu_percent: 12.5,
            ram_free_mb: 9000,
            ram_total_mb: 16000,
            gpu: Some(GpuStats {
                name: "GTX".into(),
                util_percent: 3,
                vram_free_mb: 3800,
                vram_total_mb: 4000,
            }),
            idle_secs: Some(7),
        }));
        roundtrip(Message::Heartbeat(Heartbeat {
            cpu_percent: 0.0,
            ram_free_mb: 1,
            ram_total_mb: 2,
            gpu: None,
            idle_secs: None,
        }));
    }

    #[test]
    fn local_roundtrip() {
        let req = encode_frame(&LocalRequest::ListNodes).unwrap();
        assert_eq!(
            decode_frame::<LocalRequest>(&req).unwrap(),
            LocalRequest::ListNodes
        );
        let resp = LocalResponse::Nodes(vec![NodeInfo {
            name: "a".into(),
            os: "ubuntu".into(),
            status: NodeStatus::Online,
            heartbeat: None,
            last_seen_ms: Some(1200),
        }]);
        let f = encode_frame(&resp).unwrap();
        assert_eq!(decode_frame::<LocalResponse>(&f).unwrap(), resp);
    }

    #[test]
    fn rejects_oversized_and_truncated() {
        let huge = ((MAX_FRAME_LEN + 1) as u32).to_be_bytes();
        assert!(matches!(
            parse_header(huge),
            Err(ProtoError::FrameTooLarge(_))
        ));
        let mut f = encode_frame(&Message::Heartbeat(Heartbeat {
            cpu_percent: 1.0,
            ram_free_mb: 1,
            ram_total_mb: 2,
            gpu: None,
            idle_secs: None,
        }))
        .unwrap();
        f.pop();
        assert!(matches!(
            decode_frame::<Message>(&f),
            Err(ProtoError::BadLength)
        ));
    }
}
