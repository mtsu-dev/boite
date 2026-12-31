//! What a turn keeps out of sight until its steps are opened: a conversation reads as messages do. The answer stays, and
//! the calls, the thoughts and the short words between them wait behind the line under it. All of that shows for as long
//! as the turn is at work, but for a mochi, which only says its messages. A turn that a mochi began by itself and that
//! had nothing for its person is one line, with what it looked at.

use crate::{
    plan,
    store::{Conversation, Message},
    tool,
};
use api::{
    messages::{MessageState, Part, Role, Text, Thinking},
    turns::{Turn, TurnStatus, is_alert, is_its_own, is_message, reason},
};
use std::collections::HashSet;

/// What a text carries when it is a line of the window, a proof or bad news, and not words.
const LINES: [&str; 6] = ["moved", "newConversation", "started", "startedBy", "proof", "backgroundLost"];

/// How a conversation is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Reads {
    /// It is the one of a mochi: a turn at work shows its words alone.
    pub mochi: bool,
    /// Changes of files are among the steps, and not each on a line of its own.
    pub grouped: bool,
}

/// How a turn shows while nobody opened it.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Read {
    /// What it looked at, when it had nothing for the person.
    pub quiet: Option<String>,
    /// The parts that it leaves out, by the place of their message in the turn.
    pub left: Vec<Vec<usize>>,
    /// Its line opens its steps: it leaves some out, or did something else than what it is at.
    pub opens: bool,
    /// The messages that came once it was over: they are news of their own.
    pub after: Vec<usize>,
}

/// A part, and where it is: the message among those of its turn, and its place there.
#[derive(Clone, Copy)]
struct Place<'a> {
    message: usize,
    index: usize,
    part: &'a Part,
}

pub(super) fn read(turn: &Turn, said: &[&Message], reads: Reads) -> Read {
    let quiet = if reads.mochi || turn.quiet == Some(true) { quiet(turn, said) } else { None };
    if let Some(quiet) = quiet {
        let after = (0..said.len()).filter(|nth| came_after(turn, said[*nth])).collect();
        return Read { quiet: Some(quiet.into()), after, ..Read::default() };
    }
    let left = left(turn, said, reads);
    let shown = |thought: &Thinking| {
        let lasted =
            thought.started_at.zip(thought.finished_at.flatten()).is_some_and(|(from, to)| to.0 - from.0 >= 1000);
        lasted || thought.title.is_some() || !thought.text.trim().is_empty()
    };
    let opens = |part: &Part| match part {
        Part::Thinking(thought) => shown(thought),
        Part::Text(text) => !is_over(turn) || !text.text.trim().is_empty(),
        _ => true,
    };
    // Nobody opens a line on nothing.
    let any = left.iter().zip(said).any(|(left, message)| left.iter().any(|index| opens(&message.parts[*index])));
    let its = || said.iter().filter(|message| message.head.role == Role::Assistant).flat_map(|message| &message.parts);
    let is_thought = |part: &Part| matches!(part, Part::Thinking(_)) && opens(part);
    let steps = its().filter(|part| is_call(part) || is_thought(part)).take(2).count();
    // Words take the place of a thought alone, and no line counts it. They are heard of before their first one is there.
    let is_covered = its().skip_while(|part| !is_thought(part)).any(|part| words(part).is_some());
    Read {
        left: if any { left } else { Vec::new() },
        opens: any || (steps > 1 || is_covered) && shows_work(turn, reads),
        ..Read::default()
    }
}

/// Whether all that a turn does shows, until it ends.
pub(super) fn shows_work(turn: &Turn, reads: Reads) -> bool {
    !reads.mochi && !is_over(turn)
}

const fn is_over(turn: &Turn) -> bool {
    matches!(turn.status, TurnStatus::Done | TurnStatus::Stopped | TurnStatus::Error)
}

/// A line that the core filed under a turn that was over: a time it skipped, a move. A conversation that the mochi began
/// anew after it is none.
fn came_after(turn: &Turn, message: &Message) -> bool {
    let anew = |part: &Part| matches!(part, Part::Text(text) if text.more.get("newConversation").is_some_and(|new| new["by"] == "mochi"));
    let is_late = turn.finished_at.is_some_and(|end| message.head.created_at.0 >= end.0);
    message.head.role == Role::System && is_late && !message.parts.iter().any(anew)
}

