//! What outlives the page it came from: recordings, recipes, passkeys and the cookies of a person's own browser.

use crate::none;
use serde::{Deserialize, Serialize};

/// The most a recording may weigh: it has no other end.
pub const RECORDING_MAX: u64 = 100 * 1024 * 1024;
/// The most of one that a single answer carries.
pub const RECORDING_CHUNK: u64 = 4 * 1024 * 1024;
/// How long a page waits for its passkey.
pub const PASSKEY_WAITS_MS: u64 = 120_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    #[default]
    H264,
    Hevc,
    Av1,
}

impl Codec {
    pub const ALL: [Self; 3] = [Self::H264, Self::Hevc, Self::Av1];

    pub const fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::Av1 => "AV1",
        }
    }

    /// What a browser is asked for, the best first.
    pub const fn types(self) -> &'static [&'static str] {
        match self {
            Self::H264 => &[
                "video/mp4;codecs=avc1.640028",
                "video/mp4;codecs=avc1.4d0028",
                "video/mp4;codecs=avc1.42E01E",
                "video/mp4;codecs=avc1",
            ],
            Self::Hevc => &[
                "video/mp4;codecs=hvc1.1.6.L123.B0",
                "video/mp4;codecs=hev1.1.6.L123.B0",
                "video/mp4;codecs=hvc1",
                "video/mp4;codecs=hev1",
            ],
            Self::Av1 => &["video/mp4;codecs=av01", "video/mp4;codecs=av01.0.08M.08"],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub mime: String,
    pub bytes: u64,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub frame_rate: Option<u32>,
    /// The pictures that were drawn in it.
    #[serde(default, skip_serializing_if = "none")]
    pub frames: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub codec: Option<Codec>,
    pub reason: Ending,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ending {
    Stopped,
    Size,
    Error,
}

/// A script that was run once and is kept for the next agent that needs the same thing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    pub name: String,
    pub about: String,
    #[serde(default, skip_serializing_if = "none")]
    pub usage: Option<String>,
    /// The hosts that its run reached.
    pub sites: Vec<String>,
    pub saved_at: i64,
    pub runs: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub last_run: Option<LastRun>,
    /// Only for who asks for this very one.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LastRun {
    pub at: i64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PasskeyDecision {
    Status,
    Cancel,
    Use,
    Create,
}

/// A page that waits for a passkey: a browser with no window shows nobody the dialog of one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyRequest {
    pub id: String,
    pub tab_id: String,
    pub kind: PasskeyKind,
    pub rp_id: String,
    pub origin: String,
    pub since: i64,
    /// When it is refused if nobody answers.
    pub until: i64,
    /// The passkeys a sign-in takes. Any of the site when there is none.
    #[serde(default, skip_serializing_if = "none")]
    pub allowed: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub user: Option<PasskeyUser>,
    #[serde(default, skip_serializing_if = "none")]
    pub rp_name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PasskeyKind {
    /// A sign-in.
    Get,
    Create,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyUser {
    pub name: String,
    pub display_name: String,
}

/// Every one of its bytes in base64url.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Passkey {
    pub credential_id: String,
    pub rp_id: String,
    pub private_key: String,
    #[serde(default, skip_serializing_if = "none")]
    pub user_handle: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub sign_count: Option<u32>,
}

/// Nothing prints the key of one.
impl std::fmt::Debug for Passkey {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(to, "a passkey of {}", self.rp_id)
    }
}

/// The one a page had made, and what its site said of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MadePasskey {
    #[serde(flatten)]
    pub passkey: Passkey,
    pub discoverable: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub rp_name: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub user_name: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub user_display_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportCookiesParams {
    pub profile: ImportedProfile,
    pub cookies: Vec<Cookie>,
}

/// The profile of the desktop app that they come from. This core makes one of the same id when it has none.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportedProfile {
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "none")]
    pub expires: Option<f64>,
    #[serde(default, skip_serializing_if = "none")]
    pub http_only: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub secure: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub same_site: Option<SameSite>,
}

/// Which pages of other sites a cookie goes along with.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Imported {
    pub imported: usize,
    pub profile: String,
}
