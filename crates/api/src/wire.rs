//! The frames of a connection: JSON-RPC 2.0, one text message each.

use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::borrow::Cow;

/// A method call. Its `id` is echoed as it came: a number for one client, a string for another.
#[derive(Debug, Serialize, Deserialize)]
pub struct Request<'a> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Box<RawValue>>,
    #[serde(borrow)]
    pub method: Cow<'a, str>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    pub params: Option<&'a RawValue>,
    /// The client takes a long answer [in pieces](PIECE), to see it come.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub progress: bool,
}

/// An answer longer than this leaves in pieces of this size, for who asked. Each is a line of JSON after [`PIECE_MARK`],
/// which says whose it is and how much there is, then the text itself.
pub const PIECE: usize = 64 << 10;
pub const PIECE_MARK: char = '\u{1e}';

/// What a client receives: an event, which has a `method`, or the answer to the call that had this `id`.
#[derive(Debug, Deserialize)]
pub struct Incoming {
    pub method: Option<String>,
    pub params: Option<Box<RawValue>>,
    pub id: Option<Value>,
    pub result: Option<Box<RawValue>>,
    pub error: Option<Problem>,
}

/// Why a call has no result. `message` is written for the person who made it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Problem {}

/// `Problem::code`.
pub mod code {
    pub const PARSE: i32 = -32700;
    pub const INVALID_REQUEST: i32 = -32600;
    pub const UNKNOWN_METHOD: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL: i32 = -32603;
    pub const UNAUTHORIZED: i32 = -32001;
    pub const NOT_FOUND: i32 = -32004;
    pub const REFUSED: i32 = -32010;
    pub const UNAVAILABLE: i32 = -32011;
}

/// Why the core closed a connection.
pub mod close {
    /// The core ends. Another one may take its place.
    pub const ENDING: u16 = 1001;
    pub const OVERLOADED: u16 = 1013;
    pub const UNAUTHORIZED: u16 = 4001;
    pub const BAD_ORIGIN: u16 = 4003;
    pub const PROTOCOL_MISMATCH: u16 = 4010;
    pub const DEVICE_REVOKED: u16 = 4011;
}
