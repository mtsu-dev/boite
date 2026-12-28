//! The subagents of the conversation on screen: who they are, how each of them is, and what they did since the turn that
//! gave them work.

use crate::{
    app::Order,
    ask::Ask,
    desk::sure::Sure,
    link::Link,
    order::{self, Awaited},
    store::{Conversation, News, revision},
    texts::Text,
    words::Words,
};
use api::{
    ThreadId, Time, TurnId,
    steps::{self, Stepped},
    team::{Child, MemberParams, Native, Need, StopTeam},
    threads::{BackgroundWait, Interruption, Phase, Thread},
    turns::{Stop, StopParams, Turn, TurnStatus},
    workflows::{Action, Control, ControlParams, Run},
};
use std::{collections::HashMap, mem};

pub const STOP_ONE: Text = Text("Stop \"{}\"?", "Arrêter «\u{a0}{}\u{a0}»\u{a0}?");
const STOP_MANY: Text = Text("Stop {} subagents?", "Arrêter {} sous-agents\u{a0}?");
const STOP_TEAM: Text = Text("Stop the subagents?", "Arrêter les sous-agents\u{a0}?");
const STOP_BOTH: Text = Text("Stop the agent and its subagent?", "Arrêter l'agent et son sous-agent\u{a0}?");
const STOP_ALL: Text = Text("Stop the agent and its {} subagents?", "Arrêter l'agent et ses {} sous-agents\u{a0}?");
const STOP_AND: Text = Text("Stop the agent and {}?", "Arrêter l'agent et {}\u{a0}?");
const ENDS_RUN: Text = Text("The steps left of {} do not run.", "Les étapes restantes de {} ne seront pas exécutées.");
const LOSES_ONE: Text = Text(
    "What it is doing now is lost. Its conversation, what it already answered and the files it changed stay: you can write to it again.",
    "Ce qu'il est en train de faire est perdu. Sa conversation, ce qu'il a déjà répondu et les fichiers qu'il a modifiés restent\u{a0}: vous pourrez lui réécrire.",
);
const LOSES_MANY: Text = Text(
    "What they are doing now is lost. Their conversations, what they already answered and the files they changed stay.",
    "Ce qu'ils sont en train de faire est perdu. Leurs conversations, ce qu'ils ont déjà répondu et les fichiers qu'ils ont modifiés restent.",
);
const THEN_PAUSED: Text = Text(
    "This conversation starts no other subagent until you resume them.",
    "Cette conversation ne lance plus de sous-agents tant que vous ne les reprenez pas.",
);

/// Why the work of a subagent ended without waking it.
pub const fn why(reason: Interruption) -> Text {
    match reason {
        Interruption::Error => Text("the task failed", "la tâche a échoué"),
        Interruption::Cancelled => Text("the task was cancelled", "la tâche a été annulée"),
        Interruption::NoLongerReported => Text("its process ended", "son processus s'est arrêté"),
        Interruption::SessionEnded => Text("the agent was stopped", "l'agent a été arrêté"),
        Interruption::CoreRestarted => Text("Boite or the PC restarted", "Boite ou le PC a redémarré"),
    }
}

/// The same with what it had left running.
pub fn cut_short(words: &Words, what: &str, reason: Interruption) -> String {
    let said =
        Text("{what} ended without reporting back: {}", "{what} s'est terminé sans rendre de résultat\u{a0}: {}");
    words.fill(said, words.say(why(reason))).replace("{what}", what)
}

/// Asks before it stops those of a team at work, by their ids and names. The `whole` of it is paused too, which holds
/// its workflows: there may be nobody else.
pub fn stop(words: &Words, thread_id: ThreadId, busy: &[(ThreadId, &str)], whole: bool) -> Order {
    let title = match busy {
        [] => words.say(STOP_TEAM).into(),
        [(_, name)] => words.fill(STOP_ONE, name),
        _ => words.fill(STOP_MANY, busy.len()),
    };
    sure(words, title, busy, (whole, ""), stopping(thread_id, busy, whole))
}

