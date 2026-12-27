//! The subagents of a conversation and the workflows it runs: how each stands, what it gave, a way to stop it, and what
//! the conversation may start. A workflow opens in the place of the list.

mod list;
mod run;
pub mod said;
mod settings;
mod step;

use super::{Asks, Pane, page, page::Page};
use crate::{
    app::{Order, View},
    menu,
    sheet::icon_button,
    team::State,
    texts::{PAUSED, SETTINGS, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    RunId, ThreadId, TurnId,
    team::{self, Child, Config, ConfigureParams, Native, ReadResult, ResultParams, SendParams},
    threads::{BackgroundWait, Thread, ThreadParams},
    workflows::{self, List, Run},
};
use client::Told;
use egui::{Id, Rect, Ui, UiBuilder, pos2, vec2};
use list::Listing;
use run::Followed;
use settings::Settings;
use std::collections::{HashMap, HashSet};

const STOP_ALL: Text = Text("Stop all the subagents", "Arrêter tous les sous-agents");
const FILTER: Text = Text("Filter by title", "Filtrer par titre");
const OFF: Text = Text("Off", "Désactivés");
/// From how many subagents and workflows on they are filtered.
const MANY: usize = 6;
/// What the page has done by a name, beside what it opens.
const KEEP: &str = "keep the settings";
const WAKE: &str = "wake ";
const RUN: &str = "run ";

#[derive(Default)]
pub struct Agents {
    page: Page,
    revision: u64,
    /// The conversation at the head of the team, which is another one for a subagent.
    root: Option<ThreadId>,
    children: Option<Vec<(Thread, Child)>>,
    natives: Vec<Native>,
    config: Option<Config>,
    runs: Vec<Run>,
    /// All of a result that was opened, by the turn that gave it.
    whole: HashMap<String, String>,
    problem: Option<String>,
    /// Why the core did not do what was last asked here.
    refused: Option<String>,
    settings: Settings,
    sought: String,
    /// Those that were asked to go on, until the core answers.
    woken: HashSet<ThreadId>,
    top: Top,
    /// The workflow that is open in the place of the list.
    followed: Option<Followed>,
    words: Option<&'static Words>,
}

/// What the head of the list says, kept until something of it changes.
#[derive(Default)]
struct Top {
    of: Option<(u64, u64, (u64, usize))>,
    said: String,
    stop: Option<Order>,
}

impl Agents {
    fn runs(asks: &Asks) {
        asks.latest::<Self, List>("", ThreadParams { thread_id: asks.thread }, |pane, runs, _| {
            // Those that are known stay when they cannot be read again.
            pane.runs = runs.unwrap_or_else(|_| std::mem::take(&mut pane.runs));
            pane.revision += 1;
        });
    }

    fn team(asks: &Asks) {
        asks.latest::<Self, team::Get>("", ThreadParams { thread_id: asks.thread }, |pane, team, asks| {
            match team {
                Ok(team) => pane.hear(team, asks.thread),
                Err(problem) => pane.problem = Some(problem),
            }
            pane.revision += 1;
        });
    }

    fn hear(&mut self, team: team::Team, thread: ThreadId) {
        let is_own = team.root_thread_id == thread;
        let known = team.agents.into_iter().filter_map(|child| Some((child.thread.read().ok()?, child)));
        // The team of a subagent is the one it is in: only those it started are its own.
        let own = known.filter(|(child, _): &(Thread, _)| is_own || child.parent_thread_id == Some(thread));
        self.children = Some(own.collect());
        (self.root, self.natives, self.config) = (Some(team.root_thread_id), team.native_agents, Some(team.config));
    }

    /// Reads a result from there to its end.
    fn read(asks: &Asks, key: String, agent: ThreadId, turn: TurnId, offset: usize) {
        let params =
            ResultParams { thread_id: asks.thread, agent_id: agent, turn_id: turn, offset: Some(offset), limit: None };
        asks.ask::<Self, ReadResult>(params, move |pane, page, asks| {
            let Ok(page) = page else { return };
            pane.whole.entry(key.clone()).or_default().push_str(&page.text);
            pane.revision += 1;
            if let Some(next) = page.next_offset {
                Self::read(asks, key, agent, turn, next);
            }
        });
    }

    /// Has the core keep the settings as they are shown. When it refuses, they show again as it has them.
    fn keep(&mut self, asks: &Asks) {
        let (Some(config), Some(thread_id)) = (self.config.clone(), self.root) else { return };
        self.refused = None;
        asks.ask::<Self, team::Configure>(ConfigureParams { thread_id, config }, |pane, team, asks| {
            if let Err(problem) = team {
                pane.refused = Some(problem);
                pane.revision += 1;
                Self::team(asks);
            }
        });
    }

    /// Writes to a subagent whose work ended without waking it. The same interruption is only told once.
    fn wake(&mut self, id: &str, asks: &Asks) {
        let of = |(thread, _): &&(Thread, Child)| thread.id.to_string() == id;
        let Some(((thread, _), root)) = self.children.iter().flatten().find(of).zip(self.root) else { return };
        let Some(words) = self.words else { return };
        let thread = asks.store.thread(thread.id).unwrap_or(thread);
        let Some(BackgroundWait::Interrupted { r#for, reason, at }) = &thread.background_wait else { return };
        let to = thread.id;
        if !self.woken.insert(to) {
            return;
        }
        (self.refused, self.revision) = (None, self.revision + 1);
        let text = list::wakes(words, r#for, *reason);
        let params = SendParams { thread_id: root, to_thread_id: to, text, request_id: format!("wake {to} {}", at.0) };
        asks.ask::<Self, team::Send>(params, move |pane, sent, _| {
            pane.woken.remove(&to);
            pane.refused = sent.err();
            pane.revision += 1;
        });
    }

    /// What is at the top of the list: how many there are of each kind, whether they may start, and what is done to all.
    fn head(&mut self, ui: &Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let now = Some((self.revision, view.store.version, set.number()));
        if self.top.of != now {
            let Some(children) = &self.children else { return };
            let listing = Listing::of(view, self.root, children, &self.runs, "");
            self.top = Top { of: now, said: listing.counts(words).join(", "), stop: listing.stop() };
        }
        ui.painter().hline(place.x_range(), place.bottom(), Theme::hairline(theme.border));
        let (middle, mut right) = (place.center().y, place.right() - 24.0);
        let is_own = self.root == view.shown.thread();
        if is_own && self.config.is_some() {
            let id = Id::unique("settings of the subagents");
            // Alone in the line, it stands at its start.
            let at = if self.top.said.is_empty() { place.left() + 24.0 } else { right };
            let pressed = menu::small(ui, set, id, pos2(at, middle), icon::GEAR, words.say(SETTINGS));
            ui.ctx().accesskit_node_builder(id, |node| node.set_expanded(self.settings.is_open));
            self.settings.is_open ^= pressed.clicked();
            right -= 34.0;
        }
        if let Some(stop) = self.top.stop.as_ref().filter(|_| is_own) {
            if icon_button(ui, set, pos2(right, middle), icon::SQUARE, 13.0, words.say(STOP_ALL), true) {
                orders.push(stop.clone());
            }
            right -= 34.0;
        }
        let state = self.config.as_ref().filter(|config| is_own && (!config.enabled || config.paused));
        if let Some(config) = state {
            right =
                page::chip(ui, set, pos2(right + 10.0, middle), words.say(if config.enabled { PAUSED } else { OFF }))
                    - 8.0;
        }
        let said =
            set.line(&*self.top.said, Theme::text(Face::Text, TEXT_META, theme.muted), right - place.left() - 20.0);
        ui.painter().galley(pos2(place.left() + 16.0, middle - said.size().y / 2.0), said, theme.muted);
    }
}

impl Pane for Agents {
    fn ask(&mut self, asks: &Asks) {
        // What was asked while another surface was in front has no answer here.
        self.woken.clear();
        Self::team(asks);
        Self::runs(asks);
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if told.read::<workflows::Changed>().is_ok_and(|changed| changed.thread_id == asks.thread) {
            Self::runs(asks);
        }
    }

    /// Opens a workflow, which may not be known yet.
    fn aim(&mut self, id: &str, _: &Asks) {
        self.followed = id.parse().ok().map(Followed::new);
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        if key == KEEP {
            return self.keep(asks);
        }
        if let Some(id) = key.strip_prefix(WAKE) {
            return self.wake(id, asks);
        }
        if let Some(id) = key.strip_prefix(RUN) {
            return self.aim(id, asks);
        }
        let is_known = |id: RunId| self.runs.iter().any(|run| run.id == id);
        if let Some(run) = self.followed.as_mut().filter(|run| is_known(run.id)) {
            if run.flip(key) {
                if run.is_held {
                    self.page.wants(format!("{RUN}{}", run.id));
                }
                self.followed = None;
            }
            return;
        }
        self.page.flip(key);
        let children = self.children.iter().flatten().filter_map(|(_, child)| child.result_ref);
        if let Some(of) = children.into_iter().find(|of| of.turn_id.to_string() == key)
            && !self.whole.contains_key(key)
        {
            self.whole.insert(key.into(), String::new());
            Self::read(asks, key.into(), of.agent_id, of.turn_id, 0);
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        if let Some((followed, thread)) = self.followed.as_mut().zip(view.shown.thread())
            && let Some(run) = self.runs.iter().find(|run| run.id == followed.id)
        {
            let profiles = self.config.as_ref().map_or(&[][..], |config| &config.profiles);
            return followed.show(ui, view, (run, self.revision, profiles), thread, orders);
        }
        let mut page = std::mem::take(&mut self.page);
        let (head, mut below) = ui.max_rect().split_top_bottom_at_y(ui.max_rect().top() + 48.0);
        self.words = Some(view.set.words);
        self.head(ui, view, head, orders);
        if let Some(config) = self.config.as_mut().filter(|_| self.settings.is_open) {
            let (bottom, changed) = self.settings.show(ui, view, below, (config, self.refused.as_deref()), orders);
            below.min.y = bottom;
            if let Some(changed) = changed {
                *config = changed;
                orders.push(Order::Panel(super::Wish::Flip(KEEP.into())));
            }
        }
        if self.children.iter().map(Vec::len).sum::<usize>() + self.runs.len() >= MANY {
            let place = Rect::from_min_size(below.min + vec2(10.0, 2.0), vec2(below.width() - 20.0, 34.0));
            let (before, hint) = (self.sought.clone(), view.set.words.say(FILTER));
            page::field(ui, view.set, place, (icon::SEARCH, hint), &mut self.sought);
            self.revision += u64::from(before != self.sought);
            below.min.y += 40.0;
        } else {
            self.sought.clear();
        }
        page.walk(ui, orders);
        ui.scope_builder(UiBuilder::new().max_rect(below), |ui| {
            page.show(ui, view, self.revision, orders, |rows| match &self.children {
                None => rows.missing(self.problem.as_ref()),
                Some(children) => {
                    let sought = self.sought.trim();
                    Listing::of(view, self.root, children, &self.runs, sought).show(rows, view, self);
                }
            });
        });
        self.page = page;
    }
}

impl Listing<'_> {
    /// How many are in each state, in words.
    fn counts(&self, words: &Words) -> Vec<String> {
        let all = [State::Works, State::Waits, State::Done, State::Failed, State::Stopped];
        let mut said: Vec<_> = all
            .into_iter()
            .map(|state| (state, self.count(state)))
            .filter(|(_, count)| *count > 0)
            .map(|(state, count)| words.count(state, count))
            .collect();
        let paused = self.paused();
        if paused > 0 {
            said.insert(said.len().min(1), words.fill(list::PAUSED_ONES, paused));
        }
        said
    }
}
