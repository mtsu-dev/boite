//! What shows over the page of a browser: the list a click opened, which no picture of the page has, the passkey it waits
//! for and why something was not done.

use super::{Browser, Deed};
use crate::{
    app::{Order, View},
    sheet::{Look, Setter, press},
    texts::{CANCEL, PAUSED, Text},
    theme::{Face, Ground, RADIUS_LG, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    Time,
    browser::{Gesture, PasskeyKind, PasskeyRequest, Picker, Point, Tabs},
};
use egui::{
    Align, Color32, EventFilter, Id, Key, Modifiers, PointerButton, Rect, Response, Role, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, text::LayoutJob, vec2,
};
use std::time::Duration;

const NO_BROWSER: Text = Text("No agent browser on {}", "Pas de navigateur d'agent sur {}");
const OPTIONS: Text = Text("Options of the list", "Options de la liste");
const SIGN_IN: Text = Text("{} asks to sign in with a passkey", "{} demande une connexion par passkey");
const CREATE: Text = Text("{} wants to make a passkey", "{} veut créer une passkey");
const FOR: Text = Text("For {}", "Pour {}");
const SIGN_IN_HINT: Text = Text(
    "The agent can sign in with a passkey from your vault. Cancel refuses it, and the site offers another way.",
    "L'agent peut se connecter avec une passkey de votre coffre. Annuler la refuse, et le site propose un autre moyen.",
);
const CREATE_HINT: Text = Text(
    "The agent can let the site make it and keep it in your vault. Cancel refuses it, and the site offers another way.",
    "L'agent peut laisser le site la créer et la garder dans votre coffre. Annuler la refuse, et le site propose un autre moyen.",
);
const LEFT: Text = Text("Refused in {} s without an answer", "Refusée dans {} s sans réponse");

const DARK: Text = Text("No screen open", "Aucun écran ouvert");
const DARK_HINT: Text =
    Text("When it opens a browser, you can watch it here.", "Quand il ouvre un navigateur, vous le voyez ici.");

const LINE: f32 = 30.0;
/// The least and the most a list takes.
const NARROW: f32 = 160.0;
const TALL: f32 = 320.0;

/// A list of a page, where it was opened, and the line that Enter takes.
pub struct Choice {
    picker: Picker,
    at: Point,
    active: usize,
    /// The line went elsewhere by a key, or the list came: it is brought in view.
    moves: bool,
    /// Where it was drawn.
    place: Rect,
}

impl Choice {
    /// Nothing when there is nothing to choose.
    pub fn of(picker: Picker, at: Point) -> Option<Self> {
        let first = picker.options.iter().position(|option| !option.hidden)?;
        let active = usize::try_from(picker.selected).unwrap_or(first);
        Some(Self { picker, at, active, moves: true, place: Rect::NOTHING })
    }

    fn is_open(&self, nth: usize) -> bool {
        self.picker.options.get(nth).is_some_and(|option| !option.disabled && !option.hidden)
    }

    /// The next line that can be taken, or this one when there is none.
    fn step(&self, key: Key) -> usize {
        let count = self.picker.options.len();
        let mut after = (self.active + 1..count).chain(None);
        let next = match key {
            Key::ArrowDown => after.find(|nth| self.is_open(*nth)),
            Key::ArrowUp => (0..self.active).rev().find(|nth| self.is_open(*nth)),
            Key::Home => (0..count).find(|nth| self.is_open(*nth)),
            _ => (0..count).rev().find(|nth| self.is_open(*nth)),
        };
        next.unwrap_or(self.active)
    }
}

impl Browser {
    /// Takes a line of the open list. The one that is chosen already changes nothing.
    fn choose(&mut self, nth: usize, orders: &mut Vec<Order>) {
        let Some((choice, frame)) = self.choice.take().zip(self.frame.as_ref()) else { return };
        if choice.is_open(nth) && usize::try_from(choice.picker.selected) != Ok(nth) {
            let (width, height, label) = (frame.width, frame.height, choice.picker.options[nth].label.clone());
            self.does(Deed::Did(Gesture::Choose { at: choice.at, width, height, index: nth, label }), orders);
        }
    }

    /// The keys of the open list, which the page has while it is open. A press beside it closes it.
    pub(super) fn chooses(&mut self, ui: &Ui, page: &Response, orders: &mut Vec<Order>) {
        let Some(choice) = &mut self.choice else { return };
        // Enter is a click too, on what has the keyboard: here it takes a line.
        let pressed = page.clicked_by(PointerButton::Primary);
        if pressed || ui.input(|input| page.hovered() && input.smooth_scroll_delta().y != 0.0) {
            self.choice = None;
            return;
        }
        // Who writes elsewhere left it. A press on one of its lines only takes the keyboard off the page, and the box
        // has it then.
        let is_pressed = ui.input(|input| {
            let pointer = &input.pointer;
            let acts = pointer.any_pressed() || pointer.any_down() || pointer.any_released();
            acts && pointer.latest_pos().is_some_and(|at| choice.place.contains(at))
        });
        if !is_pressed && ui.memory(|memory| memory.focused().is_some_and(|focused| focused != page.id)) {
            self.choice = None;
            return;
        }
        page.request_focus();
        let filter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(page.id, filter));
        let pressed = |key: Key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if let Some(key) = [Key::ArrowDown, Key::ArrowUp, Key::Home, Key::End].into_iter().find(|key| pressed(*key)) {
            (choice.active, choice.moves) = (choice.step(key), true);
        } else if pressed(Key::Escape) {
            self.choice = None;
        } else if pressed(Key::Enter) || pressed(Key::Space) {
            let active = choice.active;
            self.choose(active, orders);
        }
    }

    /// The open list, under its field in the page or over it, wherever there is more room.
    pub(super) fn list(&mut self, ui: &mut Ui, view: &View, room: Rect, page: Rect, orders: &mut Vec<Order>) {
        let Some(choice) = &mut self.choice else { return };
        let (set, theme) = (view.set, view.set.theme);
        let part = |x: f64, y: f64| page.min + vec2(x as f32, y as f32) * page.size();
        let of = choice.picker.rect;
        let field = Rect::from_min_max(part(of.x, of.y), part(of.x + of.width, of.y + of.height));
        let mut group = None;
        let mut lines = Vec::new();
        for (nth, option) in choice.picker.options.iter().enumerate().filter(|(_, option)| !option.hidden) {
            if option.group != group {
                lines.extend(option.group.as_ref().map(|name| (None, name)));
                group.clone_from(&option.group);
            }
            lines.push((Some(nth), &option.label));
        }
        let all = lines.len() as f32 * LINE + 10.0;
        let (below, above) = (room.bottom() - field.bottom() - 6.0, field.top() - room.top() - 6.0);
        let rises = below < all.min(240.0) && above > below;
        let tall = all.min(TALL).min(if rises { above } else { below }).max(LINE * 2.0);
        let wide = field.width().max(NARROW).min(room.width() - 8.0);
        let left = field.left().min(room.right() - wide - 4.0).max(room.left() + 4.0);
        let top = if rises { field.top() - 2.0 - tall } else { field.bottom() + 2.0 };
        let place = Rect::from_min_size(pos2(left, top), vec2(wide, tall));
        choice.place = place;
        ground(ui, set, place, "page list", set.words.say(OPTIONS));
        let mut taken = None;
        ui.scope_builder(UiBuilder::new().max_rect(place.shrink(5.0)).id_salt("page list"), |ui| {
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, LINE, lines.len(), |ui, shown| {
                for (nth, name) in &lines[shown] {
                    let line = ui.allocate_space(vec2(ui.available_width(), LINE)).1;
                    let open = nth.is_none_or(|nth| choice.is_open(nth));
                    let face = if nth.is_none() { Face::Title } else { Face::Text };
                    let ink = if open && nth.is_some() { theme.foreground } else { theme.muted };
                    if let Some(nth) = *nth {
                        let on = usize::try_from(choice.picker.selected) == Ok(nth);
                        let pressed = press(ui, Id::unique("option").with(nth), line, name, Look::Bare, theme);
                        pressed.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, open, on, *name));
                        if pressed.clicked() && open {
                            taken = Some(nth);
                        }
                        if nth == choice.active {
                            ui.painter().rect_filled(line, RADIUS_MD, theme.hover);
                        }
                        if on {
                            let mark = set.icon(icon::CHECK, 13.0, theme.foreground);
                            ui.painter().galley(line.left_center() + vec2(6.0, -7.0), mark, theme.foreground);
                        }
                    }
                    let said = set.line(&**name, Theme::text(face, TEXT_BODY, ink), line.width() - 34.0);
                    ui.painter().galley(line.left_center() + vec2(26.0, -said.size().y / 2.0), said, ink);
                }
            });
        });
        if let Some(nth) = taken {
            self.choose(nth, orders);
        }
    }
}

