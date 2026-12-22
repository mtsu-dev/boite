//! What a mochi does: what it is at now, its day, what it has not finished, and the conversations on its desk, those it
//! began as those it follows.

use super::{
    Asks, Pane,
    page::{Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, Shown, View},
    mochis::{Here, What},
    order::{Row as Standing, State},
    sheet::{Act, Sign},
    texts::Text,
    theme::icon,
};
use api::{
    mochis::{
        Checks, GetConfig, MochiParams, Origin, PullState, PutOnDesk, Today, Watch, WatchParams, WatchState, Who,
    },
    notebooks::{Item, ItemState, ListItems, ListItemsParams},
    questions::{Answer, AnswerParams, Question, QuestionAnswer},
};
use egui::Ui;

const NOW: Text = Text("Now", "Maintenant");
const ANSWER: Text =
    Text("Answer in the conversation and it carries on.", "Répondez dans la conversation et il reprend.");
const ASLEEP: Text = Text(
    "No routine or event wakes it. Your messages still run.",
    "Aucune routine ni aucun événement ne le réveille. Vos messages passent toujours.",
);
const TODAY: Text = Text("Today", "Aujourd'hui");
const NOT_YET: Text = Text("It has not woken on its own today.", "Il ne s'est pas réveillé de lui-même aujourd'hui.");
const TO_READ: Text = Text("To read", "À lire");
const OPEN: Text = Text("Open list", "Liste de suivi");
const AT_WORK: Text = Text("Working on", "En cours");
const DONE: Text = Text("Done", "Terminés");
const NOTHING: Text = Text("Nothing on its desk yet.", "Rien sur son bureau pour l'instant.");
const DROP: Text = Text("Take {} off its desk", "Retirer {} de son bureau");
const SILENT: Text = Text("silent for {}", "silencieux depuis {}");
const QUEUED: Text = Text("Queued", "En file");

#[derive(Default)]
pub struct Desk {
    page: Page,
    revision: u64,
    items: Vec<Item>,
    budget: Option<f64>,
}

impl Pane for Desk {
    fn ask(&mut self, asks: &Asks) {
        let who = Who { thread_id: Some(asks.thread), agent_id: None };
        asks.ask::<Self, ListItems>(ListItemsParams { who, waiting: None }, |pane, items, _| {
            pane.items = items.map(|items| items.items).unwrap_or_default();
            pane.revision += 1;
        });
        let Some(here) = Here::of(asks.store, asks.thread) else { return };
        asks.ask::<Self, GetConfig>(MochiParams { agent_id: here.profile.id }, |pane, config, _| {
            pane.budget = config.ok().and_then(|config| config.daily_budget_usd);
            pane.revision += 1;
        });
    }

    fn flip(&mut self, key: &str, _: &Asks) {
        self.page.flip(key);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(here) = view.mochi() else { return };
        self.page.show(ui, view, self.revision, orders, |rows| {
            now(rows, view, &here);
            day(rows, view, &here, self.budget);
            open(rows, view, &here, &self.items);
            desk(rows, view, &here);
        });
    }
}

fn now(rows: &mut Rows, view: &View, here: &Here) {
    let words = view.set.words;
    let Some(thread) = view.store.thread(here.thread) else { return };
    let row = Standing::one(view.store, thread);
    if !row.state.is_busy() && row.state != State::Waits && here.is_up() {
        return;
    }
    if !rows.section(words.say(NOW), 0) {
        return;
    }
    if row.state == State::Waits {
        return rows.none(words.say(ANSWER));
    }
    if !row.state.is_busy() {
        return rows.none(words.say(ASLEEP));
    }
    let step = thread.progress.as_ref().and_then(|progress| words.phase(progress.phase));
    rows.row(Row {
        mark: Some(Mark::Sign(Sign::State(row.state))),
        title: step.or(words.state(row.state)).unwrap_or_default().into(),
        since: row.since,
        ..Row::default()
    });
}

