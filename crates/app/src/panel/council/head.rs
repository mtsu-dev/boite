//! The head of a room: what the council was asked, its round, who sits, and the other councils of the conversation.

use super::{CHOOSE, STOP, flip, is_sitting, room::ROUND};
use crate::{
    app::{Order, Shown, View},
    desk::sure::Sure,
    menu,
    order::State,
    sheet::{Act, Look, Sheet, Sign, meta},
    texts::Text,
    theme::{Face, RADIUS_BUBBLE, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::council::{Council, Member, Status};
use egui::{
    Align2, Color32, Id, Rect, Ui, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

const OTHERS: Text = Text("Councils of this conversation", "Conseils de cette conversation");
const STOP_IT: Text = Text("Stop the council", "Arrêter le conseil");
const STOP_THIS: Text = Text("Stop this council?", "Arrêter ce conseil\u{a0}?");
const IS_LOST: Text = Text(
    "A reply still being written is lost, and the council takes no other round. What was already said stays here.",
    "Une réponse en cours d'écriture est perdue, et le conseil ne fait plus d'autre tour. Ce qui a déjà été dit reste ici.",
);
const SIDE: f32 = 14.0;
/// What a member takes in height, and how far one is from the next.
const TALL: f32 = 26.0;
const APART: f32 = 5.0;

/// Draws it, and says where it ends.
pub fn show(ui: &mut Ui, view: &View, (council, all): (&Council, &[Council]), orders: &mut Vec<Order>) -> f32 {
    let (set, area) = (view.set, ui.max_rect());
    let (theme, words, wide) = (set.theme, set.words, area.width());
    let mut sheet = Sheet::default();
    let mut right = wide - SIDE;
    if is_sitting(council) {
        let stop = Sure::stop(words.say(STOP_THIS).into(), words.say(IS_LOST).into(), flip(STOP));
        let does = Act::Does(Order::Sure(Box::new(stop)));
        sheet.tool(set, pos2(right - 10.0, 21.0), icon::SQUARE, words.say(STOP_IT), does);
        right -= 30.0;
    }
    if all.len() > 1 {
        let (id, center) = (Id::unique("councils"), area.min + vec2(right - 11.0, 21.0));
        let opened = menu::small(ui, set, id, center, icon::CHEVRON_DOWN, words.say(OTHERS));
        menu::under(&opened, |ui| {
            for other in all {
                let when = format!("{}, {}", words.fill(ROUND, other.round.max(1)), words.ago(other.created_at));
                if menu::choice(ui, set, other.id == council.id, first(&other.request), Some(&when)) {
                    orders.push(flip(format!("{CHOOSE}{}", other.id)));
                    ui.close();
                }
            }
        });
        right -= 32.0;
    }
    let round = meta(set, words.fill(ROUND, council.round.max(1)), theme.muted);
    let mut asked = LayoutJob::single_section(
        council.request.split_whitespace().collect::<Vec<_>>().join(" "),
        Theme::text(Face::Title, TEXT_BODY, theme.foreground),
    );
    asked.wrap = TextWrapping { max_width: right - SIDE - 8.0, max_rows: 2, ..TextWrapping::default() };
    let asked = set.job(asked);
    let place = Rect::from_min_size(pos2(SIDE, 12.0), asked.size());
    sheet.told(place, council.request.chars().take(600).collect::<String>(), true);
    sheet.mark(Align2::LEFT_TOP, place.min, asked);
    sheet.told(Rect::from_min_size(pos2(SIDE, place.bottom() + 2.0), round.size()), round.text(), false);
    let mut top = place.bottom() + 4.0 + round.size().y;
    sheet.mark(Align2::LEFT_TOP, pos2(SIDE, place.bottom() + 2.0), round);
    top += 8.0;
    let mut left = SIDE;
    for member in &council.members {
        let chip = chip(view, member, wide - 2.0 * SIDE, council.status == Status::Running && member.pending);
        if left > SIDE && left + chip.size.x > wide - SIDE {
            (left, top) = (SIDE, top + TALL + APART);
        }
        sheet.place(&chip, vec2(left, top));
        left += chip.size.x + APART;
    }
    let end = area.top() + top + TALL + 10.0;
    sheet.draw(ui, Id::unique(("council head", council.id)), area.min, orders);
    ui.painter().hline(area.x_range(), end, Theme::hairline(theme.border));
    end + 1.0
}

/// The first line of what was asked, which names a council in a list.
fn first(request: &str) -> &str {
    request.trim().lines().next().unwrap_or_default()
}

/// A member, which leads to its conversation.
fn chip(view: &View, member: &Member, room: f32, writes: bool) -> Sheet {
    let (set, middle) = (view.set, TALL / 2.0);
    let theme = set.theme;
    let mark = if writes { 18.0 } else { 0.0 };
    let name = set.line(&*member.name, Theme::text(Face::Text, TEXT_META, theme.foreground), room - 40.0 - mark);
    let size = vec2(name.size().x + 36.0 + mark, TALL);
    let (mut sheet, place) = (Sheet::default(), Rect::from_min_size(pos2(0.0, 0.0), size));
    sheet.fill(place, RADIUS_BUBBLE, Color32::TRANSPARENT, theme.border);
    let about = member.label();
    match member.thread_id {
        Some(thread) => {
            sheet.press(place, &*member.name, Look::Bare, Order::Show(Shown::Thread(thread)));
            sheet.hint(&about);
        }
        None => sheet.told(place, about, true),
    }
    let provider = view.store.provider(&member.provider_id).map_or(&*member.name, |known| &known.name);
    sheet.sign(pos2(15.0, middle), Sign::Agent(member.provider_id.clone(), provider.into()));
    if writes {
        sheet.sign(pos2(size.x - 15.0, middle), Sign::State(State::Works));
    }
    sheet.mark(Align2::LEFT_CENTER, pos2(26.0, middle), name);
    sheet.size = size;
    sheet
}
