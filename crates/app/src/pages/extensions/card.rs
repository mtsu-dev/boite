//! One extension on the page: who made it, what it is for, what it touches, and what can be done with it at once.

use super::{Wish, chips, told};
use crate::{
    app::Order,
    form::{Form, TEXT_HEAD, switch},
    pages::accounts,
    popover::meter,
    sheet::{Look, icon_button},
    texts::{CANCEL, INSTALL, RETRY, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    tip,
};
use api::plugins::{Origin, Plugin, Status};
use egui::{Rect, pos2, text::TextWrapping, vec2};

pub const BY: Text = Text("by {}", "par {}");
const SETTINGS: Text = Text("Settings of {}", "Réglages de {}");
const SOURCE: Text = Text("Source code", "Code source");
const UPDATE: Text = Text("Update to {}", "Mettre à jour vers {}");

/// Draws it and says what its person wants of it. While something goes on nothing else can be asked.
pub fn show(form: &mut Form, plugin: &Plugin, (busy, may): (bool, bool), refused: Option<&str>) -> Option<Wish> {
    let mut wish = None;
    form.part("card", !busy, |form| {
        wish = head(form, plugin);
        about(form, plugin);
        state(form, plugin, refused);
        chips(form, &told::chips(form.view.set.words, plugin));
        wish = wish.take().or(acts(form, plugin, may));
        form.ui.add_space(4.0);
    });
    wish
}

/// The version that is there, or the one that an install brings.
pub fn version(plugin: &Plugin) -> String {
    let version = plugin.version.as_ref().or(plugin.available_version.as_ref());
    version.map(|version| format!("v{version}")).unwrap_or_default()
}

fn head(form: &mut Form, plugin: &Plugin) -> Option<Wish> {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let place = form.room(56.0);
    let place = place.with_min_y(place.top() + 14.0);
    let tile = Rect::from_min_size(place.min, vec2(32.0, 32.0));
    form.ui.painter().rect_filled(tile, RADIUS_MD, theme.active);
    let sign = set.icon(icon::PUZZLE, 16.0, theme.muted);
    form.ui.painter().galley(tile.center() - sign.size() / 2.0, sign, theme.muted);
    let (mut right, mut wish) = (place.right(), None);
    // One whose update failed has the files that run.
    let turns = plugin.status == Status::Installed || (plugin.status == Status::Error && plugin.version.is_some());
    if turns {
        let center = pos2(right - 24.0, tile.center().y);
        if switch(form.ui, set, center, &plugin.name, plugin.enabled) {
            wish = Some(Wish::Turn);
        }
        right -= 54.0;
    }
    if plugin.status != Status::Installing {
        let name = words.fill(SETTINGS, &plugin.name);
        let center = pos2(right - 14.0, tile.center().y);
        if icon_button(form.ui, set, center, icon::GEAR, 16.0, &name, true) {
            wish = Some(Wish::Open);
        }
        right -= 32.0;
    }
    let left = tile.right() + 10.0;
    let version = set.line(version(plugin), Theme::text(Face::Mono, TEXT_META - 1.0, theme.muted), 90.0);
    let home = plugin.homepage.as_ref().filter(|_| plugin.source.is_none());
    let after = version.size().x + if home.is_some() { 34.0 } else { 8.0 };
    let name = set.line(
        &*plugin.name,
        Theme::text(Face::Title, TEXT_HEAD, theme.foreground),
        (right - left - after).max(20.0),
    );
    let author = told::author(plugin).map(|author| words.fill(BY, author)).unwrap_or_default();
    let author = set.line(author, Theme::text(Face::Text, TEXT_META - 1.0, theme.muted), right - left);
    let (wide, tall) = (name.size().x, name.size().y);
    let at = pos2(left, tile.center().y - (tall + author.size().y) / 2.0);
    let middle = at.y + tall / 2.0;
    form.read(at, name, theme.foreground);
    let beside = pos2(left + wide + 6.0, middle - version.size().y / 2.0 + 1.0);
    let ends = beside.x + version.size().x;
    form.read(beside, version, theme.muted);
    if !author.text().is_empty() {
        form.read(at + vec2(0.0, tall), author, theme.muted);
    }
    if let Some(home) = home
        && icon_button(form.ui, set, pos2(ends + 14.0, middle), icon::OUT, 12.0, words.say(SOURCE), true)
    {
        form.orders.push(Order::Visit(home.clone()));
    }
    wish
}

/// Two lines of what it is for. The rest is under the pointer, and in its dialog.
fn about(form: &mut Form, plugin: &Plugin) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let about = told::about(set.words, plugin);
    if about.is_empty() {
        return;
    }
    let ink = if plugin.enabled || !told::has_files(plugin) { theme.muted } else { theme.faint };
    let mut format = Theme::text(Face::Text, TEXT_META, ink);
    format.line_height = Some(TEXT_META * 1.5);
    let mut job = egui::text::LayoutJob::single_section(about.into(), format);
    job.wrap = TextWrapping { max_width: form.wide(), max_rows: 2, ..TextWrapping::default() };
    let said = set.job(job);
    let room = form.more(said.size().y + 8.0);
    let is_cut = said.elided;
    let read = form.read(room.min, said, ink);
    if is_cut {
        read.on_hover_text(about);
    }
}

