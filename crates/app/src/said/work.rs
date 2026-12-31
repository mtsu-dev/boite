//! What a turn did among its words: a run of steps is laid out again only when something of it changed. Under the last
//! words of a turn at work comes what it is at, laid out at each word.

use super::{Laid, Scene, Shapes, hidden::words};
use crate::{
    runs::{self, Now, Piece, Shows, shows},
    sheet::Sheet,
    store::{Conversation, Message},
};
use api::messages::{Part, Role};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

/// How the steps of a message show.
pub(super) struct Work {
    shows: Shows,
    now: Option<Now>,
    /// Those that are laid out at each word.
    apart: Vec<usize>,
}

impl Work {
    /// With what the message did `since` its last words.
    pub fn of(scene: &Scene, message: &Message, since: &[Piece]) -> Self {
        let turn = message.head.turn_id;
        let none = |shows| Self { shows, now: None, apart: Vec::new() };
        if !scene.shapes.works(turn) {
            return none(Shows::Counted);
        }
        let steps = |piece: &Piece| if let Piece::Run(run) = piece { run.clone() } else { Vec::new() };
        let since: Vec<_> = since.iter().flat_map(steps).collect();
        if scene.shapes.under(turn).is_some_and(|under| under.steps == Some(true)) {
            return Self { apart: runs::written(message, &since).into_iter().collect(), ..none(Shows::Each) };
        }
        if since.is_empty() || !is_at(scene.shapes, scene.open, message) {
            return none(Shows::Counted);
        }
        let now = Now::of(message, &since);
        Self { shows: Shows::Counted, apart: now.apart.clone(), now: Some(now) }
    }

    /// One run of them, but for what is laid out at each word.
    pub fn run(&self, scene: &Scene, message: &Message, run: &[usize], laid: &mut Laid) -> Rc<Sheet> {
        let (turn, run) = (message.head.turn_id, (run, &self.apart[..]));
        let mut from = DefaultHasher::new();
        if scene.shapes.works(turn) {
            runs::state(message, run).hash(&mut from);
        } else {
            let its = scene.open.messages.iter().filter(|other| other.head.turn_id == turn);
            (its.map(|message| message.done).max(), run).hash(&mut from);
        }
        (self.shows, scene.shapes.is_closed(turn)).hash(&mut from);
        laid.keep(run.0[0], from.finish(), |_| runs::run(scene, message, run, self.shows, scene.width))
    }

    /// What is laid out at each word, under all the rest.
    pub fn now(&self, scene: &Scene, message: &Message, width: f32) -> Option<Sheet> {
        let written = || (!self.apart.is_empty()).then(|| (&self.apart[..], &[][..]));
        match &self.now {
            Some(now) => Some(now.lay(scene, message, width)),
            None => Some(runs::run(scene, message, written()?, self.shows, width)),
        }
    }
}

/// Whether what a turn at work is at stands under a message: under the last one that has words, a thought or a call of
/// it. A card, a proof and what was published have a message of their own, while the turn goes on in the one before.
pub(super) fn is_at(shapes: &Shapes, open: &Conversation, message: &Message) -> bool {
    let turn = message.head.turn_id;
    let goes_on = |other: &Message| {
        let left = shapes.left(other.head.id);
        other.parts.iter().enumerate().any(|(at, part)| !left.contains(&at) && is_done(part))
    };
    let mut its = open.messages.iter().rev().filter(|other| other.head.turn_id == turn);
    shapes.works(turn)
        && its
            .find(|other| other.head.role == Role::Assistant && goes_on(other))
            .is_some_and(|last| last.head.id == message.head.id)
}

