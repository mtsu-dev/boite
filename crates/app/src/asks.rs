//! What waits on a person: a permission, as a card in the conversation, and a question, above the box they type in.

use crate::{
    app::Order,
    sheet::{Look, Setter, Sheet, meta},
    store::Request,
    theme::{Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
    tool,
    words::Words,
};
use api::{
    messages::{Decision, Tool},
    permissions::{self, Permission},
    questions::{Question, SkipParams},
};
use egui::{Align2, Color32, CornerRadius, Rect, Vec2, pos2, vec2};

/// The call an agent waits to make, in a line.
pub fn call(asked: &Permission) -> String {
    tool::title(&Tool { name: asked.tool_name.clone(), input: asked.input.clone(), ..Tool::default() })
}

/// What a person is asked, in a line.
pub fn about(words: &Words, asked: &Request) -> String {
    match asked {
        Request::Question(asked) => words.answer_what(&asked.text),
        Request::Permission(asked) => words.allow_what(&call(asked)),
    }
}

/// The call an agent waits to make, and the answers to it.
pub fn permission(set: &Setter, asked: &Permission, width: f32) -> Sheet {
    let theme = set.theme;
    let command = set.text(call(asked), Theme::text(Face::Mono, TEXT_META, theme.foreground), width - 48.0);
    let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, command.size().y + 116.0));
    let foot = ground.bottom() - 47.0;

    let mut sheet = Sheet::default();
    sheet.fill(ground, RADIUS_LG, theme.card, theme.border);
    let floor = CornerRadius { sw: RADIUS_LG, se: RADIUS_LG, ..CornerRadius::ZERO };
    let floor_rect = Rect::from_min_max(pos2(1.0, foot), ground.max - Vec2::splat(1.0));
    sheet.fill(floor_rect, floor, theme.hover.gamma_multiply(0.5), Color32::TRANSPARENT);
    let line = Rect::from_min_size(pos2(1.0, foot), vec2(width - 2.0, 1.0));
    sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);

    let tile = Rect::from_min_size(pos2(13.0, 8.0), Vec2::splat(26.0));
    sheet.fill(tile, RADIUS_SM, theme.live_soft, Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, tile.center(), set.icon(icon::TERMINAL, 15.0, theme.live));
    let state = meta(set, set.words.waiting_approval, theme.muted);
    let dot = pos2(width - 13.0 - state.size().x - 9.0, 20.5);
    sheet.fill(Rect::from_center_size(dot, Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
    sheet.mark(Align2::RIGHT_CENTER, pos2(width - 13.0, 20.5), state);
    let title = asked.description.as_deref().unwrap_or(&asked.tool_name);
    let title = set.line(title, Theme::text(Face::Title, TEXT_BODY, theme.foreground), dot.x - 60.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(47.0, 20.5), title);

    let well = Rect::from_min_max(pos2(13.0, 40.5), pos2(width - 13.0, foot - 12.0));
    sheet.fill(well, RADIUS_SM, theme.surface_2, theme.border);
    sheet.text(well.min + vec2(11.0, 8.0), command);

    let middle = foot + 24.0;
    let mut right = width - 13.0;
    for (name, look, decision, always) in [
        (set.words.allow_once, Look::Primary, Decision::Allow, false),
        (set.words.always_allow, Look::Outline, Decision::Allow, true),
        (set.words.deny, Look::Outline, Decision::Deny, false),
    ] {
        let answer = permissions::AnswerParams { request_id: asked.id, decision, always };
        right = sheet.button(set, right, middle, name, look, Order::Decide(answer)) - 8.0;
    }
    sheet
}

/// The question at the top of the box, with what can be picked. `picked` are the options chosen so far.
pub fn question(set: &Setter, asked: &Question, picked: &[String], width: f32) -> Sheet {
    let theme = set.theme;
    let title = set.text(&asked.text, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), width - 80.0);
    let mut sheet = Sheet::default();
    sheet.fill(Rect::from_center_size(pos2(22.0, 26.0), Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
    let mut top = 14.0 + title.size().y;
    sheet.text(pos2(38.0, 14.0), title);
    for (number, option) in asked.options.iter().enumerate() {
        let on = picked.contains(&option.id);
        let label = set.line(&option.label, Theme::text(Face::Text, TEXT_BODY, theme.foreground), width - 80.0);
        let about = option
            .description
            .as_ref()
            .map(|about| set.text(about, Theme::text(Face::Text, TEXT_META, theme.subtle), width - 80.0));
        let height = 34.0 + about.as_ref().map_or(0.0, |about| about.size().y);
        let row = Rect::from_min_size(pos2(14.0, top + 6.0), vec2(width - 28.0, height));
        if on {
            sheet.fill(row, RADIUS_MD, theme.accent_soft, theme.accent_edge);
        }
        sheet.press(row, &option.label, Look::Bare, Order::Pick(option.id.clone()));
        // The key that chooses it.
        let key = Rect::from_center_size(pos2(34.0, row.top() + 17.0), Vec2::splat(22.0));
        let (ground, ink) = if on { (theme.accent, theme.accent_ink) } else { (theme.surface_2, theme.subtle) };
        sheet.fill(key, RADIUS_SM, ground, if on { theme.accent } else { theme.edge });
        let digit = set.line((number + 1).to_string(), Theme::text(Face::Title, TEXT_META, ink), f32::INFINITY);
        sheet.mark(Align2::CENTER_CENTER, key.center(), digit);
        sheet.mark(Align2::LEFT_CENTER, pos2(56.0, row.top() + 17.0), label);
        if let Some(about) = about {
            sheet.mark(Align2::LEFT_TOP, pos2(56.0, row.top() + 28.0), about);
        }
        top = row.bottom();
    }
    let skip = Order::Skip(SkipParams { thread_id: asked.thread_id, question_id: asked.id });
    sheet.button(set, width - 14.0, top + 29.0, set.words.skip, Look::Outline, skip);
    let line = Rect::from_min_size(pos2(14.0, top + 60.0), vec2(width - 28.0, 1.0));
    sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
    sheet
}
