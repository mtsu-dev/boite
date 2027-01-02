//! The parts that the dialogs of extensions share: the dialog itself, its head, small words side by side, and a fact.

use super::told::{self, Chip, Tone};
use crate::{
    form::{Form, TEXT_HEAD, afresh},
    texts::{CLOSE, Text},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::plugins::Adds;
use egui::{Color32, Frame, Id, Margin, Modal, Rect, Role, Sense, StrokeKind, Vec2, WidgetInfo, pos2, vec2};

const ADDS: Text = Text("Adds", "Ajoute");
const ADDS_ABOUT: Text = Text(
    "Agent commands run in the agent's folder, skills and guide lines reach every new agent session, slash commands appear in the / menu.",
    "Les commandes d'agent tournent dans le dossier de l'agent, les compétences et les lignes de guide arrivent dans chaque nouvelle session d'agent, les commandes slash apparaissent dans le menu /.",
);

/// A dialog over the page, as tall as what is in it when the window has the room. Says whether it stays.
pub fn dialog(form: &mut Form, (id, wide): (Id, f32), inside: impl FnOnce(&mut Form) -> bool) -> bool {
    let Form { ui, view, written, orders, .. } = form;
    let (theme, ctx) = (view.set.theme, ui.ctx().clone());
    let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::ZERO).fill(theme.overlay());
    let room = (ctx.content_rect().size() - vec2(64.0, 64.0)).max(vec2(120.0, 60.0));
    let before = ctx.data(|data| data.get_temp::<f32>(id));
    let (mut tall, mut stays) = (0.0, true);
    let modal = Modal::new(id).frame(frame);
    let is_new = !ctx.memory(|memory| memory.areas().visible_last_frame(&modal.area.layer()));
    let shown = modal.show(&ctx, |ui| {
        let size = vec2(wide.min(room.x), before.unwrap_or(room.y).min(room.y));
        let place = ui.allocate_response(size, Sense::hover()).rect;
        let page = || {
            crate::form::page(ui, *view, (place, f32::INFINITY, id), (written, orders), |form| {
                let top = form.ui.cursor().top();
                stays = inside(form);
                tall = form.ui.cursor().top() - top + 66.0;
            });
        };
        if is_new { afresh(&ctx, id, page) } else { page() }
    });
    if before.is_none_or(|before| (before - tall).abs() > 0.5) {
        ctx.data_mut(|data| data.insert_temp(id, tall));
        ctx.request_discard("the height of a dialog");
    }
    // A field takes what is in it as it loses the focus, which it has to be drawn for.
    let leaves = id.with("leaves");
    if shown.should_close() {
        ctx.data_mut(|data| data.insert_temp(leaves, 2_u8));
        ctx.request_repaint();
        return stays;
    }
    match ctx.data(|data| data.get_temp::<u8>(leaves)) {
        Some(0) => {
            ctx.data_mut(|data| data.remove::<u8>(leaves));
            return false;
        }
        Some(left) => {
            ctx.data_mut(|data| data.insert_temp(leaves, left - 1));
            ctx.request_repaint();
        }
        None => {}
    }
    stays
}

/// The head of a dialog: what it is about, a line under it, and the way out. Says whether that was pressed.
pub fn head(form: &mut Form, (sign, title, under): (char, &str, &str)) -> bool {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let wide = form.ui.available_width() - 48.0 - 40.0;
    let title = set.text(title, Theme::text(Face::Title, TEXT_HEAD + 1.0, theme.foreground), wide);
    let under = set.text(under, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let tall = title.size().y + if under.text().is_empty() { 0.0 } else { under.size().y + 2.0 };
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), tall.max(36.0)), Sense::hover()).0;
    let tile = Rect::from_min_size(place.min, vec2(36.0, 36.0));
    form.ui.painter().rect_filled(tile, RADIUS_LG, theme.accent_soft);
    let sign = set.icon(sign, 18.0, theme.accent_text);
    form.ui.painter().galley(tile.center() - sign.size() / 2.0, sign, theme.accent_text);
    let at = pos2(tile.right() + 12.0, place.center().y - tall / 2.0);
    let below = title.size().y + 2.0;
    form.read(at, title, theme.foreground);
    if !under.text().is_empty() {
        form.read(at + vec2(0.0, below), under, theme.muted);
    }
    let close = pos2(place.right() - 14.0, tile.center().y);
    let closes = crate::sheet::icon_button(form.ui, set, close, icon::CLOSE, 16.0, set.words.say(CLOSE), true);
    form.ui.add_space(16.0);
    closes
}

