//! The subagents of a conversation and the workflows it runs: how each stands, what it gave, and a way to stop it.

use super::{
    Asks, Pane,
    page::{Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, Shown, View},
    order::{self, State},
    row,
    sheet::{Act, Sign},
    texts::{AT_WORK, NO_LONGER, PAUSE, RESUME, RETRY, STOP, Text},
    theme::icon,
};
use api::{
    ThreadId, Time,
    team::{self, Child, MemberParams, Need, ReadResult, ResultParams, StopTeam},
    threads::{Thread, ThreadParams},
    turns::Turn,
    workflows::{self, Action, Control, ControlParams, List, Run, RunStatus, StepStatus},
};
use client::Told;
use egui::Ui;
use std::collections::HashMap;

const ANSWER_IN: Text = Text("Open {} to answer", "Ouvrir {} pour répondre");
const NO_SUBAGENTS: Text = Text(
    "No subagents yet. The agent can hand part of a task to subagents, or run a workflow.",
    "Aucun sous-agent pour l'instant. L'agent peut confier une partie de la tâche à des sous-agents ou lancer un workflow.",
);
const STOP_ALL: Text = Text("Stop all the subagents", "Arrêter tous les sous-agents");
const RESULT: Text = Text("Result", "Résultat");
const FAILING: Text = Text("Failing", "En échec");

#[derive(Default)]
pub struct Agents {
    page: Page,
    revision: u64,
    root: Option<ThreadId>,
    children: Option<Vec<(Thread, Child)>>,
    runs: Vec<Run>,
    /// All of a result that was opened, by the turn that gave it.
    whole: HashMap<String, String>,
    problem: Option<String>,
}

impl Agents {
    fn runs(asks: &Asks) {
        asks.ask::<Self, List>(ThreadParams { thread_id: asks.thread }, |pane, runs, _| {
            pane.runs = runs.unwrap_or_default();
            pane.revision += 1;
        });
    }