/// What a turn that a mochi began by itself says it looked at, when it had nothing for the person. The core says when it
/// knows better; of a turn that ended before the core did, the words tell.
fn quiet<'a>(turn: &Turn, said: &[&'a Message]) -> Option<&'a str> {
    let is_refused = turn.quiet == Some(false) || turn.execution.check_failed == Some(true);
    if turn.status != TurnStatus::Done || is_refused || !is_its_own(turn) {
        return None;
    }
    let mut answer = "";
    for (nth, message) in said.iter().enumerate() {
        let is_own = message.head.role == Role::Assistant;
        // The first one is what woke it. A person who wrote after that waits for an answer.
        let asks = nth > 0 && message.head.role == Role::User;
        if asks || message.head.state == MessageState::Error || message.parts.iter().any(|part| is_alert(part, is_own))
        {
            return None;
        }
        for part in message.parts.iter().filter(|_| is_own) {
            if let Part::Text(text) = part
                && !text.text.trim().is_empty()
            {
                if is_message(answer) {
                    return None;
                }
                answer = &text.text;
            }
        }
    }
    reason(answer)
}

fn is_call(part: &Part) -> bool {
    matches!(part, Part::Tool(_)) && plan::of(part).is_none() && !plan::comes(part)
}

/// The words of a part. A line of the window is none.
pub(super) fn words(part: &Part) -> Option<&Text> {
    let Part::Text(text) = part else { return None };
    let carries = |key: &&str| text.more.get(*key).is_some_and(|value| !value.is_null() && value != false);
    (text.activity.is_none() && !LINES.iter().any(carries)).then_some(text)
}

/// The parts of a turn, cut where the person wrote: the words that end a stretch answered what was asked before it.
fn stretches<'a>(said: &[&'a Message]) -> Vec<Vec<Place<'a>>> {
    let (mut stretches, mut last) = (Vec::new(), Vec::new());
    for (nth, message) in said.iter().enumerate() {
        match message.head.role {
            Role::User if !last.is_empty() => stretches.push(std::mem::take(&mut last)),
            Role::Assistant => {
                let parts = message.parts.iter().enumerate();
                last.extend(parts.map(|(index, part)| Place { message: nth, index, part }));
            }
            Role::User | Role::System => {}
        }
    }
    // Until the agent goes on, what it was on when the person wrote is still where the turn stands.
    if stretches.is_empty() || !last.is_empty() {
        stretches.push(last);
    }
    stretches
}

/// The answer that a message begins with to what was asked before a person wrote again: the agent was still writing it when
/// they did, and a core that did not know what an agent has read filed it below their words. A word on a next step is none.
pub(super) fn late(open: &Conversation, message: &Message) -> Option<usize> {
    let is_blank = |part: &Part| matches!(part, Part::Text(text) if text.text.trim().is_empty());
    let first = message.parts.iter().position(|part| !is_blank(part))?;
    if message.head.role != Role::Assistant || !words(&message.parts[first]).is_some_and(|said| is_message(&said.text))
    {
        return None;
    }
    let before = open.messages.iter().take_while(|other| other.head.id != message.head.id);
    let of_turn = |other: &&Message| other.head.turn_id == message.head.turn_id && !other.parts.is_empty();
    let roles: Vec<_> =
        before.filter(of_turn).map(|other| other.head.role).filter(|role| *role != Role::System).collect();
    (roles.last() == Some(&Role::User) && roles.contains(&Role::Assistant)).then_some(first)
}

