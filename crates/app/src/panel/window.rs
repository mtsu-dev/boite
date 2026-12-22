//! The window of a program that an agent shows in the panel. It is only looked at, and no picture of it is taken until
//! the person asks to see it.

use super::{Asks, Pane, Wish, page::Page};
use crate::{
    app::{Order, View},
    pictures,
    sheet::{Look, Sheet, spinner},
    texts::Text,
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    ThreadId,
    threads::ThreadParams,
    windows::{Changed, Close, Frame, FrameParams, List, Watched},
};
use client::Told;
use egui::{
    Align2, Color32, ColorImage, Id, Pos2, Rect, Role, Sense, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use std::time::{Duration, Instant};

const BAR: f32 = 46.0;
const FOOT: f32 = 30.0;
/// The widest picture the core is asked for.
const LARGEST: u32 = 2048;
/// No event says that a window of the system changed. While it is in view it is looked at again this long after a
/// picture that was new, one that was not, and none.
const MOVES: Duration = Duration::from_millis(250);
const STILL: Duration = Duration::from_millis(500);
const LATER: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Window {
    page: Page,
    revision: u64,
    thread: Option<ThreadId>,
    watch: Option<Result<Option<Watched>, String>>,
    /// The person lifted the cover.
    seen: bool,
    asked: bool,
    due: Option<Instant>,
    wide: u32,
    /// The name of the last picture and its size.
    frame: Option<(String, Vec2)>,
    came: Option<ColorImage>,
    shown: Option<TextureHandle>,
    problem: Option<String>,
}

impl Window {
    fn watched(&self) -> Option<&Watched> {
        self.watch.as_ref()?.as_ref().ok()?.as_ref()
    }

    fn put(&mut self, watch: Result<Option<Watched>, String>) {
        let opened = |watch: &Watched| (watch.window_id, watch.opened_at);
        if watch.as_ref().ok().and_then(Option::as_ref).map(opened) != self.watched().map(opened) {
            self.forget();
        }
        self.watch = Some(watch);
        self.revision += 1;
    }

    fn forget(&mut self) {
        (self.frame, self.came, self.shown, self.problem, self.due) = (None, None, None, None, None);
    }

    fn next(&mut self, asks: &Asks) {
        let Some(window_id) = self.watched().map(|watch| watch.window_id).filter(|_| self.seen && !self.asked) else {
            return;
        };
        self.asked = true;
        let previous = self.frame.as_ref().map(|(id, _)| id.clone());
        let max_width = Some(self.wide.clamp(160, LARGEST));
        let params = FrameParams { thread_id: asks.thread, window_id, max_width, quality: Some(55), previous };
        let read = |answer: Result<api::windows::Framed, String>| {
            let framed = answer?;
            let image = framed.base64.and_then(|data| pictures::decode(&data, LARGEST));
            Ok::<_, String>((image, framed.id, vec2(framed.size.width as f32, framed.size.height as f32)))
        };
        asks.read::<Self, Frame, _>(params, read, move |pane, answer, _| {
            pane.asked = false;
            if !pane.seen || pane.watched().is_none_or(|watch| watch.window_id != window_id) {
                return;
            }
            let (wait, problem) = match answer {
                Ok((Some(image), id, size)) => {
                    (pane.came, pane.frame) = (Some(image), Some((id, size)));
                    (MOVES, None)
                }
                Ok(_) => (STILL, None),
                // Closed, or put away: said over the last picture.
                Err(problem) => (LATER, Some(problem)),
            };
            (pane.due, pane.problem) = (Some(Instant::now() + wait), problem);
        });
    }

    /// Which window it is, and what puts it away.
    fn head(&self, ui: &Ui, view: &View, watch: &Watched, bar: Rect, orders: &mut Vec<Order>) {
        let (set, theme, middle) = (view.set, view.set.theme, bar.height() / 2.0);
        let mut sheet = Sheet::default();
        let mut right = bar.width() - 10.0;
        let closes = self.thread.map(|thread_id| Order::call::<Close>(ThreadParams { thread_id }));
        let hides = self.seen.then(|| flip("hide"));
        for (name, order) in [(CLOSE, closes), (HIDE, hides)] {
            let Some(order) = order else { continue };
            right = sheet.button(set, right, middle, set.words.say(name), Look::Bare, order) - 4.0;
        }
        sheet.mark(Align2::CENTER_CENTER, pos2(22.0, middle), set.icon(icon::MONITOR, 16.0, theme.muted));
        let name = Theme::text(Face::Title, TEXT_BODY, theme.foreground);
        let name = set.line(&watch.process, name, (right - 40.0).max(0.0));
        let left = 38.0 + name.size().x + 10.0;
        sheet.text(pos2(38.0, middle - name.size().y / 2.0), name);
        if let Some(title) = &watch.title {
            let title = set.line(title, Theme::text(Face::Text, TEXT_META, theme.muted), (right - left).max(0.0));
            sheet.text(pos2(left, middle - title.size().y / 2.0), title);
        }
        sheet.draw(ui, Id::unique("window head"), bar.min, orders);
    }

    /// What hides it until the person wants to look.
    fn cover(ui: &Ui, view: &View, watch: &Watched, room: Rect, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let (middle, wide) = (room.width() / 2.0, room.width() - 40.0);
        let mut sheet = Sheet::default();
        sheet.mark(Align2::CENTER_CENTER, pos2(middle, 0.0), set.icon(icon::MONITOR, 22.0, theme.muted));
        let title = words.fill(COVER, &view.store.machine);
        for (text, face, ink, top) in [
            (&*title, Face::Title, theme.foreground, 32.0),
            (&watch.process, Face::Text, theme.muted, 56.0),
            (words.say(COVERED), Face::Text, theme.muted, 78.0),
        ] {
            let line = set.line(text, Theme::text(face, TEXT_BODY, ink), wide);
            sheet.text(pos2(middle, top) - line.size() / 2.0, line);
        }
        let name = words.say(SHOW);
        let wide = crate::form::button_wide(set, name);
        sheet.button(set, middle + wide / 2.0, 116.0, name, Look::Primary, flip("show"));
        sheet.draw(ui, Id::unique("window cover"), pos2(room.left(), room.center().y - 70.0), orders);
    }

    fn picture(&mut self, ui: &Ui, view: &View, watch: &Watched, room: Rect, orders: &mut Vec<Order>) {
        if let Some(image) = self.came.take() {
            self.shown = Some(ui.ctx().load_texture("window", image, TextureOptions::LINEAR));
        }
        self.wide = (room.width() * ui.ctx().pixels_per_point()) as u32;
        let left = self.due.map(|due| due.saturating_duration_since(Instant::now())).unwrap_or_default();
        match self.asked {
            true => {}
            false if left.is_zero() => orders.push(flip("next")),
            false => ui.ctx().request_repaint_after(left),
        }
        let (Some(shown), Some((_, size))) = (&self.shown, &self.frame) else {
            return spinner(ui, room.center(), 5.0, view.set.theme.accent);
        };
        let size = *size * (room.size() / *size).min_elem().min(1.0);
        let place = Rect::from_min_size(pos2(room.center().x - size.x / 2.0, room.top()), size);
        let ink = if self.problem.is_some() { Color32::from_white_alpha(110) } else { Color32::WHITE };
        ui.painter().image(shown.id(), place, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), ink);
        let held = ui.interact(place, Id::unique("window picture"), Sense::hover());
        held.widget_info(|| WidgetInfo::labeled(Role::Image, true, view.set.words.fill(PICTURE, &watch.process)));
    }
}

