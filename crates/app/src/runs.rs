//! What an agent did between two things it said: one line, which opens on each step, and a step on what came of it.

use crate::{
    app::Order,
    diff, edits,
    said::Scene,
    sheet::{Look, Setter, Sheet, meta},
    store::Message,
    texts::{DENIED, FAILED, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    tool::{self, About},
    words::Words,
    work::Source,
};
use api::{
    Time, TurnId,
    messages::{Decision, Part, Thinking, Tool, ToolStatus},
    steps::Deed,
};
use egui::{Align2, Color32, Galley, Pos2, Rect, TextFormat, pos2, vec2};
use std::{
    collections::{HashMap, HashSet},
    slice,
    sync::Arc,
};

const EXIT_CODE: Text = Text("Exit code {}", "Code de sortie {}");
const THINKING: Text = Text("Thinking", "Réflexion");
const GRANTED: Text = Text("Allowed", "Autorisé");

pub const LINE: f32 = 30.0;
pub const MIDDLE: f32 = LINE / 2.0;
/// Where the words of a line start, after its icon.
const WORDS: f32 = 33.0;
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
    Team(TurnId),
}

/// What a message is made of: something that was said, or steps without a word between them.
#[derive(Debug, PartialEq)]
pub enum Piece {
    Part(usize),
    Run(Vec<usize>),
}

pub fn pieces(parts: &[Part]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let step = match part {
            Part::Text(text) if text.text.trim().is_empty() => continue,
            Part::Thinking(thought) if !shows(thought) => continue,
            Part::Thinking(_) | Part::Tool(_) | Part::Permission { .. } => true,
            _ => false,
        };
        match pieces.last_mut() {
            Some(Piece::Run(run)) if step => run.push(index),
            _ if step => pieces.push(Piece::Run(vec![index])),
            _ => pieces.push(Piece::Part(index)),
        }
    }
    pieces
}

/// A thought nobody wrote down shows once it lasts.
fn shows(thought: &Thinking) -> bool {
    let lasts = |from: Time| thought.finished_at.is_none_or(|to| to.0 - from.0 >= SOON);
    thought.title.is_some() || !thought.text.trim().is_empty() || thought.started_at.is_some_and(lasts)
}

struct Step<'a> {
    from: Source,
    part: &'a Part,
    about: About,
    verdict: Option<Decision>,
    live: bool,
}

/// The steps of a run, in a turn that goes on or not. What was asked for a call is said on its line, and one that waits
/// for the person is their card.
fn steps<'a>(words: &Words, message: &'a Message, run: &[usize], goes: bool) -> Vec<Step<'a>> {
    let parts = &message.parts;
    let mut asked = HashMap::new();
    for at in run {
        let Part::Permission { tool_name, decision, .. } = &parts[*at] else {
            continue;
        };
        let fits = |call: &&usize| {
            matches!(&parts[**call], Part::Tool(tool) if tool.name == *tool_name) && !asked.contains_key(*call)
        };
        let call = run.iter().filter(|call| *call < at).rfind(fits).or_else(|| run.iter().find(fits));
        asked.insert(*call.unwrap_or(at), *decision);
    }
    let step = |index: &usize| {
        let verdict = asked.get(index).copied();
        let part = &parts[*index];
        let live = match part {
            Part::Tool(call) => call.status == ToolStatus::Running,
            Part::Thinking(thought) => message.streams() && *index + 1 == parts.len() && thought.finished_at.is_none(),
            _ => verdict.is_some(),
        };
        let shown = !matches!(part, Part::Permission { .. }) || verdict.is_some();
        (shown && verdict != Some(None)).then(|| Step {
            from: (message.head.id, *index),
            part,
            about: tool::about(words, parts, *index),
            verdict: verdict.flatten(),
            // What a stop cut may never have said that it ended.
            live: live && goes && !matches!(part, Part::Permission { .. }),
        })
    };
    run.iter().filter_map(step).collect()
}

