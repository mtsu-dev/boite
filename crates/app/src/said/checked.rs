//! The lines that stand for the times an agent woke and had nothing for the person.

use super::{GAP, Scene, line::Line};
use crate::{
    runs::Fold,
    sheet::{Setter, Sheet},
    texts::Text,
    theme::icon,
    words::Words,
};
use api::{Time, messages::Part};
use egui::{Vec2, vec2};

const CHECKED: Text = Text("Checked: {}", "Vérifié\u{a0}: {}");
const CHECKED_NOTHING: Text = Text("Checked, nothing to report", "Vérifié, rien à signaler");
const CHECKED_TIMES: Text = Text("Checked {} times: {why}", "Vérifié {} fois\u{a0}: {why}");
const CHECKED_LAST: Text = Text("Checked {} times, last: {why}", "Vérifié {} fois, en dernier\u{a0}: {why}");
const CHECKED_TIMES_NOTHING: Text = Text("Checked {} times, nothing to report", "Vérifié {} fois, rien à signaler");
const SHOW_SERIES: Text = Text("Show each check", "Afficher chaque vérification");
const HIDE_SERIES: Text = Text("Fold these checks", "Replier ces vérifications");
const SHOW_TURN: Text = Text("Show the whole turn", "Voir tout le tour");
const HIDE_TURN: Text = Text("Fold this turn", "Replier ce tour");
const SUMMARIZED: Text = Text("older messages summarized", "anciens messages résumés");
const SUMMARIZED_TO: Text = Text("summarized {} → {to}", "résumé {} → {to}");
/// No wider than this, the words take the room of the rules around them.
const NARROW: f32 = 400.0;

/// Such a line.
#[derive(Clone, Debug, PartialEq, Hash)]
pub(super) struct Row {
    pub fold: Fold,
    pub is_open: bool,
    /// What the last one looked at. Empty when it did not say.
    pub reason: String,
    pub times: Times,
    /// When the last one began, in milliseconds.
    pub at: i64,
    /// It says so.
    pub is_dated: bool,
    pub summaries: Vec<Summary>,
}

/// How many of them a line stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Times {
    Once,
    /// All of them said the same.
    Same(usize),
    /// What the line says is of the last one.
    Last(usize),
}

/// A summary of the older messages: how many tokens they were, and how many are left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Summary(Option<u64>, Option<u64>);

impl Summary {
    pub fn said(self, words: &Words) -> String {
        match (self.0, self.1) {
            (Some(pre), Some(post)) => words.fill(SUMMARIZED_TO, words.short(pre)).replace("{to}", &words.short(post)),
            _ => words.say(SUMMARIZED).into(),
        }
    }
}

pub(super) const fn summary(part: &Part) -> Option<Summary> {
    match part {
        Part::Compaction { pre_tokens, post_tokens, .. } => Some(Summary(*pre_tokens, *post_tokens)),
        _ => None,
    }
}

impl Row {
    fn says(&self, words: &Words) -> String {
        let is_told = !self.reason.is_empty();
        let count = |text: Text, count: usize| words.fill(text, count).replace("{why}", &self.reason);
        match self.times {
            Times::Once if is_told => words.fill(CHECKED, &self.reason),
            Times::Once => words.say(CHECKED_NOTHING).into(),
            Times::Same(times) if is_told => count(CHECKED_TIMES, times),
            Times::Last(times) if is_told => count(CHECKED_LAST, times),
            Times::Same(times) | Times::Last(times) => count(CHECKED_TIMES_NOTHING, times),
        }
    }

    const fn hint(&self) -> Text {
        match (self.times, self.is_open) {
            (Times::Once, true) => HIDE_TURN,
            (Times::Once, false) => SHOW_TURN,
            (_, true) => HIDE_SERIES,
            (_, false) => SHOW_SERIES,
        }
    }

    fn draw(&self, set: &Setter, width: f32) -> Sheet {
        let mut line = Line::new(set);
        line.icon(0.0, icon::CIRCLE_CHECK, set.theme.subtle);
        let mut name = self.says(set.words);
        // What stands after the words, and the arrow.
        let after = 60.0 + if self.is_dated { 80.0 } else { 0.0 } + 170.0 * self.summaries.len() as f32;
        line.clip(6.0, &name, set.theme.muted, width - after);
        for made in &self.summaries {
            let made = made.said(set.words);
            line.icon(8.0, icon::FOLD, set.theme.subtle);
            line.words(4.0, &made, set.theme.subtle);
            name.extend([" · ", &made]);
        }
        if self.is_dated {
            line.words(8.0, &set.words.moment(Time(self.at)), set.theme.subtle);
        }
        let opens = Some((self.is_open, self.fold));
        let mut sheet = Sheet::default();
        if width > NARROW {
            sheet = line.ruled(width, &name, opens);
        } else {
            line.put(&mut sheet, 6.0, &name, opens);
        }
        sheet.hint(set.words.say(self.hint()));
        sheet
    }
}

/// The lines over a message: the one of a series, and its own.
pub(super) fn lines(scene: &Scene, rows: &[Row]) -> Sheet {
    let mut sheet = Sheet::default();
    for row in rows {
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        sheet.place(&row.draw(scene.set, scene.width), Vec2::new(0.0, top));
    }
    sheet.size = vec2(scene.width, sheet.size.y);
    sheet
}
