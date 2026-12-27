//! One step of an agent: its line, and the card under it.

use super::{CARD, Fold, Line, THINKING, card, file, label};
use crate::{
    decision::Verdict,
    diff,
    said::Scene,
    sheet::{Sheet, meta},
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

pub(super) struct Step<'a> {
    pub(super) from: Source,
    part: &'a Part,
    pub(super) about: About,
    pub(super) verdict: Option<Verdict>,
    pub(super) live: bool,
    /// It is open until they fold it.
    unfolded: bool,
}

/// The steps of a run, in a turn that goes on or not. What was asked for a call is said on its line, and one that waits
/// for the person is their card.
pub(super) fn steps<'a>(words: &Words, message: &'a Message, run: &[usize], goes: bool) -> Vec<Step<'a>> {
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
    let step = |index: &usize| {
        let verdict = asked.get(index).copied();
        let part = &parts[*index];
        let live = match part {
            Part::Tool(call) => call.status == ToolStatus::Running,
            Part::Thinking(thought) => {
                message.streams() && *index + 1 == parts.len() && thought.finished_at.flatten().is_none()
            }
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
            // What the person ran themselves is there to be read.
            unfolded: matches!(part, Part::Tool(call) if call.user_run.is_some()),
        })
    };
    run.iter().filter_map(step).collect()
}

impl Step<'_> {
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

    /// What it did, or does: `A lu creer.ts`. A command is itself.
    pub(super) fn says(&self, words: &Words) -> String {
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

    pub(super) fn line(&self, scene: &Scene, (tally, alone): (bool, bool), width: f32) -> Sheet {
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
                let made = call.documents.len();
                let made = (made > 0).then(|| set.words.fill(DOCUMENTS[usize::from(made > 1)], made));
                match (count, made) {
                    (Some(count), _) => line.add(8.0, meta(set, count, theme.suggestion)),
                    (None, Some(made)) => line.badge(8.0, &made),
                    _ => {}
                }
            }
            (changed, _) if tally => line.add(8.0, diff::tally(set, changed)),
            _ => {}
        }
        line.verdict(self.verdict);
        if let Some(call) =
            self.call().filter(|_| self.failed() && self.verdict.is_none_or(|verdict| verdict == Verdict::Allowed))
        {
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
    pub(super) fn card(&self, scene: &Scene, width: f32) -> Option<Sheet> {
        card(scene, self.from, width - CARD - 4.0).filter(|_| self.is_open(scene.folds))
    }
}