/// The same with the turn of the agent that waits for them, and the workflows it runs.
pub fn stop_all(
    words: &Words,
    thread_id: ThreadId,
    busy: &[(ThreadId, &str)],
    whole: bool,
    turn: Option<&Turn>,
    runs: &[&Run],
) -> Order {
    let names = runs.iter().map(|run| &*run.name).collect::<Vec<_>>().join(", ");
    let title = match (turn, busy) {
        (Some(_), []) => words.fill(STOP_AND, &names),
        (Some(_), [_]) => words.say(STOP_BOTH).into(),
        (Some(_), _) => words.fill(STOP_ALL, busy.len()),
        (None, []) => words.fill(STOP_ONE, &names),
        (None, [(_, name)]) => words.fill(STOP_ONE, name),
        (None, _) => words.fill(STOP_MANY, busy.len()),
    };
    let whole = whole && !busy.is_empty();
    let turn = turn.map(|turn| StopParams { thread_id: turn.thread_id, expected_turn_id: Some(turn.id) });
    let stops = |run: &&Run| ControlParams {
        thread_id: run.root_thread_id,
        run_id: run.id.to_string(),
        action: Action::Stop,
        step_id: None,
    };
    let ended: Vec<_> = runs.iter().map(stops).collect();
    let team = stopping(thread_id, busy, whole);
    sure(words, title, busy, (whole, &names), move |link| {
        if let Some(turn) = turn {
            link.ask::<Stop>(turn, |_| News::Done);
        }
        for run in &ended {
            link.ask::<Control>(run.clone(), |_| News::Done);
        }
        team(link);
    })
}

fn stopping(thread_id: ThreadId, busy: &[(ThreadId, &str)], whole: bool) -> impl Fn(&Link) + Send + Sync + use<> {
    let agents: Vec<_> = if whole { vec![None] } else { busy.iter().map(|(id, _)| Some(*id)).collect() };
    move |link| {
        for &agent_id in &agents {
            link.ask::<StopTeam>(MemberParams { thread_id, agent_id }, |_| News::Done);
        }
    }
}

fn sure(
    words: &Words,
    title: String,
    busy: &[(ThreadId, &str)],
    (whole, runs): (bool, &str),
    does: impl Fn(&Link) + Send + Sync + 'static,
) -> Order {
    let loses = match busy.len() {
        0 => None,
        1 => Some(LOSES_ONE),
        _ => Some(LOSES_MANY),
    };
    let ends = (!runs.is_empty()).then(|| words.fill(ENDS_RUN, runs));
    let paused = whole.then(|| words.say(THEN_PAUSED).into());
    let body = loses.map(|loses| words.say(loses).into()).into_iter().chain(ends).chain(paused);
    let body = body.collect::<Vec<String>>().join("\n\n");
    Order::Sure(Box::new(Sure::stop(title, body, Order::Ask(Ask::by("stop subagents", does)))))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Works,
    Waits,
    Failed,
    Stopped,
    Done,
}

/// What one that is at work does right now.
#[derive(Clone, Debug, PartialEq)]
pub enum Doing {
    /// It has not begun.
    Queued,
    At(Phase),
    /// A tool, by its name.
    Uses(String),
    /// Its turn is over: something that it left running wakes it.
    Awaits(Awaited),
}

#[derive(PartialEq)]
pub struct Member {
    pub thread: ThreadId,
    pub name: String,
    /// What it was asked, in a line.
    pub task: String,
    pub state: State,
    pub doing: Option<Doing>,
    /// What it asks a person, or why it failed.
    pub said: String,
    /// What it had left running, which ended without waking it.
    pub cut: Option<(String, Interruption)>,
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Another machine of the group has it.
    pub machine: Option<String>,
    /// The conversation gave it its work: a step of a workflow has its place in the workflow.
    pub is_own: bool,
    pub created: Time,
    /// From when to when its last turn went.
    pub from: Option<Time>,
    pub to: Option<Time>,
    pub turns: Vec<steps::Work>,
}

impl Member {
    /// Whether it has not ended, on a person or not: every count of the window is of those.
    pub fn goes_on(&self) -> bool {
        matches!(self.state, State::Works | State::Waits)
    }
}

impl Member {
    /// One that the agent of this conversation runs by itself: it has no conversation of its own.
    pub fn native(thread: ThreadId, provider: &str, native: &Native) -> Self {
        let told = &native.told;
        let name = told.name.as_ref().or(told.task.as_ref()).unwrap_or(&told.id);
        Self {
            thread,
            name: name.lines().next().unwrap_or_default().into(),
            task: told.task.clone().unwrap_or_default(),
            state: State::Works,
            doing: None,
            said: String::new(),
            cut: None,
            provider: provider.into(),
            model: told.model.clone(),
            effort: native.effort.clone(),
            machine: None,
            is_own: false,
            created: native.started_at,
            from: Some(native.started_at),
            to: None,
            turns: Vec::new(),
        }
    }
}

