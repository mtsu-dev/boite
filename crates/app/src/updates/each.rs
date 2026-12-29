//! The updates of each machine: where they stand, what holds one back, and which releases its Boite follows.

use super::{
    ALL, At, BUSY, asks, brings,
    card::{CHANNEL, NIGHTLY, RELEASE},
    everything, is_free, known, of_agent, of_app, of_boite, of_desktop, parts,
};
use crate::{
    app::{HOME, Machines, Order, Reached, Seat, Shown, View},
    desk::{
        Wish,
        update::{self as own, Step, channel_of},
    },
    facts::Mark,
    form::Form,
    pages::{OURS, policy, roster::sign_of, versions::CURRENT},
    sheet::{Look, Setter, press},
    store::Store,
    texts::{CANCEL, FAILED, RETRY, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    Empty, Refresh, ThreadId,
    installs::{AgentUpdate, UpdateState, Updates},
    policy::Rule,
    update::{self, AppPhase, AppStatus, Channel, FollowParams, Mode, MoveInstall, Phase, Status},
};
use egui::{Rect, Sense, Ui, pos2, vec2};
use semver::Version;

const EACH: Text = Text("On each machine", "Sur chaque machine");
const UPDATE_FAILED: Text = Text("Update failed", "Mise à jour échouée");
const AVAILABLE: Text = Text("Update available", "Mise à jour disponible");
pub const CHECKING: Text = Text("Checking", "Vérification");
const THERE: Text = Text("Update to install on that computer", "Mise à jour à installer sur cet ordinateur-là");
const WHEN_FREE: Text = Text(
    "Installs automatically when conversations are free",
    "Installation automatique dès que les conversations se libèrent",
);
const MOVED: Text = Text(
    "Moved to Release from {}: Nightly needs your confirmation.",
    "Passé en Release depuis {}\u{a0}: Nightly demande votre confirmation.",
);
const MOVE_INSTALLS: Text = Text("The Release installs by itself.", "La Release s'installe toute seule.");
const MOVE_WAITS: Text = Text(
    "It stays on this build and waits for the next Release.",
    "Il garde cette version et attend la prochaine Release.",
);
const BLOCKED: Text = Text(
    "Boite {} cannot read the data of this version yet. The first release that can will be offered.",
    "Boite {} ne sait pas encore lire les données de cette version. La première version qui le peut sera proposée.",
);

/// What the updates of a machine come down to: the first of these that one of them is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    Failed,
    Updating,
    Available,
    Checking,
    Current,
}

impl Stand {
    pub const fn word(self) -> Text {
        match self {
            Self::Failed => UPDATE_FAILED,
            Self::Updating => BUSY,
            Self::Available => AVAILABLE,
            Self::Checking => CHECKING,
            Self::Current => CURRENT,
        }
    }
}

/// Where Boite, its app and the agents of a machine stand. Nothing before it said so, nor when nobody looked for a newer
/// Boite.
pub fn stand(store: &Store) -> Option<Stand> {
    let boite = store.facts.known::<update::Get>().map(|status| status.phase);
    let agents = store.facts.known::<Updates>().map_or(&[][..], |all| all);
    if boite.is_none() && agents.is_empty() {
        return None;
    }
    let is = |phase| boite == Some(phase);
    let one = |state| agents.iter().any(|agent| agent.state == state);
    let is_busy = is(Phase::Downloading) || is(Phase::Waiting) || is(Phase::Installing);
    let parts = parts(store, Words::of("en"));
    let has = |at: fn(At) -> bool| parts.iter().any(|part| at(part.at));
    let app = store.facts.known::<update::GetApp>().and_then(Option::as_ref).map(|app| app.phase);
    let own = store.update.as_ref().map(|own| own.phase);
    let looks = app == Some(AppPhase::Checking) || own == Some(own::Phase::Checking);
    let is_current = match own {
        Some(own) => own == own::Phase::Current,
        None if is_by_hand(store) => app == Some(AppPhase::Current),
        None => boite == Some(Phase::Current),
    };
    Some(if is(Phase::Error) || one(UpdateState::Failed) || has(|at| at == At::Failed) {
        Stand::Failed
    } else if is_busy || has(At::goes_on) {
        Stand::Updating
    } else if is(Phase::Available) || !parts.is_empty() {
        Stand::Available
    } else if is(Phase::Checking) || one(UpdateState::Checking) || looks {
        Stand::Checking
    } else if is_current {
        Stand::Current
    } else {
        return None;
    })
}