    /// Reads a result from there to its end.
    fn read(asks: &Asks, key: String, agent: ThreadId, turn: api::TurnId, offset: usize) {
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
}

impl Pane for Agents {
    fn ask(&mut self, asks: &Asks) {
        self.root = Some(asks.thread);
        asks.ask::<Self, team::Get>(ThreadParams { thread_id: asks.thread }, |pane, team, _| {
            match team {
                Ok(team) => {
                    let known = team.agents.into_iter().filter_map(|child| Some((child.thread.read().ok()?, child)));
                    pane.children = Some(known.collect());
                }
                Err(problem) => pane.problem = Some(problem),
            }
            pane.revision += 1;
        });
        Self::runs(asks);
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if told.read::<workflows::Changed>().is_ok_and(|changed| changed.thread_id == asks.thread) {
            Self::runs(asks);
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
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
        self.page.show(ui, view, self.revision, orders, |rows| {
            let (Some(children), Some(root)) = (&self.children, self.root) else {
                return rows.missing(self.problem.as_ref());
            };
            let words = view.set.words;
            if children.is_empty() && self.runs.is_empty() {
                return rows.none(words.say(NO_SUBAGENTS));
            }
            let known = children.iter().map(|(thread, child)| {
                let thread = view.store.thread(thread.id).unwrap_or(thread);
                (thread, child, order::Row::one(view.store, thread))
            });
            let (busy, over): (Vec<_>, Vec<_>) =
                known.partition(|(.., row)| row.state.is_busy() || row.state == State::Waits);
            let stop = |agent_id| Order::tell::<StopTeam>(MemberParams { thread_id: root, agent_id });
            if busy.len() > 1 {
                rows.row(Row {
                    mark: Some(Mark::Icon(icon::SQUARE, view.set.theme.muted)),
                    title: words.say(STOP_ALL).into(),
                    order: Some(stop(None)),
                    quiet: true,
                    ..Row::default()
                });
            }
            for (name, members) in [(words.say(AT_WORK), busy), (words.say(NO_LONGER), over)] {
                if !members.is_empty() && rows.section(name, members.len()) {
                    for (thread, child, row) in members {
                        member(rows, view, (thread, child, &row), &self.whole, stop(Some(thread.id)));
                    }
                }
            }
            self.runs.iter().rev().for_each(|run| workflow(rows, view, root, run));
        });
    }
}

/// How long a turn took and what it used.
fn took(view: &View, turn: &Turn) -> String {
    let words = view.set.words;
    let time = turn.started_at.zip(turn.finished_at).map(|(from, to)| span(view, from, to));
    let used = turn.usage.as_ref().map(|usage| words.short(usage.input_tokens + usage.output_tokens));
    [time, used].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn span(view: &View, from: Time, to: Time) -> String {
    view.set.words.lasted((to.0 - from.0) as f32 / 1000.0)
}

fn member(
    rows: &mut Rows,
    view: &View,
    (thread, child, row): (&Thread, &Child, &order::Row),
    whole: &HashMap<String, String>,
    stop: Order,
) {
    let (words, theme) = (view.set.words, view.set.theme);
    let need = child.needs_input.first().map(|need| match need {
        Need::Question { text, .. } => text.clone(),
        Need::Permission { tool_name, description, .. } => description.as_ref().unwrap_or(tool_name).clone(),
    });
    let runs = [Some(row::model(view.store, thread)), thread.effort.as_deref()];
    let stands = words.state(row.state).filter(|_| row.since.is_none()).map(str::to_string);
    let worked = child.last_turn.as_ref().map(|turn| took(view, turn)).filter(|took| !took.is_empty());
    let end = [stands, worked].into_iter().flatten().collect::<Vec<_>>().join(", ");
    rows.row(Row {
        mark: Some(Mark::Sign(Sign::Agent(thread.provider_id.clone(), view.store.agent(&thread.provider_id).into()))),
        title: thread.title.clone(),
        under: runs.into_iter().flatten().collect::<Vec<_>>().join(", "),
        end,
        ink: matches!(row.state, State::Failed | State::Waits).then(|| crate::state::color(theme, row.state)),
        state: Some(row.state),
        since: row.since,
        order: Some(Order::Show(Shown::Thread(thread.id))),
        tools: Vec::from_iter(
            row.state.is_busy().then(|| (icon::SQUARE, words.say(STOP).to_string(), Act::Does(stop))),
        ),
        tip: child.task.chars().take(600).collect(),
        ..Row::default()
    });
    if let Some(need) = need {
        rows.row(Row {
            mark: Some(Mark::Sign(Sign::State(State::Waits))),
            title: need,
            order: Some(Order::Show(Shown::Thread(thread.id))),
            tip: words.fill(ANSWER_IN, &thread.title),
            ..Row::default()
        });
    }
    let error = child.last_turn.as_ref().and_then(|turn| turn.error.as_ref()).filter(|_| row.state == State::Failed);
    if let Some(error) = error {
        rows.quote(&format!("why {}", thread.id), words.say(FAILING), &words.kept(error));
    } else if let (Some(result), Some(of)) = (&child.result, child.result_ref) {
        let key = of.turn_id.to_string();
        let all = whole.get(&key).filter(|all| !all.is_empty()).unwrap_or(result);
        rows.quote(&key, words.say(RESULT), all);
    }
}

/// A workflow, then each of its steps with the conversations that do it.
fn workflow(rows: &mut Rows, view: &View, thread_id: ThreadId, run: &Run) {
    let (words, theme) = (view.set.words, view.set.theme);
    if !rows.section(&run.name, 0) {
        return;
    }
    let done = run.nodes.iter().filter(|node| node.status == StepStatus::Done).count();
    let control = |mark, name: &str, action| {
        let params = ControlParams { thread_id, run_id: run.id.to_string(), action, step_id: None };
        (mark, name.to_string(), Act::Does(Order::tell::<Control>(params)))
    };
    let stop = || control(icon::SQUARE, words.say(STOP), Action::Stop);
    let (state, tools) = match run.status {
        RunStatus::Running => (State::Works, vec![control(icon::MOON, words.say(PAUSE), Action::Pause), stop()]),
        RunStatus::Paused => (State::Queued, vec![control(icon::PLAY, words.say(RESUME), Action::Resume), stop()]),
        RunStatus::Failed => (State::Failed, vec![control(icon::AGAIN, words.say(RETRY), Action::Retry)]),
        RunStatus::Stopped => (State::Stopped, vec![control(icon::PLAY, words.say(RESUME), Action::Resume)]),
        RunStatus::Done => (State::Rests, vec![]),
    };
    rows.row(Row {
        mark: Some(Mark::Icon(icon::CREW, theme.muted)),
        title: format!("{done}/{}", run.nodes.len()),
        end: run.finished_at.map(|to| span(view, run.created_at, to)).unwrap_or_default(),
        state: Some(state),
        since: (run.status == RunStatus::Running).then_some(run.created_at),
        tools,
        tip: run.error.as_ref().map(|why| view.set.words.kept(why)).unwrap_or_default(),
        ..Row::default()
    });
    for node in &run.nodes {
        let many = node.instances.len() > 1;
        step(
            rows,
            view,
            (&node.title, node.status, 0),
            (node.started_at, node.finished_at),
            match &*node.instances {
                [one] => one.thread_id,
                _ => None,
            },
        );
        for one in node.instances.iter().filter(|_| many) {
            step(rows, view, (&one.label, one.status, 1), (one.started_at, one.finished_at), one.thread_id);
        }
        if let Some(error) = node.error.as_ref().or_else(|| node.instances.iter().find_map(|one| one.error.as_ref())) {
            rows.quote(&format!("why {} {}", run.id, node.id), words.say(FAILING), &words.kept(error));
        }
    }
}

fn step(
    rows: &mut Rows,
    view: &View,
    (title, status, depth): (&str, StepStatus, usize),
    (from, to): (Option<Time>, Option<Time>),
    thread: Option<ThreadId>,
) {
    let theme = view.set.theme;
    let mark = match status {
        StepStatus::Waiting => Mark::Icon(icon::CIRCLE_DASHED, theme.faint),
        StepStatus::Running => Mark::Sign(Sign::State(State::Works)),
        StepStatus::Done => Mark::Icon(icon::CHECK, theme.success),
        StepStatus::Failed => Mark::Sign(Sign::State(State::Failed)),
        StepStatus::Skipped => Mark::Icon(icon::BAN, theme.faint),
        StepStatus::Stopped => Mark::Sign(Sign::State(State::Stopped)),
    };
    rows.row(Row {
        mark: Some(mark),
        title: title.into(),
        end: from.zip(to).map(|(from, to)| span(view, from, to)).unwrap_or_default(),
        since: from.filter(|_| status == StepStatus::Running),
        order: thread.map(|thread| Order::Show(Shown::Thread(thread))),
        quiet: matches!(status, StepStatus::Waiting | StepStatus::Skipped),
        depth,
        ..Row::default()
    });
}