impl Pane for Window {
    fn ask(&mut self, asks: &Asks) {
        (self.thread, self.asked) = (Some(asks.thread), false);
        asks.ask::<Self, List>(ThreadParams { thread_id: asks.thread }, |pane, listed, _| {
            pane.put(listed.map(|listed| listed.watch));
        });
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if let Ok(changed) = told.read::<Changed>()
            && changed.thread_id == asks.thread
        {
            self.put(Ok(changed.watch));
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        match key {
            "hide" => {
                self.seen = false;
                self.forget();
            }
            "show" => self.seen = true,
            _ => self.next(asks),
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        let Some(watch) = self.watched().cloned() else {
            let said = match &self.watch {
                Some(Err(problem)) => Some(problem.clone()),
                Some(Ok(_)) => Some(words.say(EMPTY).into()),
                None => None,
            };
            return self.page.show(ui, view, self.revision, orders, |rows| rows.missing(said.as_ref()));
        };
        let whole = ui.max_rect();
        self.head(ui, view, &watch, whole.with_max_y(whole.top() + BAR), orders);
        let room = Rect::from_min_max(whole.min + vec2(0.0, BAR), whole.max - vec2(0.0, FOOT));
        if !self.seen {
            return Self::cover(ui, view, &watch, room, orders);
        }
        self.picture(ui, view, &watch, room, orders);
        let (said, ink) = match &self.problem {
            Some(problem) => (&**problem, view.set.theme.danger),
            None => (words.say(ONLY), view.set.theme.muted),
        };
        let said = view.set.line(said, Theme::text(Face::Text, TEXT_META, ink), whole.width() - 24.0);
        let mut foot = Sheet::default();
        foot.text(pos2(12.0, 7.0), said);
        foot.draw(ui, Id::unique("window foot"), room.left_bottom(), orders);
    }
}

fn flip(what: &str) -> Order {
    Order::Panel(Wish::Flip(what.into()))
}

const CLOSE: Text = Text("Close", "Fermer");
const HIDE: Text = Text("Hide", "Masquer");
const SHOW: Text = Text("Show", "Afficher");
const COVER: Text = Text("An agent opened a window of {} here", "Un agent a ouvert ici une fenêtre de {}");
const COVERED: Text =
    Text("Nothing is captured until you show it.", "Rien n'est capturé tant que vous ne l'affichez pas.");
const PICTURE: Text = Text("Live view of {}", "Vue en direct de {}");
const ONLY: Text = Text(
    "View only: nothing you do here reaches the window.",
    "Lecture seule : vos actions ici n'agissent pas sur la fenêtre.",
);
const EMPTY: Text = Text(
    "No window is open in this conversation. An agent opens one with boite window watch.",
    "Aucune fenêtre n'est ouverte dans cette conversation. Un agent en ouvre une avec boite window watch.",
);