/// Words on small grounds side by side, on as many rows as they need.
pub fn chips(form: &mut Form, all: &[Chip]) {
    const TALL: f32 = 22.0;
    if all.is_empty() {
        return;
    }
    let (set, theme, wide) = (form.view.set, form.view.set.theme, form.wide());
    let (mut at, mut placed) = (Vec2::ZERO, Vec::new());
    for chip in all {
        let ink = match chip.tone {
            Tone::Plain => theme.foreground,
            Tone::Accent => theme.accent_text,
            Tone::Danger => theme.danger,
        };
        let said = set.line(&chip.said, Theme::text(Face::Text, TEXT_META - 1.0, ink), wide - 14.0);
        let size = vec2(said.size().x + 14.0, TALL);
        if at.x > 0.0 && at.x + size.x > wide {
            at = vec2(0.0, at.y + TALL + 4.0);
        }
        placed.push((at, size, said, ink));
        at.x += size.x + 4.0;
    }
    let room = form.more(at.y + TALL + 14.0);
    for (chip, (at, size, said, ink)) in all.iter().zip(placed) {
        let place = Rect::from_min_size(room.min + at, size);
        let (ground, edge) = match chip.tone {
            Tone::Plain => (Color32::TRANSPARENT, theme.border),
            Tone::Accent => (theme.accent_soft, Color32::TRANSPARENT),
            Tone::Danger => (Color32::TRANSPARENT, theme.danger),
        };
        form.ui.painter().rect(place, RADIUS_SM, ground, Theme::hairline(edge), StrokeKind::Inside);
        let read = form.ui.interact(place, form.ui.scope_id().with(("chip", &chip.said)), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Label, true, &chip.said));
        if !chip.of.is_empty() {
            read.on_hover_text(chip.of);
        }
        let inset = (size - said.size()) / 2.0;
        form.ui.painter().galley(place.min + inset, said, ink);
    }
}

/// The name of a few of them, with what they are behind its `i`.
pub fn labelled(form: &mut Form, name: Text, about: Text) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let place = form.more(26.0);
    let said = set.line(set.words.say(name), Theme::text(Face::Text, TEXT_META, theme.subtle), place.width());
    let after = said.size() * vec2(1.0, 0.5);
    form.read(place.min, said, theme.subtle);
    crate::tip::show(form.ui, set, place.min + after, set.words.say(name), &[("", set.words.say(about))]);
}

/// What it adds to agents and to the composer.
pub fn brought(form: &mut Form, adds: &Adds) {
    let all = told::adds(form.view.set.words, adds);
    if !all.is_empty() {
        labelled(form, ADDS, ADDS_ABOUT);
        let all: Vec<_> = all.into_iter().map(|said| Chip { said, tone: Tone::Plain, of: "" }).collect();
        chips(form, &all);
    }
}

/// A line of the details: what it is, then as many lines as what is said of it needs.
pub fn detail(form: &mut Form, name: &str, said: &str, face: Face) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let name = set.line(name, Theme::text(Face::Text, TEXT_META, theme.subtle), 120.0);
    let mut format = Theme::text(face, TEXT_META, theme.foreground);
    format.line_height = Some(TEXT_META * 1.45);
    let mut job = egui::text::LayoutJob::single_section(said.into(), format);
    // An address or a sum has no space to be cut at.
    job.wrap = egui::text::TextWrapping {
        max_width: form.wide() - 132.0,
        break_anywhere: face == Face::Mono,
        ..Default::default()
    };
    let said = set.job(job);
    let room = form.more(said.size().y.max(name.size().y) + 8.0);
    form.read(room.min, name, theme.subtle);
    form.read(room.min + vec2(132.0, 0.0), said, theme.foreground);
}
