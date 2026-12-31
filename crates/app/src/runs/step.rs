//! One step of an agent: its line, and the card under it.

use super::{CARD, Fold, Line, THINKING, card, label, now::gist};
use crate::{
    decision::Verdict,
    diff,
    said::Scene,
    sheet::{Setter, Sheet, meta},
    store::Message,
    texts::{DENIED, FAILED, Text},
    theme::{Face, TEXT_META, Theme, icon},
    tool::{self, About},
    words::Words,
    work::Source,
};
use api::{
    Time,
    messages::{Part, Tool, ToolStatus},
    steps::Deed,
};
use std::{
    collections::{HashMap, HashSet},
    slice,
};

/// What a tool gave to look at.
const DOCUMENTS: [Text; 2] = [Text("{} doc", "{} doc"), Text("{} docs", "{} docs")];
const EXIT_CODE: Text = Text("Exit code {}", "Code de sortie {}");
/// Those that go on beside the one that a line names.
const BESIDES: [Text; 2] = [Text("and {} more", "et {} autre"), Text("and {} more", "et {} autres")];

pub(super) struct Step<'a> {
    pub(super) from: Source,
    part: &'a Part,
    pub(super) about: About,
    pub(super) verdict: Option<Verdict>,
    pub(super) live: bool,
    /// It is open until they fold it.
    unfolded: bool,
}

/// Where the line of a step stands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stands {
    /// Among those of its run, once a person opened them, in a turn that shows all its work or not.
    Among { works: bool },
    /// The only one of its run. It says how much it changed unless its turn does, on the same line.
    Alone { tally: bool },
    /// Where its turn is at, and how many others go on beside it.
    Now(usize),
}

/// A part that is a step: what was decided of it, and whether it goes on.
#[derive(Clone, Copy)]
pub(super) struct Found {
    pub(super) at: usize,
    verdict: Option<Verdict>,
    pub(super) live: bool,
}

/// The steps of a run, in a turn that goes on or not. What was asked for a call is said on its line, and one that waits
/// for the person is their card.
pub(super) fn found(message: &Message, run: &[usize], goes: bool) -> Vec<Found> {
    let parts = &message.parts;
    let mut asked = HashMap::new();
    for at in run {
        let Part::Permission { tool_name, decision, unanswered, .. } = &parts[*at] else {
            continue;
        };
        let fits = |call: &&usize| {
            matches!(&parts[**call], Part::Tool(tool) if tool.name == *tool_name) && !asked.contains_key(*call)
        };
        let call = run.iter().filter(|call| *call < at).rfind(fits).or_else(|| run.iter().find(fits));
        asked.insert(*call.unwrap_or(at), Verdict::of(*decision, *unanswered));
    }
    let step = |at: &usize| {
        let verdict = asked.get(at).copied();
        let live = match &parts[*at] {
            Part::Tool(call) => call.status == ToolStatus::Running,
            Part::Thinking(thought) => {
                message.streams() && *at + 1 == parts.len() && thought.finished_at.flatten().is_none()
            }
            _ => false,
        };
        let shown = !matches!(parts[*at], Part::Permission { .. }) || verdict.is_some();
        // What a stop cut may never have said that it ended.
        (shown && verdict != Some(None)).then(|| Found { at: *at, verdict: verdict.flatten(), live: live && goes })
    };
    run.iter().filter_map(step).collect()
}

impl<'a> Step<'a> {
    pub(super) fn of(words: &Words, message: &'a Message, found: Found) -> Self {
        let part = &message.parts[found.at];
        Self {
            from: (message.head.id, found.at),
            part,
            about: tool::about(words, &message.parts, found.at),
            verdict: found.verdict,
            live: found.live,
            // What the person ran themselves is there to be read.
            unfolded: matches!(part, Part::Tool(call) if call.user_run.is_some()),
        }
    }

    pub(super) const fn call(&self) -> Option<&Tool> {
        if let Part::Tool(call) = self.part { Some(call) } else { None }
    }

    pub(super) fn failed(&self) -> bool {
        self.call().is_some_and(|call| matches!(call.status, ToolStatus::Error | ToolStatus::Denied))
    }

    /// What was decided of a call that is not there, with the name of its tool.
    pub(super) fn answered(&self) -> Option<(Verdict, &str)> {
        let Part::Permission { tool_name, .. } = self.part else { return None };
        Some((self.verdict?, tool_name))
    }

    fn is_open(&self, folds: &HashSet<Fold>) -> bool {
        folds.contains(&Fold::Step(self.from)) != self.unfolded
    }

    /// Has what changed a file open.
    pub(super) fn unfold(&mut self) {
        self.unfolded |= self.call().is_some_and(tool::edits);
    }

    pub(super) const fn times(&self) -> (Option<Time>, Option<Time>) {
        match self.part {
            Part::Tool(call) => (call.started_at, call.finished_at),
            Part::Thinking(thought) => (thought.started_at, thought.finished_at.flatten()),
            _ => (None, None),
        }
    }

