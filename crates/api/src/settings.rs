//! Settings: one document, with the value of each until somebody chooses another.

use crate::{
    AGENT,
    Audience::Everyone,
    DEVICE, Empty, OWNER, QuestionId, ThreadId,
    agent::OwnParams,
    call::{events, methods},
    mochis::Bearings,
    none,
    rules::{
        Dashboard, Folder, FolderName, Items, Name, Network, Origin, ProfileId, ProfileName, Program, PublicOrigin,
        Service, Socket, SyncKey, UserAgent, Whole, given, some, written,
    },
    team::Machine,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// One line for each setting: its name, what it may be, and what it is until somebody chooses.
macro_rules! settings {
    ($($(#[$about:meta])* $name:ident: $what:ty $(= $value:expr)?;)*) => {
        #[derive(Clone, Debug, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct Settings {
            $($(#[$about])* pub $name: $what,)*
            /// The settings of a newer version, kept for it.
            #[serde(flatten)]
            pub more: Map<String, Value>,
        }

        impl Default for Settings {
            fn default() -> Self {
                Self { $($name: settings!(@ $($value)?),)* more: Map::new() }
            }
        }
    };
    (@) => { Default::default() };
    (@ $value:expr) => { $value };
}

settings! {
    // Agents at work.
    /// Minutes an agent process stays ready after its turn. Zero closes it at once.
    warm_process_minutes: Whole<0, { u32::MAX }> = Whole(0);
    agent_cpu_cap_percent: Whole<0, 100> = Whole(75);
    agent_memory_budget_percent: Whole<10, 90> = Whole(60);
    /// Zero sets no limit.
    thread_memory_cap_mb: Whole<0, 1_048_576> = Whole(0);
    /// Zero lets Boite choose.
    memory_reserve_mb: Whole<0, 1_048_576> = Whole(0);
    memory_protection: bool = true;
    keep_awake: bool = true;
    /// Agents do not take the focus of the person's windows, and make no sound.
    focus_guard: bool = true;
    mute_agents: bool = true;
    reap_orphans: bool = true;
    auto_update_harnesses: bool = false;
    auto_install_updates: bool = false;
    auto_resume_limited_threads: bool = true;
    agent_log_access: bool = true;
    agent_bot_creation: BotCreation = BotCreation::Ask;
    coordination_reach: Reach = Reach::Project;
    subscription_proxy: Option<SubscriptionProxy>;

    // Conversations.
    async_questions: bool = true;
    short_answers: bool = true;
    prompt_suggestions: bool = true;
    tool_summaries: bool = false;
    /// Who writes the titles. Nobody: the first words of the conversation.
    title_model: Option<TitleModel>;
    /// `null` turns it off.
    auto_compact: Option<AutoCompact> = Some(AutoCompact::default());
    background_compaction: bool = false;
    compaction_by_type: CompactionByType;
    #[serde(deserialize_with = "written")]
    compaction_summary: Option<String>;
    cache_keepalive: Option<CacheKeepalive>;
    /// What the person writes in place of the blocks of the guide that agents read. An empty text leaves one out.
    boite_instructions: BTreeMap<String, String>;
    model_favorites: ModelFavorites;
    /// The accounts, in the order their limits are shown.
    quota_order: Items<Name, 512>;

    // What is kept. Zero days keeps it for ever.
    thread_done_retention_days: Whole<0, 3650> = Whole(3);
    thread_deletion_retention_days: Whole<0, 3650> = Whole(30);
    #[serde(skip_serializing_if = "none")]
    transcript_storage: Option<TranscriptStorage>;
    worktree_storage: WorktreeStorage = WorktreeStorage::Project { directory: None };
    storage_cleanup: StorageCleanup;

    // Who reaches this machine.
    listen_on_lan: bool = false;
    public_url: Option<PublicOrigin>;
    browser_origins: Items<Origin, 32>;
    trusted_proxies: Items<Network, 32>;
    group_threads: bool = false;
    group_bots: bool = false;
    /// What this machine does not take from the one whose settings it follows.
    sync_overrides: Items<SyncKey, 256>;

    // The browser and the windows that agents see.
    browser_profiles: Items<BrowserProfile, 32>;
    browser_default_profile: ProfileId = ProfileId("default".into());
    browser_builtin_profiles: BuiltinProfiles;
    window_capture_exclusions: Items<Program, 100>;
    dexter_pointer_url: Option<Socket>;
    /// Absent until somebody chooses: an app then hands over the choice it made before this was a setting.
    #[serde(skip_serializing_if = "none")]
    discord_presence: Option<bool>;

    // Experiments that are of the machine, not of an app.
    contacts: bool = false;
    device_stream: bool = false;
    codex_computer_use: bool = false;
    dexter_pointer: bool = false;
    decisions_note: bool = false;
    incidents: bool = false;
    panel_apps: bool = false;
    remote_access: bool = false;
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BotCreation {
    Ask,
    Free,
}

/// From the narrowest to the widest.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reach {
    Project,
    Machine,
    Group,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionProxy {
    pub enabled: bool,
    pub kind: ProxyKind,
    pub base_url: Service,
    pub dashboard_url: Dashboard,
    #[serde(default, skip_serializing_if = "none")]
    pub mode: Option<ProxyMode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyKind {
    Douane,
    CliProxyApi,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProxyMode {
    Remote,
    /// Boite runs it. Only Douane can be run.
    Local,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleModel {
    pub provider_id: Name,
    pub model: Name,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoCompact {
    /// `null` leaves only the moments.
    pub tokens: Option<Whole<1_000, 10_000_000>>,
    pub moments: Items<Moment, 3>,
    /// The smallest conversation worth it before its cache lapses: any for `null`, the choice of Boite when absent.
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub cache_expiry_min_tokens: Option<Option<Whole<1_000, 10_000_000>>>,
    /// The shortest life of a cache that is worth it, in the same way.
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub cache_expiry_min_cache_seconds: Option<Option<Whole<60, 86_400>>>,
}

impl Default for AutoCompact {
    fn default() -> Self {
        let moments = Items(vec![Moment::CacheExpiry]);
        Self { tokens: None, moments, cache_expiry_min_tokens: None, cache_expiry_min_cache_seconds: None }
    }
}

/// When a conversation may be compacted without anybody waiting for it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Moment {
    TurnEnd,
    /// The agent has answered, and waits for work it left running.
    Background,
    CacheExpiry,
}

/// Rules of their own, in place of the ones above.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompactionByType {
    #[serde(skip_serializing_if = "none")]
    pub agent: Option<CompactionPolicy>,
    #[serde(skip_serializing_if = "none")]
    pub subagent: Option<CompactionPolicy>,
    #[serde(skip_serializing_if = "none")]
    pub bot: Option<CompactionPolicy>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionPolicy {
    pub auto_compact: Option<AutoCompact>,
    pub background_compaction: bool,
    #[serde(default, deserialize_with = "written", skip_serializing_if = "none")]
    pub compaction_summary: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CacheKeepalive {
    pub hours: Whole<1, 24>,
}

/// Every machine of the owner has the list that was changed last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelFavorites {
    /// When it changed, in milliseconds.
    pub at: u64,
    pub items: Items<ModelFavorite, 200>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFavorite {
    pub provider_id: Name,
    pub model: FavoriteModel,
    /// Its label: an id means nothing on another machine.
    #[serde(default, skip_serializing_if = "none")]
    pub account: Option<Name>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FavoriteModel {
    pub id: Name,
    pub name: Name,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranscriptStorage {
    pub mode: TranscriptMode,
    /// Kept when another mode is picked.
    #[serde(default, skip_serializing_if = "none")]
    pub custom: Option<TranscriptPolicy>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TranscriptMode {
    Delete,
    Classic,
    Storage,
    Custom,
}

/// Days before each step. `null` never takes it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TranscriptPolicy {
    pub idle_compact_days: Option<Whole<0, 3650>>,
    pub deleted_compact_days: Option<Whole<0, 3650>>,
    pub deleted_erase_days: Option<Whole<0, 3650>>,
    pub images_erase_days: Option<Whole<0, 3650>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "mode")]
pub enum WorktreeStorage {
    /// Inside each project.
    Project { directory: Option<Folder> },
    /// All of them in one folder.
    Shared { directory: Folder },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct StorageCleanup {
    pub worktree_keep_when: KeepWhen,
    /// Zero never cleans one.
    pub worktree_idle_days: Whole<0, 3650>,
    pub scratch_folders: Items<Folder, 16>,
    pub scratch_after_days: Whole<1, 3650>,
    /// The names of the folders that stay.
    pub scratch_keep: Items<FolderName, 500>,
}

impl Default for StorageCleanup {
    fn default() -> Self {
        Self {
            worktree_keep_when: KeepWhen::UncommittedChanges,
            worktree_idle_days: Whole(14),
            scratch_folders: Items::default(),
            scratch_after_days: Whole(7),
            scratch_keep: Items::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeepWhen {
    UncommittedChanges,
    AnyLocalFiles,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProfile {
    pub id: ProfileId,
    pub name: ProfileName,
    #[serde(default, skip_serializing_if = "none")]
    pub engine: Option<Engine>,
    #[serde(default, skip_serializing_if = "none")]
    pub user_agent: Option<BrowserUserAgent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    App,
    Chrome,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserUserAgent {
    pub mode: UserAgentMode,
    pub value: UserAgent,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UserAgentMode {
    Suffix,
    Replace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BuiltinProfiles {
    #[serde(skip_serializing_if = "none")]
    pub default: Option<BuiltinProfile>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BuiltinProfile {
    #[serde(skip_serializing_if = "none")]
    pub engine: Option<Engine>,
}

methods! {
    Get = "settings.get" (Empty) -> Settings, DEVICE;
    Set = "settings.set" (Map<String, Value>) -> Settings, OWNER;
    /// What another machine of the owner has, for the settings that this one takes from it.
    Follow = "settings.follow" (FollowParams) -> Settings, OWNER;
    Instruct = "settings.boiteInstruction" (InstructParams) -> Settings, OWNER;
    /// What an agent may read, and ask a person to change.
    Read = "agent.settings" (OwnParams) -> Reading, AGENT;
    /// Puts a card in the conversation. How it went comes to the agent as a message.
    Request = "settings.request" (RequestParams) -> Requested, AGENT;
    /// An app says what it is set to, and hears what the desktop app is.
    Prefer = "client.preferences" (Preferences) -> Preferred, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reading {
    /// The app of the person. This core does not know it.
    pub app: Option<()>,
    pub settings: Vec<Readable>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Readable {
    pub key: String,
    pub value: Value,
    /// Where it is in the settings.
    pub page: String,
    pub section: String,
    /// A person only changes it there, where it says what it does.
    pub sensitive: bool,
}

/// Another value for a setting, or a page to open.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestParams {
    pub thread_id: ThreadId,
    /// What the person reads.
    pub reason: String,
    #[serde(default, skip_serializing_if = "none")]
    pub key: Option<String>,
    #[serde(default, deserialize_with = "some", skip_serializing_if = "none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub section: Option<String>,
    /// The machine of the group whose setting it is, when it is another one.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Requested {
    pub question_id: QuestionId,
    pub setting: SettingAsk,
}

/// What a card about the settings asks of a person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SettingAsk {
    Change {
        key: String,
        value: Value,
        /// What it was when the agent asked.
        previous: Value,
        page: String,
        section: String,
        sensitive: bool,
        /// The other machine of the group whose setting it is.
        #[serde(default, skip_serializing_if = "none")]
        machine: Option<Machine>,
    },
    Open {
        page: String,
        section: Option<String>,
    },
    /// A mochi that does not exist yet.
    Bot {
        bot: Box<Bearings>,
        /// The names of its projects.
        projects: Vec<String>,
        model: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FollowParams {
    pub patch: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstructParams {
    pub id: String,
    /// `null` gives the block its own text again.
    pub text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preferences {
    /// Its own id, the same across connections.
    pub app: Name,
    pub language: Language,
    /// Those it has on.
    pub experiments: Items<String, 32>,
    /// What it calls each setting, for an agent that speaks of one.
    #[serde(default)]
    pub labels: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Language {
    En,
    Fr,
}

/// The experiments of the desktop app, `null` before one said: those that run in this build, and those it chose.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferred {
    pub ok: bool,
    pub desktop: Option<Vec<String>>,
    pub desktop_chosen: Option<Vec<String>>,
}

events! {
    Updated = "settings.updated", |_| Everyone, DEVICE;
    DesktopExperiments = "client.desktopExperiments", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Settings);

/// The desktop app changed them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DesktopExperiments {
    pub experiments: Vec<String>,
    pub chosen: Vec<String>,
}
