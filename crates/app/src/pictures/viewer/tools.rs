//! What stands around a picture that is looked at: its name, what can be done with it, how near it is, and those before
//! and after it.

use super::{COPIES, EDGE, Held, STEP, Seen, TALL, To, View, Viewer};
use crate::{
    app::Order,
    menu,
    outside::SENDS,
    pictures::{self, view::MOST},
    sheet::{Look, Setter, press, spinner},
    shown::film,
    texts::{CLOSE, DOWNLOAD, RETRY, SEND_TO, Text, ZOOM_IN, ZOOM_OUT},
    theme::{Face, TEXT_META, Theme, icon},
};
use egui::{
    Align2, CornerRadius, Pos2, Rect, Response, Role, Sense, StrokeKind, Ui, Vec2, WidgetInfo, accesskit::Live, pos2,
    vec2,
};

const COPY_IMAGE: Text = Text("Copy image", "Copier l'image");
const COPY_NAME: Text = Text("Copy file name", "Copier le nom du fichier");
const ACTIONS: Text = Text("Media actions", "Actions sur le média");
const PREVIOUS: Text = Text("Previous", "Précédente");
const NEXT: Text = Text("Next", "Suivante");
/// After which one it is.
const OF: Text = Text("of {}", "sur {}");
const FIT: Text = Text("Fit image", "Ajuster l'image");
const NONE: Text = Text(
    "This media could not be previewed. Try again or download the file to open it.",
    "Impossible d'afficher ce média. Réessayez ou téléchargez le fichier pour l'ouvrir.",
);

/// The side of a tool.
const TOOL: f32 = 32.0;

