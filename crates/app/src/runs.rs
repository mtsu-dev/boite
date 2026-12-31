//! What an agent did between two things it said: one line, which opens on each step, and a step on what came of it.

mod line;
mod now;
mod step;

pub use line::{Line, under};
pub use now::{Now, Shows, state, written};

use crate::{
    edits::{self, Edit},
    plan,
    said::{Scene, asked},
    sheet::{Sheet, meta},
    store::Message,
    texts::THINKING,
    theme::{Face, TEXT_BODY, Theme, icon},
    tool::{self},
    words::Words,
    work::Source,
};
use api::{
    MessageId, ThreadId, Time, TurnId,
    messages::{Part, Thinking, ToolStatus},
    steps::Deed,
};
use egui::{Color32, Rect, pos2, vec2};
use step::{Stands, Step, found};

pub const LINE: f32 = 30.0;
pub const MIDDLE: f32 = LINE / 2.0;
pub const GAP: f32 = 4.0;
/// How far the steps stand in, and what a step opens on in its own line.
const IN: f32 = 23.0;
pub const CARD: f32 = 32.0;
/// What took less than this has no time.
const SOON: i64 = 1000;

/// What a person opened. Everything is folded until then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fold {
    /// By its first step.
    Run(Source),
    Step(Source),
    /// All of an output that was cut.
    Output(Source),
    /// The files a turn changed, one of them by its first change, and what changed in all.
    Files(TurnId),
    File(Source),
    Diff(TurnId),
    /// Those that were given work together, by the first of them.
    Team(ThreadId),
    /// The code of a drawing, by its place in a text.
    Drawn(Source, usize),
    /// What an agent chose unasked, under its message.
    Choices(MessageId),
    /// What an agent read when something woke it, and what a new session was told.
    Wake(MessageId),
    Switch(TurnId),
    /// The pictures of a prompt that are more than a line of them.
    Pictures(MessageId),
    /// What an agent was told of a move, and what it will be.
    Moved(MessageId),
    Moving(ThreadId),
    /// A time that an agent woke for nothing, and those that say the same from one on.
    Quiet(TurnId),
    Series(TurnId),
    /// What a turn did before its answer, by the line under that.
    Steps(TurnId),
    /// The attempts that failed one after the other, by the first.
    Failures(TurnId),
}

/// What a message is made of: something that was said, or steps without a word between them.
#[derive(Debug, PartialEq)]
pub enum Piece {
    Part(usize),
    Run(Vec<usize>),
}

/// All but the parts that are `left` out. What a call made stands on a line of its own, and so does each change of a file
/// unless they are `grouped`.
pub fn pieces(parts: &[Part], left: &[usize], grouped: bool) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let alone = |index: usize| matches!(&parts[index], Part::Tool(call) if tool::stands_alone(call, grouped));
    for (index, part) in parts.iter().enumerate().filter(|(index, _)| !left.contains(index)) {
        let step = match part {
            Part::Text(text) if text.text.trim().is_empty() => continue,
            Part::Thinking(thought) if !shows(thought) => continue,
            Part::Tool(_) if plan::of(part).is_some() => false,
            Part::Thinking(_) | Part::Tool(_) | Part::Permission { .. } => true,
            _ => false,
        };
        match pieces.last_mut() {
            Some(Piece::Run(run)) if step && !alone(index) && !alone(run[0]) => run.push(index),
            _ if step => pieces.push(Piece::Run(vec![index])),
            _ => pieces.push(Piece::Part(index)),
        }
    }
    pieces
}

/// A thought nobody wrote down shows once it lasts.
pub fn shows(thought: &Thinking) -> bool {
    let lasts = |from: Time| thought.finished_at.flatten().is_none_or(|to| to.0 - from.0 >= SOON);
    thought.title.is_some() || !thought.text.trim().is_empty() || thought.started_at.is_some_and(lasts)
}

pub fn card(scene: &Scene, from: Source, width: f32) -> Option<Sheet> {
    let part = scene.open.part(from.0, from.1)?;
    tool::card(scene.set, from, part, scene.folds.contains(&Fold::Output(from)), width)
}

