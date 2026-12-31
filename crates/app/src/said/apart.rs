//! What stands between the messages: a date, an event, an error.

use super::Scene;
use crate::{
    app::Order,
    runs::Fold,
    sheet::{Look, Setter, Sheet, extent, meta},
    store::Message,
    texts::{RESUME, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon, pad},
};
use api::turns::{Resume, ResumeParams, TurnStatus};
use egui::{Align2, Color32, Galley, Pos2, Rect, pos2, vec2};
use std::sync::Arc;

const ATTEMPTS: Text = Text("{} failed attempts", "{} tentatives en échec");
/// The line that unfolds the attempts.
const LINE: f32 = 30.0;
/// The middle of the title of an error, and where what is under it begins.
const FIRST: f32 = 25.0;
const UNDER: f32 = 38.0;
const ERROR_TITLE: Text = Text("The agent couldn't continue", "L'agent n'a pas pu continuer");
const UNREAD: Text = Text("New messages", "Nouveaux messages");

/// A line across the conversation that says what became of the messages above it.
pub(super) fn divider(set: &Setter, text: &str, width: f32) -> Sheet {
    let theme = set.theme;
    ruled(set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), width - 60.0), theme.border, width)
}

/// The line over the first message that nobody read.
pub(super) fn unread(set: &Setter, width: f32) -> Sheet {
    let theme = set.theme;
    ruled(
        set.line(set.words.say(UNREAD), Theme::text(Face::Title, TEXT_META, theme.accent_text), width),
        theme.accent,
        width,
    )
}

fn ruled(said: Arc<Galley>, ink: Color32, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    let (middle, room) = (12.0, (width - said.size().x) / 2.0 - 14.0);
    for left in [0.0, width - room] {
        let line = Rect::from_min_size(pos2(left, middle), vec2(room, 1.0));
        sheet.fill(line, 0, ink, Color32::TRANSPARENT);
    }
    sheet.note(pos2(width / 2.0, middle) - said.size() / 2.0, said);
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
    let (theme, width) = (set.theme, scene.width);
    let mut sheet = Sheet::default();
    let last = open.turns.iter().rfind(|turn| turn.started_at.is_some());
    let resumes = last.is_some_and(|turn| turn.id == message.head.turn_id && turn.status == TurnStatus::Error);
    let room = width - if resumes { 212.0 } else { pad::WORDS + pad::IN };
    let title = set.line(set.words.say(ERROR_TITLE), Theme::text(Face::Title, TEXT_META, theme.foreground), room);
    let why = set.text(set.words.kept(why), Theme::text(Face::Text, TEXT_META, theme.muted), room);
    let past = scene.failed.map(|first| history(scene, message, first, width)).unwrap_or_default();
    let ground = Rect::from_min_size(Pos2::ZERO, vec2(width, UNDER + why.size().y + pad::IN - 4.0 + past.size.y));
    sheet.fill(ground, RADIUS_LG, theme.surface_2.lerp_to_gamma(theme.danger, 0.1), Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, pos2(pad::SIGN, FIRST), set.icon(icon::ALERT, 16.0, theme.danger));
    let right = pad::WORDS + title.size().x.max(extent(&why, room).x) + 14.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(pad::WORDS, FIRST), title);
    let under = UNDER + why.size().y + 6.0;
    sheet.text(pos2(pad::WORDS, UNDER), why);
    if resumes {
        let name = meta(set, set.words.say(RESUME), theme.muted);
        let button = Rect::from_min_size(pos2(right, FIRST - 15.0), vec2(name.size().x + 44.0, 30.0));
        let resume = ResumeParams {
            thread_id: open.thread,
            turn_id: message.head.turn_id,
            model: None,
            effort: None,
            expected_selection_version: None,
        };
        sheet.press(button, set.words.say(RESUME), Look::Outline, Order::tell::<Resume>(resume));
        let mark = set.icon(icon::AGAIN, 13.0, theme.muted);
        sheet.mark(Align2::CENTER_CENTER, button.left_center() + vec2(19.0, 0.0), mark);
        sheet.mark(Align2::LEFT_CENTER, button.left_center() + vec2(32.0, 0.0), name);
    }
    sheet.place(&past, vec2(0.0, under));
    sheet.size.y = ground.height();
    sheet
}

/// The attempts that failed before this one and with it: how many and from when to when, then each of them.
fn history(scene: &Scene, message: &Message, first: usize, width: f32) -> Sheet {
    let Scene { set, open, folds, .. } = *scene;
    let theme = set.theme;
    let last = open.messages.iter().position(|other| other.head.id == message.head.id).unwrap_or(first);
    let attempts = scene.shapes.attempts(open, first..last + 1);
    let fold = Fold::Failures(open.messages[first].head.turn_id);
    let unfolded = folds.contains(&fold);
    let mut sheet = Sheet::default();
    let place = Rect::from_min_size(pos2(8.0, 0.0), vec2(width - 16.0, LINE));
    let name = set.words.fill(ATTEMPTS, attempts.len());
    sheet.press(place, &*name, Look::Bare, Order::Fold(fold));
    let mark = set.icon(if unfolded { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 14.0, theme.muted);
    sheet.mark(Align2::CENTER_CENTER, pos2(pad::SIGN, LINE / 2.0), mark);
    sheet.mark(Align2::LEFT_CENTER, pos2(pad::WORDS, LINE / 2.0), meta(set, name, theme.muted));
    let clock = |message: &Message| set.words.clock(message.head.created_at);
    let range = format!("{} - {}", clock(attempts[0].0), clock(message));
    sheet.mark(Align2::RIGHT_CENTER, pos2(width - pad::IN, LINE / 2.0), meta(set, range, theme.muted));
    sheet.size = vec2(width, LINE);
    for (attempt, why) in attempts.iter().filter(|_| unfolded) {
        let top = sheet.size.y + 6.0;
        let time = meta(set, clock(attempt), theme.subtle);
        let left = pad::WORDS + time.size().x.max(60.0) + 10.0;
        let why =
            set.text(set.words.kept(why), Theme::text(Face::Text, TEXT_META, theme.muted), width - left - pad::IN);
        let bottom = top + why.size().y;
        sheet.note(pos2(pad::WORDS, top), time);
        sheet.text(pos2(left, top), why);
        sheet.size = vec2(width, bottom);
    }
    sheet.size.y += 8.0;
    sheet
}