/// The ground of what lies over a page, which gets no press through it.
pub fn ground(ui: &Ui, set: &Setter, place: Rect, id: &str, name: &str) {
    let held = ui.interact(place, Id::unique(id), Sense::click_and_drag() - Sense::FOCUSABLE);
    held.widget_info(|| WidgetInfo::labeled(Role::Group, true, name));
    ui.painter().add(set.theme.shadow().as_shape(place, RADIUS_LG));
    ui.painter().rect(
        place,
        RADIUS_LG,
        set.theme.overlay(),
        Theme::hairline(set.theme.overlay().blend(set.theme.edge)),
        StrokeKind::Inside,
    );
}

/// Something wrong with the page, under its address.
pub fn line(ui: &Ui, set: &Setter, place: Rect, said: &str) {
    let held = ui.interact(place, Id::unique("page wrong"), Sense::hover());
    held.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    let mark = set.icon(icon::WARNING, 13.0, set.theme.danger);
    ui.painter().galley(place.left_center() + vec2(14.0, -mark.size().y / 2.0), mark, set.theme.danger);
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.danger), place.width() - 46.0);
    ui.painter().galley(place.left_center() + vec2(34.0, -said.size().y / 2.0), said, set.theme.danger);
}

/// Why the last thing was not done, at the foot of the page.
pub fn toast(ui: &Ui, set: &Setter, room: Rect, problem: &str) {
    let ink = Theme::text(Face::Text, TEXT_META, set.theme.foreground);
    let said = set.text(problem, ink, room.width().min(440.0) - 52.0);
    let size = said.size() + vec2(28.0, 18.0);
    let place = Rect::from_min_size(pos2(room.center().x - size.x / 2.0, room.bottom() - size.y - 12.0), size);
    ground(ui, set, place, "page said", problem);
    ui.painter().galley(place.min + vec2(14.0, 9.0), said, set.theme.foreground);
}