/// How often it woke by itself, and what that cost.
fn day(rows: &mut Rows, view: &View, here: &Here, budget: Option<f64>) {
    let words = view.set.words;
    let Some(status) = here.status else { return };
    if !rows.section(words.say(TODAY), 0) {
        return;
    }
    let Today { wakes, quiet, cost_usd, .. } = status.today;
    let times = |count| match count {
        1 => words.either("once".to_string(), "une fois".to_string()),
        _ => words.either(format!("{count} times"), format!("{count} fois")),
    };
    let woke = words.fill(Text("Woke on its own {} today", "S'est réveillé de lui-même {} aujourd'hui"), times(wakes));
    let nothing = words.fill(Text(", {} with nothing to report", ", {} sans rien à signaler"), times(quiet));
    let woke = match (wakes, quiet) {
        (0, _) => words.say(NOT_YET).to_string(),
        (_, 0) => woke + ".",
        _ => woke + &nothing + ".",
    };
    let dollars = |dollars: f64| {
        let dollars = format!("{dollars:.2}");
        words.either(format!("${dollars}"), format!("{}\u{a0}$", dollars.replace('.', ",")))
    };
    let mut cost = String::new();
    if cost_usd > 0.0 {
        cost = words.fill(Text(" Spent {} today.", " {} dépensés aujourd'hui."), dollars(cost_usd));
        let past =
            Text(" Past {}, its own wakes wait until tomorrow.", " Au-delà de {}, ses réveils attendent demain.");
        cost.extend(budget.map(|budget| words.fill(past, dollars(budget))));
    }
    rows.none(&(woke + &cost));
}

/// What it has not finished. All of it is changed in its brain.
fn open(rows: &mut Rows, view: &View, here: &Here, items: &[Item]) {
    if items.is_empty() || !rows.section(view.set.words.say(OPEN), items.len()) {
        return;
    }
    let theme = view.set.theme;
    for item in items {
        let (mark, ink) = match item.state {
            ItemState::Doing => (icon::CIRCLE, theme.muted),
            ItemState::WaitsUser => (icon::ASKS, theme.live),
            ItemState::WaitsOther => (icon::CLOCK, theme.muted),
        };
        rows.row(Row {
            mark: Some(Mark::Icon(mark, ink)),
            title: item.text.clone(),
            end: item.due.clone().unwrap_or_default(),
            order: Some(Order::Mochi(Some(What::Brain(here.profile.id)))),
            tip: item.text.clone(),
            ..Row::default()
        });
    }
}

fn desk(rows: &mut Rows, view: &View, here: &Here) {
    let words = view.set.words;
    let mut watches: Vec<_> = here.known.watches.iter().filter(|watch| watch.agent_id == here.profile.id).collect();
    watches.sort_by_key(|watch| watch.created_at);
    let is_new = |watch: &Watch| {
        view.store.thread(watch.thread_id).is_some_and(|thread| Standing::one(view.store, thread).state == State::New)
    };
    let (new, rest): (Vec<_>, Vec<_>) = watches.into_iter().partition(|watch| is_new(watch));
    let (done, live): (Vec<_>, Vec<_>) = rest.into_iter().partition(|watch| is_done(watch));
    let none = new.is_empty() && live.is_empty() && done.is_empty();
    for (name, all) in [(TO_READ, new), (AT_WORK, live), (DONE, done)] {
        if (none && name == AT_WORK || !all.is_empty()) && rows.section(words.say(name), all.len()) {
            all.iter().for_each(|watch| one(rows, view, here, watch));
            if none {
                rows.none(words.say(NOTHING));
            }
        }
    }
}

fn is_done(watch: &Watch) -> bool {
    let merged = watch.pull_request.as_ref().is_some_and(|pull| pull.state == PullState::Merged);
    merged || matches!(watch.state, WatchState::Done | WatchState::Archived)
}

