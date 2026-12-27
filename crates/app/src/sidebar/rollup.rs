//! What a fold says of the conversations it hides: the most urgent state among them, and how many are in it.

use crate::{
    order::{Awaited, Row, State},
    sheet::{Setter, meta},
    state,
    texts::Text,
    theme::{Face, TEXT_META, Theme},
    words::Words,
};
use egui::{Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rollup {
    pub state: State,
    pub count: usize,
}

/// The user's turn, then a failure, then work, then work that waits for its turn. What rests says nothing.
fn rank(state: State) -> Option<u8> {
    Some(match state {
        State::Waits => 0,
        State::Failed => 1,
        State::Stopped => 2,
        State::Works => 3,
        State::Awaits(Awaited::Crew) => 4,
        State::Awaits(Awaited::Monitor) => 5,
        State::Awaits(Awaited::Shell | Awaited::Agent | Awaited::Workflow | Awaited::Other) => 6,
        State::Awaits(Awaited::Checks) => 7,
        State::Queued => 8,
        State::New | State::Rests => return None,
    })
}

impl Rollup {
    pub fn of<'a>(rows: impl Iterator<Item = &'a Row>) -> Option<Self> {
        let ranks: Vec<_> = rows.filter_map(|row| Some((rank(row.state)?, row.state))).collect();
        let (first, state) = *ranks.iter().min_by_key(|(rank, _)| *rank)?;
        Some(Self { state, count: ranks.iter().filter(|(rank, _)| *rank == first).count() })
    }

    pub fn said(self, words: &Words) -> String {
        let said = match self.count {
            1 => words.say(Text("1 conversation: {}", "1 conversation : {}")),
            _ => words.say(Text("{count} conversations: {}", "{count} conversations : {}")),
        };
        said.replace("{count}", &self.count.to_string()).replacen("{}", words.state(self.state).unwrap_or_default(), 1)
    }

    /// How wide it is: its mark, and its count when there are several.
    pub fn wide(self, set: &Setter) -> f32 {
        if self.count > 1 { 16.0 + self.number(set).size().x } else { 12.0 }
    }

    fn number(self, set: &Setter) -> std::sync::Arc<egui::Galley> {
        let theme = set.theme;
        let bold = |ink| set.line(self.count.to_string(), Theme::text(Face::Title, TEXT_META, ink), f32::INFINITY);
        match self.state {
            State::Waits => bold(theme.live),
            State::Failed => bold(theme.danger),
            _ => meta(set, self.count.to_string(), theme.muted),
        }
    }

    /// Draws it from `left`.
    pub fn show(self, ui: &Ui, set: &Setter, id: Id, left: Pos2) {
        state::mark(ui, set, self.state, left + vec2(6.0, 0.0));
        if self.count > 1 {
            let number = self.number(set);
            ui.painter().galley(pos2(left.x + 16.0, left.y - number.size().y / 2.0), number, set.theme.muted);
        }
        let place = Rect::from_min_size(left - vec2(0.0, 9.0), vec2(self.wide(set), 18.0));
        let said = self.said(set.words);
        let heard = ui.interact(place, id, Sense::hover());
        heard.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        heard.on_hover_text(said);
    }
}
