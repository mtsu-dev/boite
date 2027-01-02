//! What is newer, of Boite and of the agents, on each machine: what the foot of the list, the settings and the offers say
//! of it, and what brings it.

pub mod card;
pub mod each;
pub mod look;
mod notice;
mod offer;
mod rows;

use crate::{
    app::{HOME, Machines, Order, Reached, Seat},
    desk::{
        Wish,
        update::{self as own, Step},
    },
    facts::{Fact, Mark},
    store::{News, Store},
    texts::{DOWNLOADING, FAILED, RESTART, Text},
    words::Words,
};
use api::{
    installs::{self, AgentUpdate, UpdateState},
    update::{self, AppPhase, AppStatus, Channel, EverythingParams, Phase, Status},
};
pub use notice::show;

pub const TITLE: Text = Text("Updates", "Mises à jour");
pub const BUSY: Text = Text("Updating", "Mise à jour en cours");
pub const ALL: Text = Text("Update all", "Tout mettre à jour");
pub const WAITS: Text = Text("Waits for work to finish", "Attend la fin du travail");
pub const RESTARTS: Text = Text("Restarting", "Redémarrage");
const READY: Text = Text("Restart to finish", "Redémarrez pour finir");
const READY_LATER: Text = Text("Restart once the agents are done", "Redémarrez une fois les agents à jour");
const HERE: Text = Text("Downloading {}%", "Téléchargement {}\u{a0}%");
const UPDATING: Text = Text("Updating", "Mise à jour");
const HELD_BY_ONE: Text = Text("Waits for a conversation to pause", "Attend la pause d'une conversation");
const HELD: Text = Text("Waits for {} conversations to pause", "Attend la pause de {} conversations");
const UNSEEN: Text = Text("The check failed", "La vérification a échoué");
const APP: Text = Text("Update the app", "Mettre à jour l'app");

/// The parts of a machine that are Boite itself: this program, that of another computer, and the core of a server. Every
/// other one is an agent.
const OWN: &str = "app";
const DESKTOP: &str = "desktop";
const SERVER: &str = "server";

/// What a part is at.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Offered,
    /// How much of it is here, of a hundred.
    Comes(Option<f32>),
    /// All of it is here, and it restarts by a button of its own, unless an agent is being updated beside it.
    Ready(bool),
    /// For the work of its machine to end.
    Waits,
    /// An agent, for this many conversations to pause.
    Held(usize),
    Updating,
    Restarts,
    Failed,
    /// It failed, and no button brings it: the core went back to the release there was, and skips this one.
    Dropped,
    /// It was offered, and its machine could not look again: it brings nothing before it does.
    Unseen,
}

impl At {
    /// Whether a button begins it.
    const fn begins(self) -> bool {
        matches!(self, Self::Offered | Self::Failed)
    }

    /// Whether something goes on by itself.
    const fn goes_on(self) -> bool {
        !matches!(self, Self::Offered | Self::Failed | Self::Dropped | Self::Unseen | Self::Ready(_))
    }

    fn says(self, words: &Words) -> Option<String> {
        Some(match self {
            Self::Offered => return None,
            Self::Comes(Some(share)) => words.fill(HERE, share.round()),
            Self::Comes(None) => words.say(DOWNLOADING).into(),
            Self::Ready(true) => words.say(READY).into(),
            Self::Ready(false) => words.say(READY_LATER).into(),
            Self::Waits => words.say(WAITS).into(),
            Self::Held(1) => words.say(HELD_BY_ONE).into(),
            Self::Held(count) => words.fill(HELD, count),
            Self::Updating => words.say(UPDATING).into(),
            Self::Restarts => words.say(RESTARTS).into(),
            Self::Failed | Self::Dropped => words.say(FAILED).into(),
            Self::Unseen => words.say(UNSEEN).into(),
        })
    }
}

/// A program that has something newer, or is on its way to it.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    id: String,
    name: String,
    from: Option<String>,
    to: String,
    at: At,
    why: Option<String>,
}

