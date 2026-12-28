//! The news of an update at the foot of the list: what is newer, of Boite and of the agents, and the button that brings
//! it.

pub mod card;
pub mod each;
mod offer;

use crate::{
    app::{HOME, Machines, Order, Reached, Seat, View},
    desk::{
        Wish,
        update::{self as own, Step},
    },
    form::{button, button_wide},
    logo, menu,
    popover::Popover,
    sheet::{Look, press},
    store::Store,
    texts::{FAILED, RESTART, RETRY, Text, UPDATE},
    theme::{Face, Ground, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    installs::{self, AgentUpdate, UpdateState},
    update::{self, EverythingParams, Phase, Status},
};
use egui::{Id, Pos2, Rect, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use std::borrow::Cow;

const WIDE: f32 = 340.0;
pub const TITLE: Text = Text("Updates", "Mises à jour");
const TRIGGER: Text = Text("Updates available", "Mises à jour disponibles");
pub const BUSY: Text = Text("Updating", "Mise à jour en cours");
pub const ALL: Text = Text("Update all", "Tout mettre à jour");
pub const WAITS: Text = Text("Waits for work to finish", "Attend la fin du travail");
pub const RESTARTS: Text = Text("Restarting", "Redémarrage");
const READY: Text = Text("Restart to finish", "Redémarre pour finir");
const READY_LATER: Text = Text("Restart once the agents are done", "Redémarre une fois les agents à jour");
const HERE: Text = Text("Downloading {}%", "Téléchargement {}\u{a0}%");
const APP: Text = Text("Update the app", "Mettre à jour l'app");
const AFTER: Text = Text(
    "Boite downloads its release, then asks to restart. Conversations resume where they were.",
    "Boite télécharge sa version, puis demande à redémarrer. Les conversations reprennent où elles en étaient.",
);
const MOVED: Text = Text("Boite is out in Release!", "Boite sort en Release !");
const MOVED_ABOUT: Text = Text(
    "Your app now follows the Release channel, moved there automatically. Nightly builds are for developers and testers from now on; you can switch back in Settings, Machines and updates.",
    "Votre application suit maintenant le canal Release, où elle est passée toute seule. Les versions Nightly s'adressent désormais aux développeurs et aux testeurs ; vous pouvez y revenir dans Réglages, Machines et mises à jour.",
);
const MOVED_BLOCKED: Text = Text(
    "The move finishes with the next Release, the first one that can read your data.",
    "Le passage se termine avec la prochaine Release, la première qui sait lire vos données.",
);
const LATER: Text = Text("Remind me later", "Me le rappeler plus tard");
const SEEN: Text = Text("Got it", "Compris");

/// A program that has something newer, or is on its way to it.
struct Line<'a> {
    provider: &'a str,
    name: &'a str,
    from: Option<&'a str>,
    to: &'a str,
    state: Option<Text>,
    /// How much of it is here.
    share: Option<f32>,
    why: Option<Cow<'a, str>>,
}

/// How much of the next Boite is here, of a hundred.
fn percent(state: &own::State) -> Option<f32> {
    let total = state.total.filter(|total| *total > 0)?;
    Some((state.received as f32 / total as f32 * 100.0).min(100.0))
}

/// This program, when what is newer can be had.
fn of_app<'a>(state: &'a own::State, is_free: bool, words: &Words) -> Option<Line<'a>> {
    let state_of = match state.phase {
        own::Phase::Idle | own::Phase::Checking | own::Phase::Current | own::Phase::Blocked => return None,
        own::Phase::Available => None,
        own::Phase::Downloading => Some(BUSY),
        own::Phase::Ready if is_free => Some(READY),
        own::Phase::Ready => Some(READY_LATER),
        own::Phase::Waiting => Some(WAITS),
        own::Phase::Installing => Some(RESTARTS),
        own::Phase::Failed => Some(FAILED),
    };
    let share = percent(state).filter(|_| state.phase == own::Phase::Downloading);
    let why = state.why.as_ref().map(|why| why.say(words).into());
    let (from, to) = (Some(&*state.current), state.version.as_deref()?);
    Some(Line { provider: "boite", name: "Boite", from, to, state: state_of, share, why })
}

