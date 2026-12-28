//! The updates of each machine: where they stand, what holds one back, and which releases its Boite follows.

use super::{
    ALL, At, BUSY, brings,
    card::{CHANNEL, NIGHTLY, RELEASE},
    everything, known, of_agent, of_boite, of_desktop, parts,
};
use crate::{
    app::{HOME, Machines, Order, Reached, Seat, Shown, View},
    desk::Wish,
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
    update::{self, AppPhase, Channel, FollowParams, MoveInstall, Phase, Status},
};
use egui::{Rect, Sense, Ui, pos2, vec2};

const EACH: Text = Text("On each machine", "Sur chaque machine");
const UPDATE_FAILED: Text = Text("Update failed", "Mise à jour échouée");
const AVAILABLE: Text = Text("Update available", "Mise à jour disponible");
pub const CHECKING: Text = Text("Checking", "Vérification");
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

/// Where Boite, its app and the agents of a machine stand. Nothing before it said so.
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
    let looks = store.facts.known::<update::GetApp>().and_then(Option::as_ref);
    let looks = looks.is_some_and(|app| app.phase == AppPhase::Checking);
    Some(if is(Phase::Error) || one(UpdateState::Failed) || has(|at| at == At::Failed) {
        Stand::Failed
    } else if is_busy || has(At::goes_on) {
        Stand::Updating
    } else if is(Phase::Available) || !parts.is_empty() {
        Stand::Available
    } else if is(Phase::Checking) || one(UpdateState::Checking) || looks {
        Stand::Checking
    } else {
        Stand::Current
    })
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

/// A line for each machine of the group, with what a person can do about its updates.
pub fn show(form: &mut Form) {
    let (words, all) = (form.view.set.words, form.view.machines);
    let shown: Vec<_> = all.all().into_iter().filter(|(seat, store)| *seat != HOME || has_news(store)).collect();
    if shown.is_empty() {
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
    let version = status.map(|status| match of_boite(status).or_else(|| of_desktop(store)) {
        Some(newer) => format!("Boite {} → {}", newer.from.as_ref().unwrap_or(&status.current_version), newer.to),
        None => format!("Boite {}", status.current_version),
    });
    let stand = stand(store).map(|stand| words.say(stand.word()).to_string());
    let under = version.into_iter().chain(stand).collect::<Vec<_>>().join(" · ");
    let place = form.told(&name, "", &under, 200.0);
    let (mut right, middle) = (place.right(), place.center().y);
    if status.is_some_and(|status| matches!(status.phase, Phase::Downloading | Phase::Waiting)) {
        if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Outline).clicked() {
            form.orders.push(Order::tell::<update::Cancel>(Empty {}));
        }
    } else if let Some(all) = everything(store)
        && form.end(&mut right, middle, (Some(icon::DOWNLOAD), words.say(ALL)), Look::Outline).clicked()
    {
        form.orders.push(brings(Mark::next(), all));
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
    use super::{Stand, held, stand, update};
    use crate::{facts::Fact, store::Store};
    use api::installs::{AgentUpdate, Updates};
    use serde_json::json;

    fn of(agents: &[serde_json::Value]) -> Store {
        let agents: Vec<AgentUpdate> = agents.iter().map(|one| serde_json::from_value(one.clone()).unwrap()).collect();
        let mut store = Store::default();
        store.facts.keep(Fact::of::<Updates>(Ok(agents)));
        store
    }

    fn agent(state: &str, pending: bool) -> serde_json::Value {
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
        assert_eq!(at(&[("idle", false)]), Some(Stand::Current));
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

    #[test]
    fn a_conversation_that_left_holds_nothing_back() {
        let mut waits = agent("updating", false);
        waits["waitingThreadIds"] = json!([api::ThreadId::new()]);
        let store = of(&[waits]);
        let agents = store.facts.known::<Updates>().unwrap();
        assert_eq!(held(&store, &agents[0]).count(), 0);
    }
}