/// Whether the Boite of a machine looks for nothing newer by itself: its window does, when it has one.
fn is_by_hand(store: &Store) -> bool {
    let status = store.facts.known::<update::Get>();
    status.is_some_and(|status| matches!(status.mode, Mode::Manual | Mode::Docker))
}

/// The conversations that an update waits for, by their titles.
pub fn held<'a>(store: &'a Store, agent: &'a AgentUpdate) -> impl Iterator<Item = (ThreadId, &'a str)> {
    let waited = agent.waiting_thread_ids.iter().flatten();
    waited.filter_map(|id| Some((*id, &*store.thread(*id)?.title)))
}

/// Under an agent at the foot of the list: what its update waits for, each a way to it.
pub fn waits(ui: &mut Ui, view: &View, agent: &AgentUpdate, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let mut held = held(view.store, agent).peekable();
    if held.peek().is_none() {
        return;
    }
    let wide = ui.available_width();
    let said = set.text(set.words.say(WHEN_FREE), Theme::text(Face::Text, TEXT_META, theme.subtle), wide - 42.0);
    let room = ui.allocate_exact_size(vec2(wide, said.size().y + 4.0), Sense::hover()).0;
    ui.painter().galley(room.min + vec2(34.0, 0.0), said, theme.subtle);
    for (id, title) in held {
        let room = ui.allocate_exact_size(vec2(wide, 30.0), Sense::hover()).0.with_min_x(room.left() + 26.0);
        if press(ui, ui.scope_id().with(("waited", id)), room, title, Look::Bare, theme).clicked() {
            orders.push(Order::Show(Shown::Thread(id)));
            ui.close();
        }
        goes(ui, set, room, title);
    }
}

/// The sign and the title of a conversation, in their button.
fn goes(ui: &Ui, set: &Setter, room: Rect, title: &str) {
    let ink = set.theme.foreground;
    let mark = set.icon(icon::ARROW_RIGHT, 13.0, set.theme.muted);
    ui.painter().galley(room.left_center() + vec2(8.0, -mark.size().y / 2.0), mark, set.theme.muted);
    let title = set.line(title, Theme::text(Face::Text, TEXT_META, ink), room.width() - 36.0);
    ui.painter().galley(room.left_center() + vec2(28.0, -title.size().y / 2.0), title, ink);
}

/// Whether there is something to say of this computer besides its own card.
fn has_news(store: &Store) -> bool {
    let agents = store.facts.known::<Updates>().map_or(&[][..], |all| all);
    agents.iter().any(|agent| agent.state == UpdateState::Failed || held(store, agent).next().is_some())
}

/// The newer Boite that only a person at another computer can install, and what becomes of it there. Its own window says
/// so, or another machine runs it already.
fn there(status: &Status, app: Option<&AppStatus>, seen: &[&str]) -> Option<(String, Text)> {
    if let Some((phase, version)) = app.and_then(|app| Some((app.phase, app.version.clone()?))) {
        match phase {
            AppPhase::Idle | AppPhase::Current => {}
            AppPhase::Downloading | AppPhase::Waiting | AppPhase::Installing => return Some((version, BUSY)),
            AppPhase::Error => return Some((version, UPDATE_FAILED)),
            AppPhase::Checking | AppPhase::Available | AppPhase::Ready => return Some((version, THERE)),
        }
    }
    let channel = app.map_or_else(|| channel_of(&status.current_version), |app| app.channel);
    // One that somebody built is no release, and becomes none.
    let is_release = |version: &Version| !version.pre.starts_with("dev");
    let current = Version::parse(&status.current_version).ok().filter(is_release)?;
    let seen = seen.iter().filter(|version| channel_of(version) == channel);
    let newest = seen.filter_map(|version| Version::parse(version).ok()).filter(is_release).max()?;
    (newest > current).then(|| (newest.to_string(), THERE))
}

