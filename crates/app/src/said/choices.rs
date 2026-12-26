//! The note under an answer: what its agent chose that nobody asked for. One line that counts it, which opens.

use super::Scene;
use crate::{
    app::Order,
    markdown::{Choice, bare, cut, inline},
    runs::Fold,
    sheet::{Look, Sheet, meta},
    store::Message,
    texts::Text,
    theme::{Face, TEXT_META, icon},
};
use api::messages::{Part, Role};
use egui::{Align2, Color32, Pos2, Rect, pos2, vec2};

const ONE: Text = Text("1 choice you didn't ask for", "1 choix que vous n'avez pas demandé");
const MANY: Text = Text("{} choices you didn't ask for", "{} choix que vous n'avez pas demandés");
const OR: Text = Text("or", "ou");
const OTHER: Text = Text("Take the other reading: {}", "Prends l'autre lecture : {}");
/// The most that an answer lists, whatever its agent wrote.
const MOST: usize = 3;
const PILL: f32 = 28.0;

pub(super) fn note(scene: &Scene, message: &Message) -> Option<Sheet> {
    let Scene { set, width, .. } = *scene;
    if message.streams() || message.head.role != Role::Assistant {
        return None;
    }
    let texts =
        message.parts.iter().filter_map(|part| if let Part::Text(text) = part { Some(&*text.text) } else { None });
    let choices: Vec<_> = texts.flat_map(|text| cut(text).1).take(MOST).collect();
    let said = match choices.len() {
        0 => return None,
        1 => set.words.say(ONE).into(),
        count => set.words.fill(MANY, count),
    };
    let (theme, fold) = (set.theme, Fold::Choices(message.head.id));
    let open = scene.folds.contains(&fold);
    let (ink, ground) = if open { (theme.foreground, theme.accent_soft) } else { (theme.muted, theme.surface_2) };
    let name = meta(set, &*said, ink);
    let pill = Rect::from_min_size(Pos2::ZERO, vec2(name.size().x + 60.0, PILL));
    let mut sheet = Sheet::default();
    sheet.fill(pill, 14, ground, Color32::TRANSPARENT);
    sheet.press(pill, said, Look::Drawn, Order::Fold(fold));
    sheet.mark(Align2::CENTER_CENTER, pos2(17.0, PILL / 2.0), set.icon(icon::SPLIT, 14.0, ink));
    sheet.mark(Align2::LEFT_CENTER, pos2(30.0, PILL / 2.0), name);
    let chevron = if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
    sheet.mark(Align2::CENTER_CENTER, pos2(pill.right() - 17.0, PILL / 2.0), set.icon(chevron, 14.0, ink));
    if open {
        sheet.size.y += 6.0;
        for choice in &choices {
            let row = row(scene, choice, width - 40.0);
            sheet.place(&row, vec2(0.0, sheet.size.y));
        }
    }
    Some(sheet)
}

/// What was chosen, and the other reading, which a press writes for the person to send.
fn row(scene: &Scene, choice: &Choice, width: f32) -> Sheet {
    const PAD: f32 = 10.0;
    let Scene { set, .. } = *scene;
    let theme = set.theme;
    let small = (Face::Text, TEXT_META, 20.0);
    let mut sheet = Sheet::default();
    let chosen = inline(set, &choice.chosen, width - PAD * 2.0, small, theme.foreground);
    sheet.place(&chosen, vec2(PAD, 6.0));
    if let Some(other) = &choice.other {
        let or = meta(set, set.words.say(OR), theme.subtle);
        let room = width - PAD * 2.0 - or.size().x - 8.0;
        let said = inline(set, other, room, small, theme.muted);
        // Beside what was chosen when there is room for both on one line.
        let beside = chosen.size.y < 21.0 && chosen.size.x + 8.0 + said.size.x < room;
        let at = if beside { pos2(PAD + chosen.size.x + 8.0, 6.0) } else { pos2(PAD, chosen.size.y + 8.0) };
        sheet.mark(Align2::LEFT_CENTER, at + vec2(0.0, 10.0), or.clone());
        let place = Rect::from_min_size(at + vec2(or.size().x + 8.0, 0.0), said.size);
        let prompt = set.words.fill(OTHER, bare(other));
        sheet.place(&said, place.min.to_vec2());
        sheet.press(place.expand2(vec2(5.0, 1.0)), &*prompt, Look::Bare, Order::Write(set.words.fill(OTHER, other)));
    }
    sheet.size.y += 6.0;
    sheet
}