pub struct Team {
    /// The turn that gave them work, and when it began: everything is on its clock.
    pub turn: TurnId,
    pub from: Time,
    pub members: Vec<Member>,
    /// Another number at each change, and at each one that is more than another step of their work.
    pub revision: u64,
    pub looks: u64,
    /// What each did is known: those who did nothing are left out.
    is_read: bool,
}

impl Team {
    /// All that work for a conversation. The list of conversations hears of each of them at once, the steps of its
    /// workflows with them, and is what its row counts. The core `told` the rest: what it asked of each, what came of
    /// it, and those that are on another machine.
    pub fn of<'a>(open: &Conversation, known: impl Iterator<Item = &'a Thread>, before: Option<Self>) -> Option<Self> {
        let own = |thread: &&Thread| thread.parent_thread_id == Some(open.thread);
        let told = |id: ThreadId| open.told.iter().find(|(thread, _)| thread.id == id).map(|(_, child)| child);
        let mut members: Vec<_> = known.filter(own).map(|thread| member(thread, told(thread.id))).collect();
        // The team of a subagent is the one it is in.
        let far = open.told.iter().filter(|(thread, _)| own(&thread));
        let far = far.filter(|(thread, _)| members.iter().all(|known| known.thread != thread.id));
        let far: Vec<_> = far.map(|(thread, child)| member(thread, Some(child))).collect();
        members.extend(far);
        members.sort_by_key(|member| member.created.0);
        let last = members.last()?.created;
        let began = open.turns.iter().filter_map(|turn| Some((turn.id, turn.started_at?)));
        let began = began.filter(|(_, at)| at.0 <= last.0).max_by_key(|(_, at)| at.0);
        // The turn that gave them work may be on a page that nobody read yet.
        let (turn, from) = began.or_else(|| Some((open.turns.first()?.id, last)))?;
        let Some(mut before) = before else {
            return Some(Self { turn, from, members, revision: revision(), looks: revision(), is_read: false });
        };
        let of = before.members.iter_mut().map(|known| (known.thread, mem::take(&mut known.turns)));
        let mut turns: HashMap<_, _> = of.collect();
        if before.is_read {
            let did = |id: &ThreadId| turns.get(id).is_some_and(|turns| !turns.is_empty());
            members.retain(|member| did(&member.thread) || member.goes_on());
        }
        let is_same = before.turn == turn && before.members == members;
        for member in &mut members {
            member.turns = turns.remove(&member.thread).unwrap_or_default();
        }
        let (revision, looks) = if is_same { (before.revision, before.looks) } else { (revision(), revision()) };
        Some(Self { turn, from, members, revision, looks, is_read: before.is_read })
    }

    /// Keeps what they did, and only those who did something since then.
    pub fn read(&mut self, works: Vec<steps::Work>) {
        self.members.iter_mut().for_each(|member| member.turns.clear());
        for work in works {
            let member = self.members.iter_mut().find(|member| member.thread == work.thread_id);
            member.into_iter().for_each(|member| member.turns.push(work.clone()));
        }
        self.members.retain(|member| !member.turns.is_empty() || member.goes_on());
        (self.is_read, self.revision, self.looks) = (true, revision(), revision());
    }

    /// One more thing that one of them did.
    pub fn step(&mut self, Stepped { thread_id, turn_id, step }: Stepped) {
        let Some(member) = self.members.iter_mut().find(|member| member.thread == thread_id) else {
            return;
        };
        self.revision = revision();
        let id = |step: &steps::Step| (step.message_id, step.part_index);
        match member.turns.iter_mut().find(|turn| turn.turn_id == turn_id) {
            Some(turn) => match turn.steps.iter_mut().find(|known| id(known) == id(&step)) {
                Some(known) => *known = step,
                None => turn.steps.push(step),
            },
            None => member.turns.push(steps::Work {
                thread_id,
                turn_id,
                status: TurnStatus::Running,
                started_at: Some(step.started_at),
                finished_at: None,
                steps: vec![step],
            }),
        }
    }

    pub fn count(&self, state: State) -> usize {
        self.members.iter().filter(|member| member.state == state).count()
    }
}

