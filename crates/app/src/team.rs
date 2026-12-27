//! The subagents of the conversation on screen: who they are, how each of them is, and what they did since the turn that
//! gave them work.

use crate::{
    app::Order,
    ask::Ask,
    desk::sure::Sure,
    store::{Conversation, News},
    texts::Text,
    words::Words,
};
use api::{
    ThreadId, Time, TurnId,
    steps::{self, Stepped},
    team::{self, Child, MemberParams, Need, StopTeam},
    threads::{Thread, ThreadStatus},
    turns::TurnStatus,
};

pub const STOP_ONE: Text = Text("Stop \"{}\"?", "Arrêter «\u{a0}{}\u{a0}»\u{a0}?");
const STOP_MANY: Text = Text("Stop {} subagents?", "Arrêter {} sous-agents\u{a0}?");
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

/// Asks before it stops those of a team at work, by their ids and names. The `whole` of it is paused too.
pub fn stop(words: &Words, thread_id: ThreadId, busy: &[(ThreadId, &str)], whole: bool) -> Order {
    let title = match busy {
        [(_, name)] => words.fill(STOP_ONE, name),
        _ => words.fill(STOP_MANY, busy.len()),
    };
    let mut body = words.say(if busy.len() == 1 { LOSES_ONE } else { LOSES_MANY }).to_string();
    if whole {
        body = format!("{body}\n\n{}", words.say(THEN_PAUSED));
    }
    let agents: Vec<_> = if whole { vec![None] } else { busy.iter().map(|(id, _)| Some(*id)).collect() };
    let order = Order::Ask(Ask::by("stop subagents", move |link| {
        for &agent_id in &agents {
            link.ask::<StopTeam>(MemberParams { thread_id, agent_id }, |_| News::Done);
        }
    }));
    Order::Sure(Box::new(Sure::stop(title, body, order)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Works,
    Waits,
    Failed,
    Stopped,
    Done,
}

pub struct Member {
    pub thread: ThreadId,
    pub name: String,
    pub state: State,
    /// What it asks a person, or why it failed.
    pub said: String,
    pub provider: String,
    pub created: Time,
    /// From when to when its last turn went.
    pub from: Option<Time>,
    pub to: Option<Time>,
    pub turns: Vec<steps::Work>,
}

pub struct Team {
    /// The turn that gave them work, and when it began: everything is on its clock.
    pub turn: TurnId,
    pub from: Time,
    pub members: Vec<Member>,
    /// Another number at each change.
    pub revision: u64,
}

impl Team {
    /// Those of a conversation, with what is known of their work. `None` when none of them is of a turn that is shown.
    pub fn of(open: &Conversation, team: &team::Team, before: Option<Self>) -> Option<Self> {
        let mut children: Vec<_> =
            team.agents.iter().filter_map(|child| Some((child, child.thread.read().ok()?))).collect();
        // The team of a subagent is the one it is in.
        children.retain(|(_, thread): &(&Child, Thread)| thread.parent_thread_id == Some(open.thread));
        let last = children.iter().map(|(_, thread)| thread.created_at.0).max()?;
        let began = open.turns.iter().filter_map(|turn| Some((turn.id, turn.started_at?)));
        let (turn, from) = began.filter(|(_, at)| at.0 <= last).max_by_key(|(_, at)| at.0)?;
        let (mut known, revision) = before.map_or((Vec::new(), 0), |before| (before.members, before.revision + 1));
        let member = |(child, thread): &(&Child, Thread)| {
            let known = known.iter_mut().find(|known| known.thread == thread.id);
            Member {
                turns: known.map(|known| std::mem::take(&mut known.turns)).unwrap_or_default(),
                ..member(child, thread)
            }
        };
        Some(Self { turn, from, members: children.iter().map(member).collect(), revision })
    }

    /// Keeps what they did, and only those who did something since then.
    pub fn read(&mut self, works: Vec<steps::Work>) {
        self.members.iter_mut().for_each(|member| member.turns.clear());
        for work in works {
            let member = self.members.iter_mut().find(|member| member.thread == work.thread_id);
            member.into_iter().for_each(|member| member.turns.push(work.clone()));
        }
        self.members.retain(|member| !member.turns.is_empty() || member.state == State::Works);
        self.revision += 1;
    }

    /// One more thing that one of them did.
    pub fn step(&mut self, Stepped { thread_id, turn_id, step }: Stepped) {
        let Some(member) = self.members.iter_mut().find(|member| member.thread == thread_id) else {
            return;
        };
        self.revision += 1;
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

fn member(child: &Child, thread: &Thread) -> Member {
    let need = child.needs_input.first().map(|need| match need {
        Need::Question { text, .. } => text.clone(),
        Need::Permission { tool_name, description, .. } => description.as_ref().unwrap_or(tool_name).clone(),
    });
    let failed = child.last_turn.as_ref().filter(|turn| turn.status == TurnStatus::Error);
    let state = match thread.status {
        _ if need.is_some() => State::Waits,
        ThreadStatus::Waiting => State::Waits,
        ThreadStatus::Running | ThreadStatus::Queued => State::Works,
        ThreadStatus::Error => State::Failed,
        ThreadStatus::Idle => match child.last_turn.as_ref().map(|turn| turn.status) {
            Some(TurnStatus::Error) => State::Failed,
            Some(TurnStatus::Stopped) => State::Stopped,
            Some(TurnStatus::Queued | TurnStatus::Running | TurnStatus::Done) | None => State::Done,
        },
    };
    let said = need.or_else(|| failed.and_then(|turn| turn.error.clone())).or_else(|| child.result.clone());
    let said = said.as_deref().and_then(|said| said.lines().next()).unwrap_or_default().into();
    let last = child.last_turn.as_ref();
    Member {
        thread: thread.id,
        name: thread.title.clone(),
        state,
        said,
        provider: thread.provider_id.clone(),
        created: thread.created_at,
        from: last.and_then(|turn| turn.started_at),
        to: last.and_then(|turn| turn.finished_at),
        turns: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{MessageId, steps::Kind};

    #[test]
    fn a_step_goes_to_the_agent_that_did_it() {
        let (one, other, turn) = (ThreadId::new(), ThreadId::new(), TurnId::new());
        let member = |thread| Member {
            thread,
            name: String::new(),
            state: State::Works,
            said: String::new(),
            provider: String::new(),
            created: Time(0),
            from: None,
            to: None,
            turns: Vec::new(),
        };
        let mut team = Team { turn, from: Time(0), members: vec![member(one), member(other)], revision: 0 };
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
