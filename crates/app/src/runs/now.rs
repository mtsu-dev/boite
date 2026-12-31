//! What a turn at work is at, under all that it said: the thought it had last, and what it does. Each takes the place of
//! the one before, so that nothing under them moves.

use super::{
    opened,
    step::{Found, Stands, Step, found},
    under,
};
use crate::{said::Scene, sheet::Sheet, store::Message, tool};
use api::messages::{Part, Thinking, ToolStatus};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    mem::discriminant,
};

/// How much of a new thought makes a line of it. Until then the one before it stays.
const LINE: usize = 60;
/// More than two lines hold in any window.
const MOST: usize = 600;

/// How the steps of a run show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shows {
    /// By their count, which opens on them.
    Counted,
    /// Each on its line.
    Each,
}

/// What a turn is at.
pub struct Now {
    /// Those of its steps that are no part of what is done: they go on, or are said here.
    pub apart: Vec<usize>,
    /// What says what it thinks, and that.
    thought: Option<(Found, String)>,
    does: Option<Found>,
    /// How many calls go on beside that.
    besides: usize,
}

impl Now {
    /// From all that it did since its last words.
    pub fn of(message: &Message, run: &[usize]) -> Self {
        let mut steps = found(message, run, true);
        steps.retain(|step| !matches!(message.parts[step.at], Part::Permission { .. }));
        let runs = |step: &&Found| step.live && matches!(message.parts[step.at], Part::Tool(_));
        let calls = steps.iter().filter(runs).count();
        // What went on last stays until something else does.
        let does = steps.iter().rfind(runs).or(steps.last()).copied();
        let thought = thinks(message, run);
        let thought = thought.and_then(|(at, says)| Some((*steps.iter().find(|step| step.at == at)?, says)));
        let said = [does, thought.as_ref().map(|(step, _)| *step)].map(|step| step.map(|step| step.at));
        let apart =
            steps.iter().filter(|step| step.live || said.contains(&Some(step.at))).map(|step| step.at).collect();
        Self { apart, thought, does, besides: calls.saturating_sub(1) }
    }

    /// The last thought, over what goes on.
    pub fn lay(&self, scene: &Scene, message: &Message, width: f32) -> Sheet {
        let step = |found| Step::of(scene.set.words, message, found);
        let mut sheet = Sheet::default();
        if let Some((found, says)) = &self.thought {
            let thought = step(*found);
            opened(scene, &mut sheet, (&thought, &thought.thought(scene, says, false, width)), (0.0, width));
        }
        let Some(found) = self.does else { return sheet };
        let does = step(found);
        let line = does.line(scene, Stands::Now(self.besides), width);
        // What a thought opens is under its words already.
        if self.thought.as_ref().is_some_and(|(thought, _)| thought.at == found.at) {
            under(&mut sheet, &line, 0.0);
        } else {
            opened(scene, &mut sheet, (&does, &line), (0.0, width));
        }
        sheet
    }
}

/// The thought that a run ends on while it is written: it is another at each word.
pub fn written(message: &Message, run: &[usize]) -> Option<usize> {
    let last = found(message, &run[run.len().saturating_sub(1)..], true).pop()?;
    (last.live && matches!(message.parts[last.at], Part::Thinking(_))).then_some(last.at)
}

/// Another number when the steps of a run are to be laid out again, all but those that stand `apart`: they are laid out
/// at each word.
pub fn state(message: &Message, (run, apart): (&[usize], &[usize])) -> u64 {
    let mut state = DefaultHasher::new();
    (run, apart).hash(&mut state);
    for part in run.iter().filter(|at| !apart.contains(at)).map(|at| &message.parts[*at]) {
        match part {
            Part::Tool(call) if call.status != ToolStatus::Running => {
                let lengths = [&call.output, &call.summary].map(|text| text.as_ref().map(String::len));
                (tool::is_light(part), lengths, call.documents.len(), call.lines, call.exit_code).hash(&mut state);
                (discriminant(&call.status), call.finished_at.map(|at| at.0), call.gone.is_some()).hash(&mut state);
            }
            Part::Thinking(thought) => {
                // Its title may come after all the rest.
                let (title, end) = (thought.title.as_deref(), thought.finished_at.flatten().map(|at| at.0));
                (thought.text.len(), title, thought.text_deferred, end).hash(&mut state);
            }
            _ => message.made.hash(&mut state),
        }
    }
    state.finish()
}

