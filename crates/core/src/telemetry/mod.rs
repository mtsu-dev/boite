//! How Boite is used, counted for its makers. Nothing is counted before the owner of the machine agreed to it, and
//! only a build that they published knows where to send it.
//!
//! What was agreed to is in `telemetry.json`, with the ids whose deletion was asked for and not done yet. What is
//! counted waits in memory, and is sent every few minutes while there is some. [`facts`] says all that can leave.

mod facts;

use crate::{
    App,
    disk::write_private,
    error::{Error, Result, log, refuse},
    policy,
    router::Routes,
    web,
};
use anyhow::{Context, anyhow, ensure};
use api::{
    Time,
    policy::Rule,
    telemetry::{Choice, Configure, Export, Get, Mode, RetryForget, State},
};
use bytes::Bytes;
use facts::Uuid;
use hyper::{
    Request,
    header::{CONTENT_TYPE, USER_AGENT},
    http::uri::{Scheme, Uri},
};
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::VecDeque,
    env, fs,
    io::ErrorKind,
    mem,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    sync::{Notify, watch},
    time::{sleep, timeout},
};

pub use facts::Fact;

/// Where the builds send it that everybody has.
const RELAY: &str = "https://boite-v2-telemetry.nefreex.workers.dev";

const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(5 * 60);
const LONGEST: Duration = Duration::from_secs(60 * 60);
const DAY: i64 = 86_400_000;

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
        tokio::spawn(telemetry.follow());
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

    /// Sends what waits, for as long as the core runs.
    async fn follow(&self) {
        let mut failed = 0;
        loop {
            let due = self.kept.lock().due.from_now();
            tokio::select! {
                () = sleep(due) => {}
                () = self.stirred.notified() => continue,
            }
            // A day begins at midnight in UTC, for everybody.
            let tomorrow = Time((Time::now().0 / DAY + 1) * DAY);
            self.kept.lock().due = tomorrow;
            failed = if self.send().await.is_ok() { 0 } else { failed + 1 };
            let mut kept = self.kept.lock();
            if failed > 0 || !kept.waiting.is_empty() {
                kept.due = kept.due.min(Time::now() + LONGEST.min(EVERY * (1 << failed.min(4))));
            }
        }
    }

    /// `Err` when some of it has to be tried again.
    async fn send(&self) -> Result<()> {
        let _alone = self.sending.lock().await;
        // Whatever has to be deleted first, the choice goes on its own.
        let told = self.tell_choice().await;
        self.forget().await?;
        self.ping();
        let round = *self.round.borrow();
        let (body, events) = {
            let mut kept = self.kept.lock();
            let events = mem::take(&mut kept.waiting);
            let consent = &kept.consent;
            let body = match (kept.mode(), &consent.install_id) {
                (Mode::Enhanced, Some(id)) => json!({ "mode": "B", "install_id": id, "events": events }),
                _ => json!({ "mode": "A", "anonymous_id": consent.anonymous_id, "events": events }),
            };
            (body, events)
        };
        if !events.is_empty()
            && let Err(error) = self.post("track", &body).await
        {
            let mut kept = self.kept.lock();
            if *self.round.borrow() == round {
                let newer = mem::replace(&mut kept.waiting, events);
                kept.waiting.extend(newer);
                kept.trim();
            }
            return Err(error);
        }
        told
    }

    async fn tell_choice(&self) -> Result<()> {
        let choice = self.kept.lock().consent.choice.clone();
        let Some(Receipt { mode, uuid, .. }) = choice.filter(|choice| choice.pending) else { return Ok(()) };
        // An older Boite counted that somebody chose nothing.
        let is_off = mode == Mode::Off;
        if !is_off {
            self.post("consent", &json!({ "mode": mode, "receipt_id": uuid })).await?;
        }
        self.edit(|consent| {
            // Somebody may have chosen again meanwhile.
            if let Some(choice) = consent.choice.as_mut().filter(|choice| choice.uuid == uuid) {
                choice.pending = false;
                consent.choice.take_if(|_| is_off);
            }
        });
        Ok(())
    }

    async fn forget(&self) -> Result<()> {
        let all = self.kept.lock().consent.forget.clone();
        for id in all {
            self.post("forget", &json!({ "install_id": id })).await?;
            self.edit(|consent| consent.forget.retain(|left| *left != id));
        }
        Ok(())
    }

    async fn post(&self, what: &str, body: &Value) -> Result<Bytes> {
        let unavailable = |why: &str| Error::Unavailable(format!("telemetry: {why}"));
        let Some(relay) = &self.relay else { return Err(unavailable("no relay configured")) };
        // Not even a deletion leaves a machine whose administrator closed this.
        policy::check(Rule::Analytics)?;
        let request = Request::post(format!("{relay}/{what}"))
            .header(CONTENT_TYPE, "application/json")
            .header(USER_AGENT, format!("Boite/{} (telemetry)", self.version))
            .body(serde_json::to_vec(body)?)?;
        let mut round = self.round.subscribe();
        let answer = tokio::select! {
            answer = web::send(request) => answer,
            _ = round.changed() => Err(anyhow!("somebody chose again")),
        };
        let answer = answer.and_then(|answer| {
            ensure!(answer.status().is_success(), "HTTP {}", answer.status());
            Ok(answer.into_body())
        });
        answer.map_err(|error| unavailable(&format!("{what}: {error:#}")))
    }

    async fn retry(&'static self) -> Result<State> {
        // What it says of the deletions is in the state.
        let _ = self.send().await;
        if !self.kept()?.consent.forget.is_empty() {
            let why = "telemetry: deletion is still pending; retry when the relay is available";
            return Err(Error::Unavailable(why.into()));
        }
        self.state()
    }

    async fn export(&'static self) -> Result<Map<String, Value>> {
        let id = {
            let kept = self.kept()?;
            kept.consent.install_id.clone().filter(|_| kept.mode() == Mode::Enhanced)
        };
        let Some(id) = id else { return Err(Error::Invalid("telemetry export: expected enhanced mode".into())) };
        let _ = self.send().await;
        let answer = self.post("export", &json!({ "install_id": id })).await?;
        Ok(serde_json::from_slice(&answer).context("telemetry export: invalid relay response")?)
    }

    /// The core ends, and waits no longer for this than for anything else.
    pub async fn close(&self) {
        if self.count(&Fact::Ended(Time::now() - self.started)) {
            self.round.send_modify(|round| *round += 1);
            let _ = timeout(Duration::from_secs(1), self.send()).await;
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
