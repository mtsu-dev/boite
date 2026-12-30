//! The same page on a phone: the sign of Boite, what a person may want, and where it will begin. The box stays at the foot,
//! where it is in a conversation.

use super::sentence::Sentence;
use crate::{
    app::{Order, View},
    backdrop::Backdrop,
    composer::Composer,
    logo, phone,
    texts::Text,
    theme::{Face, TEXT_META, Theme},
};
use api::projects::Project;
use egui::{
    Align, Id, Rect, Role, ScrollArea, Sense, Shape, Ui, UiBuilder, WidgetInfo, pos2, scroll_area::ScrollBarVisibility,
    text::LayoutJob, vec2,
};

const TITLE: Text = Text("What would you like to do?", "Que voulez-vous faire ?");
const HINT: Text = Text(
    "Start a task, ask a question, or pick up your work.",
    "Lancez une tâche, posez une question ou reprenez votre travail.",
);
const ISOLATED: Text = Text("in a worktree", "dans un worktree");
const SIGN: f32 = 42.0;
/// How wide its words go, the air around them, and between two of them.
const WIDE: f32 = 340.0;
const AIR: f32 = 24.0;
const APART: f32 = 14.0;

pub fn show(
    ui: &mut Ui,
    view: &View,
    (page, project): (Rect, Option<&Project>),
    (composer, backdrop): (&mut Composer, &mut Backdrop),
    orders: &mut Vec<Order>,
) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let under = ui.painter().add(Shape::Noop);
    let foot = Rect::from_min_max(page.min, page.max - vec2(0.0, phone::BOX.y)).shrink2(vec2(phone::BOX.x, 0.0));
    let above = page.with_max_y(foot.bottom() - composer.height);
    let width = (page.width() - 2.0 * AIR).min(WIDE);
    let middle = |text: &str, format| {
        let mut said = LayoutJob::single_section(text.into(), format);
        (said.wrap.max_width, said.halign) = (width, Align::Center);
        set.job(said)
    };
    let mut large = Theme::text(Face::Title, 24.0, theme.foreground);
    (large.line_height, large.extra_letter_spacing) = (Some(28.8), -0.6);
    let title = middle(words.say(TITLE), large);
    let mut small = Theme::text(Face::Text, TEXT_META, theme.muted);
    small.line_height = Some(TEXT_META * 1.6);
    let hint = middle(words.say(HINT), small.clone());
    let place = Sentence::short(view, project, width);
    let isolated = composer.drafts.get(view.shown).is_some_and(|written| written.worktree == Some(true));
    let isolated = isolated.then(|| middle(words.say(ISOLATED), small));
    let tall = SIGN + title.size().y + hint.size().y + 6.0 + place.size.y + 3.0 * APART;
    let tall = tall + isolated.as_ref().map_or(0.0, |said| said.size().y + APART);
    let mut top = above.top() + AIR;
    // On its side a phone has no room for all of it: it scrolls.
    ui.scope_builder(UiBuilder::new().max_rect(above).id_salt("home"), |ui| {
        ScrollArea::vertical().auto_shrink(false).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden).show(
            ui,
            |ui| {
                let whole = vec2(above.width(), above.height().max(tall + 2.0 * AIR));
                let room = ui.allocate_exact_size(whole, Sense::hover()).0;
                // With a keyboard it is at the top, where it does not move as the box grows.
                let spare = if phone::foot_tall() > 0.0 { room.height() - 2.0 * AIR - tall } else { 0.0 };
                let mut at = pos2(room.center().x, room.top() + AIR + spare / 2.0);
                top = at.y;
                logo::show(ui, set, "boite", "Boite", at + vec2(0.0, SIGN / 2.0), SIGN);
                at.y += SIGN + APART;
                let seen = Rect::from_center_size(at + vec2(0.0, title.size().y / 2.0), title.size());
                let read = ui.interact(seen, Id::unique("sentence"), Sense::hover());
                read.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words.say(TITLE)));
                let after = at.y + title.size().y + APART;
                ui.painter().galley(at, title, theme.foreground);
                at.y = after;
                let after = at.y + hint.size().y + 6.0 + APART;
                ui.painter().galley(at, hint, theme.muted);
                at.y = after;
                let under_it = place.show(ui, view, at, orders).bottom();
                if let Some(isolated) = isolated {
                    ui.painter().galley(pos2(at.x, under_it + APART), isolated, theme.muted);
                }
            },
        );
    });
    composer.show(ui, view, foot, orders);
    let words = Rect::from_center_size(pos2(above.center().x, top + tall / 2.0), vec2(width, tall));
    backdrop.show(ui, page, [words, foot.with_min_y(foot.bottom() - composer.height)], under);
}