/// Why it is there.
fn why(origin: Origin) -> (char, Text) {
    match origin {
        Origin::Started => (icon::BOT, Text("It started this", "Lancé par lui")),
        Origin::Entrusted => (icon::BOT, Text("Handed to it", "Confié à lui")),
        Origin::Followed => (icon::ASKS, Text("It follows this", "Suivi par lui")),
        Origin::Touched => (icon::ASKS, Text("It wrote here", "Il y a écrit")),
    }
}

fn stands(state: WatchState) -> State {
    match state {
        WatchState::Working => State::Works,
        WatchState::Queued => State::Queued,
        WatchState::NeedsYou => State::Waits,
        WatchState::Failed => State::Failed,
        WatchState::Idle | WatchState::Done | WatchState::Archived => State::Rests,
    }
}

/// A conversation on its desk, with what it asks: an answer here is one there.
fn one(rows: &mut Rows, view: &View, here: &Here, watch: &Watch) {
    let words = view.set.words;
    let project = watch.project_id.and_then(|id| view.store.project(id)).map(|project| project.name.clone());
    let (mark, origin) = why(watch.origin);
    let state = stands(watch.state);
    let silent = watch.stalled_since.map(|since| words.fill(SILENT, words.ago(since)));
    let queued = (watch.state == WatchState::Queued).then(|| words.say(QUEUED).to_string());
    let asked = watch.question.as_ref().map(|question| question.text.clone());
    let under = [asked, silent, queued, watch.pull_request.as_ref().map(|pull| pulled(view, pull))];
    let who = Who { agent_id: Some(here.profile.id), thread_id: None };
    let drop = WatchParams { who, watch_thread_id: watch.thread_id, watched: false, machine: None };
    rows.row(Row {
        mark: Some(match state {
            State::Rests => Mark::Icon(mark, view.set.theme.muted),
            state => Mark::Sign(Sign::State(state)),
        }),
        title: watch.title.clone(),
        after: project.clone().unwrap_or_default(),
        under: under.into_iter().flatten().collect::<Vec<_>>().join(", "),
        end: words.ago(watch.last_activity_at),
        order: Some(Order::Show(Shown::Thread(watch.thread_id))),
        tools: vec![(icon::CLOSE, words.fill(DROP, &watch.title), Act::Does(Order::tell::<PutOnDesk>(drop)))],
        tip: [Some(watch.title.clone()), project, Some(words.say(origin).into())]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n"),
        quiet: is_done(watch),
        ..Row::default()
    });
    if let Some(asked) = view.store.request(watch.thread_id).and_then(|asked| asked.question()) {
        answers(rows, view, asked);
    }
}

/// What can be answered from here to a question of one choice. A card with an approval is answered where all of it is.
fn answers(rows: &mut Rows, view: &View, asked: &Question) {
    let is_card = asked.setting.is_some() || asked.agent_setting.is_some();
    for option in asked.options.iter().filter(|_| !asked.multiple && !is_card) {
        let answer = QuestionAnswer { option_ids: vec![option.id.clone()], text: None, value: None };
        let answer = AnswerParams { thread_id: asked.thread_id, question_id: asked.id, answer };
        rows.row(Row {
            mark: Some(Mark::Icon(icon::CHEVRON_RIGHT, view.set.theme.live)),
            title: option.label.clone(),
            order: Some(Order::tell::<Answer>(answer)),
            depth: 1,
            ..Row::default()
        });
    }
}

fn pulled(view: &View, pull: &api::mochis::WatchedPull) -> String {
    let state = match (pull.state, pull.checks) {
        (PullState::Draft, _) => Text(", draft", ", brouillon"),
        (PullState::Merged, _) => Text(", merged", ", fusionnée"),
        (PullState::Closed, _) => Text(", closed", ", fermée"),
        (PullState::Open, None) => Text("", ""),
        (PullState::Open, Some(Checks::Pending)) => Text(", checks running", ", vérifications en cours"),
        (PullState::Open, Some(Checks::Passing)) => Text(", checks pass", ", vérifications OK"),
        (PullState::Open, Some(Checks::Failing)) => Text(", checks failing", ", vérifications en échec"),
    };
    format!("PR #{}{}", pull.number, view.set.words.say(state))
}
