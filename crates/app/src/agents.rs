//! Those a turn gave work to, in a card where it did: how many are done, and how each of them is once it is open.

use crate::{
    app::{Order, Shown},
    runs::Fold,
    said::Scene,
    sheet::{Look, Setter, Sheet, meta},
    team::{Member, State, Team},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::Time;
use egui::{
    Align2, Color32, Pos2, Rect, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

const HEAD: f32 = 51.0;
const ROW: f32 = 30.0;
/// One that says why it stopped, or what it waits for, does it on a second line.
const TALL: f32 = 45.0;
/// So many of them have their letter on the head.
const LETTERS: usize = 3;

/// Those of the last turn that gave any: an older child has its place in what was said before.
fn given(team: &Team) -> impl Iterator<Item = &Member> {
    team.members.iter().filter(|member| member.created.0 >= team.from.0)
}

/// When the first of them began: the card stands there in the conversation.
pub fn at(team: &Team) -> Option<Time> {
    given(team).map(|member| member.created).min_by_key(|at| at.0)
}

pub fn card(scene: &Scene, team: &Team) -> Sheet {
    let Scene { set, folds, width, .. } = *scene;
    let theme = set.theme;
    let members: Vec<_> = given(team).collect();
    let open = folds.contains(&Fold::Team(team.turn));
    let tall = |member: &&Member| if reason(set.words, member).is_some() { TALL } else { ROW };
    let rows = if open { members.iter().map(tall).sum::<f32>() + 3.0 } else { 0.0 };
    let mut sheet = Sheet::default();
    sheet.fill(Rect::from_min_size(Pos2::ZERO, vec2(width, HEAD + rows)), RADIUS_MD, theme.card, theme.border);
    head(set, &mut sheet, team, &members, open, width);
    let mut top = HEAD;
    for member in members.iter().filter(|_| open) {
        row(set, &mut sheet, member, Rect::from_min_size(pos2(5.0, top), vec2(width - 10.0, tall(member))));
        top += tall(member);
    }
    sheet
}

fn head(set: &Setter, sheet: &mut Sheet, team: &Team, members: &[&Member], open: bool, width: f32) {
    let theme = set.theme;
    let name = set.words.subagents(members.len());
    let place = Rect::from_min_size(Pos2::ZERO, vec2(width, HEAD));
    sheet.press(place, &name, Look::Bare, Order::Fold(Fold::Team(team.turn)));
    let shown = members.len().min(LETTERS);
    let more = if shown < members.len() { format!("+{}", members.len() - shown) } else { String::new() };
    let more = meta(set, more, theme.muted);
    let right = 19.0 + shown as f32 * 19.0 + if more.is_empty() { 0.0 } else { more.size().x + 5.0 };
    let tile = Rect::from_min_max(pos2(12.0, 11.0), pos2(right, 39.0));
    sheet.fill(tile, RADIUS_SM, theme.surface_2, Color32::TRANSPARENT);
    for (nth, member) in members.iter().take(LETTERS).enumerate() {
        letter(set, sheet, member, pos2(25.0 + nth as f32 * 19.0, 25.5));
    }
    sheet.mark(Align2::RIGHT_CENTER, pos2(right - 6.0, 25.5), more);
    // The time and the chevron keep their place at the end.
    let (left, room) = (right + 10.0, width - right - 146.0);
    let bold = |ink| Theme::text(Face::Title, TEXT_META, ink);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, 17.0), set.line(&name, bold(theme.foreground), room));
    let mut said = LayoutJob { wrap: TextWrapping::truncate_at_width(room), ..LayoutJob::default() };
    for state in [State::Works, State::Waits, State::Done, State::Failed, State::Stopped] {
        let count = members.iter().filter(|member| member.state == state).count();
        let format = match state {
            State::Works | State::Stopped => Theme::text(Face::Text, TEXT_META, theme.muted),
            State::Waits => bold(theme.live),
            State::Done => bold(theme.success),
            State::Failed => bold(theme.danger),
        };
        if count > 0 {
            let comma = if said.is_empty() { "" } else { ", " };
            said.append(comma, 0.0, Theme::text(Face::Text, TEXT_META, theme.muted));
            said.append(&set.words.count(state, count), 0.0, format);
        }
    }
    sheet.mark(Align2::LEFT_CENTER, pos2(left, 35.0), set.job(said));
    let works = members.iter().any(|member| matches!(member.state, State::Works | State::Waits));
    let from = members.iter().filter_map(|member| member.from).min_by_key(|from| from.0);
    let to = members.iter().filter_map(|member| member.to).max_by_key(|to| to.0).filter(|_| !works);
    time(set, sheet, pos2(width - 36.0, 25.5), from, to);
    let chevron = if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
    sheet.mark(Align2::CENTER_CENTER, pos2(width - 19.0, 25.5), set.icon(chevron, 14.0, theme.muted));
}

fn letter(set: &Setter, sheet: &mut Sheet, member: &Member, at: Pos2) {
    let letter: String = member.provider.chars().take(1).flat_map(char::to_uppercase).collect();
    let letter = set.line(letter, Theme::text(Face::Title, 10.0, set.theme.muted), 20.0);
    sheet.mark(Align2::CENTER_CENTER, at, letter);
}

/// Up to `to`, or as it goes on.
fn time(set: &Setter, sheet: &mut Sheet, right: Pos2, from: Option<Time>, to: Option<Time>) {
    match (from, to) {
        (Some(from), None) => sheet.clock(set, Align2::RIGHT_CENTER, right, from, false),
        (Some(from), Some(to)) => {
            let time = set.words.lasted((to.0 - from.0) as f32 / 1000.0);
            sheet.mark(Align2::RIGHT_CENTER, right, meta(set, time, set.theme.muted));
        }
        (None, _) => {}
    }
}

/// Why it stopped, or what it waits for.
fn reason(words: &Words, member: &Member) -> Option<String> {
    let tells = matches!(member.state, State::Failed | State::Waits) && !member.said.is_empty();
    tells.then(|| words.kept(&member.said))
}

fn row(set: &Setter, sheet: &mut Sheet, member: &Member, place: Rect) {
    let theme = set.theme;
    sheet.press(place, &member.name, Look::Bare, Order::Show(Shown::Thread(member.thread)));
    letter(set, sheet, member, pos2(27.0, place.center().y));
    let middle = place.top() + ROW / 2.0;
    let text = |size| Theme::text(Face::Text, size, theme.muted);
    let room = place.width() - 200.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(44.0, middle), set.line(&member.name, text(TEXT_BODY), room));
    if let Some(reason) = reason(set.words, member) {
        sheet.mark(Align2::LEFT_CENTER, pos2(44.0, middle + 17.0), set.line(reason, text(TEXT_META), room));
    }
    let works = matches!(member.state, State::Works | State::Waits);
    time(set, sheet, pos2(place.right() - 5.0, middle), member.from, member.to.filter(|_| !works));
    let at = pos2(place.right() - 96.0, middle);
    let (mark, ink) = match member.state {
        State::Works => return sheet.spin(at),
        State::Waits => (icon::HAND, theme.live),
        State::Failed => (icon::ALERT, theme.danger),
        State::Stopped => (icon::SQUARE, theme.muted),
        State::Done => (icon::CHECK, theme.success),
    };
    sheet.mark(Align2::CENTER_CENTER, at, set.icon(mark, 14.0, ink));
}