pub fn file(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A run, but for those of its steps that stand `apart`, and what the whole turn changed when its last change is here.
/// Nothing when all of it waits for the person.
pub fn run(scene: &Scene, message: &Message, (run, apart): (&[usize], &[usize]), shows: Shows, width: f32) -> Sheet {
    let turn = message.head.turn_id;
    let (goes, works) = (scene.open.running().is_some_and(|running| running.id == turn), scene.shapes.works(turn));
    let found = found(message, run, goes).into_iter().filter(|step| !apart.contains(&step.at));
    let steps = found.map(|step| Step::of(scene.set.words, message, step));
    let (answers, mut steps): (Vec<_>, Vec<_>) = steps.partition(|step| step.answered().is_some());
    let edits = edits::of(scene, turn);
    // The line of the turn says what they changed while they are closed, and as long as it is at work.
    let is_last = edits.last.is_some_and(|(id, index)| id == message.head.id && run.contains(&index));
    let edits = if is_last && !scene.shapes.tells_changes(turn) { &edits.files[..] } else { &[] };
    // All that the turn changed is open under its last change already, or under its line.
    if scene.store.reading.diffs && edits.is_empty() && !works {
        steps.iter_mut().for_each(Step::unfold);
    }
    let sheet = match shows {
        Shows::Counted => counted(scene, &steps, Fold::Run((message.head.id, run[0])), (turn, edits), width),
        Shows::Each => {
            let mut sheet = Sheet::default();
            each(scene, &mut sheet, (&steps, works), (0.0, width));
            sheet
        }
    };
    answered(scene, &answers, sheet, width)
}

/// The steps of a run, in a turn that goes on or not.
fn steps<'a>(words: &Words, message: &'a Message, run: &[usize], goes: bool) -> Vec<Step<'a>> {
    found(message, run, goes).into_iter().map(|step| Step::of(words, message, step)).collect()
}

/// Each step on its line, this far in, with what a person opened of it.
fn each(scene: &Scene, sheet: &mut Sheet, (steps, works): (&[Step], bool), (left, width): (f32, f32)) {
    for step in steps {
        opened(scene, sheet, (step, &step.line(scene, Stands::Among { works }, width - left)), (left, width));
    }
}

/// Such a line, and its card.
fn opened(scene: &Scene, sheet: &mut Sheet, (step, line): (&Step, &Sheet), (left, width): (f32, f32)) {
    if sheet.size.y > 0.0 {
        sheet.size.y += GAP;
    }
    sheet.place(line, vec2(left, sheet.size.y));
    if let Some(card) = step.card(scene, width - left) {
        under(sheet, &card, left + CARD);
        sheet.size.y += 8.0;
    }
}

/// The line of these steps, and each of them under it once a person opened it.
fn counted(scene: &Scene, steps: &[Step], fold: Fold, (turn, edits): (TurnId, &[Edit]), width: f32) -> Sheet {
    // Nobody counts thoughts: at work, those without a call wait for the line of the turn.
    if scene.shapes.works(turn) && steps.iter().all(|step| step.call().is_none()) {
        return Sheet::default();
    }
    let room = if edits.is_empty() { width } else { width - 160.0 };
    let mut sheet = match steps {
        [] => return Sheet::default(),
        [step] => step.line(scene, Stands::Alone { tally: edits.is_empty() }, room),
        steps => head(scene, steps, fold, room),
    };
    if !edits.is_empty() {
        edits::show(scene, &mut sheet, turn, edits, width);
    }
    match steps {
        [step] => {
            if let Some(card) = step.card(scene, width) {
                under(&mut sheet, &card, CARD);
                sheet.size.y += 8.0;
            }
        }
        steps if scene.folds.contains(&fold) => {
            let top = sheet.size.y + GAP;
            each(scene, &mut sheet, (steps, scene.shapes.works(turn)), (IN, width));
            let rail = Rect::from_min_max(pos2(15.0, top), pos2(16.0, sheet.size.y + 4.0));
            sheet.fill(rail, 0, scene.set.theme.border, Color32::TRANSPARENT);
            sheet.size.y += GAP;
        }
        _ => {}
    }
    sheet
}

/// Under the steps, what the person decided of a call that is not one of them.
fn answered(scene: &Scene, answers: &[Step], mut sheet: Sheet, width: f32) -> Sheet {
    for (verdict, tool) in answers.iter().filter_map(Step::answered) {
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        sheet.place(&asked::permission(scene.set, verdict, tool, width), vec2(0.0, top));
    }
    sheet
}

/// The steps of a turn that did something, the last one first and as many of them as asked, and how many there are.
pub fn log(scene: &Scene, turn: TurnId, most: usize, width: f32) -> (Sheet, usize) {
    let goes = scene.open.running().is_some_and(|running| running.id == turn);
    let (mut sheet, mut count) = (Sheet::default(), 0);
    for message in scene.open.messages.iter().rev().filter(|message| message.head.turn_id == turn) {
        let call = |at: &usize| matches!(message.parts[*at], Part::Tool(_) | Part::Permission { .. });
        let run: Vec<_> = (0..message.parts.len()).filter(call).collect();
        for step in steps(scene.set.words, message, &run, goes).iter().rev().filter(|step| step.call().is_some()) {
            count += 1;
            if count > most {
                continue;
            }
            under(&mut sheet, &step.line(scene, Stands::Among { works: false }, width), 0.0);
            if let Some(card) = step.card(scene, width) {
                under(&mut sheet, &card, CARD);
                sheet.size.y += 8.0;
            }
        }
    }
    (sheet, count)
}

