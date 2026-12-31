//! Dictation: a recording becomes text, by a program of this machine or by a service that is paid with a key.
//!
//! The recording comes and goes with its request. It is in no row, no event and no log.

use crate::{DEVICE, Done, Empty, OWNER, call::methods, none, secrets::Typed};
use serde::{Deserialize, Serialize};

methods! {
    Read = "speech.status" (Empty) -> Status, DEVICE;
    ReadConfig = "speech.config" (Empty) -> Config, OWNER;
    Configure = "speech.configure" (ConfigureParams) -> Status, OWNER;
    /// Brings a model and what runs it, then uses it. The answer comes at once, and the status says how far it is.
    Install = "speech.install" (InstallParams) -> Status, OWNER;
    /// Gives up the model that is on its way, or the one that has just come.
    InstallCancel = "speech.installCancel" (Empty) -> Status, OWNER;
    /// Without a model, all of them and what runs them.
    Uninstall = "speech.uninstall" (UninstallParams) -> Status, OWNER;
    /// Somebody begins to speak: the program reads its model meanwhile.
    Warm = "speech.warm" (Empty) -> Done, DEVICE;
    /// One at a time for each connection.
    Transcribe = "speech.transcribe" (TranscribeParams) -> Heard, DEVICE;
    Cancel = "speech.cancel" (CancelParams) -> Done, DEVICE;
    /// A recording that is written down while it is made, for a model that can.
    StreamStart = "speech.streamStart" (StreamParams) -> Done, DEVICE;
    /// Two seconds at most, each with the number after the last. The answer is the text so far.
    StreamChunk = "speech.streamChunk" (ChunkParams) -> Written, DEVICE;
    /// The rest, if there is any. The answer is the whole text.
    StreamFinish = "speech.streamFinish" (ChunkParams) -> Written, DEVICE;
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
    /// A model of Boite's own, where the path names none. Whoever leaves it out keeps the one there is.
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

/// One of them, or none for the model in use.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstallParams {
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UninstallParams {
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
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

/// The models of Boite's own, and the one on its way.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Models {
    pub models: Vec<Model>,
    pub installing: bool,
    pub downloading: Option<String>,
    pub downloaded_bytes: u64,
    /// Zero until the server of a link has said it.
    pub total_bytes: u64,
    /// Boite has what runs the model in use on this machine, there or to be brought.
    pub can_install_runtime: bool,
    /// What runs it answers slower than the one there is now.
    pub runtime_outdated: bool,
    /// The engine in use writes a recording down while it is made.
    pub streaming: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// Zero while it is not known.
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub tier: Option<Tier>,
    /// Where one that was added from a link came from.
    #[serde(default, skip_serializing_if = "none")]
    pub host: Option<String>,
    pub installed: bool,
    /// Whisper without.
    #[serde(default, skip_serializing_if = "none")]
    pub backend: Option<Backend>,
    #[serde(default, skip_serializing_if = "none")]
    pub streaming: Option<bool>,
    /// Kept for those who chose it once.
    #[serde(default, skip_serializing_if = "none")]
    pub legacy: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Catalogue,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    Fast,
    Balanced,
    Accurate,
    /// The text comes while the person speaks.
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Backend {
    Whistle,
    Nemotron,
    Parakeet,
    Cohere,
    Tinyasr,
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
    /// The one the interface speaks, two letters, for a model that has to be told and was not.
    #[serde(default, skip_serializing_if = "none")]
    pub app_language: Option<String>,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamParams {
    pub request_id: String,
    pub revision: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkParams {
    pub request_id: String,
    pub revision: String,
    pub sequence: i64,
    /// As in a transcription, and as short as it is.
    #[serde(default, skip_serializing_if = "none")]
    pub audio: Option<String>,
}

/// What a recording says so far.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Written {
    pub text: String,
}
