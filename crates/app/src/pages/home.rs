//! Where the settings open: a tile for each page, under the name of what it is about. One says how its page stands when
//! that can be told from here.

use super::{FAMILIES, Page, accounts, table};
use crate::{
    app::{Order, View},
    form::{Form, TEXT_HEAD},
    motion::glide,
    sheet::{Look, press},
    texts::{CONNECT_PROVIDER, OFF, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_META, Theme},
};
use api::{devices, speech};
use egui::{Align2, Id, Rect, Sense, StrokeKind, Vec2, WidgetInfo, accesskit::Role, pos2, vec2};

const CONNECTED: [Text; 2] = [Text("{} connected", "{} connecté"), Text("{} connected", "{} connectés")];
const MACHINES: Text = Text("{} machines", "{} machines");
const DEVICES: [Text; 2] =
    [Text("{} paired device", "{} appareil appairé"), Text("{} paired devices", "{} appareils appairés")];
const ON: Text = Text("On", "Activée");
const NOT_YET: Text = Text("Not set up", "Pas configurée");

const GAP: f32 = 12.0;
const PAD: f32 = 17.0;
const GLYPH: f32 = 34.0;
/// Between the sign and the words, whichever way they stand.
const APART: f32 = 16.0;
/// Between the name and what is said under it, from letter to letter.
const UNDER: f32 = 10.0;
/// How tall the letters of a line are, for its size.
const LETTERS: f32 = 0.75;
/// The rooms under which a row has two tiles, and one.
const PAIRS: f32 = 760.0;
const ALONE: f32 = 400.0;

pub fn show(form: &mut Form) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    form.ui.spacing_mut().item_spacing = Vec2::ZERO;
    for (nth, (family, pages)) in FAMILIES.iter().filter_map(|(family, pages)| Some(((*family)?, pages))).enumerate() {
        form.ui.add_space(if nth == 0 { 8.0 } else { 24.0 });
        let head = set.line(set.words.say(family), Theme::text(Face::Medium, TEXT_META, theme.subtle), 400.0);
        let room = vec2(form.ui.available_width(), TEXT_META * LETTERS + GAP);
        let (room, read) = form.ui.allocate_exact_size(room, Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Heading, true, set.words.say(family)));
        let middle = room.top() + TEXT_META * LETTERS / 2.0;
        form.ui.painter().galley(pos2(room.left(), middle - head.size().y / 2.0), head, theme.subtle);
        let count = match room.width() {
            wide if wide <= ALONE => 1,
            wide if wide <= PAIRS => 2,
            _ => 4,
        };
        let pages: Vec<_> = pages.iter().filter(|page| page.is_there(&form.view)).collect();
        for (nth, row) in pages.chunks(count).enumerate() {
            if nth > 0 {
                form.ui.add_space(GAP);
            }
            tiles(form, row, count);
        }
    }
}