impl Part {
    fn boite(id: &str, from: &str, to: &str, at: At, why: Option<String>) -> Self {
        let from = Some(from.to_string()).filter(|from| !from.is_empty());
        Self { id: id.into(), name: "Boite".into(), from, to: to.into(), at, why }
    }

    fn is_agent(&self) -> bool {
        ![OWN, DESKTOP, SERVER].contains(&&*self.id)
    }
}

/// How much of something is here, of a hundred.
fn share(received: u64, total: Option<u64>) -> Option<f32> {
    let total = total.filter(|total| *total > 0)?;
    Some((received as f32 / total as f32 * 100.0).min(100.0))
}

fn percent(state: &own::State) -> Option<f32> {
    share(state.received, state.total)
}

/// This program, when what is newer can be had.
fn of_app(state: &own::State, is_free: bool, words: &Words) -> Option<Part> {
    let at = match state.phase {
        own::Phase::Idle | own::Phase::Checking | own::Phase::Current | own::Phase::Blocked => return None,
        own::Phase::Available => At::Offered,
        own::Phase::Downloading => At::Comes(percent(state)),
        own::Phase::Ready => At::Ready(is_free),
        own::Phase::Waiting => At::Waits,
        own::Phase::Installing => At::Restarts,
        own::Phase::Failed => At::Failed,
    };
    let why = state.why.as_ref().map(|why| why.say(words).to_string());
    Some(Part::boite(OWN, &state.current, state.version.as_deref()?, at, why))
}

/// Whether no agent of this machine is being updated, which a restart would cut. One that still waits for a conversation,
/// for hours at times, is not: the next core begins with it.
pub fn is_free(store: &Store) -> bool {
    !known(store).1.iter().any(|agent| agent.state == UpdateState::Updating && agent.waiting_for.unwrap_or(0) == 0)
}

fn of_boite(status: &Status) -> Option<Part> {
    let at = match status.phase {
        Phase::Idle | Phase::Checking | Phase::Current | Phase::Blocked => return None,
        Phase::Available => At::Offered,
        Phase::Downloading => At::Comes(share(status.received, status.total)),
        Phase::Waiting => At::Waits,
        Phase::Installing => At::Restarts,
        Phase::Error => At::Failed,
    };
    Some(Part::boite(SERVER, &status.current_version, status.version.as_deref()?, at, status.error.clone()))
}

/// What was asked of the app of another computer is over once its window took it, which can begin by a look at what is newer,
/// or offers another release, and with that window when it only waited there.
pub fn settles(store: &mut Store) {
    let (asked, told) = (store.facts.known::<update::Everything>(), store.facts.known::<update::GetApp>());
    let Some((app, told)) = asked.and_then(|asked| asked.app.as_ref()).zip(told) else { return };
    let is_over = told.as_ref().map_or(asked.is_some_and(|asked| asked.app_error.is_none()), |told| {
        let took = [AppPhase::Checking, AppPhase::Downloading, AppPhase::Waiting, AppPhase::Installing];
        took.contains(&told.phase) || told.version != app.version
    });
    if is_over {
        store.facts.forget::<update::Everything>();
    }
}

/// The app of another computer, which its own window installs: what is all there is still an offer from here. Only the
/// installer of Windows asks nothing of who is before it.
fn of_desktop(store: &Store) -> Option<Part> {
    if store.update.is_some() || store.os != "windows" {
        return None;
    }
    let told = store.facts.known::<update::GetApp>().and_then(Option::as_ref);
    let asked = store.facts.known::<update::Everything>();
    // The release that was asked of it, and why that did not reach its window.
    let asked = asked.and_then(|all| Some((all.app.as_ref()?.version.as_deref()?, all.app_error.as_deref())));
    let offered = told.and_then(|app| Some((app.phase, app.version.as_deref()?)));
    let (phase, to) = match (offered, asked) {
        (Some((phase, to)), _) => (Some(phase), to),
        (None, Some((to, Some(_)))) => (None, to),
        (None, _) => return None,
    };
    let asked = asked.filter(|(version, _)| *version == to).map(|(_, why)| why);
    // What went wrong there last. Its window waits for nothing then: what was asked can be asked again.
    let refused = told.and_then(|app| app.error.as_deref());
    let at = match phase {
        Some(AppPhase::Downloading) => At::Comes(told.and_then(|app| share(app.received, app.total))),
        Some(AppPhase::Waiting | AppPhase::Installing) => At::Restarts,
        _ if matches!(asked, Some(Some(_))) => At::Failed,
        None | Some(AppPhase::Idle | AppPhase::Current) => return None,
        Some(_) if asked.is_some() && refused.is_none() => At::Waits,
        Some(AppPhase::Available | AppPhase::Ready) if asked.is_none() => At::Offered,
        // It looks for a newer one, and this one stands until then.
        Some(AppPhase::Checking) if refused.is_none() => At::Offered,
        Some(_) => At::Failed,
    };
    let why = asked.flatten().or(refused).filter(|_| at == At::Failed);
    let from = told.map_or("", |app| &app.current_version);
    Some(Part::boite(DESKTOP, from, to, at, why.map(Into::into)))
}

