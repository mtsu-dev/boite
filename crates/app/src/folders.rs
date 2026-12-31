//! Choosing the folder of a new project among those of a machine.

use crate::{
    app::{Order, Reached, View},
    cut, menu,
    sheet::{Look, Setter, press},
    store::News,
    texts::{CANCEL, MACHINE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    wheel,
};
use api::projects::{Add, AddParams, Browsed};
use egui::{
    Align2, Color32, Context, FontId, Frame, Galley, Id, Key, Margin, Modal, ModalResponse, Pos2, Rect, Role,
    ScrollArea, Sense, StrokeKind, TextEdit, Ui, Vec2, output::OutputEvent, pos2, text_edit::TextEditState, vec2,
};
use std::sync::Arc;

const CHOOSE_FOLDER: Text = Text("Choose this folder", "Choisir ce dossier");
const FOLDER_PATH: Text = Text("Path of a folder", "Chemin d'un dossier");
const FOLDER_ABOVE: Text = Text("Folder above", "Dossier parent");
const SIZE: Vec2 = vec2(520.0, 440.0);
/// How tall it is at least: one that has less room scrolls.
const LEAST: f32 = 260.0;
const LINE: f32 = 36.0;
const FIELD: f32 = 38.0;
/// How tall a button is at the end of a dialog, and what is between two.
pub const HIGH: f32 = 34.0;
const GAP: f32 = 8.0;

/// The browser while it is open.
#[derive(Default)]
pub struct Folders {
    at: Option<Browsed>,
    /// What is written: a path to go to, or the beginning of a name in the folder.
    written: String,
}

impl Folders {
    pub fn found(&mut self, folder: Browsed) {
        self.written.clone_from(&folder.path);
        self.at = Some(folder);
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        let (set, theme) = (view.set, view.set.theme);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(16)).fill(theme.overlay());
        let mut chosen = false;
        let shown = whole(ui, Id::unique("folders"), frame, |ui| {
            let room = room(ui.ctx());
            let size = vec2(SIZE.x.min(room.x), room.y.clamp(LEAST, SIZE.y));
            let area = ui.allocate_response(size, Sense::hover()).rect;
            // The machine has a line of its own where one has no room for all.
            let has_line = view.machines.is_several() && size.x < SIZE.x;
            let names = [CHOOSE_FOLDER, CANCEL].map(|name| set.words.say(name));
            let (places, tall) = ends(set, &names, size.x);
            let foot = if has_line { tall + GAP + HIGH } else { tall };
            self.field(ui, set, area.with_max_y(area.top() + FIELD), orders);
            let list = Rect::from_min_max(
                pos2(area.left(), area.top() + FIELD + 8.0),
                pos2(area.right(), area.bottom() - foot - 10.0),
            );
            self.list(ui, set, list, orders);
            machine(ui, view, (area.left_bottom() - vec2(0.0, foot - HIGH), size.x), orders);
            let path = self.at.as_ref().map(|at| at.path.clone());
            let choose = end(ui, set, area.right_bottom(), names[0], Look::Primary).1;
            if let Some(path) = path.filter(|_| choose) {
                orders.push(Order::ask::<Add>(AddParams { path, name: None }, News::Begun));
                chosen = true;
            }
            end(ui, set, area.right_bottom() + places[1], names[1], Look::Bare).1
        });
        !(chosen || shown.inner || shown.should_close())
    }

    fn field(&mut self, ui: &mut Ui, set: &Setter, place: Rect, orders: &mut Vec<Order>) {
        let theme = set.theme;
        ui.painter().rect(place, 10, theme.background, Theme::hairline(theme.edge), StrokeKind::Inside);
        let id = Id::unique("folder path");
        let mark = set.icon(icon::FOLDER, 16.0, theme.muted);
        ui.painter().galley(pos2(place.left() + 12.0, place.center().y - 8.0), mark, theme.muted);
        let edit = TextEdit::singleline(&mut self.written)
            .id(id)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(FontId::new(TEXT_META, Face::Mono.into()))
            .text_color(theme.foreground);
        let inside = Rect::from_min_max(pos2(place.left() + 38.0, place.top() + 10.0), place.max - vec2(12.0, 8.0));
        let field = ui.place(inside, edit.desired_width(inside.width()));
        field.widget_info(|| egui::WidgetInfo::text_edit(true, "", &self.written, set.words.say(FOLDER_PATH)));
        if field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            orders.push(Order::Browse(Some(self.written.clone())));
        }
        if ui.memory(|memory| memory.focused().is_none()) {
            field.request_focus();
        }
    }

    fn list(&self, ui: &mut Ui, set: &Setter, area: Rect, orders: &mut Vec<Order>) {
        let Some(at) = &self.at else { return };
        // What is written after the folder names those to show.
        let begun =
            self.written.strip_prefix(&*at.path).unwrap_or_default().trim_start_matches(['/', '\\']).to_lowercase();
        let up = at.parent.iter().map(|path| (icon::ARROW_UP, set.words.say(FOLDER_ABOVE), path));
        let inside = at.directories.iter().filter(|folder| folder.name.to_lowercase().starts_with(&begun));
        let lines: Vec<_> = up.chain(inside.map(|folder| (icon::FOLDER, &*folder.name, &folder.path))).collect();
        ui.scope_builder(egui::UiBuilder::new().max_rect(area).id_salt(&at.path), |ui| {
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, LINE, lines.len(), |ui, seen| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (mark, name, path) in &lines[seen] {
                    let place = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
                    let pressed = press(ui, Id::unique(("folder", path)), place, name, Look::Bare, set.theme);
                    let mark = set.icon(*mark, 16.0, set.theme.muted);
                    ui.painter().galley(pos2(place.left() + 12.0, place.center().y - 8.0), mark, set.theme.muted);
                    let text = set.line(*name, Theme::text(Face::Text, TEXT_BODY, set.theme.foreground), f32::INFINITY);
                    let line = Rect::from_min_max(pos2(place.left() + 38.0, place.top()), place.max - vec2(12.0, 0.0));
                    cut::line(ui, text, line);
                    if pressed.clicked() {
                        orders.push(Order::Browse(Some((*path).clone())));
                    }
                }
            });
        });
    }
}