/// What a thought says, in the few words that two lines hold: how it begins, or with `latest` the last thing that it said
/// whole.
pub(super) fn gist(thought: &Thinking, latest: bool) -> Option<String> {
    let said = |part: &&str| !part.trim_matches(['*', '#', ' ', '\n', '\r']).is_empty();
    let text = thought.text.trim_start();
    let part = if latest {
        let mut parts = text.rsplit("\n\n").filter(said);
        let last = parts.next();
        let is_whole = thought.finished_at.flatten().is_some() || last.is_some_and(|last| last.len() >= LINE);
        if is_whole { last } else { parts.next().or(last) }
    } else {
        text.split("\n\n").find(said).filter(|_| thought.title.is_none())
    };
    let part = part.or(thought.title.as_deref())?.trim_matches(['*', '#', ' ', '\n', '\r']);
    let start: String = part.chars().take(MOST).collect();
    Some(start.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|words| !words.is_empty())
}

/// Which thought of a run says what its turn thinks, and that.
fn thinks(message: &Message, run: &[usize]) -> Option<(usize, String)> {
    let thought = |at: &usize| match &message.parts[*at] {
        Part::Thinking(thought) => Some((*at, thought, gist(thought, true)?)),
        _ => None,
    };
    let mut thoughts = run.iter().rev().filter_map(thought);
    let (at, last, says) = thoughts.next()?;
    let begins = last.finished_at.flatten().is_none() && last.text.len() < LINE;
    let before = if begins { thoughts.next() } else { None };
    Some(before.map_or((at, says), |(at, _, says)| (at, says)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        runs::Fold,
        said::talk::{Talk, call, text, told},
    };
    use serde_json::{Value, json};

    /// What a turn shows at work, or once it is over, with these lines open.
    fn shown(parts: &[Value], works: bool, opens: impl Fn(&Talk) -> Vec<Fold>) -> Vec<String> {
        let talk = Talk::default().turn("w", None, &json!({})).says("w", "assistant", 1, parts);
        let talk = if works { talk.at_work() } else { talk };
        let lines = opens(&talk);
        told(&talk.open(), &lines)
    }

    fn closed(parts: &[Value]) -> Vec<String> {
        shown(parts, true, |_| Vec::new())
    }

    fn thought(said: &str) -> Value {
        json!({ "type": "thinking", "text": said, "startedAt": 0, "finishedAt": 5000 })
    }

    /// One that goes on.
    fn thinks(said: &str) -> Value {
        json!({ "type": "thinking", "text": said, "finishedAt": null })
    }

    fn runs(id: &str) -> Value {
        json!({ "type": "tool", "toolId": id, "name": "Bash", "input": { "command": format!("make {id}") }, "output": null,
            "status": "running" })
    }

    #[test]
    fn a_turn_at_work_says_what_it_did_between_its_words_and_what_it_is_at() {
        let said = [
            text("Reading first."),
            thought("Where is it?"),
            call("a"),
            call("b"),
            text("Found it."),
            thought("Only a longer wait."),
            call("c"),
            thought("The queue has them too."),
            runs("check"),
        ];
        let now = ["The queue has them too.", "Running make check"];
        let before = ["Reading first.", "Ran 2 commands", "Found it."];
        assert_eq!(closed(&said), [&before[..], &["Ran 1 command"], &now].concat());
        // A person who opens what it did since finds the thoughts before the last one there.
        let run = |talk: &Talk| vec![Fold::Run((talk.messages[0].head.id, 5))];
        let opened = [&before[..], &["Ran 1 command", "5s", "Only a longer wait.", "5s", "ls"], &now].concat();
        assert_eq!(shown(&said, true, run), opened);
        // Its own line opens each step, and once it is over it has all of them.
        let steps = |talk: &Talk| vec![Fold::Steps(talk.id("w"))];
        let first = ["Reading first.", "Where is it?", "5s", "ls", "ls"];
        let then = ["Found it.", "Only a longer wait.", "5s", "ls", "The queue has them too.", "5s", "make check"];
        assert_eq!(shown(&said, true, steps), [&first[..], &then].concat());
        let done = [&said[..8], &[call("check"), text("Fixed.")]].concat();
        let over = shown(&done, false, |_| Vec::new());
        assert!(over.contains(&"Fixed.".into()) && !over.contains(&"Found it.".into()), "{over:?}");
    }

    #[test]
    fn what_a_turn_is_at_takes_the_place_of_what_it_was_at() {
        let first = thought("The first mail left already, so a longer wait would only hide the second one.");
        let says = "The first mail left already, so a longer wait would only hide the second one.";
        assert_eq!(closed(std::slice::from_ref(&first)), [says, "Thinking", "5s"]);
        assert_eq!(closed(&[first.clone(), runs("a")]), [says, "Running make a"]);
        // What just ended stays until something else begins.
        assert_eq!(closed(&[first.clone(), call("a")]), [says, "Ran ls"]);
        // One without a word yet has its clock, which another run of this test reads otherwise.
        let begins = json!({ "type": "thinking", "text": "", "startedAt": 0, "finishedAt": null });
        assert_eq!(closed(&[first.clone(), call("a"), begins])[..3], ["Ran 1 command", says, "Thinking"]);
        assert_eq!(closed(&[first.clone(), call("a"), thinks("Now the")]), ["Ran 1 command", says, "Thinking"]);
        let next = "The queue on the disk still holds what was written before the key.";
        assert_eq!(closed(&[first.clone(), call("a"), thinks(next)]), ["Ran 1 command", next, "Thinking"]);
        // Once it took that place it keeps it, though what it said last is short.
        let more = format!("{next}\n\nSo it is the disk.\n\nNow");
        assert_eq!(closed(&[first, call("a"), thinks(&more)]), ["Ran 1 command", "So it is the disk.", "Thinking"]);
        // Several at once: one of them, and how many go on beside it.
        assert_eq!(
            closed(&[runs("a"), call("b"), runs("c"), runs("d")]),
            ["Ran 1 command", "Running make d", "and 2 more"]
        );
        // Thoughts alone are not worth a line of their own between two sentences.
        assert_eq!(closed(&[text("Hm."), thought(says), text("Yes.")]), ["Hm.", "Yes."]);
    }

    #[test]
    fn a_thought_says_the_last_thing_that_it_said_whole() {
        let of = |text: &str, over: bool| Thinking {
            text: text.into(),
            finished_at: Some(over.then_some(api::Time(1))),
            ..Thinking::default()
        };
        let long = "**Reading the queue**\n\nIt keeps what was written\nbefore the key.\n\nNow the";
        assert_eq!(gist(&of(long, false), true).as_deref(), Some("It keeps what was written before the key."));
        assert_eq!(gist(&of(long, true), true).as_deref(), Some("Now the"));
        assert_eq!(gist(&of(long, true), false).as_deref(), Some("Reading the queue"));
        assert_eq!(gist(&of("Now", false), true).as_deref(), Some("Now"), "nothing else is there to say");
        assert_eq!(gist(&of(" \n\n** **", false), true), None);
        let light = Thinking { title: Some("Its title".into()), ..Thinking::default() };
        assert_eq!([true, false].map(|latest| gist(&light, latest)), [(); 2].map(|()| Some("Its title".into())));
        assert!(gist(&of(&"思".repeat(10_000), true), true).unwrap().chars().count() <= MOST);
    }
}