/// Whether no agent of this machine is being updated, which a restart would cut.
pub fn is_free(store: &Store) -> bool {
    !known(store).1.iter().any(|agent| agent.state == UpdateState::Updating)
}

fn of_boite(status: &Status) -> Option<Line<'_>> {
    let state = match status.phase {
        Phase::Idle | Phase::Checking | Phase::Current | Phase::Blocked => return None,
        Phase::Available => None,
        Phase::Downloading => Some(BUSY),
        Phase::Waiting => Some(WAITS),
        Phase::Installing => Some(RESTARTS),
        Phase::Error => Some(FAILED),
    };
    let (from, to) = (Some(&*status.current_version), status.version.as_deref()?);
    Some(Line {
        provider: "boite",
        name: "Boite",
        from,
        to,
        state,
        share: None,
        why: status.error.as_deref().map(Into::into),
    })
}

fn of_agent(agent: &AgentUpdate) -> Option<Line<'_>> {
    let state = match agent.state {
        UpdateState::Updating => Some(BUSY),
        UpdateState::Failed => Some(FAILED),
        UpdateState::Idle | UpdateState::Checking if agent.pending => None,
        UpdateState::Idle | UpdateState::Checking => return None,
    };
    let (from, to) = (agent.current.as_deref(), agent.latest.as_deref()?);
    let why = agent.message.as_deref().map(Into::into);
    Some(Line { provider: &agent.provider_id, name: &agent.name, from, to, state, share: None, why })
}

/// What the core says of itself, when it can update itself, and of each agent.
fn known(store: &Store) -> (Option<&Status>, &[AgentUpdate]) {
    let boite = store.facts.known::<update::Get>().filter(|status| status.mode == update::Mode::Systemd);
    (boite, store.facts.known::<installs::Updates>().map_or(&[], |agents| agents))
}

/// What a machine has to bring, or is bringing. This program is on this computer alone.
fn lines<'a>(store: &'a Store, words: &'a Words) -> impl Iterator<Item = Line<'a>> {
    let (boite, agents) = known(store);
    let app = store.update.as_ref().and_then(|state| of_app(state, is_free(store), words));
    app.into_iter().chain(boite.and_then(of_boite)).chain(agents.iter().filter_map(of_agent))
}

/// This computer, and the others that are there: what was known of one that is away may be over.
fn that_answer(all: Machines<'_>) -> impl Iterator<Item = (Seat, &Store)> {
    all.all().into_iter().filter(move |(seat, _)| *seat == HOME || all.reached(*seat) == Reached::Ready)
}

/// How many programs have something newer, on all the machines that answer.
pub fn count(all: Machines) -> usize {
    that_answer(all).map(|(_, store)| lines(store, Words::of("en")).count()).sum()
}

/// What brings all that a machine has to bring, if there is anything. This program restarts by a button of its own.
fn everything(store: &Store) -> Option<EverythingParams> {
    let (boite, agents) = known(store);
    let server = boite.filter(|status| of_boite(status).is_some_and(|line| line.state.is_none_or(|at| at == FAILED)));
    let left = agents.iter().filter(|agent| of_agent(agent).is_some_and(|line| line.state != Some(BUSY)));
    let all = EverythingParams {
        agents: left.map(|agent| agent.provider_id.clone()).collect(),
        server: server.and_then(|status| status.version.clone()),
        app: None,
    };
    (!all.agents.is_empty() || all.server.is_some()).then_some(all)
}

/// What the button for this program does now. Nothing restarts by itself: it only comes here, then this button asks for
/// the rest.
fn next(own: &own::State, is_free: bool) -> Option<(Text, Step)> {
    match own.phase {
        own::Phase::Ready if is_free => Some((RESTART, Step::Install)),
        own::Phase::Available => Some((APP, Step::Bring)),
        own::Phase::Failed if own.version.is_some() => Some((APP, Step::Bring)),
        _ => None,
    }
}

