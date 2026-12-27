//! One step of a workflow at length: what it waits for, how each of its executions stands, what it was asked and what it
//! gave.

use super::{
    list,
    run::{CONTINUE, control},
    said::{self, Worked},
};
use crate::{
    app::{Order, Shown, View},
    order::State,
    panel::{
        Wish,
        graph::{HELD, PER_ITEM, Plan, runs_on},
        page::{Mark, Page, Row, Rows},
    },
    sheet::{Sheet, Sign},
    texts::{OPEN_CONVERSATION, OUTPUT, RESULT, RETRY, TASK, Text},
    theme::icon,
    words::Words,
};
use api::{
    ThreadId, Time,
    team::Profile,
    workflows::{Action, Instance, Node, Repeat, Run, RunStatus, Step, StepStatus},
};
use egui::Ui;
use std::collections::HashSet;

const SKIP: Text = Text("Skip", "Sauter");
const AFTER: Text = Text("After {}", "Après {}");
const CHECKPOINT: Text = Text(
    "Checkpoint: the steps after it wait until the run continues",
    "Point d'arrêt\u{a0}: les étapes suivantes attendent que le workflow continue",
);
const ONLY_IF: Text = Text("Only if {}", "Seulement si {}");
const REPEATS: Text = Text(
    "Repeats from {step} until {condition}, {max} rounds at most",
    "Reprend depuis {step} jusqu'à {condition}, {max} tours au plus",
);
const IN_LOOP: Text = Text("Runs again in the loop of {}", "Repasse dans la boucle de {}");
const ROUND: Text = Text("Round {} of {max}", "Tour {} sur {max}");
const EXECUTIONS: Text = Text("Executions", "Exécutions");
const NOT_YET: Text = Text("Not started yet.", "Pas encore démarrée.");
const LEFT_OUT: Text = Text("Skipped: its condition did not hold.", "Sautée\u{a0}: sa condition n'était pas remplie.");

pub struct Details {
    pub id: String,
    page: Page,
    /// The execution that a person opened or closed.
    picked: Option<String>,
    /// What was open at first, once.
    known: HashSet<String>,
    flips: u64,
}

/// One time that a step ran, by a name that no other round has.
struct Execution<'a> {
    id: String,
    one: &'a Instance,
    round: u32,
}

/// What the rows are made from.
struct Of<'a> {
    run: &'a Run,
    node: &'a Node,
    step: Option<&'a Step>,
    profiles: &'a [Profile],
    thread: ThreadId,
    /// The loop it is in, by its last step, and how often that goes round at most.
    around: Option<(&'a Node, Option<&'a Repeat>)>,
}

impl Details {
    pub fn new(id: String) -> Self {
        Self { id, page: Page::default(), picked: None, known: HashSet::new(), flips: 0 }
    }

    pub fn flip(&mut self, key: &str) {
        self.flips += 1;
        match key.strip_prefix("one ") {
            // Pressed again, it closes, and none is open.
            Some(id) => self.picked = Some(if self.picked.as_deref() == Some(id) { String::new() } else { id.into() }),
            None => self.page.flip(key),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (run, revision, profiles): (&Run, u64, &[Profile]),
        (thread, plan, notices): (ThreadId, &Plan, &Sheet),
        orders: &mut Vec<Order>,
    ) {
        let Some(at) = run.nodes.iter().position(|node| node.id == self.id) else { return };
        let node = &run.nodes[at];
        let planned = |node: &Node| run.plan.steps.iter().find(|step| step.id == node.id);
        let around = plan.loop_of(at).map(|around| {
            let last = &run.nodes[around.to];
            (last, planned(last).and_then(|step| step.repeat.as_ref()))
        });
        let of = Of { run, node, step: planned(node), profiles, thread, around };
        let executions = executions(node, around.is_some());
        // The first one that is at work or failed is open, or the first one.
        let ran = |one: &&Execution| matches!(one.one.status, StepStatus::Running | StepStatus::Failed);
        let first = executions.iter().find(ran).or(executions.first()).map(|one| one.id.clone());
        let picked = self.picked.get_or_insert_with(|| first.unwrap_or_default()).clone();
        for key in executions.iter().map(|one| &*one.id).chain([""]) {
            if self.known.insert(key.into()) {
                ["task", "gave"].iter().for_each(|part| self.page.open(&format!("{part} {key}")));
            }
        }
        self.page.walk(ui, orders);
        let revision = revision.wrapping_mul(1 << 20).wrapping_add(self.flips);
        self.page.show(ui, view, revision, orders, |rows| {
            if notices.size.y > 0.0 {
                rows.sheet(notices.clone());
            }
            of.head(rows, view);
            of.facts(rows, view);
            match &*executions {
                [] => of.unstarted(rows, view),
                [one] => of.content(rows, view, one),
                many => {
                    if rows.section(view.set.words.say(EXECUTIONS), many.len()) {
                        for one in many {
                            let is_open = one.id == picked;
                            of.execution(rows, view, one, is_open);
                            if is_open {
                                of.content(rows, view, one);
                            }
                        }
                    }
                }
            }
        });
    }
}

/// Those of this round, and in a loop those of the round before, whose answers can still be read.
fn executions<'a>(node: &'a Node, is_in_loop: bool) -> Vec<Execution<'a>> {
    let round = node.round.unwrap_or(1);
    let one = |round: u32| move |one: &'a Instance| Execution { id: format!("{round}:{}", one.key), one, round };
    let before = node.previous.iter().flatten().filter(|_| is_in_loop);
    node.instances.iter().map(one(round)).chain(before.map(one(round.saturating_sub(1)))).collect()
}