/// Whether a button can bring something to an agent. One whose check alone failed has nothing to bring.
fn is_offered(agent: &AgentUpdate) -> bool {
    let is_newer = agent.latest.is_some() && agent.current.is_some() && agent.latest != agent.current;
    let is_skipped = agent.skipped.is_some() && agent.skipped == agent.latest;
    !is_skipped && (agent.pending || agent.state == UpdateState::Failed && is_newer)
}

fn of_agent(agent: &AgentUpdate) -> Option<Part> {
    let at = match (agent.state, agent.waiting_for) {
        (UpdateState::Updating, Some(count)) if count > 0 => At::Held(count),
        (UpdateState::Updating, _) => At::Updating,
        _ if !is_offered(agent) => return None,
        // What was found before can be had, also when nobody could look again.
        (UpdateState::Failed, _) if !look::is_unseen(agent) => At::Failed,
        _ => At::Offered,
    };
    let why = agent.message.clone().filter(|_| at == At::Failed);
    let (id, name) = (agent.provider_id.clone(), agent.name.clone());
    // The one it has, while nobody knows what it goes to.
    let (from, to) = match &agent.latest {
        Some(latest) => (agent.current.clone(), latest.clone()),
        None => (None, agent.current.clone().unwrap_or_default()),
    };
    Some(Part { id, name, from, to, at, why })
}

/// What the core says of itself, when it can update itself, and of each agent.
fn known(store: &Store) -> (Option<&Status>, &[AgentUpdate]) {
    let boite = store.facts.known::<update::Get>();
    let boite = boite.filter(|status| matches!(status.mode, update::Mode::Systemd | update::Mode::Android));
    (boite, store.facts.known::<installs::Updates>().map_or(&[], |agents| agents))
}

/// What a machine has to bring, or is bringing. This program is on this computer alone.
fn parts(store: &Store, words: &Words) -> Vec<Part> {
    let (boite, agents) = known(store);
    let app = store.update.as_ref().and_then(|state| of_app(state, is_free(store), words));
    let own = app.into_iter().chain(boite.and_then(of_boite)).chain(of_desktop(store));
    own.chain(agents.iter().filter_map(of_agent)).collect()
}

/// This computer, and the others that are there: what was known of one that is away may be over.
fn that_answer(all: Machines<'_>) -> impl Iterator<Item = (Seat, &Store)> {
    all.all().into_iter().filter(move |(seat, _)| *seat == HOME || all.reached(*seat) == Reached::Ready)
}

/// How many programs have something newer, on all the machines that answer.
pub fn count(all: Machines) -> usize {
    that_answer(all).map(|(_, store)| parts(store, Words::of("en")).len()).sum()
}

/// What brings all that a machine has to bring, if there is anything. This program comes by a button of its own.
fn everything(store: &Store) -> Option<EverythingParams> {
    all_of(&parts(store, Words::of("en")))
}

fn all_of(parts: &[Part]) -> Option<EverythingParams> {
    let begins = || parts.iter().filter(|part| part.at.begins());
    let version = |id| begins().find(|part| part.id == id).map(|part| part.to.clone());
    let agents: Vec<_> = begins().filter(|part| part.is_agent()).map(|part| part.id.clone()).collect();
    let all = EverythingParams { agents, server: version(SERVER), app: version(DESKTOP) };
    (!all.agents.is_empty() || all.server.is_some() || all.app.is_some()).then_some(all)
}

