//! How Boite is used, counted for its makers. Nothing is counted before the owner of the machine agreed to it, and
//! only a build that they published knows where to send it.
//!
//! What was agreed to is in `telemetry.json`, with the ids whose deletion was asked for and not done yet. What is
//! counted waits in memory, and is sent every few minutes while there is some. [`facts`] says all that can leave.

mod facts;
mod sent;

use crate::{
    App,
    disk::write_private,
    error::{Result, log, refuse},
    policy,
    router::Routes,
};
use api::{
    Time,
    policy::Rule,
    telemetry::{Choice, Configure, Export, Get, Mode, RetryForget, State},
};
use facts::Uuid;
use hyper::http::uri::{Scheme, Uri};
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env, fs,
    io::ErrorKind,
    mem,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{Notify, watch};

pub use facts::Fact;

/// Where the builds send it that everybody has.
const RELAY: &str = "https://boite-v2-telemetry.nefreex.workers.dev";

const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(5 * 60);

/// What is over it was counted for nothing: the oldest leaves.
const MOST: usize = 200;

pub struct Telemetry {
    /// `None` sends nothing: a build of one's own.
    relay: Option<String>,
    version: &'static str,
    started: Time,
    file: PathBuf,
    kept: Mutex<Kept>,
    /// It may be due earlier than it was.
    stirred: Notify,
    /// Goes up with each choice. What is being sent under the one before stops.
    round: watch::Sender<u32>,
    sending: tokio::sync::Mutex<()>,
}

struct Kept {
    consent: Consent,
    undecided: bool,
    /// The file is there and says nothing we can read, so it is not ours to write over: it may name what is to be
    /// deleted.
    is_lost: bool,
    waiting: VecDeque<Value>,
    due: Time,
    /// The most that the administrator allowed when it was last looked at.
    ceiling: Option<Mode>,
}

/// `telemetry.json`, which the Boite before this one reads too.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Consent {
    mode: Mode,
    anonymous_id: Uuid,
    /// The id of this machine, while more than counts are sent.
    install_id: Option<Uuid>,
    forget: Vec<Uuid>,
    first_run: bool,
    ping_day: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ping_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choice: Option<Receipt>,
}

/// The last choice that is counted by itself, under an id of its own.
#[derive(Clone, Serialize, Deserialize)]
struct Receipt {
    mode: Mode,
    uuid: Uuid,
    pending: bool,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(|ctx, _| async move { ctx.app.telemetry.state() });
    routes.call::<Configure, _>(|ctx, choice| async move { ctx.app.telemetry.choose(choice) });
    routes.call::<Export, _>(|ctx, _| ctx.app.telemetry.export());
    routes.call::<RetryForget, _>(|ctx, _| ctx.app.telemetry.retry());
}

pub fn start(app: &'static App) {
    let telemetry = &app.telemetry;
    if telemetry.relay.is_some() {
        telemetry.launch();
        host::task::spawn(telemetry.follow());
    }
}

/// Where a build sends what it counts, unless whoever runs it says otherwise.
fn relay() -> Result<Option<String>> {
    let is_published = option_env!("BOITE_RELEASE_TELEMETRY") == Some("1");
    let relay = env::var("BOITE_TELEMETRY_URL").unwrap_or_else(|_| if is_published { RELAY } else { "" }.into());
    if relay.is_empty() {
        return Ok(None);
    }
    let Ok(address) = relay.parse::<Uri>() else { refuse!("BOITE_TELEMETRY_URL: expected a valid URL") };
    let (scheme, host) = (address.scheme(), address.host().unwrap_or_default());
    if scheme != Some(&Scheme::HTTPS) && !(scheme == Some(&Scheme::HTTP) && matches!(host, "127.0.0.1" | "localhost")) {
        refuse!("BOITE_TELEMETRY_URL: expected HTTPS or loopback HTTP");
    }
    if relay.contains(['@', '?', '#']) {
        refuse!("BOITE_TELEMETRY_URL: expected an origin without credentials, query or fragment");
    }
    Ok(Some(relay.trim_end_matches('/').into()))
}

impl Telemetry {
    pub fn new(folder: &Path, version: &'static str) -> Result<Self> {
        let file = folder.join("telemetry.json");
        let (consent, undecided, is_lost) = match fs::read(&file) {
            Ok(text) => match Consent::read(&text) {
                Some(consent) => (consent, false, false),
                None => (Consent::none(), false, true),
            },
            Err(error) if error.kind() == ErrorKind::NotFound => (Consent::none(), true, false),
            Err(_) => (Consent::none(), false, true),
        };
        let telemetry = Self {
            relay: relay()?,
            version,
            started: Time::now(),
            file,
            kept: Mutex::new(Kept {
                consent,
                undecided,
                is_lost,
                waiting: VecDeque::new(),
                due: Time::now(),
                ceiling: policy::analytics(),
            }),
            stirred: Notify::new(),
            round: watch::Sender::new(0),
            sending: tokio::sync::Mutex::default(),
        };
        if let Err(error) = telemetry.kept() {
            log!("{error:?}");
        }
        Ok(telemetry)
    }