/// Whose folders these are, and those of which other machine a person can have instead.
fn machine(ui: &Ui, view: &View, (at, wide): (Pos2, f32), orders: &mut Vec<Order>) {
    let (set, machines) = (view.set, view.machines);
    if !machines.is_several() {
        return;
    }
    let ink = set.theme.foreground;
    let name = machines.name(view.seat);
    let text = set.line(name, Theme::text(Face::Text, TEXT_META, ink), 180.0_f32.min(wide - 66.0));
    let place = Align2::LEFT_BOTTOM.anchor_size(at, vec2(text.size().x + 66.0, HIGH));
    let said = format!("{}: {name}", set.words.say(MACHINE));
    let pressed = press(ui, end_id("machine"), place, &said, Look::Outline, set.theme);
    for (mark, left) in [(icon::MONITOR, place.left() + 12.0), (icon::CHEVRON_DOWN, place.right() - 24.0)] {
        let mark = set.icon(mark, 14.0, set.theme.muted);
        ui.painter().galley(pos2(left, place.center().y - 7.0), mark, set.theme.muted);
    }
    ui.painter().galley(pos2(place.left() + 34.0, place.center().y - text.size().y / 2.0), text, ink);
    menu::under(&pressed, |ui| {
        for (seat, _) in machines.all() {
            if (seat == view.seat || machines.reached(seat) == Reached::Ready)
                && menu::choice(ui, set, seat == view.seat, machines.name(seat), None)
            {
                orders.push(Order::Browse(None).on(seat));
                ui.close();
            }
        }
    });
}

/// How large what is in a dialog can be. Something of the window shows on each side of it.
pub fn room(ctx: &Context) -> Vec2 {
    (ctx.content_rect().size() - vec2(72.0, 72.0)).max(vec2(120.0, 60.0))
}

