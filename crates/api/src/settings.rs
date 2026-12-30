//! Settings: one document, with the value of each until somebody chooses another.

mod browsers;
mod compaction;
mod kept;

pub use browsers::*;
pub use compaction::*;
pub use kept::*;

use crate::{
    AGENT,
    Audience::Everyone,
    DEVICE, Empty, OWNER, QuestionId, ThreadId,
    call::{events, methods},
    mochis::Bearings,
    none,
    rules::{
        Dashboard, Items, Name, Network, Origin, ProfileId, Program, PublicOrigin, Service, Socket, SyncKey, Whole,
        some, written,
    },
    team::Machine,
    threads::AboutParams,
};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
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
    /// How long Boite may have been away for what that cut to go on by itself.
    resume_after_absence: Absence = Absence::Hour;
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
    #[serde(skip_serializing_if = "none")]
    boite_instructions: Option<BTreeMap<String, String>>;
    model_favorites: ModelFavorites;
    /// The accounts, in the order their limits are shown.
    quota_order: Items<Name, 512>;

    /// How long conversations stay.
    conversation_storage: ConversationStorage = ConversationStorage::ThirtyDays;
    /// What older programs have in its place. They are told what it comes to, in days: zero is for ever.
    thread_done_retention_days: Whole<0, 3650> = Whole(30);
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
    group_builds: bool = false;
    /// What this machine does not take from the one whose settings it follows.
    sync_overrides: Items<SyncKey, 256>;

    // The browser and the windows that agents see.
    browser_profiles: Items<BrowserProfile, 32>;
    browser_default_profile: ProfileId = ProfileId("default".into());
    #[serde(skip_serializing_if = "BuiltinProfiles::is_unset")]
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

/// From the shortest to the longest. After a longer one, what was cut waits for a person.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Absence {
    Never,
    Hour,
    SixHours,
    Day,
    Week,
    Always,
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

methods! {
    Get = "settings.get" (Empty) -> Settings, DEVICE;
    Set = "settings.set" (Map<String, Value>) -> Settings, OWNER;
    /// What another machine of the owner has, for the settings that this one takes from it.
    Follow = "settings.follow" (FollowParams) -> Settings, OWNER;
    Instruct = "settings.boiteInstruction" (InstructParams) -> Settings, OWNER;
    /// What an agent may read, and ask a person to change.
    Read = "agent.settings" (AboutParams) -> Reading, AGENT;
    /// Puts a card in the conversation. How it went comes to the agent as a message.
    Request = "settings.request" (RequestParams) -> Requested, AGENT;
    /// An app says what it is set to, and hears what the desktop app is.
    Prefer = "client.preferences" (Preferences) -> Preferred, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reading {
    /// The app the person used last, once one said what it is set to.
    pub app: Option<AppSeen>,
    pub settings: Vec<Readable>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppSeen {
    pub language: Language,
    /// The computer or the phone it runs on.
    pub device: Option<String>,
    pub client: Option<Client>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Client {
    /// The desktop app.
    Shell,
    /// A page in a browser.
    Pwa,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Readable {
    pub key: String,
    pub value: Value,
    /// Where it is in the settings.
    pub page: String,
    pub section: String,
    /// What that app calls it.
    #[serde(default, skip_serializing_if = "none")]
    pub label: Option<String>,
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
    /// The plugin whose repository its page is to read.
    #[serde(default, skip_serializing_if = "none")]
    pub plugin: Option<crate::plugins::InspectParams>,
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

/// A repository to show before somebody installs it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginAsk {
    pub url: String,
    #[serde(rename = "ref")]
    pub at: Option<String>,
    /// The address of a file, when that is what named the branch: the path may follow it.
    #[serde(default, skip_serializing_if = "none")]
    pub page: Option<String>,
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
        /// The app it was read on, for an experiment that each switches by itself.
        #[serde(default, skip_serializing_if = "none")]
        app: Option<String>,
        /// The other machine of the group whose setting it is.
        #[serde(default, skip_serializing_if = "none")]
        machine: Option<Machine>,
    },
    Open {
        page: String,
        section: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        plugin: Option<PluginAsk>,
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
    #[serde(deserialize_with = "text_or_null")]
    pub text: Option<String>,
}

fn text_or_null<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(from)
        .map_err(|_| D::Error::custom("something else, expected a string, or null to reset the block"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preferences {
    /// Its own id, the same across connections.
    pub app: String,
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