impl Step<'_> {
    const fn call(&self) -> Option<&Tool> {
        if let Part::Tool(call) = self.part { Some(call) } else { None }
    }

    fn failed(&self) -> bool {
        self.call().is_some_and(|call| matches!(call.status, ToolStatus::Error | ToolStatus::Denied))
    }

    /// What the person ran themselves is there to be read: it is open until they fold it.
    fn is_open(&self, folds: &HashSet<Fold>) -> bool {
        let own = self.call().is_some_and(|call| call.user_run.is_some());
        folds.contains(&Fold::Step(self.from)) != own
    }

    const fn times(&self) -> (Option<Time>, Option<Time>) {
        match self.part {
            Part::Tool(call) => (call.started_at, call.finished_at),
            Part::Thinking(thought) => (thought.started_at, thought.finished_at),
            _ => (None, None),
        }
    }

    fn mark(&self) -> char {
        match self.call().map(tool::deed) {
            None => icon::BRAIN,
            Some(Deed::Command) => icon::TERMINAL,
            Some(Deed::Read) => icon::FILE_TEXT,
            Some(Deed::Edit) => icon::FILE_PEN,
            Some(Deed::Search) => icon::SEARCH,
            Some(Deed::Web) => icon::GLOBE,
            Some(Deed::Agent) => icon::BOT,
            Some(Deed::Other) => icon::WRENCH,
        }
    }

    /// What it did, or does: `A lu creer.ts`. A command is itself.
    fn says(&self, words: &Words) -> String {
        let name = &self.about.name;
        let Some(call) = self.call() else {
            return if name.is_empty() { words.say(THINKING) } else { name.trim_end_matches('.') }.into();
        };
        let deed = tool::deed(call);
        match (deed, tool::subject(call)) {
            (Deed::Command, _) => name.clone(),
            (Deed::Other, _) => tool::title(call),
            (Deed::Read | Deed::Edit, Some(path)) => {
                format!("{} {}", words.did(deed, !self.live), file(path))
            }
            (_, Some(subject)) => format!("{} {subject}", words.did(deed, !self.live)),
            (_, None) => words.deeds(deed, 1),
        }
    }

    fn line(&self, scene: &Scene, (tally, alone): (bool, bool), width: f32) -> Sheet {
        let Scene { set, folds, .. } = *scene;
        let theme = set.theme;
        let command = self.call().filter(|call| tool::deed(call) == Deed::Command);
        // It is read in its card: alone it is only counted, except while it runs or when the person ran it.
        let counted = alone && !self.live && command.is_some_and(|call| call.user_run.is_none());
        let mono = command.is_some() && !counted;
        let ink = if self.live { theme.accent } else { theme.muted };
        let face =
            if mono { Theme::text(Face::Mono, diff::CODE, ink) } else { Theme::text(Face::Text, TEXT_META, ink) };
        let says = if counted { label(set.words, slice::from_ref(self)) } else { self.says(set.words) };
        let mut line = Line::new(set);
        match (self.about.changed, self.call()) {
            ((0, 0), Some(call)) if tool::deed(call) != Deed::Command => {
                let count = call.lines.filter(|lines| *lines > 0).map(|lines| set.words.lines(lines));
                line.add(8.0, meta(set, count.unwrap_or_default(), theme.suggestion));
            }
            (changed, _) if tally => line.add(8.0, diff::tally(set, changed)),
            _ => {}
        }
        line.verdict(self.verdict);
        if let Some(call) = self.call().filter(|_| self.failed()) {
            let why = match (call.status, call.exit_code) {
                (ToolStatus::Denied, _) => set.words.say(DENIED).into(),
                (_, Some(code)) if code != 0 => set.words.fill(EXIT_CODE, code),
                _ => set.words.say(FAILED).into(),
            };
            line.dot(theme.danger);
            line.add(6.0, meta(set, why, theme.muted));
        }
        let (from, to) = self.times();
        line.time(from, to, self.live, true);
        let opens = tool::opens(self.part).then(|| (self.is_open(folds), Fold::Step(self.from)));
        line.end(self.mark(), &says, face, width, opens)
    }

    /// What it opens on, once it is.
    fn card(&self, scene: &Scene, width: f32) -> Option<Sheet> {
        card(scene, self.from, width - CARD - 4.0).filter(|_| self.is_open(scene.folds))
    }
}

pub fn card(scene: &Scene, from: Source, width: f32) -> Option<Sheet> {
    let part = scene.open.part(from.0, from.1)?;
    tool::card(scene.set, from, part, scene.folds.contains(&Fold::Output(from)), width)
}

pub fn file(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// What follows the words of a line, from their end, and what of it shows only under the pointer.
pub struct Line<'a> {
    set: &'a Setter<'a>,
    sheet: Sheet,
    more: Sheet,
    right: f32,
    /// What an icon says, in words.
    tells: String,
}

impl<'a> Line<'a> {
    pub fn new(set: &'a Setter<'a>) -> Self {
        Self { set, sheet: Sheet::default(), more: Sheet::default(), right: 0.0, tells: String::new() }
    }

    pub fn add(&mut self, gap: f32, galley: Arc<Galley>) {
        if !galley.is_empty() {
            let left = self.right + gap;
            self.right = left + galley.size().x;
            self.sheet.mark(Align2::LEFT_CENTER, pos2(left, MIDDLE), galley);
        }
    }