/// A row of them, all as tall as the one that says most.
fn tiles(form: &mut Form, pages: &[&Page], count: usize) {
    let (view, set, theme) = (form.view, form.view.set, form.view.set.theme);
    let each = (form.ui.available_width() - GAP * (count - 1) as f32) / count as f32;
    let beside = count < 4;
    let wide = each - 2.0 * PAD - if beside { GLYPH + APART } else { 0.0 };
    let words = pages.iter().map(|page| {
        let name = set.text(set.words.say(page.name()), Theme::text(Face::Medium, TEXT_HEAD, theme.foreground), wide);
        let (under, calls) = status(&view, **page).unwrap_or_default();
        let ink = if calls { theme.accent_text } else { theme.muted };
        (name, set.line(under, Theme::text(Face::Text, TEXT_META, ink), wide))
    });
    let words: Vec<_> = words.collect();
    let line = TEXT_HEAD * LETTERS;
    // A line more adds all of its height, and the first one its letters alone.
    let more = |name: &egui::Galley| name.size().y * (1.0 - 1.0 / name.rows.len().max(1) as f32);
    let text = words.iter().map(|(name, _)| line + more(name)).fold(line, f32::max) + UNDER + TEXT_META * LETTERS;
    let tall = 2.0 * PAD + if beside { text.max(GLYPH) } else { GLYPH + APART + text };
    let room = form.ui.allocate_exact_size(vec2(form.ui.available_width(), tall), Sense::hover()).0;
    for (nth, (page, (name, under))) in pages.iter().zip(words).enumerate() {
        let place = Rect::from_min_size(room.min + vec2((each + GAP) * nth as f32, 0.0), vec2(each, tall));
        let id = Id::unique(("home tile", page));
        let said =
            if under.text().is_empty() { name.text().into() } else { format!("{}, {}", name.text(), under.text()) };
        let pressed = press(form.ui, id, place, &said, Look::Drawn, theme);
        let (over, down) = (pressed.hovered(), pressed.is_pointer_button_down_on());
        let lift = glide(form.ui.ctx(), id.with("lift"), if over && !down { 2.0 } else { 0.0 });
        let place = place.translate(vec2(0.0, -lift));
        let (fill, edge) = match (over, down) {
            (_, true) => (theme.surface_2.blend(theme.active), theme.edge),
            (true, _) => (theme.surface_3, theme.edge),
            _ => (theme.surface_2, theme.border),
        };
        let painter = form.ui.painter();
        painter.rect(place, RADIUS_LG, fill, Theme::hairline(edge), StrokeKind::Inside);
        let inside = place.shrink(PAD);
        let at = if beside { Align2::LEFT_CENTER } else { Align2::LEFT_TOP };
        let glyph = at.align_size_within_rect(Vec2::splat(GLYPH), inside);
        painter.rect_filled(glyph, RADIUS_MD, if over { theme.surface_3.blend(theme.active) } else { theme.surface_3 });
        let ink = if over { theme.foreground } else { theme.muted };
        let sign = set.icon(page.icon(), 18.0, ink);
        painter.galley(glyph.center() - sign.size() / 2.0, sign, ink);
        let own = line + more(&name) + if under.text().is_empty() { 0.0 } else { UNDER + TEXT_META * LETTERS };
        let start =
            if beside { inside.right_center() - vec2(wide, own / 2.0) } else { glyph.left_bottom() + vec2(0.0, APART) };
        let next = start.y + line + more(&name) + UNDER + TEXT_META * LETTERS / 2.0;
        // A line of text has room over its letters.
        let first = name.size().y - more(&name);
        painter.galley(start - vec2(0.0, (first - line) / 2.0), name, theme.foreground);
        painter.galley(pos2(start.x, next - under.size().y / 2.0), under, theme.muted);
        if pressed.clicked() {
            form.orders.push(Order::Setting(**page, None));
        }
    }
}

/// How a page stands, when it is worth a glance, and whether that asks something of the person.
pub(super) fn status(view: &View, page: Page) -> Option<(String, bool)> {
    let (words, store) = (view.set.words, view.store);
    let kept = |key| table::value(view, key);
    let counted = |of: [Text; 2], count| words.fill(of[usize::from(count > 1)], count);
    let said = match page {
        Page::Accounts if !store.providers.is_empty() => match accounts::connected(store) {
            0 => return Some((words.say(CONNECT_PROVIDER).into(), true)),
            count => counted(CONNECTED, count),
        },
        Page::Machines => {
            let machines = Some(view.machines.stores().count()).filter(|count| *count > 1);
            let devices = store.facts.known::<devices::List>().map(Vec::len).filter(|count| *count > 0);
            let machines = machines.map(|count| words.fill(MACHINES, count));
            let parts: Vec<_> = machines.into_iter().chain(devices.map(|count| counted(DEVICES, count))).collect();
            Some(parts.join(" · ")).filter(|said| !said.is_empty())?
        }
        Page::Appearance => {
            let theme = table::chosen(view, "window.look.theme")?;
            format!("{} · {}", words.say(theme), if words.french { "Français" } else { "English" })
        }
        Page::Voice if kept("window.voice.enabled") == false => words.say(OFF).into(),
        Page::Voice => {
            let status = store.facts.known::<speech::Read>().filter(|_| store.connected)?;
            words.say(if status.ready { ON } else { NOT_YET }).into()
        }
        _ => return None,
    };
    Some((said, false))
}
