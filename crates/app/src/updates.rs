//! The news of an update at the foot of the list: what is newer, of Boite and of the agents, and the button that brings
//! it.

use crate::{
    app::{Order, View},
    form::{button, button_wide},
    logo,
    popover::Popover,
    sheet::{Look, press},
    store::Store,
    texts::{FAILED, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    installs::{self, AgentUpdate, UpdateState},
    update::{self, EverythingParams, Phase, Status},
};
use egui::{Id, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};

const WIDE: f32 = 340.0;
pub const TITLE: Text = Text("Updates", "Mises à jour");
const TRIGGER: Text = Text("Updates available", "Mises à jour disponibles");
const BUSY: Text = Text("Updating", "Mise à jour en cours");
pub const ALL: Text = Text("Update all", "Tout mettre à jour");
const WAITS: Text = Text("Waits for work to finish", "Attend la fin du travail");
const RESTARTS: Text = Text("Restarting", "Redémarrage");

/// A program that has something newer, or is on its way to it.
struct Line<'a> {
    provider: &'a str,
    name: &'a str,
    from: Option<&'a str>,
    to: &'a str,
    state: Option<Text>,
    why: Option<&'a str>,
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
    Some(Line { provider: "boite", name: "Boite", from, to, state, why: status.error.as_deref() })
}

fn of_agent(agent: &AgentUpdate) -> Option<Line<'_>> {
    let state = match agent.state {
        UpdateState::Updating => Some(BUSY),
        UpdateState::Failed => Some(FAILED),
        UpdateState::Idle | UpdateState::Checking if agent.pending => None,
        UpdateState::Idle | UpdateState::Checking => return None,
    };
    let (from, to) = (agent.current.as_deref(), agent.latest.as_deref()?);
    Some(Line { provider: &agent.provider_id, name: &agent.name, from, to, state, why: agent.message.as_deref() })
}

/// What the core says of itself, when it can update itself, and of each agent.
fn known(store: &Store) -> (Option<&Status>, &[AgentUpdate]) {
    let boite = store.facts.known::<update::Get>().filter(|status| status.mode == update::Mode::Systemd);
    (boite, store.facts.known::<installs::Updates>().map_or(&[], |agents| agents))
}

/// How many programs have something newer.
pub fn count(store: &Store) -> usize {
    let (boite, agents) = known(store);
    usize::from(boite.and_then(of_boite).is_some()) + agents.iter().filter_map(of_agent).count()
}

/// The button, whose middle is there, when there is something to say. Says whether there is.
pub fn show(ui: &Ui, view: &View, center: Pos2, orders: &mut Vec<Order>) -> bool {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let (boite, agents) = known(view.store);
    let lines: Vec<_> = boite.and_then(of_boite).into_iter().chain(agents.iter().filter_map(of_agent)).collect();
    if lines.is_empty() {
        return false;
    }
    let busy = lines.iter().any(|line| line.state.is_some_and(|state| state != FAILED));
    let name = words.say(if busy { BUSY } else { TRIGGER });
    let place = Rect::from_center_size(center, Vec2::splat(32.0));
    let pressed = press(ui, Id::unique("updates"), place, name, Look::Bare, theme).on_hover_text(name);
    let mark = set.icon(icon::DOWNLOAD, 16.0, theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, theme.muted);
    ui.painter().circle(center + vec2(7.0, -7.0), 4.0, theme.accent, egui::Stroke::new(2.0, theme.frame));
    let popover = Popover { mark: icon::DOWNLOAD, title: words.say(TITLE), wide: WIDE, again: None, foot: None };
    popover.show(&pressed, set, orders, |ui, orders| {
        lines.iter().for_each(|line| self::line(ui, view, line));
        let server =
            boite.filter(|status| of_boite(status).is_some_and(|line| line.state.is_none_or(|at| at == FAILED)));
        let left = agents.iter().filter(|agent| agent.pending || agent.state == UpdateState::Failed);
        let all = EverythingParams {
            agents: left.map(|agent| agent.provider_id.clone()).collect(),
            server: server.and_then(|status| status.version.clone()),
            app: None,
        };
        if all.agents.is_empty() && all.server.is_none() {
            return;
        }
        let room = ui.allocate_exact_size(vec2(WIDE - 16.0, 44.0), Sense::hover()).0;
        let wide = button_wide(set, words.say(ALL));
        let place = Rect::from_min_max(pos2(room.right() - wide - 4.0, room.top() + 7.0), room.max - vec2(4.0, 5.0));
        if button(ui, set, place, ("", words.say(ALL)), Look::Primary) {
            orders.push(Order::tell::<update::Everything>(all));
        }
    });
    true
}

fn line(ui: &mut Ui, view: &View, line: &Line) {
    let (set, theme) = (view.set, view.set.theme);
    let room = ui.allocate_exact_size(vec2(WIDE - 16.0, 36.0), Sense::hover());
    let (room, middle) = (room.0, room.0.center().y);
    if let Some(why) = line.why {
        ui.interact(room, Id::unique(("update", line.provider)), Sense::hover()).on_hover_text(set.words.kept(why));
    }
    logo::show(ui, set, line.provider, line.name, pos2(room.left() + 14.0, middle), 16.0);
    let versions = match (line.state, line.from) {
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