/// How far an install is, how it does, and why what was asked of it was refused.
fn state(form: &mut Form, plugin: &Plugin, refused: Option<&str>) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    if plugin.status == Status::Installing {
        let place = form.more(10.0);
        let track = Rect::from_min_size(place.min + vec2(0.0, 2.0), vec2(place.width(), 4.0));
        let name = format!("{}: {}", plugin.name, set.words.say(told::INSTALLING));
        meter(form.ui, theme, track, plugin.progress as f32 / 100.0, theme.accent, &name);
    }
    if let Some(stands) = told::stands(set.words, theme, plugin) {
        let place = form.more(26.0);
        let middle = place.top() + 9.0;
        form.ui.painter().circle_filled(pos2(place.left() + 3.0, middle), 3.0, stands.ink);
        let ink = if stands.ink == theme.danger { theme.danger } else { theme.muted };
        let said = set.line(stands.said, Theme::text(Face::Text, TEXT_META, ink), place.width() - 12.0 - tip::ROOM);
        let (wide, at) = (said.size().x, pos2(place.left() + 12.0, middle - said.size().y / 2.0));
        form.read(at, said, ink);
        if !stands.why.is_empty() {
            tip::show(form.ui, set, pos2(at.x + wide, middle), &plugin.name, &[("", &stands.why)]);
        }
    }
    if let Some(refused) = refused {
        form.remark(refused, theme.danger);
    }
}

/// What it waits for: to be installed, updated, tried again or given up.
fn acts(form: &mut Form, plugin: &Plugin, may: bool) -> Option<Wish> {
    let words = form.view.set.words;
    let newer = told::newer(plugin).map(|newer| words.fill(UPDATE, format!("v{newer}")));
    let (sign, name, look, wish) = match (plugin.status, newer) {
        (Status::Installing, _) => (None, words.say(CANCEL).into(), Look::Outline, Wish::Cancel),
        (Status::NotInstalled, _) => (Some(icon::DOWNLOAD), words.say(INSTALL).into(), Look::Primary, Wish::Install),
        (Status::Installed, Some(newer)) => (None, newer, Look::Primary, Wish::Install),
        (Status::Error, _) => (Some(icon::REFRESH), words.say(RETRY).into(), Look::Outline, Wish::Install),
        (Status::Rejected, _) if plugin.origin == Origin::Recommended => {
            (Some(icon::REFRESH), words.say(accounts::REINSTALL).into(), Look::Outline, Wish::Install)
        }
        (Status::Installed | Status::Rejected, _) => return None,
    };
    let place = form.more(40.0);
    let mut pressed = false;
    form.part("acts", may || matches!(wish, Wish::Cancel), |form| {
        let pressed_now = form.start(&mut place.left(), place.top() + 16.0, (sign, &name), look);
        pressed = pressed_now.clicked();
        // The name of one among several is said with its own.
        pressed_now.ctx.accesskit_node_builder(pressed_now.id, |node| node.set_description(&*plugin.name));
    });
    pressed.then_some(wish)
}