/// Over a picture that stays as it is.
pub fn paused(ui: &Ui, set: &Setter, place: Rect) {
    let said = set.line(set.words.say(PAUSED), Theme::text(Face::Title, TEXT_BODY, set.theme.foreground), 200.0);
    let ground = Rect::from_center_size(place.center(), said.size() + vec2(28.0, 16.0));
    let held = ui.interact(ground, Id::unique("paused"), Sense::hover());
    held.widget_info(|| WidgetInfo::labeled(Role::Label, true, set.words.say(PAUSED)));
    ui.painter().rect_filled(ground, RADIUS_LG, set.theme.overlay());
    ui.painter().galley(ground.center() - said.size() / 2.0, said, set.theme.foreground);
}

/// The passkey a page waits for, over the top of it as the browser's own dialog would be. Says when it is refused.
pub fn passkey(ui: &Ui, set: &Setter, room: Rect, asked: &PasskeyRequest) -> bool {
    let (words, theme) = (set.words, set.theme);
    let (title, hint) = match asked.kind {
        PasskeyKind::Get => (SIGN_IN, SIGN_IN_HINT),
        PasskeyKind::Create => (CREATE, CREATE_HINT),
    };
    let wide = (room.width() - 24.0).min(420.0);
    let width = wide - 48.0 - 14.0;
    let quiet = |text: String| set.text(text, Theme::text(Face::Text, TEXT_META, theme.muted), width);
    let title = words.fill(title, super::address::host(&asked.origin));
    let user =
        asked.user.as_ref().map(|user| if user.display_name.is_empty() { &user.name } else { &user.display_name });
    let left = asked.until - Time::now().0;
    let seconds = (left.max(0) as u64).div_ceil(1000);
    ui.ctx().request_repaint_after(Duration::from_millis((left.max(0) as u64 % 1000).max(50)));
    let mut said = vec![set.text(&*title, Theme::text(Face::Title, TEXT_BODY, theme.foreground), width)];
    said.extend(user.map(|user| quiet(words.fill(FOR, user))));
    said.push(quiet(words.say(hint).into()));
    said.push(quiet(words.fill(LEFT, seconds.to_string())));
    let tall: f32 = said.iter().map(|text| text.size().y + 5.0).sum();
    let place = Rect::from_min_size(pos2(room.center().x - wide / 2.0, room.top() + 8.0), vec2(wide, tall + 66.0));
    ground(ui, set, place, "passkey", &title);
    let mark = set.icon(icon::KEY, 20.0, theme.live);
    ui.painter().galley(place.min + vec2(14.0, 14.0), mark, theme.live);
    let mut top = place.top() + 14.0;
    for text in said {
        let size = text.size();
        ui.painter().galley(pos2(place.left() + 48.0, top), text, Color32::PLACEHOLDER);
        top += size.y + 5.0;
    }
    let name = set.line(words.say(CANCEL), Theme::text(Face::Text, TEXT_BODY, theme.foreground), 160.0);
    let button = Rect::from_min_size(pos2(place.left() + 48.0, top + 5.0), vec2(name.size().x + 28.0, 32.0));
    let pressed = press(ui, Id::unique("refuse passkey"), button, words.say(CANCEL), Look::Outline, theme);
    ui.painter().galley(button.center() - name.size() / 2.0, name, theme.foreground);
    pressed.clicked()
}

