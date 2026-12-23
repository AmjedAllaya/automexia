//! Messages between a hook process and the host.
//!
//! The hook process speaks an agent's format on one side and these messages on
//! the other. The host therefore never sees an agent-specific payload.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agent::PaneId;
use crate::event::{HookEvent, Outcome};
use crate::MAX_MESSAGE_BYTES;

/// Version of the messages below. A host rejects any other value.
pub const PROTOCOL_VERSION: u32 = 1;

/// Identifies one request. It names the files that carry request and answer,
/// so it is limited to 32 lowercase hexadecimal digits.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct RequestId(String);

impl RequestId {
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidRequestId> {
        let value = value.into();
        if value.len() == 32
            && value
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            Ok(Self(value))
        } else {
            Err(InvalidRequestId)
        }
    }

    /// A fresh identifier, unique across processes and calls. It need not be
    /// unguessable: only the same user can write to the spool.
    pub fn generate() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut hasher = Sha256::new();
        hasher.update(nanos.to_le_bytes());
        hasher.update(std::process::id().to_le_bytes());
        hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
        let digest = hasher.finalize();
        let hex: String = digest
            .iter()
            .take(16)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self(hex)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for RequestId {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidRequestId;

impl fmt::Display for InvalidRequestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("request id must be 32 lowercase hexadecimal digits")
    }
}

impl std::error::Error for InvalidRequestId {}

/// A hook process reports an event and, for gating events, waits for the answer.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookRequest {
    pub v: u32,
    pub id: RequestId,
    pub pane: PaneId,
    pub event: HookEvent,
}

impl HookRequest {
    pub fn new(pane: PaneId, event: HookEvent) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id: RequestId::generate(),
            pane,
            event,
        }
    }
}

/// The host's answer to a gating event.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookResponse {
    pub v: u32,
    pub id: RequestId,
    pub outcome: Outcome,
}

impl HookResponse {
    pub fn new(id: RequestId, outcome: Outcome) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            outcome,
        }
    }
}

/// A message could not be read.
#[derive(Debug, Eq, PartialEq)]
pub enum DecodeError {
    TooLarge,
    Malformed(String),
    UnsupportedVersion(u32),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::TooLarge => {
                write!(formatter, "message exceeds {MAX_MESSAGE_BYTES} bytes")
            }
            DecodeError::Malformed(reason) => {
                write!(formatter, "malformed message: {reason}")
            }
            DecodeError::UnsupportedVersion(v) => {
                write!(formatter, "unsupported protocol version {v}")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

fn decode<'a, T: Deserialize<'a>>(
    bytes: &'a [u8],
    version: impl Fn(&T) -> u32,
) -> Result<T, DecodeError> {
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err(DecodeError::TooLarge);
    }
    let message: T = serde_json::from_slice(bytes)
        .map_err(|error| DecodeError::Malformed(error.to_string()))?;
    match version(&message) {
        PROTOCOL_VERSION => Ok(message),
        other => Err(DecodeError::UnsupportedVersion(other)),
    }
}

pub fn decode_request(bytes: &[u8]) -> Result<HookRequest, DecodeError> {
    decode(bytes, |request: &HookRequest| request.v)
}

pub fn decode_response(bytes: &[u8]) -> Result<HookResponse, DecodeError> {
    decode(bytes, |response: &HookResponse| response.v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentKind;
    use crate::event::{EventKind, ToolCall};

    fn request() -> HookRequest {
        HookRequest::new(
            PaneId::new("abc-1").unwrap(),
            HookEvent {
                agent: AgentKind::Codex,
                kind: EventKind::PermissionRequest,
                session_id: None,
                cwd: None,
                tool: Some(ToolCall {
                    name: "Bash".into(),
                    command: Some("ls".into()),
                    paths: vec![],
                    plan: None,
                    echo: None,
                }),
            },
        )
    }

    #[test]
    fn requests_and_responses_round_trip() {
        let request = request();
        let bytes = serde_json::to_vec(&request).unwrap();
        assert_eq!(decode_request(&bytes).unwrap(), request);
        let response = HookResponse::new(
            request.id.clone(),
            Outcome::Deny {
                reason: "no".into(),
            },
        );
        assert_eq!(
            decode_response(&serde_json::to_vec(&response).unwrap()).unwrap(),
            response
        );
    }

    #[test]
    fn generated_ids_are_valid_and_distinct() {
        let ids: std::collections::HashSet<_> =
            (0..1000).map(|_| RequestId::generate()).collect();
        assert_eq!(ids.len(), 1000);
        assert!(ids.iter().all(|id| RequestId::new(id.as_str()).is_ok()));
    }

    #[test]
    fn ids_cannot_escape_the_spool_directory() {
        for bad in [
            "",
            "../etc/passwd",
            &"A".repeat(32),
            &"g".repeat(32),
            &"a".repeat(31),
            &"a".repeat(33),
        ] {
            assert!(RequestId::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn foreign_versions_oversized_and_unknown_fields_are_refused() {
        let mut value = serde_json::to_value(request()).unwrap();
        value["v"] = 2.into();
        assert_eq!(
            decode_request(value.to_string().as_bytes()),
            Err(DecodeError::UnsupportedVersion(2))
        );
        let mut value = serde_json::to_value(request()).unwrap();
        value["extra"] = true.into();
        assert!(matches!(
            decode_request(value.to_string().as_bytes()),
            Err(DecodeError::Malformed(_))
        ));
        assert_eq!(
            decode_request(&vec![b' '; MAX_MESSAGE_BYTES + 1]),
            Err(DecodeError::TooLarge)
        );
        assert!(decode_request(b"nope").is_err());
    }
}
