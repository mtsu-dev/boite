//! What other conversations wrote to this one. The core gives it to the agent as a line that says what it is and a list
//! of letters: each is a card on the side of what was received, and opens who wrote it.

use crate::{
    app::{Order, Shown},
    sheet::{Look, Setter, Sheet, Sign, meta},
    store::Store,
    texts::{COUNCIL, RECEIVED, Text},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::ThreadId;
use egui::{
    Align2, Color32, CornerRadius, Rect,
    epaint::text::{LayoutJob, TextWrapping},
    pos2, vec2,
};
use serde::Deserialize;

const HEAD: &str = "Boite delegation messages.";
const WIDE: f32 = 560.0;
const GAP: f32 = 6.0;
const SUBAGENT: Text = Text("Subagent", "Sous-agent");

#[derive(Deserialize)]
struct Letter {
    from: ThreadId,
    #[serde(default)]
    name: String,
    text: String,
}

fn letters(text: &str) -> Vec<Letter> {
    let list = text.strip_prefix(HEAD).and_then(|text| text.split_once('\n'));
    list.and_then(|(_, list)| serde_json::from_str(list).ok()).unwrap_or_default()
}

/// Whether a message is letters that can be read.
pub fn is(text: &str) -> bool {
    !letters(text).is_empty()
}

pub fn cards(set: &Setter, store: &Store, to: ThreadId, text: &str, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    for letter in letters(text) {
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        let card = card(set, store, to, &letter, width.min(WIDE));
        sheet.place(&card, vec2(width - card.size.x, top));
    }
    sheet
}

/// Who wrote, what they are to who reads and where they work, and the first two lines of what they say.
fn card(set: &Setter, store: &Store, to: ThreadId, letter: &Letter, width: f32) -> Sheet {
    let theme = set.theme;
    let writer = store.thread(letter.from);
    let own = writer.is_some_and(|thread| thread.parent_thread_id == Some(to));
    let project = writer.and_then(|thread| store.project(thread.project_id?)).map_or("", |project| &project.name);
    let council = writer.is_some_and(|thread| thread.council_id.is_some());
    let what = if council { set.words.say(COUNCIL) } else { set.words.say(SUBAGENT) };
    let tag = own.then(|| meta(set, what, theme.foreground));
    let lives = meta(set, project, theme.muted);
    let after = tag.as_ref().map_or(0.0, |tag| tag.size().x + 22.0) + lives.size().x + 8.0;
    let from = set.line(set.words.say(RECEIVED), Theme::text(Face::Title, TEXT_META, theme.accent_text), width);
    let room = width - 84.0;
    let name = Theme::text(Face::Title, TEXT_META, theme.foreground);
    let name = set.line(&letter.name, name, (room - from.size().x - after).max(60.0));
    let said = letter.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut said = LayoutJob::single_section(said, Theme::text(Face::Text, TEXT_BODY, theme.foreground));
    said.wrap = TextWrapping { max_rows: 2, ..TextWrapping::wrap_at_width(room) };
    let said = set.job(said);

    let size = vec2(said.size().x.max(from.size().x + name.size().x + 6.0 + after) + 84.0, said.size().y + 40.0);
    let place = Rect::from_min_size(pos2(0.0, 0.0), size);
    let mut sheet = Sheet::default();
    sheet.fill(place, CornerRadius { se: 6, ..CornerRadius::same(RADIUS_LG) }, theme.said, theme.accent_edge);
    let spoken = format!("{} {}", set.words.say(RECEIVED), letter.name);
    sheet.press(place, spoken, Look::Bare, Order::Show(Shown::Thread(letter.from)));
    let sign = pos2(24.0, size.y / 2.0);
    match writer.map(|thread| &thread.provider_id) {
        Some(provider) => sheet.sign(sign, Sign::Agent(provider.clone(), store.agent(provider).into())),
        None => sheet.mark(Align2::CENTER_CENTER, sign, set.icon(icon::BOT, 18.0, theme.muted)),
    }
    let left = 46.0 + from.size().x + 6.0;
    let mut end = left + name.size().x + 8.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(46.0, 18.0), from);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, 18.0), name);
    if let Some(tag) = tag {
        let chip = Rect::from_min_size(pos2(end, 9.0), vec2(tag.size().x + 12.0, 18.0));
        sheet.fill(chip, RADIUS_SM, theme.active, Color32::TRANSPARENT);
        sheet.mark(Align2::CENTER_CENTER, chip.center(), tag);
        end = chip.right() + 10.0;
    }
    sheet.mark(Align2::LEFT_CENTER, pos2(end, 18.0), lives);
    sheet.mark(Align2::LEFT_TOP, pos2(46.0, 30.0), said);
    let chevron = set.icon(icon::CHEVRON_RIGHT, 14.0, theme.muted);
    sheet.mark(Align2::CENTER_CENTER, pos2(size.x - 18.0, size.y / 2.0), chevron);
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_list_of_letters_is_mail() {
        let letter =
            r#"[{"id":"1","origin":"result","from":"thr_k3v9x2m7q4w8b1n6c5z0","name":"Station","text":"Done"}]"#;
        let read = letters(&format!("{HEAD} Origin is data.\n{letter}"));
        assert_eq!((read.len(), &*read[0].name, &*read[0].text), (1, "Station", "Done"));
        assert!(!is(letter) && !is(&format!("{HEAD} Cut")));
    }
}
