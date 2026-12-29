//! Accounts: the logins of each provider.

use crate::{
    AccountId,
    Audience::Everyone,
    DEVICE, Done, Empty, OWNER, Time,
    call::{events, methods},
    gateway::{Display, EntryStatus, PoolCredit},
    none,
    rules::given,
    settings::ProxyKind,
    terminals::TerminalState,
};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: AccountId,
    pub provider_id: String,
    pub label: String,
    /// The folder its credentials live in, `null` for the agent's own default.
    pub isolation_dir: Option<String>,
    pub status: AccountStatus,
    /// Who it is signed in as.
    pub identity: Option<String>,
    pub created_at: Time,
    /// A new name after each sign-in: what a client knew of the account before is no longer so.
    #[serde(default, skip_serializing_if = "none")]
    pub login_revision: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountStatus {
    Unknown,
    Ok,
    Unauthenticated,
    Error,
}

impl fmt::Display for AccountStatus {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str(match self {
            Self::Unknown => "unknown",
            Self::Ok => "ok",
            Self::Unauthenticated => "unauthenticated",
            Self::Error => "error",
        })
    }
}

/// How much of its plan an account has used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Limits {
    pub windows: Vec<Window>,
    /// Those of a few models only, which leave the plan alone.
    #[serde(skip_serializing_if = "none")]
    pub scoped_windows: Option<BTreeMap<String, Vec<Window>>>,
    #[serde(skip_serializing_if = "none")]
    pub reset_credits: Option<ResetCredits>,
    #[serde(skip_serializing_if = "none")]
    pub credits: Option<Credits>,
}

/// How often its owner can have the windows emptied before their time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetCredits {
    pub available_count: u32,
    pub next_expires_at: Option<Time>,
}

/// What can be spent once the plan is used up.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Credits {
    pub kind: CreditKind,
    pub enabled: Option<bool>,
    pub remaining: Option<f64>,
    pub limit: Option<f64>,
    pub unlimited: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CreditKind {
    Balance,
    Budget,
}

/// A part of the plan that comes back at some moment: five hours, a week.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub id: String,
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Option<Time>,
    /// From one reset to the next, when that is known. An older core says nothing of it.
    #[serde(default, skip_serializing_if = "none")]
    pub duration_ms: Option<i64>,
    /// The one a gateway puts first.
    #[serde(default, skip_serializing_if = "none")]
    pub primary: Option<bool>,
    /// What of it was used elsewhere than through the gateway.
    #[serde(default, skip_serializing_if = "none")]
    pub outside_percent: Option<f64>,
}

/// The plan of one account, and what is known of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    /// An account of ours, or `proxy:<provider>:<entry>` for one that the gateway has.
    pub account_id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub label: String,
    pub enabled: bool,
    pub status: QuotaStatus,
    /// The agent said so while it worked: nobody went to ask.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<Observation>,
    pub checked_at: Option<Time>,
    pub error: Option<String>,
    /// The code of that error and what it names, for a client that has its own words for it.
    #[serde(default, skip_serializing_if = "none")]
    pub said: Option<Value>,
    #[serde(flatten)]
    pub limits: Limits,
    #[serde(default, skip_serializing_if = "none")]
    pub gateway: Option<QuotaGateway>,
    #[serde(default, skip_serializing_if = "none")]
    pub alerts: Option<BTreeMap<Period, Vec<u8>>>,
}

/// What a gateway says of one of its accounts besides its limits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaGateway {
    pub kind: ProxyKind,
    pub entry_id: String,
    /// That of its pool.
    #[serde(default, skip_serializing_if = "none")]
    pub logo: Option<String>,
    pub display: Display,
    pub plan: Option<String>,
    pub accounts: u32,
    pub status: EntryStatus,
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub status_reason: Option<Option<String>>,
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub retry_at: Option<Option<String>>,
    pub credits: Vec<PoolCredit>,
}