/// The button, whose middle is there, when there is something to say. Says whether there is.
pub fn show(ui: &Ui, view: &View, center: Pos2, orders: &mut Vec<Order>) -> bool {
    let (set, theme, words, all) = (view.set, view.set.theme, view.set.words, view.machines);
    let there: Vec<_> = that_answer(all).filter(|(_, store)| lines(store, words).next().is_some()).collect();
    let own = all.store(HOME).and_then(|store| Some((store.update.as_ref()?, is_free(store))));
    let moved = own.map(|(state, _)| state).filter(|state| state.moved.is_some());
    if there.is_empty() && moved.is_none() {
        return false;
    }
    let states: Vec<_> = there.iter().flat_map(|(_, store)| lines(store, words)).map(|line| line.state).collect();
    let busy = states.iter().flatten().any(|state| ![FAILED, READY].contains(state));
    let name = words.say(match moved {
        Some(_) if there.is_empty() => MOVED,
        _ if busy => BUSY,
        _ => TRIGGER,
    });
    let place = Rect::from_center_size(center, Vec2::splat(32.0));
    let pressed = press(ui, Id::unique("updates"), place, name, Look::Bare, theme).on_hover_text(name);
    let mark = set.icon(icon::DOWNLOAD, 16.0, theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, theme.muted);
    let offers: Vec<_> = there.iter().flat_map(|(_, store)| offer::all(store)).collect();
    let fresh = offer::fresh(view.store, &offers);
    let is_ready = own.is_some_and(|(state, _)| state.phase == own::Phase::Ready);
    if !fresh.is_empty() || busy || is_ready || moved.is_some() {
        let around = egui::Stroke::new(2.0, theme.seen(ui.ctx(), Ground::Frame, center));
        ui.painter().circle(center + vec2(7.0, -7.0), 4.0, theme.accent, around);
    }
    offer::comes(ui, view.store, &pressed, fresh, moved.is_some());
    let end = (!offers.is_empty()).then(|| (icon::CLOSE, words.say(LATER), offer::later(view.store, offers)));
    let popover = Popover {
        mark: icon::DOWNLOAD,
        title: words.say(TITLE),
        wide: WIDE,
        end,
        near: None,
        busy: false,
        foot: None,
        pulled: None,
    };
    popover.show(&pressed, set, orders, |ui, orders| {
        if let Some(state) = moved {
            left_nightly(ui, view, state, orders);
        }
        for (seat, _) in &there {
            ui.push_id(seat, |ui| {
                if *seat != HOME || there.len() > 1 {
                    menu::head(ui, set, all.name(*seat));
                }
                view.on(*seat, orders, |view, orders| of_machine(ui, view, orders));
            });
        }
        let step = own.and_then(|(state, is_free)| next(state, is_free));
        let brings = step.filter(|(_, step)| *step == Step::Bring);
        if brings.is_some() {
            said(ui, view, AFTER);
        }
        let more: Vec<_> = there.iter().filter_map(|(seat, store)| Some((*seat, everything(store)?))).collect();
        if more.is_empty() && step.is_none() {
            return;
        }
        let room = ui.allocate_exact_size(vec2(WIDE - 16.0, 44.0), Sense::hover()).0;
        let mut right = room.right() - 4.0;
        let mut end = |ui: &Ui, name: Text, look| {
            let wide = button_wide(set, words.say(name));
            let place = Rect::from_min_max(pos2(right - wide, room.top() + 7.0), pos2(right, room.bottom() - 5.0));
            right -= wide + 6.0;
            button(ui, set, place, ("", words.say(name)), look)
        };
        let failed = states.iter().filter(|state| **state == Some(FAILED)).count();
        let name = match failed + states.iter().filter(|state| state.is_none()).count() {
            open if open == failed => RETRY,
            1 => UPDATE,
            _ => ALL,
        };
        let has_more = !more.is_empty();
        if has_more && end(ui, name, Look::Primary) {
            orders.extend(brings.map(|(_, step)| asks(step)));
            orders.extend(more.into_iter().map(|(seat, all)| Order::tell::<update::Everything>(all).on(seat)));
        }
        if let Some((name, step)) = step
            && end(ui, name, if has_more { Look::Outline } else { Look::Primary })
        {
            orders.push(asks(step));
        }
    });
    true
}