/// Draws a dialog over the window. One that is taller than the window, as over the keyboard of a phone on its side,
/// scrolls.
pub fn whole<T>(ui: &Ui, id: Id, frame: Frame, inside: impl FnOnce(&mut Ui) -> T) -> ModalResponse<T> {
    let tall = room(ui.ctx()).y;
    // What reaches in the margin, as the button that closes it, is cut by nothing.
    let margin = frame.inner_margin;
    let high = tall + margin.sum().y;
    let modal = Modal::new(id).frame(frame.inner_margin(0));
    // What is only measured the first time holds no keyboard yet: the dialog comes with the pass after it.
    let measured = id.with("measured");
    let was_measured = ui.data_mut(|data| data.remove_temp::<bool>(measured)).is_some();
    let is_new = was_measured || !ui.memory(|memory| memory.areas().visible_last_frame(&modal.area.layer()));
    modal.show(ui.ctx(), |ui| {
        if ui.is_sizing_pass() {
            ui.data_mut(|data| data.insert_temp(measured, true));
        }
        // Its corners are round, and the shade of what goes on under an edge is not.
        let shade = std::mem::replace(&mut ui.spacing_mut().scroll.fade.strength, 0.0);
        let mut page = ScrollArea::vertical().content_margin(margin).max_height(high).min_scrolled_height(high);
        if is_new {
            page = page.vertical_scroll_offset(0.0);
        }
        // What is asked to scroll takes that from the events as it is drawn.
        let leaves = ui.input(|input| input.events.iter().any(wheel::is_reader));
        let shown = page.show(ui, |ui| {
            ui.spacing_mut().scroll.fade.strength = shade;
            let inner = inside(ui);
            follow(ui, id.with("written"), (is_new, leaves), (tall, margin));
            inner
        });
        shown.inner
    })
}

/// How long a page inside a dialog can take to bring what has the keyboard in view, in seconds.
const BROUGHT: f64 = 0.5;

/// What has the keyboard, how tall the room was, since when, how far down in it the caret is, and where it was, unless the
/// page was asked to move just then.
type Followed = (Id, f32, f64, Option<f32>, Option<f32>);

/// Brings what has the keyboard in view as it takes it, as the dialog comes or as the room changes: the keyboard of a
/// phone takes half of it. A button that has it from the start stays where it is: the dialog opens on its title.
/// `leaves` is whether a reader of the window goes elsewhere in it.
fn follow(ui: &Ui, id: Id, (is_new, leaves): (bool, bool), (tall, margin): (f32, Margin)) {
    if is_new {
        ui.data_mut(|data| data.remove::<Followed>(id));
    }
    let Some(focused) = ui.memory(|memory| memory.focused()) else { return };
    let drawn = ui.ctx().viewport(|viewport| viewport.this_pass.widgets.get(focused).copied());
    let Some(drawn) = drawn.filter(|drawn| drawn.layer_id == ui.layer_id()) else { return };
    if is_new && TextEditState::load(ui.ctx(), focused).is_none() {
        ui.data_mut(|data| {
            data.insert_temp(id, (focused, tall, f64::NEG_INFINITY, None::<f32>, Some(drawn.rect.top())))
        });
    }
    if ui.is_sizing_pass() {
        return;
    }
    // A long text goes on past its box: what is written there is at the caret.
    let caret = ui.output(|output| output.ime.map(|ime| ime.cursor_rect.expand(8.0)));
    let at = caret.map(|caret| caret.top() - drawn.rect.top());
    // Past the end of the page there is nothing to go to, and each frame would go further.
    let all = ui.min_rect() + margin;
    let place = caret.unwrap_or(drawn.rect).intersect(all);
    let (time, is_held) = ui.input(|input| (input.time, input.pointer.any_down()));
    // What egui says that a key or a word did to the field, which is drawn by now: many keys write, and Alt does not.
    let writes = ui.output(|output| output.events.iter().any(is_written));
    let (since, stands) = ui.data(|data| {
        let last = data.get_temp::<Followed>(id);
        let before = last.filter(|before| (before.0, before.1) == (focused, tall));
        // Who writes goes with the caret, also in a box that is taller than the room, or that they had scrolled away.
        let moves = |was: Option<f32>| at.zip(was).is_some_and(|(at, was)| (at - was).abs() > 1.0);
        let stays = before.filter(|before| !writes && !moves(before.3));
        let since = stays.map_or(time, |before| if leaves { f64::NEG_INFINITY } else { before.2 });
        (since, last.is_none_or(|last| last.4.is_some_and(|top| (top - drawn.rect.top()).abs() < 0.1)))
    });
    // A page in the dialog moves it meanwhile, and a hand goes before both.
    let is_out = time - since < BROUGHT && !is_held && !ui.clip_rect().expand(0.5).contains_rect(place);
    // egui moves the page after it placed what is in it, step by step. Who asks before it stands again is a step behind, and
    // goes too far, then back.
    let asks = is_out && stands;
    if asks {
        ui.scroll_to_rect(place.expand(8.0).intersect(all), None);
    } else if is_out {
        ui.ctx().request_repaint();
    }
    let top = Some(drawn.rect.top()).filter(|_| !asks);
    ui.data_mut(|data| data.insert_temp::<Followed>(id, (focused, tall, since, at, top)));
}