impl Viewer {
    /// Its name, its size and which one it is.
    pub(super) fn caption(&self, ui: &Ui, set: &Setter, window: Rect, made: Option<Vec2>) {
        let theme = set.theme;
        let quiet = |text: String| set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let size = made.filter(|_| match &self.items[self.at].0 {
            Seen::Chart(_) => false,
            Seen::Film(film) => film::size(ui.ctx(), film.of).is_some(),
            _ => true,
        });
        let size = size.map(|made| quiet(format!("{} × {}", made.x, made.y)));
        let count = self.items.len();
        let place = (count > 1).then(|| quiet(format!("{} {}", self.at + 1, set.words.fill(OF, count))));
        let after: f32 = [&size, &place].into_iter().flatten().map(|text| text.size().x + 14.0).sum();
        let room = window.width() - EDGE * 3.0 - TALL * 4.0 - after - 32.0;
        let name = set.line(&*self.items[self.at].1, Theme::text(Face::Title, TEXT_META, theme.foreground), room);
        let left = window.left_top() + Vec2::splat(EDGE);
        let ground = Rect::from_min_size(left, vec2(name.size().x + after + 32.0, TALL));
        surface(ui, set, ground);
        let mut x = ground.left() + 16.0;
        for text in [Some(name), size, place].into_iter().flatten() {
            let at = pos2(x, ground.center().y - text.size().y / 2.0);
            let said = ui.interact(Rect::from_min_size(at, text.size()), ui.scope_id().with(x as i32), Sense::hover());
            said.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.text()));
            x += text.size().x + 14.0;
            ui.painter().galley(at, text, theme.foreground);
        }
    }

    /// What can be done with it, and what closes it. Returns whether that was pressed.
    pub(super) fn tools(&mut self, ui: &Ui, set: &Setter, window: Rect, orders: &mut Vec<Order>) -> bool {
        let size = vec2(TOOL * 3.0 + 14.0, TALL);
        let ground = Rect::from_min_size(window.right_top() + vec2(-EDGE - size.x, EDGE), size);
        surface(ui, set, ground);
        let place = |from: f32| pos2(ground.right() - 5.0 - TOOL / 2.0 - from * (TOOL + 2.0), ground.center().y);
        if tool(ui, set, place(2.0), icon::TAKE, set.words.say(DOWNLOAD), true).clicked() {
            self.take(To::Downloads, orders);
        }
        let more = tool(ui, set, place(1.0), icon::MORE, set.words.say(ACTIONS), true);
        menu::under(&more, |ui| {
            if COPIES && self.plays().is_none() && menu::item(ui, set, icon::COPY, set.words.say(COPY_IMAGE)) {
                self.take(To::Clipboard, orders);
            }
            // A diagram has no file yet.
            if !matches!(self.items[self.at].0, Seen::Chart(_))
                && menu::item(ui, set, icon::FILE_TEXT, set.words.say(COPY_NAME))
            {
                orders.push(Order::Copy(self.items[self.at].1.clone()));
                self.tell(ui.ctx(), set.words, Ok(true));
            }
            if menu::item(ui, set, icon::TAKE, set.words.say(DOWNLOAD)) {
                self.take(To::Downloads, orders);
            }
            if SENDS && menu::item(ui, set, icon::SHARE, set.words.say(SEND_TO)) {
                self.take(To::Others, orders);
            }
        });
        let close = tool(ui, set, place(0.0), icon::CLOSE, set.words.say(CLOSE), true);
        if ui.memory(|memory| memory.focused().is_none_or(|focused| Some(focused) == self.before)) {
            close.request_focus();
        }
        close.clicked()
    }

    /// How near it is, at the foot.
    pub(super) fn nearer(&mut self, ui: &Ui, set: &Setter, window: Rect) {
        const SHARE: f32 = 82.0;
        if self.plays().is_some() {
            return;
        }
        let size = vec2(TOOL * 2.0 + SHARE + 14.0, TALL);
        let ground = Rect::from_center_size(pos2(window.center().x, window.bottom() - EDGE - TALL / 2.0), size);
        surface(ui, set, ground);
        let (middle, aside) = (ground.center(), (SHARE + TOOL) / 2.0 + 2.0);
        let scale = self.view.scale;
        if tool(ui, set, middle - vec2(aside, 0.0), icon::MINUS, set.words.say(ZOOM_OUT), scale > 1.0).clicked() {
            self.step(-STEP);
        }
        if tool(ui, set, middle + vec2(aside, 0.0), icon::PLUS, set.words.say(ZOOM_IN), scale < MOST).clicked() {
            self.step(STEP);
        }
        let place = Rect::from_center_size(middle, vec2(SHARE, TOOL));
        let name = set.words.say(FIT);
        let fit = press(ui, ui.scope_id().with("fit"), place, name, Look::Bare, set.theme).on_hover_text(name);
        if fit.clicked() {
            (self.view, self.settles) = (View::FITTED, true);
        }
        let ink = set.theme.foreground;
        let mark = set.icon(icon::LARGER, 15.0, ink);
        ui.painter().galley(pos2(place.left() + 12.0, middle.y - mark.size().y / 2.0), mark, ink);
        let share = (scale * 100.0).round();
        let share = set.words.either(format!("{share}%"), format!("{share}\u{a0}%"));
        let share = set.line(share, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY);
        ui.painter().galley(pos2(place.left() + 34.0, middle.y - share.size().y / 2.0), share, ink);
    }

    /// The one before and the one after.
    pub(super) fn others(&mut self, ui: &Ui, set: &Setter, window: Rect) {
        let sides = [
            (self.at > 0, window.left() + EDGE + 22.0, icon::ARROW_LEFT, PREVIOUS, self.at.wrapping_sub(1)),
            (self.at + 1 < self.items.len(), window.right() - EDGE - 22.0, icon::ARROW_RIGHT, NEXT, self.at + 1),
        ];
        for (is, x, mark, name, to) in sides {
            if is {
                let center = pos2(x, window.center().y);
                surface(ui, set, Rect::from_center_size(center, Vec2::splat(44.0)));
                if tool(ui, set, center, mark, set.words.say(name), true).clicked() {
                    self.go(ui.ctx(), to);
                }
            }
        }
    }

    /// What there is to say about it, over the foot; and that it is on its way.
    pub(super) fn notice(&mut self, ui: &Ui, set: &Setter, window: Rect, comes: bool) {
        let now = ui.input(|input| input.time);
        self.told.take_if(|(_, until)| *until <= now);
        let failed = matches!(self.items[self.at].0.held(ui.ctx()), Some(Held::None));
        let said = self.told.as_ref().map(|(said, _)| &**said).or(failed.then(|| set.words.say(NONE)));
        let Some(said) = said else {
            if comes {
                spinner(ui, window.center(), 10.0, set.theme.muted);
            }
            return;
        };
        if let Some((_, until)) = self.told.as_ref().filter(|(_, until)| until.is_finite()) {
            ui.ctx().request_repaint_after_secs((until - now) as f32);
        }
        let ink = set.theme.foreground;
        let text = set.text(said, Theme::text(Face::Text, TEXT_META, ink), window.width().min(560.0));
        let middle = pos2(window.center().x, window.bottom() - EDGE - TALL - 24.0 - text.size().y / 2.0);
        let ground = Rect::from_center_size(middle, text.size() + vec2(32.0, 20.0));
        surface(ui, set, ground);
        let told = ui.interact(ground, ui.scope_id().with("notice"), Sense::hover());
        told.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
        ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Polite));
        ui.painter().galley(Align2::CENTER_CENTER.anchor_size(middle, text.size()).min, text, ink);
        if failed && self.told.is_none() {
            let center = pos2(middle.x, ground.top() - 8.0 - TALL / 2.0);
            surface(ui, set, Rect::from_center_size(center, Vec2::splat(TALL)));
            if tool(ui, set, center, icon::AGAIN, set.words.say(RETRY), true).clicked() {
                pictures::again(ui.ctx());
            }
        }
    }
}

/// The ground of a group of tools.
fn surface(ui: &Ui, set: &Setter, rect: Rect) {
    let round = CornerRadius::same((rect.height().min(TALL + 2.0) / 2.0) as u8);
    ui.painter().add(set.theme.shadow().as_shape(rect, round));
    ui.painter().rect(rect, round, set.theme.overlay(), Theme::hairline(set.theme.edge), StrokeKind::Inside);
}

/// A tool of such a group.
fn tool(ui: &Ui, set: &Setter, center: Pos2, mark: char, name: &str, on: bool) -> Response {
    let place = Rect::from_center_size(center, Vec2::splat(TOOL));
    let held = press(ui, ui.scope_id().with(name), place, name, Look::Bare, set.theme);
    let ink = if on { set.theme.foreground } else { set.theme.faint };
    let mark = set.icon(mark, 17.0, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    held.on_hover_text(name)
}