/// The Boite that a machine runs.
fn runs(store: &Store) -> Option<&str> {
    let own = store.update.as_ref().map(|own| &*own.current);
    own.or_else(|| store.facts.known::<update::Get>().map(|status| &*status.current_version))
}

/// What stands under the name of a machine: the Boite it runs, the one it goes to, and where its updates are. The machines
/// of the group run those that were `seen`.
fn under(store: &Store, seen: &[&str], words: &Words) -> String {
    let status = store.facts.known::<update::Get>();
    let part = match store.update.as_ref() {
        Some(own) => of_app(own, is_free(store), words),
        None => status.and_then(of_boite).or_else(|| of_desktop(store)),
    };
    let app = store.facts.known::<update::GetApp>().and_then(Option::as_ref);
    let may = store.update.is_none() && is_by_hand(store) && !policy::forbids(store, Rule::UpdatesApp);
    let by_hand = status.filter(|_| part.is_none() && may);
    let (newer, word) = match (part, by_hand.and_then(|status| there(status, app, seen))) {
        (Some(part), _) => (Some(part.to), None),
        (None, there) => there.unzip(),
    };
    let boite = runs(store).map(|runs| match newer {
        Some(newer) => format!("Boite {runs} → {newer}"),
        None => format!("Boite {runs}"),
    });
    let word = word.or_else(|| stand(store).map(Stand::word)).map(|word| words.say(word).to_string());
    boite.into_iter().chain(word).collect::<Vec<_>>().join(" · ")
}

/// Whether this program has something newer that a button brings.
fn brings_own(store: &Store, words: &Words) -> bool {
    let part = store.update.as_ref().and_then(|own| of_app(own, is_free(store), words));
    part.is_some_and(|part| part.at.begins()) && !policy::forbids(store, Rule::UpdatesApp)
}

/// A line for each machine of the group, with what a person can do about its updates. A computer that is alone has its own
/// card for that.
pub fn show(form: &mut Form) {
    let (words, all) = (form.view.set.words, form.view.machines);
    let shown = all.all();
    if shown.len() == 1 && !shown.iter().any(|(_, store)| has_news(store)) {
        return;
    }
    form.card(words.say(EACH), |form| {
        for (seat, _) in shown {
            form.on(seat, |form| machine(form, all, seat));
        }
    });
}

fn machine(form: &mut Form, all: Machines, seat: Seat) {
    let (words, store) = (form.view.set.words, form.view.store);
    let (reached, name) = (all.reached(seat), all.name(seat));
    let name = if seat == HOME { format!("{name} ({})", words.say(OURS)) } else { name.into() };
    form.sign(sign_of(all, seat));
    if reached != Reached::Ready {
        form.told(&name, "", words.say(reached.word()), 0.0);
        return;
    }
    let status = store.facts.known::<update::Get>().filter(|_| seat != HOME);
    // Nobody has to go anywhere for that of this computer.
    let seen: Vec<_> = all.all().into_iter().filter_map(|(_, store)| runs(store)).filter(|_| seat != HOME).collect();
    let goes_on = status.is_some_and(|status| matches!(status.phase, Phase::Downloading | Phase::Waiting));
    let (newer, own) = (everything(store), brings_own(store, words));
    let (does, is_narrow) = (goes_on || own || newer.is_some(), form.ui.available_width() < 480.0);
    let wide = if does && !is_narrow { 200.0 } else { 0.0 };
    let mut place = form.told(&name, "", &under(store, &seen, words), wide);
    if does && is_narrow {
        place = form.more(44.0);
    }
    let (mut right, middle) = (place.right(), place.center().y);
    if goes_on {
        if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Outline).clicked() {
            form.orders.push(Order::tell::<update::Cancel>(Empty {}));
        }
    } else if (own || newer.is_some())
        && form.end(&mut right, middle, (Some(icon::DOWNLOAD), words.say(ALL)), Look::Outline).clicked()
    {
        form.orders.extend(own.then(|| asks(Step::Bring)));
        form.orders.extend(newer.map(|newer| brings(Mark::next(), newer)));
    }
    status.into_iter().for_each(|status| boite(form, status));
    known(store).1.iter().for_each(|one| agent(form, one));
}