fn mark(view: &View, status: StepStatus) -> Mark {
    let theme = view.set.theme;
    match status {
        StepStatus::Waiting => Mark::Icon(icon::CIRCLE_DASHED, theme.faint),
        StepStatus::Running => Mark::Sign(Sign::State(State::Works)),
        StepStatus::Done => Mark::Icon(icon::CHECK, theme.success),
        StepStatus::Failed => Mark::Sign(Sign::State(State::Failed)),
        StepStatus::Skipped => Mark::Icon(icon::BAN, theme.faint),
        StepStatus::Stopped => Mark::Sign(Sign::State(State::Stopped)),
    }
}

impl Of<'_> {
    /// Its name, on what it runs, and what a person does to it.
    fn head(&self, rows: &mut Rows, view: &View) {
        let (words, node, run) = (view.set.words, self.node, self.run);
        let does = |mark, name: Text, action| {
            let order = control(self.thread, run, action, Some(&node.id));
            Row {
                mark: Some(Mark::Icon(mark, view.set.theme.foreground)),
                title: words.say(name).into(),
                order: Some(order),
                ..Row::default()
            }
        };
        let is_held = said::is_held(run, node);
        let ran = node.instances.iter().chain(node.previous.iter().flatten());
        let time = said::worked(ran, Time::now());
        let sum = node.usage.as_ref().map(api::turns::Usage::tokens);
        let has_run = !node.instances.is_empty() || sum.is_some();
        let tokens = has_run.then(|| said::tokens(words, node.instances.iter(), sum, node.usage_partial == Some(true)));
        let on = Some(runs_on(view, self.profiles, node, self.step, None)).filter(|on| !on.is_empty());
        let stands = words.say(if is_held { HELD } else { said::status(node.status) });
        rows.row(Row {
            mark: Some(mark(view, node.status)),
            title: said::title(node),
            under: [Some(stands.to_string()), on, tokens].into_iter().flatten().collect::<Vec<_>>().join(", "),
            end: if let Worked::For(from, to) = time { list::span(words, from, to) } else { String::new() },
            since: if let Worked::Since(since) = time { Some(since) } else { None },
            tip: node.id.clone(),
            ..Row::default()
        });
        if is_held {
            rows.row(does(icon::PLAY, CONTINUE, Action::Continue));
        }
        if self.can_skip() {
            rows.row(does(icon::TO_END, SKIP, Action::Skip));
        }
        if run.status != RunStatus::Done && said::is_broken(node) {
            rows.row(does(icon::AGAIN, RETRY, Action::Retry));
        }
    }

    /// A step that did not start, that is in no loop, and whose run goes on.
    fn can_skip(&self) -> bool {
        let is_free = self.node.status == StepStatus::Waiting && self.node.instances.is_empty();
        list::is_live(self.run) && is_free && self.around.is_none()
    }

    fn round(&self, words: &Words, round: u32) -> Option<String> {
        let most = self.around?.1.map_or(0, |repeat| repeat.max);
        Some(words.fill(ROUND, round).replace("{max}", &most.to_string()))
    }

    /// What the plan says of it, then why it did not end well.
    fn facts(&self, rows: &mut Rows, view: &View) {
        let (words, node, run) = (view.set.words, self.node, self.run);
        let title = |id: &String| run.nodes.iter().find(|node| node.id == *id).map_or_else(|| id.clone(), said::title);
        let mut facts = Vec::new();
        if !node.after.is_empty() {
            facts.push(words.fill(AFTER, node.after.iter().map(title).collect::<Vec<_>>().join(", ")));
        }
        if let Some(step) = self.step {
            facts.extend(step.for_each.as_ref().map(|path| words.fill(PER_ITEM, path)));
            facts.extend(step.checkpoint.then(|| words.say(CHECKPOINT).to_string()));
            facts.extend(step.when.as_ref().map(|when| words.fill(ONLY_IF, said::condition(words, when))));
        }
        if let Some((last, repeat)) = self.around {
            facts.push(match repeat.filter(|_| last.id == node.id) {
                Some(repeat) => words
                    .say(REPEATS)
                    .replace("{step}", &title(&repeat.from))
                    .replace("{max}", &repeat.max.to_string())
                    .replace("{condition}", &said::condition(words, &repeat.until)),
                None => words.fill(IN_LOOP, said::title(last)),
            });
            facts.extend(node.round.filter(|round| *round > 1).and_then(|round| self.round(words, round)));
        }
        if !facts.is_empty() {
            rows.none(&facts.join("\n"));
        }
        let is_said = node.status == StepStatus::Skipped || (node.status == StepStatus::Stopped && !self.has_run());
        if let Some(error) = node.error.as_ref().filter(|_| !is_said) {
            rows.words(&said::step_error(words, run, node, error), view.set.theme.danger);
        }
    }

    fn has_run(&self) -> bool {
        self.node.instances.iter().any(|one| one.started_at.is_some())
    }

    fn execution(&self, rows: &mut Rows, view: &View, of: &Execution, is_open: bool) {
        let (words, one) = (view.set.words, of.one);
        let key = format!("one {}", of.id);
        let name = if one.label.is_empty() { &one.key } else { &one.label };
        let round = self.round(words, of.round);
        let on = Some(runs_on(view, self.profiles, self.node, self.step, Some(one))).filter(|on| !on.is_empty());
        let tokens = one.started_at.map(|_| said::tokens(words, std::iter::once(one), None, false));
        let time = said::worked(std::iter::once(one), Time::now());
        rows.row(Row {
            key: key.clone(),
            heads: Some(is_open),
            mark: Some(mark(view, one.status)),
            title: name.clone(),
            under: [round, on, tokens].into_iter().flatten().collect::<Vec<_>>().join(", "),
            end: if let Worked::For(from, to) = time { list::span(words, from, to) } else { String::new() },
            since: if let Worked::Since(since) = time { Some(since) } else { None },
            order: Some(Order::Panel(Wish::Flip(key))),
            ..Row::default()
        });
    }

    fn unstarted(&self, rows: &mut Rows, view: &View) {
        let words = view.set.words;
        if self.node.status == StepStatus::Skipped {
            let asked = self.node.error.as_deref().filter(|error| *error == said::ON_REQUEST);
            let why = asked.map(|error| said::step_error(words, self.run, self.node, error));
            return rows.none(why.as_deref().unwrap_or_else(|| words.say(LEFT_OUT)));
        }
        rows.none(words.say(NOT_YET));
        if let Some(step) = self.step.filter(|step| !step.task.is_empty()) {
            rows.quote("task ", words.say(TASK), &step.task);
        }
    }

    /// What it was asked, what it gave, and the way to its conversation.
    fn content(&self, rows: &mut Rows, view: &View, of: &Execution) {
        let (words, one) = (view.set.words, of.one);
        let never = self.node.status == StepStatus::Stopped && one.started_at.is_none();
        if self.node.status == StepStatus::Skipped || never {
            return self.unstarted(rows, view);
        }
        if let Some(error) = one.error.as_ref().filter(|error| self.node.error.as_ref() != Some(error)) {
            rows.words(&said::step_error(words, self.run, self.node, error), view.set.theme.danger);
        }
        let task = one.task.as_ref().or_else(|| Some(&self.step?.task)).filter(|task| !task.is_empty());
        if let Some(task) = task {
            rows.caption(words.say(TASK));
            rows.quote(&format!("task {}", of.id), words.say(TASK), task);
        }
        let key = format!("gave {}", of.id);
        if let Some(output) = one.output.as_ref().filter(|output| !output.is_null()) {
            rows.caption(words.say(OUTPUT));
            let whole = output.as_str().map_or_else(|| fenced(output), Into::into);
            rows.quote(&key, words.say(OUTPUT), &whole);
        } else if let Some(result) = one.result.as_ref().filter(|result| !result.is_empty()) {
            rows.caption(words.say(RESULT));
            rows.quote(&key, words.say(RESULT), result);
        }
        match one.thread_id {
            Some(thread) => rows.row(Row {
                key: format!("conversation {}", of.id),
                mark: Some(Mark::Icon(icon::ARROW_RIGHT, view.set.theme.muted)),
                title: words.say(OPEN_CONVERSATION).into(),
                order: Some(Order::Show(Shown::Thread(thread))),
                ..Row::default()
            }),
            None if one.started_at.is_none() => rows.none(words.say(NOT_YET)),
            None => {}
        }
    }
}

/// A value as a code, which nothing in it ends.
fn fenced(value: &serde_json::Value) -> String {
    let said = serde_json::to_string_pretty(value).unwrap_or_default();
    let longest = said.split(|letter| letter != '`').map(str::len).max().unwrap_or_default();
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}json\n{said}\n{fence}")
}
