//! What other conversations wrote to this one. The core gives it to the agent as a line that says what it is and a list
//! of letters: each is a card on the side of what was received, and opens who wrote it.

use crate::{
    app::{Order, Shown},
    sheet::{Look, Setter, Sheet},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::ThreadId;
use egui::{
    Align2, CornerRadius, Rect,
    epaint::text::{LayoutJob, TextWrapping},
    pos2, vec2,
};
use serde::Deserialize;

const HEAD: &str = "Boite delegation messages.";
const WIDE: f32 = 560.0;
const GAP: f32 = 6.0;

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

pub fn cards(set: &Setter, text: &str, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    for letter in letters(text) {
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        let card = card(set, &letter, width.min(WIDE));
        sheet.place(&card, vec2(width - card.size.x, top));
    }
    sheet
}

/// Who wrote, and the first two lines of what they say.
fn card(set: &Setter, letter: &Letter, width: f32) -> Sheet {
    let theme = set.theme;
    let from = set.line(set.words.received, Theme::text(Face::Title, TEXT_META, theme.accent), width);
    let room = width - 84.0;
    let name = Theme::text(Face::Title, TEXT_META, theme.foreground);
    let name = set.line(&letter.name, name, room - from.size().x);
    let said = letter.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut said = LayoutJob::single_section(said, Theme::text(Face::Text, TEXT_BODY, theme.foreground));
    said.wrap = TextWrapping { max_rows: 2, ..TextWrapping::wrap_at_width(room) };
    let said = set.job(said);

    let size = vec2(said.size().x.max(from.size().x + name.size().x + 6.0) + 84.0, said.size().y + 40.0);
    let place = Rect::from_min_size(pos2(0.0, 0.0), size);
    let mut sheet = Sheet::default();
    sheet.fill(place, CornerRadius { se: 6, ..CornerRadius::same(RADIUS_LG) }, theme.said, theme.accent_edge);
    let spoken = format!("{} {}", set.words.received, letter.name);
    sheet.press(place, spoken, Look::Bare, Order::Show(Shown::Thread(letter.from)));
    sheet.mark(Align2::CENTER_CENTER, pos2(24.0, size.y / 2.0), set.icon(icon::BOT, 18.0, theme.muted));
    let left = 46.0 + from.size().x + 6.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(46.0, 18.0), from);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, 18.0), name);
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