/// The releases that a server follows, and why it has none of them.
fn boite(form: &mut Form, status: &Status) {
    let (words, muted) = (form.view.set.words, form.view.set.theme.muted);
    if status.chooses_channel {
        let lock = policy::lock(&form.view, &[Rule::UpdatesServer]);
        let is_busy = matches!(status.phase, Phase::Downloading | Phase::Waiting | Phase::Installing | Phase::Checking);
        let may = lock.is_none() && !is_busy;
        form.lock(lock);
        form.part("channel", may, |form| {
            let all = [(Channel::Stable, words.say(RELEASE).into()), (Channel::Nightly, words.say(NIGHTLY).into())];
            match form.pick(words.say(CHANNEL), "", &all, status.channel) {
                Some(Channel::Nightly) => form.orders.push(Order::Desk(Wish::NightlyThere)),
                Some(channel) => form.orders.push(follow(channel)),
                None => {}
            }
        });
    }
    if let Some(gone) = &status.pending_move {
        let end = match gone.install {
            _ if status.phase == Phase::Blocked => None,
            MoveInstall::Auto => Some(MOVE_INSTALLS),
            MoveInstall::Waits => Some(MOVE_WAITS),
            MoveInstall::Held => None,
        };
        let said = [Some(words.fill(MOVED, &gone.moved.from)), end.map(|end| words.say(end).into())];
        form.note(&said.into_iter().flatten().collect::<Vec<_>>().join(" "), muted);
    }
    if let Some(version) = status.version.as_ref().filter(|_| status.phase == Phase::Blocked) {
        form.note(&words.fill(BLOCKED, version), muted);
    }
    if status.phase == Phase::Error {
        fails(form, "Boite", status.error.as_deref());
        if form.button("", "", words.say(RETRY), Look::Outline) {
            form.orders.push(Order::learn::<update::Get>(Refresh { refresh: true }));
        }
    }
}

/// Has the Boite of a machine follow these releases. A person said that they want Nightly before that is asked.
pub fn follow(channel: Channel) -> Order {
    Order::tell::<update::Follow>(FollowParams { channel, consent: channel == Channel::Nightly })
}

fn fails(form: &mut Form, name: &str, why: Option<&str>) {
    let words = form.view.set.words;
    let why = why.map_or_else(|| words.say(FAILED).into(), |why| words.kept(why));
    form.note(&format!("{name} · {why}"), form.view.set.theme.danger);
}