/// What the screen of a mochi says while it opened no page.
pub fn dark(ui: &Ui, set: &Setter) {
    let (theme, middle) = (set.theme, ui.max_rect().center().x);
    let mark = set.icon(icon::MONITOR, 20.0, theme.muted);
    let center = pos2(middle, ui.max_rect().top() + 50.0);
    ui.painter().galley(center - mark.size() / 2.0, mark, theme.muted);
    // A line through it, with a little of the ground beside.
    let line = |by: f32| [center + vec2(-8.5 + by, -8.5), center + vec2(8.5, 8.5 - by)];
    ui.painter().line_segment(line(2.6), Stroke::new(1.8, theme.seen(ui.ctx(), Ground::Page, center)));
    ui.painter().line_segment(line(0.0), Stroke::new(1.5, theme.muted));
    let mut top = center.y + 16.0;
    let lines = [(DARK, Face::Medium, TEXT_BODY, theme.foreground), (DARK_HINT, Face::Text, TEXT_META, theme.muted)];
    for (says, face, size, ink) in lines {
        let mut job = LayoutJob::single_section(set.words.say(says).into(), Theme::text(face, size, ink));
        (job.halign, job.wrap.max_width) = (Align::Center, (ui.max_rect().width() - 32.0).min(248.0));
        let said = set.job(job);
        let place = Rect::from_min_size(pos2(middle - said.size().x / 2.0, top), said.size());
        let read = ui.interact(place, ui.scope_id().with(("dark", size as u32, ink)), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.text()));
        top = place.bottom() + 6.0;
        ui.painter().galley(pos2(middle, place.top()), said, ink);
    }
}

/// Why this machine has no browser to show.
pub fn unavailable(view: &View, tabs: &Tabs) -> String {
    let said = view.set.words.fill(NO_BROWSER, &view.store.machine);
    [Some(said), tabs.reason.as_ref().map(|why| view.set.words.kept(why))]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
}