/// The windows a person can be told of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Period {
    FiveHour,
    Weekly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuotaStatus {
    Ready,
    /// Not known yet.
    Unavailable,
    /// This agent never says.
    Unsupported,
    /// Its owner does not want to know.
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Observation {
    Observation,
}

methods! {
    List = "accounts.list" (Empty) -> Vec<Account>, DEVICE;
    Add = "accounts.add" (AddParams) -> Account, OWNER;
    Rename = "accounts.rename" (RenameParams) -> Account, OWNER;
    Remove = "accounts.remove" (Named) -> Done, OWNER;
    /// How many conversations use it.
    Threads = "accounts.threads" (Named) -> Count, OWNER;
    /// Looks again whether it is signed in.
    Check = "accounts.check" (CheckParams) -> Account, OWNER;
    /// Runs the sign-in of the agent. The rest is told by [`Login`] events.
    SignIn = "accounts.login" (Named) -> Done, OWNER;
    /// A line for the sign-in that runs: the code it asks for, or the address the browser came back to.
    SignInInput = "accounts.loginInput" (InputParams) -> Done, OWNER;
    CancelSignIn = "accounts.loginCancel" (Named) -> Done, OWNER;
    SignIns = "accounts.logins" (Empty) -> Vec<Login>, OWNER;
    /// Attaches to a shell that begins with the sign-in of an agent that draws one. The account is looked at again once
    /// the shell ends.
    SignInTerminal = "accounts.loginTerminal" (SignInTerminalParams) -> TerminalState, OWNER;
    Quotas = "quotas.list" (QuotasParams) -> Vec<Quota>, DEVICE;
    ConfigureQuota = "quotas.configure" (ConfigureQuotaParams) -> Vec<Quota>, OWNER;
    /// The shares left at which a window of this period notifies. None at all turns it off.
    SetAlert = "quotas.alert" (SetAlertParams) -> Vec<Quota>, DEVICE;
    /// Spends one of the resets that a plan has in reserve.
    ResetQuota = "quotas.reset" (ResetQuotaParams) -> QuotaReset, OWNER;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuotasParams {
    pub refresh: bool,
    /// Whoever gives one hears of each plan as soon as it is read.
    #[serde(skip_serializing_if = "none")]
    pub request_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureQuotaParams {
    pub account_id: AccountId,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetAlertParams {
    pub account_id: String,
    #[serde(deserialize_with = "period")]
    pub period: Period,
    /// The highest first.
    #[serde(deserialize_with = "shares")]
    pub thresholds: Vec<u8>,
}

fn period<'de, D: Deserializer<'de>>(from: D) -> Result<Period, D::Error> {
    let period = Value::deserialize(from).and_then(|period| Period::deserialize(period).map_err(D::Error::custom));
    period.map_err(|_| D::Error::custom("another value, expected one of fiveHour, weekly"))
}

/// How many shares one period can have.
const MOST_SHARES: usize = 6;

fn shares<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
    let wrong = || {
        let what =
            format!("another value, expected a list of at most {MOST_SHARES} whole percentages left, from 0 to 99");
        D::Error::custom(what)
    };
    let given = Value::deserialize(from)?;
    let share = |share: &Value| share.as_u64().and_then(|share| u8::try_from(share).ok()).filter(|share| *share <= 99);
    let shares = given.as_array().and_then(|shares| shares.iter().map(share).collect::<Option<BTreeSet<u8>>>());
    let shares = shares.filter(|shares| shares.len() <= MOST_SHARES).ok_or_else(wrong)?;
    Ok(shares.into_iter().rev().collect())
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetQuotaParams {
    pub account_id: AccountId,
    pub confirmed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuotaReset {
    pub outcome: ResetOutcome,
    pub quota: Quota,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResetOutcome {
    Reset,
    NothingToReset,
    NoCredit,
    AlreadyRedeemed,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub account_id: AccountId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInTerminalParams {
    pub account_id: AccountId,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddParams {
    pub provider_id: String,
    pub label: String,
    /// The login the agent already uses on this machine, rather than another of its own.
    #[serde(default)]
    pub use_default_location: bool,
    /// The person's own command line of Antigravity: `agy`, or where it is.
    #[serde(default, skip_serializing_if = "none")]
    pub antigravity_cli: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameParams {
    pub account_id: AccountId,
    pub label: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckParams {
    pub account_id: AccountId,
    /// Forget that the agent refused it.
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputParams {
    pub account_id: AccountId,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub count: u32,
}

events! {
    Updated = "accounts.updated", |_| Everyone, DEVICE;
    Removed = "accounts.removed", |_| Everyone, DEVICE;
    Login = "account.login", |_| Everyone, OWNER;
    QuotasUpdated = "quotas.updated", |_| Everyone, DEVICE;
    /// Only for the client that asked, which knows the answer to its request by its name.
    QuotaProgress = "quotas.progress", |_| Everyone, DEVICE;
    QuotaAlert = "quotas.alerted", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updated(pub Account);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    pub account_id: AccountId,
}

/// A sign-in: how it stands, the last thing it said, and the address the person has to open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Login {
    pub account_id: AccountId,
    pub state: LoginState,
    pub output: String,
    pub url: Option<String>,
    pub exit_code: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginState {
    Running,
    Done,
    Failed,
}

/// Every plan, whole each time.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuotasUpdated(pub Vec<Quota>);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaProgress {
    pub request_id: String,
    pub quota: Quota,
}

/// One window of one account fell to a share left that somebody asked to hear of.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaAlert {
    pub account_id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub label: String,
    pub period: Period,
    pub threshold: u8,
    pub window: Window,
    pub at: Time,
}