/// An agent whose update failed, or waits for conversations.
fn agent(form: &mut Form, agent: &AgentUpdate) {
    let (words, store) = (form.view.set.words, form.view.store);
    if agent.state == UpdateState::Failed {
        return fails(form, &agent.name, agent.message.as_deref());
    }
    let held: Vec<_> = held(store, agent).collect();
    if held.is_empty() {
        return;
    }
    let to = of_agent(agent).map_or_else(String::new, |part| part.to);
    form.told(format!("{} {to}", agent.name).trim(), "", words.say(WHEN_FREE), 0.0);
    for (id, title) in held {
        let place = form.more(36.0);
        let room = Rect::from_min_max(pos2(place.left() - 8.0, place.top()), place.max);
        let pressed =
            press(form.ui, form.ui.scope_id().with(("waited", id)), room, title, Look::Bare, form.view.set.theme);
        goes(form.ui, form.view.set, room, title);
        if pressed.clicked() {
            form.orders.push(Order::Show(Shown::Thread(id)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Stand, brings_own, held, own, stand, under, update};
    use crate::{desk::update::State, facts::Fact, store::Store, words::Words};
    use api::{
        installs::{AgentUpdate, Updates},
        policy,
    };
    use serde_json::{Value, json};

    fn of(agents: &[Value]) -> Store {
        let agents: Vec<AgentUpdate> = agents.iter().map(|one| serde_json::from_value(one.clone()).unwrap()).collect();
        let mut store = Store::default();
        store.facts.keep(Fact::of::<Updates>(Ok(agents)));
        store
    }

    fn agent(state: &str, pending: bool) -> Value {
        json!({
            "providerId": "claude", "name": "Claude", "route": "self", "current": "1.0.0", "latest": "1.1.0",
            "pending": pending, "skipped": null, "state": state, "message": null, "checkedAt": null,
        })
    }

    #[test]
    fn the_updates_of_a_machine_come_down_to_the_most_pressing() {
        assert_eq!(stand(&Store::default()), None);
        let at = |all: &[(&str, bool)]| {
            stand(&of(&all.iter().map(|(state, pending)| agent(state, *pending)).collect::<Vec<_>>()))
        };
        assert_eq!(at(&[("idle", false)]), None, "nobody said that its Boite is the last one");
        assert_eq!(at(&[("idle", true), ("checking", false)]), Some(Stand::Available));
        assert_eq!(at(&[("idle", true), ("updating", false)]), Some(Stand::Updating));
        assert_eq!(at(&[("updating", false), ("failed", true)]), Some(Stand::Failed));
        // Its app is a part of a machine as well.
        let mut there = of(&[agent("idle", false)]);
        there.os = "windows".into();
        let app = json!({
            "phase": "available", "currentVersion": "2.0.0", "version": "2.1.0", "channel": "stable", "received": 0,
            "total": null, "error": null,
        });
        there.facts.keep(Fact::of::<update::GetApp>(Ok(serde_json::from_value(app).unwrap())));
        assert_eq!(stand(&there), Some(Stand::Available));
    }

    /// The Boite of another computer, and what its window says of a newer one.
    fn by_hand(runs: &str, app: Value) -> Store {
        let mut there = runs_as("manual", "idle", runs);
        there.facts.keep(Fact::of::<update::GetApp>(Ok(serde_json::from_value(app).unwrap())));
        there
    }

    fn runs_as(mode: &str, phase: &str, runs: &str) -> Store {
        let mut there = Store { os: "macos".into(), ..Store::default() };
        let status = json!({
            "mode": mode, "phase": phase, "currentVersion": runs, "version": null, "channel": "stable",
            "choosesChannel": false, "movedToRelease": null, "pendingMove": null, "publishedAt": null, "checkedAt": null,
            "received": 0, "total": null, "error": null,
        });
        there.facts.keep(Fact::of::<update::Get>(Ok(serde_json::from_value(status).unwrap())));
        there
    }

    #[test]
    fn a_boite_that_nobody_updates_from_here_says_when_it_is_behind() {
        let [old, next, last] = ["2.2.0-nightly.20260104.1", "2.2.0-nightly.20260105.1", "2.2.0-nightly.20260105.10"];
        let says = |runs, app, seen: &[&str]| under(&by_hand(runs, app), seen, Words::of("en"));
        let window = |phase: &str, version: Option<&str>, channel: &str| {
            json!({
                "phase": phase, "currentVersion": old, "version": version, "channel": channel, "received": 0,
                "total": null, "error": null,
            })
        };
        // Nobody looked: it is not said to be up to date.
        assert_eq!(says(old, Value::Null, &[old, "2.3.0", "a build"]), format!("Boite {old}"));
        assert_eq!(says("2.2.0", Value::Null, &["3.0.0-dev"]), "Boite 2.2.0");
        assert_eq!(says("3.0.0-dev", Value::Null, &["3.0.0"]), "Boite 3.0.0-dev");
        assert_eq!(says(old, window("current", None, "nightly"), &[old]), format!("Boite {old} · Up to date"));
        let behind = format!("Boite {old} → {last} · Update to install on that computer");
        assert_eq!(says(old, Value::Null, &[next, last, old]), behind);
        // What its own window offers comes there, of the releases it follows.
        let offered = says(old, window("available", Some("2.2.0"), "stable"), &[last]);
        assert_eq!(offered, format!("Boite {old} → 2.2.0 · Update to install on that computer"));
        assert_eq!(says(old, window("current", None, "stable"), &[last]), format!("Boite {old} · Up to date"));
        let comes = says(old, window("downloading", Some(next), "nightly"), &[last]);
        assert_eq!(comes, format!("Boite {old} → {next} · Updating"));
        assert_eq!(says(old, window("error", None, "nightly"), &[old]), format!("Boite {old}"));
        // Nobody can install it there either.
        let mut locked = by_hand(old, Value::Null);
        let policy = json!({
            "file": "", "present": true, "values": { "updates": { "app": false } }, "locked": ["updates.app"],
            "problems": [], "failedClosed": false, "readAt": 0,
        });
        locked.facts.keep(Fact::of::<policy::Get>(Ok(serde_json::from_value(policy).unwrap())));
        assert_eq!(under(&locked, &[last], Words::of("en")), format!("Boite {old}"));
        // One that updates itself has looked, or has not.
        let alone = |phase| under(&runs_as("systemd", phase, old), &[last], Words::of("en"));
        assert_eq!([alone("idle"), alone("blocked")], [(); 2].map(|()| format!("Boite {old}")));
        assert_eq!(alone("current"), format!("Boite {old} · Up to date"));
    }

    #[test]
    fn this_computer_says_what_its_own_card_does() {
        let here = |phase, version: Option<&str>| {
            let mut here = by_hand("2.0.0", Value::Null);
            here.update = Some(State {
                phase,
                current: "2.0.0".into(),
                version: version.map(Into::into),
                channel: update::Channel::Stable,
                received: 0,
                total: None,
                why: None,
                checked: None,
                moved: None,
            });
            here
        };
        let says = |phase, version| under(&here(phase, version), &[], Words::of("en"));
        let has_button = |phase, version| brings_own(&here(phase, version), Words::of("en"));
        // It could not look: its card says why.
        assert_eq!(says(own::Phase::Failed, None), "Boite 2.0.0");
        assert_eq!(says(own::Phase::Failed, Some("2.1.0")), "Boite 2.0.0 → 2.1.0 · Update failed");
        assert_eq!(says(own::Phase::Idle, None), "Boite 2.0.0");
        assert_eq!(says(own::Phase::Current, None), "Boite 2.0.0 · Up to date");
        assert_eq!(says(own::Phase::Available, Some("2.1.0")), "Boite 2.0.0 → 2.1.0 · Update available");
        assert!(has_button(own::Phase::Available, Some("2.1.0")) && has_button(own::Phase::Failed, Some("2.1.0")));
        assert!(!has_button(own::Phase::Failed, None) && !has_button(own::Phase::Installing, Some("2.1.0")));
    }

    #[test]
    fn a_conversation_that_left_holds_nothing_back() {
        let mut waits = agent("updating", false);
        waits["waitingThreadIds"] = json!([api::ThreadId::new()]);
        let store = of(&[waits]);
        let agents = store.facts.known::<Updates>().unwrap();
        assert_eq!(held(&store, &agents[0]).count(), 0);
    }
}