/// All that these messages did, in words.
pub fn did<'a>(words: &Words, messages: impl Iterator<Item = &'a Message>) -> Option<String> {
    let of = |message: &'a Message| {
        let is_call =
            |at: &usize| matches!(message.parts[*at], Part::Tool(_)) && plan::of(&message.parts[*at]).is_none();
        steps(words, message, &(0..message.parts.len()).filter(is_call).collect::<Vec<_>>(), false)
    };
    let all: Vec<_> = messages.flat_map(of).collect();
    (!all.is_empty()).then(|| label(words, &all))
}

/// What a run says of all its steps.
fn head(scene: &Scene, steps: &[Step], fold: Fold, width: f32) -> Sheet {
    let Scene { set, folds, .. } = *scene;
    let open = folds.contains(&fold);
    let live = steps.iter().rfind(|step| step.live);
    let last = steps.iter().rfind(|step| step.call().is_some());
    let says = label(set.words, steps);
    let mut line = Line::new(set);
    let from = steps.iter().filter_map(|step| step.times().0).min_by_key(|from| from.0);
    let to = steps.iter().filter_map(|step| step.times().1).max_by_key(|to| to.0);
    line.time(from, to, live.is_some(), open);
    line.verdict(steps.iter().filter_map(|step| step.verdict).min());
    let failed = steps.iter().filter(|step| step.failed()).count();
    if failed > 0 {
        line.add(8.0, set.icon(icon::WARNING, 12.0, set.theme.muted));
        line.add(4.0, meta(set, failed.to_string(), set.theme.muted));
        line.tells = format!(", {}", set.words.issues(failed));
    }
    let mark = live.or(last).map_or(icon::BRAIN, Step::mark);
    line.end(mark, &says, Theme::text(Face::Text, TEXT_BODY, set.theme.muted), width, Some((open, fold)))
}

/// What some calls were for, and whether that was to search the web, `None` when they only tried; how many; which files.
type Clause<'a> = (Option<(Deed, bool)>, usize, Vec<&'a str>);

