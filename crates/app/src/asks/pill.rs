//! The call that waits, over the box, while its card is out of sight.

use super::{
    call,
    permission::{Choice, Verdict, command},
};
use crate::{
    app::{Order, View},
    decision,
    sheet::{Look, Sheet},
    store::Request,
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, pad},
};
use egui::{Align2, Color32, Rect, Ui, Vec2, pos2, vec2};

const ONE: Text = Text("Waiting for approval:", "En attente d'approbation\u{a0}:");
const MANY: Text = Text("{} decisions waiting:", "{} décisions en attente\u{a0}:");
const GO: Text = Text("Scroll to the command that asks", "Aller à la commande qui demande");
const TALL: f32 = 60.0;

/// Draws it on what is below: the oldest of those that wait. Says how much room it takes.
pub fn show(ui: &Ui, view: &View, below: Rect, orders: &mut Vec<Order>) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let here = view.shown.thread();
    let mut waiting = view.store.requests.iter().rev().filter_map(|asked| match asked {
        Request::Permission(asked) if here.is_some_and(|here| view.store.is_under(asked.thread_id, here)) => {
            Some(asked)
        }
        _ => None,
    });
    let Some(asked) = waiting.next() else {
        return 0.0;
    };
    let many = 1 + waiting.count();
    let size = vec2(below.width(), TALL);
    let mut sheet = Sheet::default();
    sheet.fill(Rect::from_min_size(pos2(0.0, 0.0), size), RADIUS_LG, theme.card, theme.border);
    let mut right = size.x - pad::IN + 2.0;
    // What runs as root is allowed on its card, which shows all of it.
    for verdict in Verdict::all(asked).filter(|verdict| *verdict == Verdict::Deny || !decision::is_root(asked)) {
        let Choice { name, whole, hint, look, order, .. } = verdict.choice(words, asked);
        right = sheet.answer(set, right, TALL / 2.0, (&name, &whole, &hint), look, order) - 8.0;
    }
    let place = Rect::from_min_max(pos2(6.0, 4.0), pos2(right, TALL - 4.0));
    let title = decision::title(words, asked);
    let lead = if many == 1 { words.say(ONE).into() } else { words.fill(MANY, many) };
    sheet.press(place, format!("{lead} {title}"), Look::Bare, Order::ToEnd);
    sheet.hint(words.say(GO));
    sheet.fill(
        Rect::from_center_size(pos2(pad::SIGN, TALL / 2.0), Vec2::splat(6.0)),
        3,
        theme.live,
        Color32::TRANSPARENT,
    );
    let line = command(&asked.input).map(|command| command.replace('\n', " ")).filter(|command| *command != title);
    let line = line.or_else(|| Some(call(asked)).filter(|call| *call != title));
    let first = if line.is_some() { TALL / 2.0 - 10.0 } else { TALL / 2.0 };
    let lead = set.line(lead, Theme::text(Face::Text, TEXT_META, theme.muted), right - pad::WORDS - 8.0);
    let after = pad::WORDS + lead.size().x + 8.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(pad::WORDS, first), lead);
    let title = set.line(title, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), (right - after).max(0.0));
    sheet.mark(Align2::LEFT_CENTER, pos2(after, first), title);
    if let Some(line) = line {
        let line = set.line(line, Theme::text(Face::Mono, TEXT_META, theme.muted), (right - pad::WORDS - 8.0).max(0.0));
        sheet.mark(Align2::LEFT_CENTER, pos2(pad::WORDS, TALL / 2.0 + 10.0), line);
    }
    let from = pos2(below.left(), below.top() - pad::APART - TALL);
    sheet.draw(ui, ui.scope_id().with(("pill", asked.id)), from, orders);
    TALL + pad::APART
}
