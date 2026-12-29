//! A prompt that just left the box, as it will stand once the conversation has it.

use super::{AFTER_PROMPT, GAP, IN, NAME, bubble, reads, room};
use crate::{
    sheet::{Setter, Sheet, extent, meta},
    theme::icon,
    web::points::{self, Points},
};
use api::{composer::Queued, messages::Kind, threads::Phase};
use egui::{Align2, Pos2, pos2, vec2};

/// Those that go, one under another. With `starts`, the agent is said to begin where its answer will be.
pub fn going(set: &Setter, all: &[Queued], (width, wave): (f32, bool), starts: bool) -> Sheet {
    let mut sheet = Sheet::default();
    for item in all {
        let one = one(set, item, width);
        sheet.place(&one, vec2(0.0, sheet.size.y));
        sheet.size.y += AFTER_PROMPT + if wave { NAME } else { 0.0 };
    }
    if let Some(said) = set.words.phase(Phase::Starting).filter(|_| starts) {
        let (said, top) = (meta(set, said, set.theme.muted), sheet.size.y);
        sheet.note(pos2(IN, top + 10.0 - said.size().y / 2.0), said);
        sheet.size.y = top + 20.0 + GAP;
    }
    sheet
}

/// Its words, and how many files go with them: they are on their way, and show once they are there.
fn one(set: &Setter, item: &Queued, width: f32) -> Sheet {
    let theme = set.theme;
    let pictures = item.attachments.iter().filter(|file| file.kind == Kind::Image).count();
    let (room, references) = (room(set, width), points::read(&item.more));
    let mut within = Sheet::default();
    if !item.text.is_empty() {
        let galley = reads(set, &item.text, &Points::of(references.clone()).with(pictures), room);
        within.size = extent(&galley, room);
        within.text(Pos2::ZERO, galley);
    }
    let pins = references.iter().filter(|one| points::is_pin(one)).count();
    let top = if within.size.y > 0.0 { within.size.y + 8.0 } else { 0.0 };
    let mut left = 0.0;
    for (count, mark) in [(item.attachments.len(), icon::PAPERCLIP), (pins, icon::PIN)] {
        if count > 0 {
            let (said, middle) = (meta(set, count.to_string(), theme.muted), top + 9.0);
            let right = left + 18.0 + said.size().x;
            within.mark(Align2::LEFT_CENTER, pos2(left, middle), set.icon(mark, 12.0, theme.muted));
            within.mark(Align2::LEFT_CENTER, pos2(left + 18.0, middle), said);
            within.size = vec2(within.size.x.max(right), top + 18.0);
            left = right + 12.0;
        }
    }
    bubble(theme, &within, width).0
}