    fn dot(&mut self, ink: Color32) {
        let place = Rect::from_center_size(pos2(self.right + 11.0, MIDDLE), vec2(6.0, 6.0));
        self.sheet.fill(place, 3, ink, Color32::TRANSPARENT);
        self.right += 14.0;
    }

    fn verdict(&mut self, verdict: Option<Decision>) {
        let (theme, words) = (self.set.theme, self.set.words);
        let (mark, name, ink) = match verdict {
            Some(Decision::Allow) => (icon::ALLOWED, words.say(GRANTED), theme.success),
            Some(Decision::Deny) => (icon::DENIED, words.say(DENIED), theme.danger),
            None => return,
        };
        self.add(8.0, self.set.icon(mark, 13.0, ink));
        self.add(4.0, meta(self.set, name, ink));
    }

    /// How long it took, or a clock and an arc while it goes on.
    fn time(&mut self, from: Option<Time>, to: Option<Time>, live: bool, open: bool) {
        let Some(from) = from else { return };
        let (set, left) = (self.set, self.right + 8.0);
        if live {
            self.sheet.clock(set, Align2::LEFT_CENTER, pos2(left, MIDDLE), from, true);
            // As wide as an hour in digits, for what follows to stay in place.
            self.right = left + 90.0;
        } else if let Some(to) = to.filter(|to| to.0 - from.0 >= SOON) {
            let time = meta(set, set.words.lasted((to.0 - from.0) as f32 / 1000.0), set.theme.muted);
            self.right = left + time.size().x;
            let sheet = if open { &mut self.sheet } else { &mut self.more };
            sheet.mark(Align2::LEFT_CENTER, pos2(left, MIDDLE), time);
        }
    }

    /// The whole line: its words take what room the rest leaves. It is pressed when there is something to open.
    pub fn end(mut self, mark: char, says: &str, face: TextFormat, width: f32, opens: Option<(bool, Fold)>) -> Sheet {
        let (mut line, set) = (Sheet::default(), self.set);
        let after = if opens.is_some() { 28.0 } else { 0.0 };
        let words = set.line(says, face, width - WORDS - self.right - after);
        let by = vec2(WORDS + words.size().x, 0.0);
        if let Some((open, _)) = opens {
            let chevron = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
            let at = pos2(self.right + 14.0, MIDDLE);
            self.more.mark(Align2::CENTER_CENTER, at, set.icon(chevron, 12.0, set.theme.muted));
        }
        let place = Rect::from_min_size(Pos2::ZERO, vec2(by.x + self.right + after, LINE));
        if let Some((_, fold)) = opens {
            line.press(place, format!("{says}{}", self.tells), Look::Bare, Order::Fold(fold));
        }
        line.mark(Align2::CENTER_CENTER, pos2(15.5, MIDDLE), set.icon(mark, 15.0, set.theme.muted));
        line.mark(Align2::LEFT_CENTER, pos2(WORDS, MIDDLE), words);
        line.place(&self.sheet, by);
        let mut more = Sheet::default();
        more.place(&self.more, by);
        line.aside(place, more);
        line.size.y = LINE;
        line
    }
}

/// A run, and what the whole turn changed when its last change is here. Nothing when all of it waits for the person.
pub fn run(scene: &Scene, message: &Message, run: &[usize], width: f32) -> Sheet {
    let turn = message.head.turn_id;
    let goes = scene.open.running().is_some_and(|running| running.id == turn);
    let steps = steps(scene.set.words, message, run, goes);
    let (mut edits, last) = edits::of(scene, turn);
    if last.is_none_or(|(id, index)| id != message.head.id || !run.contains(&index)) {
        edits.clear();
    }
    let room = if edits.is_empty() { width } else { width - 160.0 };
    let mut sheet = match &*steps {
        [] => return Sheet::default(),
        [step] => step.line(scene, (edits.is_empty(), true), room),
        steps => head(scene, steps, room),
    };
    if !edits.is_empty() {
        edits::show(scene, &mut sheet, turn, &edits, width);
    }
    match &*steps {
        [step] => {
            if let Some(card) = step.card(scene, width) {
                under(&mut sheet, &card, CARD);
                sheet.size.y += 8.0;
            }
        }
        steps if scene.folds.contains(&Fold::Run(steps[0].from)) => {
            let top = sheet.size.y + GAP;
            for step in steps {
                under(&mut sheet, &step.line(scene, (true, false), width - IN), IN);
                if let Some(card) = step.card(scene, width - IN) {
                    under(&mut sheet, &card, IN + CARD);
                    sheet.size.y += 8.0;
                }
            }
            let rail = Rect::from_min_max(pos2(15.0, top), pos2(16.0, sheet.size.y + 4.0));
            sheet.fill(rail, 0, scene.set.theme.border, Color32::TRANSPARENT);
            sheet.size.y += GAP;
        }
        _ => {}
    }
    sheet
}