/// The lines of a machine, and under each agent what its update waits for.
fn of_machine(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let waiting = known(view.store).1;
    for one in lines(view.store, view.set.words) {
        line(ui, view, &one);
        let agent = waiting.iter().find(|agent| agent.provider_id == one.provider);
        agent.into_iter().for_each(|agent| each::waits(ui, view, agent, orders));
    }
}

fn asks(step: Step) -> Order {
    Order::Desk(Wish::Update(step))
}

/// A few words under what they are about.
fn said(ui: &mut Ui, view: &View, text: Text) {
    let (set, theme) = (view.set, view.set.theme);
    let text = set.text(set.words.say(text), Theme::text(Face::Text, TEXT_META, theme.muted), WIDE - 28.0);
    let room = ui.allocate_exact_size(vec2(WIDE - 16.0, text.size().y + 8.0), Sense::hover()).1;
    room.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.text()));
    ui.painter().galley(room.rect.min + vec2(6.0, 4.0), text, theme.muted);
}

/// It follows another channel than the one it was installed from, and says so once.
fn left_nightly(ui: &mut Ui, view: &View, state: &own::State, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let room = ui.allocate_exact_size(vec2(WIDE - 16.0, 28.0), Sense::hover()).0;
    let title = set.line(words.say(MOVED), Theme::text(Face::Title, TEXT_BODY, set.theme.foreground), WIDE - 28.0);
    ui.painter().galley(room.left_center() + vec2(6.0, -title.size().y / 2.0), title, set.theme.foreground);
    said(ui, view, MOVED_ABOUT);
    if state.phase == own::Phase::Blocked {
        said(ui, view, MOVED_BLOCKED);
    }
    let room = ui.allocate_exact_size(vec2(WIDE - 16.0, 42.0), Sense::hover()).0;
    let wide = button_wide(set, words.say(SEEN));
    let place = Rect::from_min_size(room.min + vec2(6.0, 4.0), vec2(wide, 32.0));
    if button(ui, set, place, ("", words.say(SEEN)), Look::Outline) {
        orders.push(asks(Step::Seen));
    }
}

fn line(ui: &mut Ui, view: &View, line: &Line) {
    let (set, theme) = (view.set, view.set.theme);
    let room = ui.allocate_exact_size(vec2(WIDE - 16.0, 36.0), Sense::hover());
    let (room, middle) = (room.0, room.0.center().y);
    if let Some(why) = &line.why {
        ui.interact(room, ui.scope_id().with(("update", line.provider)), Sense::hover())
            .on_hover_text(set.words.kept(why));
    }
    logo::show(ui, set, line.provider, line.name, pos2(room.left() + 14.0, middle), 16.0);
    let versions = match (line.state, line.from) {
        (Some(_), _) if line.share.is_some() => {
            format!("{} · {}", line.to, set.words.fill(HERE, line.share.unwrap_or_default().round()))
        }
        (Some(state), _) => format!("{} · {}", line.to, set.words.say(state)),
        (None, Some(from)) if from.len() + line.to.len() <= 26 => format!("{from} → {}", line.to),
        (None, _) => line.to.into(),
    };
    let ink = if line.state == Some(FAILED) { theme.danger } else { theme.muted };
    let versions = set.line(versions, Theme::text(Face::Text, TEXT_META, ink), 230.0);
    let right = room.right() - 6.0 - versions.size().x;
    let name = set.line(line.name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), right - room.left() - 40.0);
    ui.painter().galley(pos2(room.left() + 30.0, middle - name.size().y / 2.0), name, theme.foreground);
    ui.painter().galley(pos2(right, middle - versions.size().y / 2.0), versions, ink);
}