/// How one stands is what its row says. What only the core tells of it comes a moment later.
fn member(thread: &Thread, child: Option<&Child>) -> Member {
    let last = child.and_then(|child| child.last_turn.as_ref());
    let machine = child.and_then(|child| child.machine.as_ref()).map(|machine| machine.name.clone());
    let need = child.and_then(|child| child.needs_input.first()).map(|need| match need {
        Need::Question { text, .. } => text.clone(),
        Need::Permission { tool_name, description, .. } => description.as_ref().unwrap_or(tool_name).clone(),
    });
    let ended = || match last.map(|turn| turn.status) {
        Some(TurnStatus::Error) => State::Failed,
        Some(TurnStatus::Stopped) => State::Stopped,
        Some(TurnStatus::Queued | TurnStatus::Running | TurnStatus::Done) | None => State::Done,
    };
    // The same as its row in the list, for both to count the same ones.
    let order::Row { state: stands, since, .. } = order::Row::of(thread, &[]);
    let state = match stands {
        _ if thread.archived => ended(),
        order::State::Waits => State::Waits,
        // Only its own machine knows of the question.
        _ if machine.is_some() && need.is_some() => State::Waits,
        busy if busy.is_busy() => State::Works,
        order::State::Failed => State::Failed,
        order::State::Stopped => State::Stopped,
        _ => ended(),
    };
    let doing = match stands {
        _ if state != State::Works => None,
        order::State::Awaits(what) => Some(Doing::Awaits(what)),
        order::State::Queued => Some(Doing::Queued),
        _ => thread.progress.as_ref().map(|progress| match (progress.phase, &progress.detail) {
            (Phase::Tool, Some(tool)) => Doing::Uses(tool.clone()),
            (phase, _) => Doing::At(phase),
        }),
    };
    let cut = match &thread.background_wait {
        Some(BackgroundWait::Interrupted { r#for, reason, at }) if state == State::Stopped => {
            Some((r#for.clone(), *reason, *at))
        }
        _ => None,
    };
    let said = match state {
        State::Waits => need,
        State::Failed => last.and_then(|turn| turn.error.clone()),
        _ => child.and_then(|child| child.result.clone()),
    };
    let line = |text: &str| text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim().to_owned();
    let runs = last.map(|turn| &turn.execution);
    let goes_on = matches!(state, State::Works | State::Waits);
    let from = last.and_then(|turn| turn.started_at).or(since);
    Member {
        thread: thread.id,
        name: thread.title.clone(),
        task: child.map(|child| line(&child.task)).unwrap_or_default(),
        state,
        doing,
        said: said.as_deref().map(line).unwrap_or_default(),
        provider: runs.map_or(&thread.provider_id, |runs| &runs.provider_id).clone(),
        model: runs.map_or(&thread.model, |runs| &runs.model).clone(),
        effort: runs.map_or(&thread.effort, |runs| &runs.effort).clone(),
        machine,
        is_own: child.is_some(),
        created: thread.created_at,
        from: from.or(goes_on.then_some(thread.created_at)),
        to: cut.as_ref().map(|(.., at)| *at).or(last.and_then(|turn| turn.finished_at)).filter(|_| !goes_on),
        cut: cut.map(|(what, why, _)| (what, why)),
        turns: Vec::new(),
    }
}

#[cfg(test)]
impl Member {
    /// One that is at work.
    pub fn named(thread: ThreadId, name: &str) -> Self {
        Self {
            thread,
            name: name.into(),
            task: String::new(),
            state: State::Works,
            doing: None,
            said: String::new(),
            cut: None,
            provider: "echo".into(),
            model: None,
            effort: None,
            machine: None,
            is_own: true,
            created: Time(0),
            from: None,
            to: None,
            turns: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{MessageId, steps::Kind};

    #[test]
    fn a_step_goes_to_the_agent_that_did_it() {
        let (one, other, turn) = (ThreadId::new(), ThreadId::new(), TurnId::new());
        let members = vec![Member::named(one, "One"), Member::named(other, "Other")];
        let mut team = Team { turn, from: Time(0), members, revision: 0, looks: 0, is_read: false };
        let step = steps::Step {
            message_id: MessageId::new(),
            part_index: 0,
            kind: Kind::Run,
            started_at: Time(5000),
            finished_at: None,
            lines: 0,
            failed: false,
        };
        let told = Stepped { thread_id: one, turn_id: TurnId::new(), step };
        team.step(told);
        // The same one, over.
        team.step(Stepped { step: steps::Step { finished_at: Some(Time(9000)), ..step }, ..told });
        team.step(Stepped { thread_id: ThreadId::new(), ..told });
        let turns: Vec<_> = team.members.iter().map(|member| member.turns.len()).collect();
        assert_eq!(turns, [1, 0]);
        assert_eq!(team.members[0].turns[0].steps, [steps::Step { finished_at: Some(Time(9000)), ..step }]);
        assert_eq!((team.members[0].turns[0].started_at, team.count(State::Works)), (Some(Time(5000)), 2));
    }
}