/// The parts that a turn leaves out, by the place of their message in it.
fn left(turn: &Turn, said: &[&Message], reads: Reads) -> Vec<Vec<usize>> {
    let live = !is_over(turn);
    // Whoever writes to it meanwhile waits for its words. A page can begin on what they wrote, past what woke it.
    let wrote = |(nth, message): (usize, &&Message)| {
        let is_later = turn.started_at.is_some_and(|from| message.head.created_at.0 > from.0);
        message.head.role == Role::User && (nth > 0 || is_later)
    };
    let silent = live && reads.mochi && is_its_own(turn) && !said.iter().enumerate().any(wrote);
    let shows_work = shows_work(turn, reads);
    let mut left = vec![Vec::new(); said.len()];
    let stretches = stretches(said);
    for (nth, places) in stretches.iter().enumerate() {
        let last = nth + 1 == stretches.len();
        let stands = Stands { live, last, working: last && !reads.mochi && turn.status != TurnStatus::Done };
        let from = stands.from(places);
        let last_call = places.iter().rposition(|place| is_call(place.part));
        let waits = if live { waiting(places, said) } else { HashSet::new() };
        for (at, place) in places.iter().enumerate() {
            let before = at < from;
            let leaves = match place.part {
                // Once it goes on, that its older messages were summarized is no news.
                Part::Compaction { .. } => before || !stands.working && last_call.is_some(),
                _ if shows_work => false,
                Part::Tool(call) if is_call(place.part) => {
                    let apart = !reads.mochi && tool::stands_alone(call, reads.grouped);
                    (before || !stands.working) && !apart && !waits.contains(&(place.message, place.index))
                }
                Part::Thinking(_) | Part::Permission { .. } => {
                    (before || !stands.working) && !waits.contains(&(place.message, place.index))
                }
                part => words(part).is_some_and(|text| silent || before && !is_message(&text.text)),
            };
            if leaves {
                left[place.message].push(place.index);
            }
        }
    }
    left
}

/// Where a stretch of a turn is.
#[derive(Clone, Copy)]
struct Stands {
    live: bool,
    last: bool,
    /// Its steps since the last sentence are still where the turn stands.
    working: bool,
}

impl Stands {
    /// From where on a stretch shows: the first words after its last call. Of the part that an answer still writes only
    /// the kind is read, for a word more to change nothing.
    fn from(self, places: &[Place]) -> usize {
        let says = |at: usize| {
            let writes = self.live && self.last && at + 1 == places.len();
            words(places[at].part).is_some_and(|text| writes || !text.text.trim().is_empty())
        };
        let after = places.iter().rposition(|place| is_call(place.part)).map_or(0, |call| call + 1);
        (after..places.len()).find(|at| says(*at)).unwrap_or_else(|| {
            // Nothing was said since: the sentence that announced the last call, and the calls since, are where it stands.
            if self.last { (0..places.len()).rfind(|at| says(*at)).unwrap_or_default() } else { places.len() }
        })
    }
}

/// What waits for the person, and the calls that is asked for: their card draws both.
fn waiting(places: &[Place], said: &[&Message]) -> HashSet<(usize, usize)> {
    let asks = |part: &Part| matches!(part, Part::Permission { decision: None, .. });
    let mut kept: HashSet<_> =
        places.iter().filter(|place| asks(place.part)).map(|place| (place.message, place.index)).collect();
    let messages: HashSet<_> = kept.iter().map(|(message, _)| *message).collect();
    for message in messages {
        let pairs = pairs(&said[message].parts).into_iter();
        let calls = pairs.filter(|(asked, _)| asks(&said[message].parts[*asked])).map(|(_, call)| (message, call));
        kept.extend(calls);
    }
    kept
}

/// The call that each permission was asked for, by their places. It carries no name of it: it takes the nearest call of
/// its tool before it that no other took, else the first one after it, and never past what was said.
fn pairs(parts: &[Part]) -> Vec<(usize, usize)> {
    let breaks = |at: &usize| match &parts[*at] {
        Part::Thinking(_) | Part::Permission { .. } => false,
        Part::Text(text) => !text.text.trim().is_empty(),
        part => !is_call(part),
    };
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        let Part::Permission { tool_name, .. } = part else { continue };
        let fits = |call: &usize| {
            let named = matches!(&parts[*call], Part::Tool(tool) if tool.name == *tool_name);
            named && is_call(&parts[*call]) && pairs.iter().all(|(_, taken)| taken != call)
        };
        let before = (0..at).rev().take_while(|at| !breaks(at)).find(fits);
        let found = before.or_else(|| (at + 1..parts.len()).take_while(|at| !breaks(at)).find(fits));
        pairs.extend(found.map(|call| (at, call)));
    }
    pairs
}

#[cfg(test)]
mod tests;