/// Has a machine bring these. The mark says when it began to.
fn brings(mark: Mark, all: EverythingParams) -> Order {
    let app = all.app.clone();
    Order::hands::<update::Everything>(mark, all, move |mut began| {
        // Why an agent did not begin, the core says of the agent too.
        let Some(version) = app.clone() else { return began.server_error.map_or(News::Done, News::Refused) };
        // What it answers is of the release that was asked for, also when no window is there to say so.
        let channel = Channel::default();
        let none = || AppStatus {
            phase: AppPhase::Idle,
            current_version: String::new(),
            version: None,
            channel,
            received: 0,
            total: None,
            error: None,
        };
        began.app.get_or_insert_with(none).version = Some(version);
        News::Learned(Fact::of::<update::Everything>(Ok(began)))
    })
}

/// What the button for this program does now. Nothing restarts by itself: it only comes here, then this button asks for
/// the rest.
fn next(at: At) -> Option<(Text, Step)> {
    match at {
        At::Ready(_) => Some((RESTART, Step::Install)),
        At::Offered | At::Failed => Some((APP, Step::Bring)),
        _ => None,
    }
}

fn asks(step: Step) -> Order {
    Order::Desk(Wish::Update(step))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// Another computer whose window says this of its app.
    fn computer(os: &str, app: &Value) -> Store {
        let mut store = Store { os: os.into(), ..Store::default() };
        store.facts.keep(Fact::of::<update::GetApp>(Ok(serde_json::from_value(app.clone()).unwrap())));
        store
    }

    fn app(phase: &str, version: Option<&str>) -> Value {
        let (received, total) = (30, 120);
        json!({
            "phase": phase, "currentVersion": "2.0.0", "version": version, "channel": "stable", "received": received,
            "total": total, "error": (phase == "error").then_some("The disk is full."),
        })
    }

    /// What the core of that computer answered when its app was asked for.
    fn asked(store: &mut Store, version: &str, why: Option<&str>) {
        let server = json!({
            "mode": "manual", "phase": "idle", "currentVersion": "2.0.0", "version": null, "channel": "stable",
            "choosesChannel": false, "movedToRelease": null, "pendingMove": null, "publishedAt": null,
            "checkedAt": null, "received": 0, "total": null, "error": null,
        });
        let began = json!({
            "agents": [], "failed": [], "server": server, "serverError": null, "app": app("idle", Some(version)),
            "appError": why,
        });
        store.facts.keep(Fact::of::<update::Everything>(Ok(serde_json::from_value(began).unwrap())));
    }

    #[test]
    fn the_app_of_another_computer_is_offered_where_nobody_needs_to_be_there() {
        let at = |os: &str, app: &Value| of_desktop(&computer(os, app)).map(|part| part.at);
        assert_eq!(at("windows", &app("available", Some("2.1.0"))), Some(At::Offered));
        assert_eq!(at("windows", &app("ready", Some("2.1.0"))), Some(At::Offered), "its window installs it");
        assert_eq!(at("windows", &app("downloading", Some("2.1.0"))), Some(At::Comes(Some(25.0))));
        assert_eq!(at("windows", &app("installing", Some("2.1.0"))), Some(At::Restarts));
        assert_eq!(at("windows", &app("error", Some("2.1.0"))), Some(At::Failed));
        assert_eq!(at("windows", &app("current", None)), None);
        assert_eq!(at("windows", &Value::Null), None, "its window is closed");
        assert_eq!(at("macos", &app("available", Some("2.1.0"))), None);
        let all = everything(&computer("windows", &app("available", Some("2.1.0")))).unwrap();
        assert_eq!((all.app.as_deref(), all.server, all.agents.len()), (Some("2.1.0"), None, 0));
    }

    #[test]
    fn what_was_asked_of_another_computer_waits_there_until_its_window_moves() {
        let mut there = computer("windows", &app("available", Some("2.1.0")));
        asked(&mut there, "2.1.0", None);
        assert_eq!(of_desktop(&there).unwrap().at, At::Waits);
        assert!(everything(&there).is_none(), "it is not asked twice");
        asked(&mut there, "2.1.0", Some("No window of Boite is open there."));
        let refused = of_desktop(&there).unwrap();
        assert_eq!((refused.at, refused.why.as_deref()), (At::Failed, Some("No window of Boite is open there.")));
        assert_eq!(everything(&there).unwrap().app.as_deref(), Some("2.1.0"), "it is asked again");
        // A window that closed meanwhile offers nothing, and what was asked of it still says why.
        there.facts.keep(Fact::of::<update::GetApp>(Ok(None)));
        assert_eq!(of_desktop(&there).unwrap().to, "2.1.0");
        // It took it, and somebody there stopped it: it can be asked again.
        let mut there = computer("windows", &app("available", Some("2.1.0")));
        asked(&mut there, "2.1.0", None);
        settles(&mut there);
        assert_eq!(of_desktop(&there).unwrap().at, At::Waits);
        for (phase, at) in [("waiting", At::Restarts), ("ready", At::Offered)] {
            let told = serde_json::from_value(app(phase, Some("2.1.0"))).unwrap();
            there.facts.keep(Fact::of::<update::GetApp>(Ok(told)));
            settles(&mut there);
            assert_eq!(of_desktop(&there).unwrap().at, at);
        }
        // One that failed there is tried again. Its window looks for the release first, and may fail as before.
        let mut there = computer("windows", &app("error", Some("2.1.0")));
        for (phase, at) in [("error", At::Failed), ("checking", At::Offered), ("error", At::Failed)] {
            asked(&mut there, "2.1.0", None);
            let told = serde_json::from_value(app(phase, Some("2.1.0"))).unwrap();
            there.facts.keep(Fact::of::<update::GetApp>(Ok(told)));
            settles(&mut there);
            assert_eq!(of_desktop(&there).unwrap().at, at, "{phase}");
            assert!(everything(&there).is_some(), "it can be asked again");
        }
        // Somebody updated it there after it could not be asked from here.
        asked(&mut there, "2.1.0", Some("No window of Boite is open there."));
        let told = serde_json::from_value(app("current", None)).unwrap();
        there.facts.keep(Fact::of::<update::GetApp>(Ok(told)));
        settles(&mut there);
        assert_eq!(of_desktop(&there), None);
        // Another release is another offer.
        let mut there = computer("windows", &app("available", Some("2.2.0")));
        asked(&mut there, "2.1.0", Some("No window of Boite is open there."));
        assert_eq!(of_desktop(&there).unwrap().at, At::Offered);
    }

    #[test]
    fn an_agent_has_a_line_for_what_a_button_can_bring_or_what_comes() {
        let one = |state: &str, latest: Option<&str>, skipped: Option<&str>, pending: bool| {
            json!({
                "providerId": "claude", "name": "Claude", "route": "self", "current": "1.0.0", "latest": latest,
                "pending": pending, "skipped": skipped, "state": state, "message": "No answer.", "checkedAt": null,
            })
        };
        let of = |agent| of_agent(&serde_json::from_value(agent).unwrap()).map(|part| (part.at, part.to));
        let part = |state: &str, latest, skipped, pending| of(one(state, latest, skipped, pending));
        let newer = Some("1.1.0");
        assert_eq!(part("idle", newer, None, true), Some((At::Offered, "1.1.0".into())));
        assert_eq!(part("failed", newer, None, false), Some((At::Failed, "1.1.0".into())));
        assert_eq!(part("failed", Some("1.0.0"), None, false), None, "only its check failed");
        let mut unseen = one("failed", newer, None, true);
        unseen["failedPhase"] = "check".into();
        assert_eq!(of(unseen), Some((At::Offered, "1.1.0".into())), "what was found before can be had");
        assert_eq!(part("failed", None, None, false), None);
        assert_eq!(part("failed", newer, newer, false), None, "nobody wants to hear of it");
        assert_eq!(part("updating", None, None, false), Some((At::Updating, "1.0.0".into())));
    }
}