/// Whether a part is something that the agent said, thought or did.
fn is_done(part: &Part) -> bool {
    match part {
        Part::Thinking(thought) => shows(thought),
        Part::Tool(_) => true,
        _ => words(part).is_some_and(|said| !said.text.trim().is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        runs::Fold,
        said::{
            Shape, lay,
            opener::at_work,
            talk::{Talk, call, painted, text, told, told_by},
        },
    };
    use api::MessageId;
    use serde_json::{Value, json};
    use std::cell::Cell;

    const LONG: &str = "The queue on the disk still holds what was written before the key.";

    fn works(parts: &[Value]) -> Talk {
        Talk::default().turn("w", None, &json!({})).says("w", "assistant", 1, parts).at_work()
    }

    fn thinks(said: &str) -> Value {
        json!({ "type": "thinking", "text": said, "finishedAt": null })
    }

    fn thought(said: &str) -> Value {
        json!({ "type": "thinking", "text": said, "startedAt": 0, "finishedAt": 5000 })
    }

    /// A call that did this, on a line of its own when it made something else than a change.
    fn makes(made: &Value) -> Value {
        json!({ "type": "tool", "toolId": "m", "name": "Edit", "deed": "edit", "input": { "file_path": "a.ts" },
            "documents": [made], "output": "", "status": "done" })
    }

    #[test]
    fn a_word_more_of_a_thought_lays_out_that_thought_alone() {
        let talk = works(&[text("Reading."), call("a"), call("b"), call("c"), thinks(LONG)]);
        let (steps, thought) = (Fold::Steps(talk.id("w")), Fold::Step((talk.messages[0].head.id, 4)));
        let mut open = talk.open();
        for lines in [&[][..], &[steps], &[thought], &[steps, thought]] {
            let mut laid = Laid::default();
            told_by(&open, 0, lines, &mut laid);
            let done = [0, 1].map(|part| laid.kept[&part].1.clone());
            // Words of what it says now, then the first ones of what it says next.
            for more in [" And more", " of it.\n\nNow", " something else."] {
                let Part::Thinking(thought) = &mut open.messages[0].parts[4] else { unreachable!() };
                thought.text.push_str(more);
                let whole = thought.text.clone();
                let says = told_by(&open, 0, lines, &mut laid);
                for (part, known) in done.iter().enumerate() {
                    assert!(Rc::ptr_eq(known, &laid.kept[&part].1), "{more} laid out {part} again, with {lines:?}");
                }
                let is_open = lines.contains(&Fold::Step((open.messages[0].head.id, 4)));
                assert_eq!(says.contains(&whole), is_open || !whole.contains('\n'), "{says:?} with {lines:?}");
            }
        }
        let mut laid = Laid::default();
        let before = told_by(&open, 0, &[], &mut laid);
        assert_eq!(before[..2], ["Reading.", "Ran 3 commands"]);
        open.messages[0].parts.push(serde_json::from_value(call("d")).unwrap());
        assert_eq!(told_by(&open, 0, &[], &mut laid)[..2], ["Reading.", "Ran 3 commands"], "it stands on the last one");
        open.messages[0].parts.push(serde_json::from_value(call("e")).unwrap());
        assert_eq!(told_by(&open, 0, &[], &mut laid)[..2], ["Reading.", "Ran 4 commands"]);
    }

    #[test]
    fn a_thought_whose_title_comes_last_says_it() {
        let mut open = works(&[thought(""), call("a"), text("Found it.")]).open();
        let (steps, mut laid) = ([Fold::Steps(open.messages[0].head.turn_id)], Laid::default());
        told_by(&open, 0, &steps, &mut laid);
        let Part::Thinking(thought) = &mut open.messages[0].parts[0] else { unreachable!() };
        thought.title = Some("Where the queue is read".into());
        let says = told_by(&open, 0, &steps, &mut laid);
        assert_eq!(says[0], "Where the queue is read", "{says:?}");
    }

    #[test]
    fn what_a_turn_is_at_stays_until_something_else_shows() {
        let page = makes(&json!({ "kind": "markdown", "title": "Plan", "text": "One." }));
        let question = json!({ "type": "question", "questionId": api::QuestionId::new(), "text": "Which?", "options": [],
            "allowText": true, "multiple": false });
        let at = told(&works(&[thought(LONG), call("a")]).open(), &[]);
        assert_eq!(at, [LONG, "Ran ls"]);
        assert_eq!(told(&works(&[thought(LONG), call("a"), question.clone()]).open(), &[]), at, "its card says it");
        // What stands on a line of its own does not take the thought away.
        let made = told(&works(&[thought(LONG), page]).open(), &[]);
        assert_eq!(made[0], LONG, "{made:?}");
        let first = |next: &[Value]| {
            let talk = works(&[thought(LONG), call("a")]).says("w", "assistant", 2, next).at_work();
            told_by(&talk.open(), 0, &[], &mut Laid::default())
        };
        assert_eq!(first(&[]), at);
        assert_eq!(first(&[text("")]), at);
        assert_eq!(first(&[question]), at);
        assert_eq!(first(&[text("Found it.")]), ["Ran 1 command"]);
        // What was published comes after the message that the turn goes on in.
        let of = json!({ "type": "artifact", "id": MessageId::new(), "name": "a.html", "mimeType": "text/html",
            "createdAt": 0 });
        let mut page = of.clone();
        page["view"] = json!({ "title": "A page", "height": 300, "source": "a.html" });
        assert_eq!(first(&[page]), at);
        assert_eq!(first(&[of]), at);
        // The core has a message of its own for each of these, and the turn goes on in the one before.
        let asks = json!({ "type": "permission", "requestId": api::RequestId::new(), "toolName": "Bash", "input": {},
            "decision": "allow" });
        let taken = json!({ "type": "window_capture", "kind": "screenshot", "windowId": "1", "process": "app", "width": 8,
            "height": 8, "at": 0, "thumbnail": null });
        let cards = [
            json!({ "type": "council", "councilId": api::CouncilId::new(), "topic": "The queue" }),
            json!({ "type": "secret_request", "requestId": "r", "name": "KEY", "reason": "To sign in",
                "placeholder": null, "status": "saved", "ref": null }),
            json!({ "type": "text", "text": "`ls` ended with 0", "proof": true }),
            json!({ "type": "question", "questionId": api::QuestionId::new(), "text": "Which?", "options": [],
                "allowText": true, "multiple": false, "answer": { "optionIds": [], "text": "This one" } }),
            asks,
            taken,
        ];
        for card in cards {
            assert_eq!(first(std::slice::from_ref(&card)), at, "{card}");
        }
        assert_eq!(first(&[call("b")]), ["Ran 1 command"]);
    }

    #[test]
    fn what_waits_for_the_person_takes_no_room_among_the_words() {
        let tall = |waits: Value| {
            let tall = Cell::new(0.0);
            painted(&works(&[text("Reading."), waits]).open(), |scene| {
                let sheet = lay(scene, 0, Shape::Whole, &mut Laid::default()).sheet;
                tall.set(sheet.size.y);
                sheet
            });
            tall.get()
        };
        let asks = json!({ "type": "permission", "requestId": api::RequestId::new(), "toolName": "Bash", "input": {},
            "decision": null });
        assert_eq!(tall(asks), tall(text("")));
    }

    #[test]
    fn the_line_of_a_turn_at_work_says_its_only_change() {
        let edit = makes(&json!({ "kind": "diff", "path": "a.ts", "oldText": "one", "newText": "two" }));
        let line = |parts: &[Value]| painted(&works(parts).open(), |scene| at_work(scene, None));
        for parts in [&[text("I fix it."), edit.clone(), text("Now")][..], &[edit]] {
            let said = line(parts);
            assert!(said.iter().any(|said| said.contains("1 file")), "{said:?}");
        }
        assert!(!line(&[call("a")]).iter().any(|said| said.contains("file")));
        // It is there from the first word on, and no call takes it away.
        let mut runs = call("a");
        (runs["status"], runs["output"]) = (json!("running"), Value::Null);
        for parts in [&[text("I look.")][..], &[text("I look."), runs], &[text("I look."), call("a")]] {
            assert!(!line(parts).is_empty(), "{parts:?}");
        }
    }

    #[test]
    fn the_steps_of_a_turn_that_is_over_show_as_they_did() {
        let long = format!("{LONG}\n\nThe rest.");
        let talk = Talk::default().turn("w", None, &json!({}));
        let talk = talk.says("w", "assistant", 1, &[thought(&long), call("a"), text("Done.")]);
        let lines = [Fold::Steps(talk.id("w")), Fold::Run((talk.messages[0].head.id, 0))];
        assert_eq!(
            told(&talk.open(), &lines)[..6],
            ["Ran 1 command", "5s", &LONG[..LONG.len() - 1], "5s", "ls", "Done."]
        );
    }
}