/// Whether a field was written in or its caret moved.
fn is_written(event: &OutputEvent) -> bool {
    let is_change = matches!(event, OutputEvent::ValueChanged(_) | OutputEvent::TextSelectionChanged(_));
    is_change && event.widget_info().role == Role::TextInput
}

/// Where the lower right corners of these buttons are from that of their dialog, in lines that are no wider than this, and
/// how tall the lines are. The first is the one in the corner.
pub fn ends(set: &Setter, names: &[&str], width: f32) -> (Vec<Vec2>, f32) {
    let (mut at, mut all) = (Vec2::ZERO, Vec::new());
    for name in names {
        let wide = own(set, name, set.theme.foreground).1.x;
        if at.x < 0.0 && wide - at.x > width {
            at = vec2(0.0, at.y - HIGH - GAP);
        }
        all.push(at);
        at.x -= wide + GAP;
    }
    (all, HIGH - at.y)
}

/// The name on a button, and how large the button is.
fn own(set: &Setter, name: &str, ink: Color32) -> (Arc<Galley>, Vec2) {
    let text = set.line(name, Theme::text(Face::Title, TEXT_BODY, ink), f32::INFINITY);
    let size = vec2(text.size().x + 32.0, HIGH);
    (text, size)
}

/// What the keyboard knows the button of this name by.
pub fn end_id(name: &str) -> Id {
    Id::unique(("folders", name))
}