pub fn under(sheet: &mut Sheet, more: &Sheet, left: f32) {
    let top = sheet.size.y + GAP;
    sheet.place(more, vec2(left, top));
}

/// What a run says of all its steps.
fn head(scene: &Scene, steps: &[Step], width: f32) -> Sheet {
    let Scene { set, folds, .. } = *scene;
    let fold = Fold::Run(steps[0].from);
    let open = folds.contains(&fold);
    let live = steps.iter().rfind(|step| step.live);
    let last = steps.iter().rfind(|step| step.call().is_some());
    let says = label(set.words, steps);
    let mut line = Line::new(set);
    let from = steps.iter().filter_map(|step| step.times().0).min_by_key(|from| from.0);
    let to = steps.iter().filter_map(|step| step.times().1).max_by_key(|to| to.0);
    line.time(from, to, live.is_some(), open);
    let verdicts: Vec<_> = steps.iter().filter_map(|step| step.verdict).collect();
    let denied = verdicts.iter().find(|verdict| **verdict == Decision::Deny);
    line.verdict(denied.or(verdicts.first()).copied());
    let failed = steps.iter().filter(|step| step.failed()).count();
    if failed > 0 {
        line.add(8.0, set.icon(icon::WARNING, 12.0, set.theme.muted));
        line.add(4.0, meta(set, failed.to_string(), set.theme.muted));
        line.tells = format!(", {}", set.words.issues(failed));
    }
    let mark = live.or(last).map_or(icon::BRAIN, Step::mark);
    line.end(mark, &says, Theme::text(Face::Text, TEXT_BODY, set.theme.muted), width, Some((open, fold)))
}

/// What it does, else what its agent said it did, else how many things of each kind.
fn label(words: &Words, steps: &[Step]) -> String {
    let calls = || steps.iter().filter_map(|step| Some((step, step.call()?)));
    if let Some((step, call)) = calls().rfind(|(step, _)| step.live) {
        let about = call.input.get("description").and_then(|about| about.as_str()?.lines().next());
        let command = tool::deed(call) == Deed::Command;
        return match about.filter(|_| command) {
            Some(about) => about.into(),
            None if command => format!("{} {}", words.did(Deed::Command, false), step.about.name),
            None => step.says(words),
        };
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
    let mut clauses: Vec<(Option<Deed>, usize, Vec<&str>)> = Vec::new();
    for (_, call) in calls() {
        let deed = tool::deed(call);
        let tried = call.status == ToolStatus::Denied || deed == Deed::Edit && call.status != ToolStatus::Done;
        let (kind, file) = ((!tried).then_some(deed), tool::subject(call).filter(|_| deed == Deed::Edit && !tried));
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
    let said = |(kind, count, _): &(Option<Deed>, usize, Vec<&str>)| {
        kind.map_or_else(|| words.tried(*count), |deed| words.deeds(deed, *count))
    };
    words.sentence(&clauses.iter().map(said).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{
        MessageId, ThreadId,
        messages::{Head, MessageState, Role},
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
        label(words, &steps(words, &Message { head, parts, revision: 0, done: 0 }, &run, goes))
    }

    #[test]
    fn what_is_done_without_a_word_between_is_one_run() {
        let thought = |text: &str| Part::Thinking(Thinking { text: text.into(), ..Thinking::default() });
        let read = || call(Deed::Read, json!({ "file_path": "a" }), ToolStatus::Done);
        let parts =
            [thought("Why"), read(), "\n".to_string().into(), read(), "Here".to_string().into(), thought(""), read()];
        assert_eq!(pieces(&parts), [Piece::Run(vec![0, 1, 3]), Piece::Part(4), Piece::Run(vec![6])]);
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
    fn a_run_that_says_what_it_did_is_not_counted() {
        let ran = |summary: &str| {
            let call = Tool { status: ToolStatus::Done, deed: Some(Deed::Command), ..Tool::default() };
            Part::Tool(Tool { summary: Some(summary.into()), ..call })
        };
        assert_eq!(said("en", vec![ran("Built it"), ran("Tested it"), ran("Built it")], true), "Built it · Tested it");
    }
}