    fn kept(&self) -> Result<MutexGuard<'_, Kept>> {
        let kept = self.kept.lock();
        if kept.is_lost {
            refuse!(
                "telemetry.json: cannot load consent; expected readable JSON with valid consent and UUID identifiers. \
                 Preserve this file and restore a valid backup or repair it while retaining forget and installId; see \
                 docs/internals/analytics.md#repairing-consent-state."
            );
        }
        Ok(kept)
    }

    fn state(&self) -> Result<State> {
        let kept = self.kept()?;
        let configured = self.relay.is_some();
        // A deletion that this build cannot ask for waits for one that can.
        let pending_deletion = configured && !kept.consent.forget.is_empty();
        Ok(State { mode: kept.mode(), configured, pending_deletion, undecided: kept.undecided })
    }

    fn choose(&self, Choice { mode, count_choice }: Choice) -> Result<State> {
        let ceiling = policy::analytics();
        if ceiling.is_some_and(|most| mode > most) {
            let most = if ceiling == Some(Mode::Basic) { "; basic at most" } else { "" };
            let mode = json!(mode);
            let detail = format!("mode {}{most}", mode.as_str().unwrap_or_default());
            return Err(policy::read().refusal_about(Rule::Analytics, &detail));
        }
        let mut kept = self.kept()?;
        let mut new = kept.consent.clone();
        let is_new = mode != new.mode;
        // Off leaves no trace, not even that it was chosen.
        let is_counted = count_choice && self.relay.is_some() && mode != Mode::Off;
        let is_told = is_counted && (new.mode == Mode::Off || new.choice.as_ref().is_none_or(|last| last.mode != mode));
        if is_new {
            new.mode = mode;
            // An id that is to be deleted never comes back.
            new.forget.extend(new.install_id.take());
            new.install_id = (mode == Mode::Enhanced).then(Uuid::new);
            new.choice = new.choice.filter(|last| mode != Mode::Off && (is_counted || !last.pending));
        }
        if is_told {
            new.choice = Some(Receipt { mode, uuid: Uuid::new(), pending: true });
        }
        if is_new || is_told || kept.undecided {
            self.save(&new)?;
            (kept.consent, kept.undecided) = (new, false);
            kept.due = Time::now() + FIRST;
        }
        drop(kept);
        if is_new {
            self.begin_again();
        }
        self.stirred.notify_one();
        self.state()
    }

    /// The administrator changed something.
    pub fn ruled(&self) {
        let now = policy::analytics();
        if mem::replace(&mut self.kept.lock().ceiling, now) != now {
            self.begin_again();
        }
    }

    /// What was counted, and what is on its way, was under another choice.
    fn begin_again(&self) {
        self.kept.lock().waiting.clear();
        self.round.send_modify(|round| *round += 1);
        self.launch();
    }

    fn launch(&self) {
        let is_first = !self.kept.lock().consent.first_run;
        if is_first && self.count(&Fact::First) {
            self.edit(|consent| consent.first_run = true);
        }
        self.count(&Fact::Launched(Time::now() - self.started));
        self.ping();
        self.kept.lock().due = Time::now() + FIRST;
        self.stirred.notify_one();
    }

    /// Says once a day that this machine is there, and once more after an update.
    fn ping(&self) {
        let today = Time::now().iso()[..10].to_string();
        let is_said = {
            let kept = self.kept.lock();
            kept.consent.ping_day == today && kept.consent.ping_version.as_deref() == Some(self.version)
        };
        if !is_said && self.count(&Fact::Ping) {
            self.edit(|consent| {
                consent.ping_day = today;
                consent.ping_version = Some(self.version.into());
            });
        }
    }

    /// Whether it is counted at all. A change counts through `Tx::live`, so an export asked by whoever just heard of
    /// that change holds it.
    pub fn count(&self, fact: &Fact) -> bool {
        let mut kept = self.kept.lock();
        let mode = if self.relay.is_some() { kept.mode() } else { Mode::Off };
        let Some(event) = facts::event(fact, mode, self.version) else { return false };
        if kept.waiting.is_empty() {
            kept.due = kept.due.min(Time::now() + EVERY);
            self.stirred.notify_one();
        }
        kept.waiting.push_back(event);
        kept.trim();
        true
    }

    fn save(&self, consent: &Consent) -> Result<()> {
        Ok(write_private(&self.file, &serde_json::to_vec(consent)?)?)
    }

    fn edit(&self, change: impl FnOnce(&mut Consent)) {
        let mut kept = self.kept.lock();
        change(&mut kept.consent);
        if let Err(error) = self.save(&kept.consent) {
            log!("telemetry.json: {error:?}");
        }
    }
}

impl Kept {
    /// What is sent: what was chosen, and no more than the administrator allows.
    fn mode(&self) -> Mode {
        let chosen = self.consent.mode;
        self.ceiling.map_or(chosen, |most| most.min(chosen))
    }

    fn trim(&mut self) {
        let over = self.waiting.len().saturating_sub(MOST);
        self.waiting.drain(..over);
    }
}

impl Consent {
    fn none() -> Self {
        Self {
            mode: Mode::Off,
            anonymous_id: Uuid::new(),
            install_id: None,
            forget: vec![],
            first_run: false,
            ping_day: String::new(),
            ping_version: None,
            choice: None,
        }
    }

    fn read(text: &[u8]) -> Option<Self> {
        let consent: Self = serde_json::from_slice(text).ok()?;
        (consent.mode != Mode::Enhanced || consent.install_id.is_some()).then_some(consent)
    }
}