    pub(super) fn mark(&self) -> char {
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

    /// What it did, or does: `A lu creer.ts`. A command is itself, once it is written.
    pub(super) fn says(&self, words: &Words) -> String {
        let name = &self.about.name;
        let Some(call) = self.call() else {
            return if name.is_empty() { words.say(THINKING) } else { name.trim_end_matches('.') }.into();
        };
        match tool::deed(call) {
            Deed::Command if tool::command(call).is_some() => name.clone(),
            Deed::Other => tool::title(call),
            _ => tool::says(words, call, !self.live),
        }
    }

    /// A thought, in two lines of it at most, and how long it took where nothing else says that.
    pub(super) fn thought(&self, scene: &Scene, says: &str, timed: bool, width: f32) -> Sheet {
        let opens = tool::opens(self.part).then(|| (self.is_open(scene.folds), Fold::Step(self.from)));
        let all = matches!(self.part, Part::Thinking(thought) if thought.text_deferred != Some(true)
            && thought.text.split_whitespace().eq(says.split_whitespace()));
        let mut line = Line::new(scene.set);
        if timed {
            let (from, to) = self.times();
            line.time(from, to, false, true);
        }
        line.end_on_two(self.mark(), (says, all), width, opens)
    }

    pub(super) fn line(&self, scene: &Scene, stands: Stands, width: f32) -> Sheet {
        let Scene { set, folds, .. } = *scene;
        let theme = set.theme;
        let (alone, now) = (matches!(stands, Stands::Alone { .. }), matches!(stands, Stands::Now(_)));
        if let (Part::Thinking(thought), Stands::Among { works: true }) = (self.part, stands)
            && let Some(says) = gist(thought, false).filter(|_| !self.live)
        {
            return self.thought(scene, &says, true, width);
        }
        let command = self.call().filter(|call| tool::deed(call) == Deed::Command);
        // It is read in its card: alone it is only counted, except while it runs or when the person ran it.
        let counted = alone && !self.live && command.is_some_and(|call| call.user_run.is_none());
        // What runs alone says what it does, in words: the command is under it once it is open.
        let told = now || alone && self.live;
        let mono = command.is_some_and(|call| tool::command(call).is_some()) && !counted && !told;
        let ink = if self.live && !now { theme.accent } else { theme.muted };
        let face =
            if mono { Theme::text(Face::Mono, diff::CODE, ink) } else { Theme::text(Face::Text, TEXT_META, ink) };
        let says = match self.call() {
            // The words of a thought are over it.
            None if now => set.words.say(THINKING).into(),
            // It keeps its words until another takes its place.
            Some(call) if now => tool::is_for(call).unwrap_or_else(|| tool::says(set.words, call, !self.live)),
            _ if counted || told => label(set.words, slice::from_ref(self)),
            _ => self.says(set.words),
        };
        let mut line = Line::new(set);
        self.made(&mut line, set, stands);
        line.verdict(self.verdict);
        self.wrong(&mut line, set);
        let (from, to) = self.times();
        line.time(from, to, self.live, true);
        // What a thought opens on is under its words.
        let opens = tool::opens(self.part) && !(now && self.call().is_none());
        line.end(self.mark(), &says, face, width, opens.then(|| (self.is_open(folds), Fold::Step(self.from))))
    }

    /// What it read, made or changed, and how many go on beside it.
    fn made(&self, line: &mut Line, set: &Setter, stands: Stands) {
        match (self.about.changed, self.call()) {
            ((0, 0), Some(call)) if tool::deed(call) != Deed::Command => {
                let count = call.lines.filter(|lines| *lines > 0).map(|lines| set.words.lines(lines));
                let made = call.documents.len();
                let made = (made > 0).then(|| set.words.fill(DOCUMENTS[usize::from(made > 1)], made));
                match (count, made) {
                    (Some(count), _) => line.add(8.0, meta(set, count, set.theme.suggestion)),
                    (None, Some(made)) => line.badge(8.0, &made),
                    _ => {}
                }
            }
            (changed, _) if stands != (Stands::Alone { tally: false }) => line.add(8.0, diff::tally(set, changed)),
            _ => {}
        }
        if let Stands::Now(others @ 1..) = stands {
            let others = set.words.fill(BESIDES[usize::from(others > 1)], others);
            line.tells = format!(" {others}");
            line.add(8.0, meta(set, others, set.theme.muted));
        }
    }

    /// Why it did not work, unless what was decided of it says so.
    fn wrong(&self, line: &mut Line, set: &Setter) {
        let is_told = !self.verdict.is_none_or(|verdict| verdict == Verdict::Allowed);
        let Some(call) = self.call().filter(|_| self.failed() && !is_told) else { return };
        let why = match (call.status, call.exit_code) {
            (ToolStatus::Denied, _) => set.words.say(DENIED).into(),
            (_, Some(code)) if code != 0 => set.words.fill(EXIT_CODE, code),
            _ => set.words.say(FAILED).into(),
        };
        line.dot(set.theme.danger);
        line.add(6.0, meta(set, why, set.theme.muted));
    }

    /// What it opens on, once it is.
    pub(super) fn card(&self, scene: &Scene, width: f32) -> Option<Sheet> {
        card(scene, self.from, width - CARD - 4.0).filter(|_| self.is_open(scene.folds))
    }
}