/// A button whose lower right corner is `at`: its lower left one, and whether it was pressed.
pub fn end(ui: &Ui, set: &Setter, at: Pos2, name: &str, look: Look) -> (Pos2, bool) {
    let ink = if look == Look::Primary { set.theme.accent_ink } else { set.theme.foreground };
    let (text, size) = own(set, name, ink);
    let place = Align2::RIGHT_BOTTOM.anchor_size(at, size);
    let pressed = press(ui, end_id(name), place, name, look, set.theme).clicked();
    ui.painter().galley(place.center() - text.size() / 2.0, text, ink);
    (place.left_bottom(), pressed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Align, Event, ImeEvent, Modifiers,
        accesskit::{Action, ActionRequest, TreeId},
        style::ScrollAnimation,
    };

    #[test]
    fn a_dialog_taller_than_the_window_is_whole_in_it_and_scrolls() {
        let ctx = Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 180.0));
        let mut frame = |by: f32| {
            let scrolls = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, by),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            };
            let events = vec![Event::PointerMoved(screen.center()), scrolls];
            let (mut ends, mut shows) = (Rect::NOTHING, Rect::NOTHING);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let output = ctx.run_ui(input, |ui| {
                whole(ui, Id::unique("tall"), Frame::NONE, |ui| {
                    shows = ui.clip_rect();
                    ui.allocate_space(vec2(300.0, 400.0));
                    ends = ui.allocate_space(vec2(300.0, HIGH)).1;
                });
            });
            output.drop_without_applying_deltas();
            (ends, shows)
        };
        let (ends, shows) = [0.0, 0.0].map(&mut frame)[1];
        assert!(screen.contains_rect(shows) && !shows.intersects(ends), "{shows:?} {ends:?}");
        let (ends, shows) = [-2000.0; 30].map(&mut frame)[29];
        assert!(shows.contains_rect(ends), "{shows:?} {ends:?}");
    }
    #[test]
    fn what_reaches_in_the_margin_of_a_dialog_is_not_cut() {
        let ctx = Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 480.0));
        let frame = Frame::NONE.inner_margin(Margin::same(16));
        let mut places = (Rect::NOTHING, Rect::NOTHING);
        for _ in 0..3 {
            let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                let shown = whole(ui, Id::unique("margin"), frame, |ui| {
                    let inside = ui.allocate_space(vec2(300.0, 100.0)).1;
                    let closes = ui.interact(inside.translate(vec2(0.0, -4.0)), Id::unique("closes"), Sense::click());
                    (inside, closes)
                });
                let (inside, closes) = shown.inner;
                assert_eq!(closes.interact_rect, closes.rect);
                places = (inside.expand(16.0), shown.response.rect);
            });
            output.drop_without_applying_deltas();
        }
        assert_eq!(places.0, places.1, "it is as large as with its margin");
    }

    #[test]
    fn what_takes_the_keyboard_comes_in_view() {
        // A field that takes it later, and a button that has it as the dialog comes or once it was measured.
        for (takes, is_field) in [(2, true), (0, false), (1, false)] {
            let ctx = Context::default();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 180.0));
            let (mut text, mut seen) = (String::new(), (Rect::NOTHING, Rect::NOTHING));
            for nth in 0..40 {
                let time = Some(f64::from(nth) / 60.0);
                let input = egui::RawInput { screen_rect: Some(screen), time, ..Default::default() };
                let output = ctx.run_ui(input, |ui| {
                    whole(ui, Id::unique("tall"), Frame::NONE, |ui| {
                        ui.allocate_space(vec2(300.0, 400.0));
                        let last = match is_field {
                            true => ui.add(TextEdit::singleline(&mut text)),
                            false => ui.button("Stay"),
                        };
                        if nth == takes {
                            last.request_focus();
                        }
                        seen = (last.rect, ui.clip_rect());
                    });
                });
                output.drop_without_applying_deltas();
            }
            assert_eq!(seen.1.contains_rect(seen.0), is_field, "{seen:?}");
        }
    }

    #[test]
    fn who_writes_sees_the_caret_in_a_box_that_is_taller_than_the_room_or_out_of_sight() {
        let paste = |text: &str| Event::Paste(text.to_owned());
        let nothing = Event::Ime(ImeEvent::Preedit { text: String::new(), active_range_chars: None });
        let press = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        // Some lines at once, or what writes once the page was scrolled back to its top, or what writes nothing.
        for (above, leaves, event, written) in [
            (0.0, false, paste("\ntwo\nthree\nfour\nfive"), "one\ntwo\nthree\nfour\nfive"),
            (300.0, true, paste(" two"), "one two"),
            (300.0, true, press(Key::W, Modifiers::CTRL), ""),
            (300.0, true, press(Key::AltLeft, Modifiers::ALT), "one"),
            (300.0, true, nothing, "one"),
        ] {
            let ctx = Context::default();
            ctx.all_styles_mut(|style| style.scroll_animation = ScrollAnimation::none());
            let (mut text, mut seen) = (String::from("one"), (Rect::NOTHING, Rect::NOTHING));
            for nth in 0..90 {
                let writes = (nth == 60).then(|| event.clone());
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 136.0));
                let (time, events) = (Some(f64::from(nth) / 60.0), writes.into_iter().collect());
                let input = egui::RawInput { screen_rect: Some(screen), time, events, ..Default::default() };
                let output = ctx.run_ui(input, |ui| {
                    whole(ui, Id::unique("tall"), Frame::NONE, |ui| {
                        if leaves && nth == 50 {
                            ui.scroll_to_rect(Rect::from_min_size(ui.min_rect().min, Vec2::ZERO), Some(Align::TOP));
                        }
                        ui.allocate_space(vec2(300.0, above));
                        // The box has a page of its own, which takes what egui asks for the caret.
                        let page = ScrollArea::vertical().max_height(110.0).min_scrolled_height(110.0);
                        page.show(ui, |ui| {
                            let field = ui.add(TextEdit::multiline(&mut text).min_size(vec2(300.0, 110.0)));
                            if nth == 2 {
                                field.request_focus();
                            }
                        });
                        ui.allocate_space(vec2(300.0, 100.0));
                        let caret = ui.output(|output| output.ime.map(|ime| ime.cursor_rect));
                        let now = (caret.unwrap_or(Rect::NOTHING), ui.clip_rect());
                        assert!(nth < 70 || now == seen, "{event:?}: it goes to and fro, {seen:?} {now:?}");
                        seen = now;
                    });
                });
                output.drop_without_applying_deltas();
                assert!(!leaves || nth != 59 || seen.0 == Rect::NOTHING, "the box is out of sight: {seen:?}");
            }
            assert_eq!(text, written);
            let shows = seen.0.is_positive() && seen.1.contains_rect(seen.0);
            assert_eq!(shows, written != "one", "{event:?}: {seen:?}");
        }
    }

    #[test]
    fn what_takes_the_keyboard_comes_in_view_at_one_go() {
        // At 30 frames each second a step is as long as the room.
        for rate in [30.0, 60.0] {
            let ctx = Context::default();
            let (mut text, mut last) = (String::new(), None::<Rect>);
            for nth in 0..60 {
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 136.0));
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f64::from(nth) / rate),
                    predicted_dt: 1.0 / rate as f32,
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |ui| {
                    whole(ui, Id::unique("tall"), Frame::NONE, |ui| {
                        ui.allocate_space(vec2(300.0, 300.0));
                        let field = ui.add(TextEdit::singleline(&mut text));
                        if nth == 2 {
                            field.request_focus();
                        }
                        ui.allocate_space(vec2(300.0, 300.0));
                        let went = last.map_or(0.0, |last| field.rect.top() - last.top());
                        assert!(nth < 3 || went <= 0.1, "it goes back by {went} in frame {nth}");
                        last = Some(field.rect);
                    });
                });
                output.drop_without_applying_deltas();
            }
            let left = 100.0 - last.expect("it is drawn").bottom();
            assert!((0.0..12.0).contains(&left), "it goes {left} too far");
        }
    }

    #[test]
    fn a_reader_goes_away_from_what_took_the_keyboard_unless_the_room_changes() {
        for changes in [false, true] {
            let ctx = Context::default();
            ctx.all_styles_mut(|style| style.scroll_animation = ScrollAnimation::none());
            let (mut text, mut seen) = (String::new(), (Rect::NOTHING, Rect::NOTHING));
            let mut field = None;
            for nth in 0..60 {
                let tall = if changes && nth >= 10 { 170.0 } else { 180.0 };
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(640.0, tall));
                let asked = field.filter(|_| nth == 10).map(|field: Id| ActionRequest {
                    action: Action::ScrollUp,
                    target_tree: TreeId::ROOT,
                    target_node: field.accesskit_id(),
                    data: None,
                });
                let events = asked.into_iter().map(Event::AccessKitActionRequest).collect();
                let time = Some(f64::from(nth) / 60.0);
                let input = egui::RawInput { screen_rect: Some(screen), time, events, ..Default::default() };
                let output = ctx.run_ui(input, |ui| {
                    whole(ui, Id::unique("tall"), Frame::NONE, |ui| {
                        ui.allocate_space(vec2(300.0, 400.0));
                        let last = ui.add(TextEdit::singleline(&mut text));
                        if nth == 2 {
                            last.request_focus();
                        }
                        (field, seen) = (Some(last.id), (last.rect, ui.clip_rect()));
                    });
                });
                output.drop_without_applying_deltas();
                assert!(nth != 9 || seen.1.contains_rect(seen.0), "it came in view: {seen:?}");
            }
            assert_eq!(seen.1.contains_rect(seen.0), changes, "{seen:?}");
        }
    }
}