/// What it does, else what its agent said it did, else how many things of each kind.
fn label(words: &Words, steps: &[Step]) -> String {
    let calls = || steps.iter().filter_map(|step| Some((step, step.call()?)));
    if let Some((_, call)) = calls().rfind(|(step, _)| step.live) {
        return tool::says(words, call, false);
    }
    let thinks = steps.last().filter(|last| last.live);
    if thinks.is_some() || calls().next().is_none() {
        let said = steps.iter().rfind(|step| !step.about.name.is_empty());
        return thinks.or(said).map_or_else(|| words.say(THINKING).into(), |thought| thought.says(words));
    }
    let mut said: Vec<&str> = Vec::new();
    for summary in calls().map(|(_, call)| call.summary.as_deref().unwrap_or_default().trim()) {
        if !said.contains(&summary) {
            said.push(summary);
        }
    }
    if !said.contains(&"") {
        return said.join(" · ");
    }
    // An edit counts its files, and one that did not happen is only an attempt.
    let mut clauses: Vec<Clause> = Vec::new();
    for (_, call) in calls() {
        let deed = tool::deed(call);
        let tried = call.status == ToolStatus::Denied || deed == Deed::Edit && call.status != ToolStatus::Done;
        let (kind, file) = (
            (!tried).then(|| (deed, tool::searches_web(call))),
            tool::subject(call).filter(|_| deed == Deed::Edit && !tried),
        );
        let at = clauses.iter().position(|(known, ..)| *known == kind).unwrap_or_else(|| {
            clauses.push((kind, 0, Vec::new()));
            clauses.len() - 1
        });
        let (_, count, files) = &mut clauses[at];
        if file.is_none_or(|file| !files.contains(&file)) {
            *count += 1;
            files.extend(file);
        }
    }
    let said = |(kind, count, _): &Clause| match *kind {
        None => words.tried(*count),
        Some((_, true)) => words.web_searches(*count),
        Some((deed, false)) => words.deeds(deed, *count),
    };
    words.sentence(&clauses.iter().map(said).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::Setter;
    use api::{
        MessageId, ThreadId,
        messages::{Head, MessageState, Role, Tool},
    };
    use serde_json::json;

    fn call(deed: Deed, input: serde_json::Value, status: ToolStatus) -> Part {
        Part::Tool(Tool { name: "Tool".into(), deed: Some(deed), input, status, ..Tool::default() })
    }

    fn said(words: &str, parts: Vec<Part>, goes: bool) -> String {
        let (words, run) = (Words::of(words), (0..parts.len()).collect::<Vec<_>>());
        let head = Head {
            id: MessageId::new(),
            thread_id: ThreadId::new(),
            turn_id: TurnId::new(),
            role: Role::Assistant,
            state: MessageState::Complete,
            created_at: Time(0),
        };
        label(words, &steps(words, &Message { head, parts, revision: 0, done: 0, made: 0 }, &run, goes))
    }

    #[test]
    fn what_is_done_without_a_word_between_is_one_run() {
        let thought = |text: &str| Part::Thinking(Thinking { text: text.into(), ..Thinking::default() });
        let read = || call(Deed::Read, json!({ "file_path": "a" }), ToolStatus::Done);
        let parts =
            [thought("Why"), read(), "\n".to_string().into(), read(), "Here".to_string().into(), thought(""), read()];
        assert_eq!(pieces(&parts, &[], true), [Piece::Run(vec![0, 1, 3]), Piece::Part(4), Piece::Run(vec![6])]);
        assert_eq!(pieces(&parts, &[0, 1, 3], true), [Piece::Part(4), Piece::Run(vec![6])], "its steps are closed");
    }

    #[test]
    fn a_change_is_alone_unless_they_are_grouped() {
        let does = |deed, status| call(deed, json!({ "file_path": "a" }), status);
        let parts = [
            does(Deed::Read, ToolStatus::Done),
            does(Deed::Edit, ToolStatus::Done),
            does(Deed::Read, ToolStatus::Done),
            does(Deed::Edit, ToolStatus::Error),
        ];
        assert_eq!(pieces(&parts, &[], true), [Piece::Run(vec![0, 1, 2, 3])]);
        assert_eq!(pieces(&parts, &[], false), [Piece::Run(vec![0]), Piece::Run(vec![1]), Piece::Run(vec![2, 3])]);
    }

    #[test]
    fn a_run_says_how_many_things_of_each_kind_it_did() {
        let edit = |file: &str, status| call(Deed::Edit, json!({ "file_path": file }), status);
        let parts = || {
            vec![
                call(Deed::Command, json!({ "command": "ls" }), ToolStatus::Error),
                edit("a", ToolStatus::Done),
                edit("a", ToolStatus::Done),
                edit("b", ToolStatus::Denied),
                call(Deed::Read, json!({ "file_path": "c" }), ToolStatus::Done),
            ]
        };
        let french = "1 commande exécutée, 1 fichier modifié, tentative de 1 appel et 1 fichier lu";
        assert_eq!(said("fr", parts(), true), french);
        assert_eq!(said("en", parts(), true), "Ran 1 command, changed 1 file, attempted 1 call and read 1 file");
        let mut live = parts();
        live.push(edit("src/d.rs", ToolStatus::Running));
        assert_eq!(said("fr", live.clone(), true), "Modifie d.rs");
        let french = "1 commande exécutée, 1 fichier modifié, tentative de 2 appels et 1 fichier lu";
        assert_eq!(said("fr", live, false), french, "a stop cut the last one");
        let asks = json!({ "command": "ls -l", "description": "Lists the files" });
        assert_eq!(said("en", vec![call(Deed::Command, asks, ToolStatus::Running)], true), "Lists the files");
    }

    #[test]
    fn a_step_at_work_turns_even_when_nothing_says_since_when() {
        let turns = |live: bool| {
            let ctx = egui::Context::default();
            Theme::install(&ctx);
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: Words::of("en") };
                let mut line = Line::new(&set);
                line.time(None, None, live, false);
                let face = Theme::text(Face::Text, TEXT_BODY, set.theme.muted);
                let line = line.end(icon::TERMINAL, "Lists the files", face, 640.0, None);
                line.draw(ui, egui::Id::unique("line"), egui::Pos2::ZERO, &mut Vec::new());
            });
            frame.textures_delta.clear();
            frame.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Path(_)))
        };
        assert_eq!((turns(true), turns(false)), (true, false));
    }

    #[test]
    fn a_run_that_says_what_it_did_is_not_counted() {
        let ran = |summary: &str| {
            let call = Tool { status: ToolStatus::Done, deed: Some(Deed::Command), ..Tool::default() };
            Part::Tool(Tool { summary: Some(summary.into()), ..call })
        };
        assert_eq!(said("en", vec![ran("Built it"), ran("Tested it"), ran("Built it")], true), "Built it · Tested it");
    }
}
