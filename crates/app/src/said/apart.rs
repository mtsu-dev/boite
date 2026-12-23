//! What stands between the messages: a date, an event, an error.

use super::{IN, Scene};
use crate::{
    app::Order,
    sheet::{Look, Setter, Sheet, extent, meta},
    store::Message,
    texts::{RESUME, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::turns::{Resume, ResumeParams, TurnStatus};
use egui::{Align2, Color32, Pos2, Rect, pos2, vec2};

const ERROR_TITLE: Text = Text("The agent couldn't continue", "L'agent n'a pas pu continuer");

/// A line across the conversation that says what became of the messages above it.
pub(super) fn divider(set: &Setter, text: &str, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    let said = set.line(text, Theme::text(Face::Text, TEXT_META, set.theme.muted), width - 60.0);
    let (middle, room) = (12.0, (width - said.size().x) / 2.0 - 14.0);
    for left in [0.0, width - room] {
        let line = Rect::from_min_size(pos2(left, middle), vec2(room, 1.0));
        sheet.fill(line, 0, set.theme.border, Color32::TRANSPARENT);
    }
    sheet.text(pos2(width / 2.0, middle) - said.size() / 2.0, said);
    sheet.size.y = middle * 2.0;
    sheet
}

/// Something that happened, on a line.
pub(super) fn event(set: &Setter, text: &str, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    sheet.text(pos2(0.0, 3.0), set.text(text, Theme::text(Face::Text, TEXT_BODY, set.theme.suggestion), width));
    sheet.size.y += 3.0;
    sheet
}

/// Why the agent stopped, and how it goes on.
pub(super) fn wrong(scene: &Scene, message: &Message, why: &str) -> Sheet {
    let Scene { set, open, .. } = *scene;
    let (theme, width) = (set.theme, scene.width - IN);
    let mut sheet = Sheet::default();
    let last = open.turns.iter().rfind(|turn| turn.started_at.is_some());
    let resumes = last.is_some_and(|turn| turn.id == message.head.turn_id && turn.status == TurnStatus::Error);
    let room = width - if resumes { 200.0 } else { 54.0 };
    let title = set.line(set.words.say(ERROR_TITLE), Theme::text(Face::Title, TEXT_META, theme.foreground), room);
    let why = set.text(why, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    let ground = Rect::from_min_size(Pos2::ZERO, vec2(width, why.size().y + 41.0));
    sheet.fill(ground, RADIUS_LG, theme.surface_2.lerp_to_gamma(theme.danger, 0.1), Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, pos2(20.0, 19.0), set.icon(icon::ALERT, 16.0, theme.danger));
    let right = 38.0 + title.size().x.max(extent(&why, room).x) + 10.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(38.0, 19.0), title);
    sheet.text(pos2(38.0, 30.0), why);
    if resumes {
        let name = meta(set, set.words.say(RESUME), theme.muted);
        let button = Rect::from_min_size(pos2(right, 6.0), vec2(name.size().x + 42.0, 26.0));
        let resume = ResumeParams {
            thread_id: open.thread,
            turn_id: message.head.turn_id,
            model: None,
            effort: None,
            expected_selection_version: None,
        };
        sheet.press(button, set.words.say(RESUME), Look::Outline, Order::tell::<Resume>(resume));
        let mark = set.icon(icon::AGAIN, 13.0, theme.muted);
        sheet.mark(Align2::CENTER_CENTER, button.left_center() + vec2(18.0, 0.0), mark);
        sheet.mark(Align2::LEFT_CENTER, button.left_center() + vec2(31.0, 0.0), name);
    }
    sheet
}
