//! Dictation: a recording becomes text, by a program of this machine or by a service that is paid with a key.
//!
//! The recording comes and goes with its request. It is in no row, no event and no log.

use crate::{DEVICE, Done, Empty, OWNER, call::methods, none, secrets::Typed};
use serde::{Deserialize, Serialize};

methods! {
    Read = "speech.status" (Empty) -> Status, DEVICE;
    ReadConfig = "speech.config" (Empty) -> Config, OWNER;
    Configure = "speech.configure" (ConfigureParams) -> Status, OWNER;
    /// A model of Boite's own. There is none yet, and it says what to do instead.
    Install = "speech.install" (InstallParams) -> Status, OWNER;
    /// Somebody begins to speak: the program reads its model meanwhile.
    Warm = "speech.warm" (Empty) -> Done, DEVICE;
    /// One at a time for each connection.
    Transcribe = "speech.transcribe" (TranscribeParams) -> Heard, DEVICE;
    Cancel = "speech.cancel" (CancelParams) -> Done, DEVICE;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    #[default]
    Local,
    Api,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Service {
    #[default]
    Groq,
    Openrouter,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub engine: Engine,
    /// Two letters, or nothing to have it detected.
    pub language: String,
    pub api_provider: Service,
    /// Whether the other service is asked when the first one fails.
    pub fallback: bool,
    /// The program that listens, `whisper-server` or `whisper-cli`. Without one, what `PATH` has.
    pub executable: String,
    /// The file it listens with.
    pub model_path: String,
    /// A model of Boite's own, where the path names none.
    #[serde(default)]
    pub model: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureParams {
    #[serde(flatten)]
    pub config: Config,
    /// Nothing leaves the key as it is, an empty one takes it away.
    #[serde(default, skip_serializing_if = "none")]
    pub groq_key: Option<Typed>,
    #[serde(default, skip_serializing_if = "none")]
    pub openrouter_key: Option<Typed>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstallParams {
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
}

/// What a service made of the key that is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyState {
    #[default]
    Unchecked,
    Working,
    Rejected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Another one after every change: a recording made before it is refused.
    pub revision: String,
    pub engine: Engine,
    pub ready: bool,
    pub local_ready: bool,
    pub groq_key_set: bool,
    pub openrouter_key_set: bool,
    pub groq_key_state: KeyState,
    pub openrouter_key_state: KeyState,
    pub error: Option<String>,
    pub preview_interval_ms: u32,
    #[serde(flatten)]
    pub models: Models,
}

/// The models of Boite's own: none, and none on its way.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Models {
    pub models: [(); 0],
    pub installing: bool,
    pub downloading: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub can_install_runtime: bool,
    pub runtime_outdated: bool,
    pub streaming: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeParams {
    pub request_id: String,
    pub revision: String,
    /// A WAV file in base64: 16 bits, 16 kHz, one voice, two minutes at most.
    pub audio: String,
    /// It is not over yet: speed counts more than every word.
    #[serde(default)]
    pub preview: bool,
    /// What a preview of the same recording heard.
    #[serde(default, skip_serializing_if = "none")]
    pub language: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub language: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelParams {
    pub request_id: String,
}
