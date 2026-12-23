//! The browser of the agent: its page as the core draws it, in which a person clicks and writes too.

use super::{
    Asks, Pane,
    page::{Page, field},
};
use crate::{
    app::{Order, View},
    pictures,
    sheet::{Look, icon_button, press},
    texts::{BACK, FORWARD, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    ThreadId,
    browser::{
        self, Changed, Direction, Frame, FrameAnswer, FrameParams, Gesture, Input, InputParams, Point, Status, Tabs,
    },
    threads::ThreadParams,
};
use client::Told;
use egui::{
    Color32, ColorImage, Event, EventFilter, Id, Key, Modifiers, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, pos2, vec2,
};

const NO_BROWSER: Text = Text("The agent has no browser open", "L'agent n'a pas de navigateur ouvert");
const ADDRESS: Text = Text("Address of the page", "Adresse de la page");
const RELOAD: Text = Text("Reload", "Recharger");
const UNTITLED: Text = Text("Untitled page", "Page sans titre");
const BAR: f32 = 46.0;
const TABS: f32 = 34.0;
/// No picture is drawn from more points than this on its longest side.
const LARGEST: u32 = 2048;

#[derive(Default)]
pub struct Browser {
    page: Page,
    revision: u64,
    thread: Option<ThreadId>,
    tabs: Option<Result<Tabs, String>>,
    /// The tab a person chose to look at. Without one, that of the agent.
    tab: Option<String>,
    /// Another number each time the pictures begin anew: an answer to an older question asks for no more.
    run: u64,
    asked: bool,
    frame: Option<browser::Page>,
    came: Option<ColorImage>,
    shown: Option<TextureHandle>,
    address: String,
    /// The size the page was given to fill the panel.
    fits: Option<(u32, u32)>,
}

impl Browser {
    /// Asks for the next picture: the core answers once the page changed, so nothing is asked while it does not.
    fn next(&mut self, asks: &Asks) {
        let live = matches!(&self.tabs, Some(Ok(tabs)) if tabs.live && !tabs.tabs.is_empty());
        if self.asked || !live {
            return;
        }
        self.asked = true;
        let after = self.frame.as_ref().map(|page| page.id.clone());
        let params =
            FrameParams { thread_id: asks.thread, tab_id: self.tab.clone(), max_width: None, quality: None, after };
        let run = self.run;
        let read = |answer: Result<FrameAnswer, String>| match answer.ok()? {
            FrameAnswer::New(picture) => Some(Some((pictures::decode(&picture.base64, LARGEST)?, picture.page))),
            FrameAnswer::Same { .. } => Some(None),
        };
        asks.read::<Self, Frame, _>(params, read, move |pane, answer, asks| {
            if pane.run != run {
                return;
            }
            pane.asked = false;
            // Without a picture, the next event asks again.
            let Some(answer) = answer else {
                return pane.frame = None;
            };
            if let Some((image, page)) = answer {
                if pane.frame.as_ref().is_none_or(|before| before.url != page.url) {
                    pane.address.clone_from(&page.url);
                }
                (pane.came, pane.frame) = (Some(image), Some(page));
            }
            pane.next(asks);
        });
    }

    fn put(&mut self, tabs: Result<Tabs, String>, asks: &Asks) {
        let known = |tab: &String| tabs.iter().flat_map(|tabs| &tabs.tabs).any(|one| one.tab_id == *tab);
        if !self.tab.as_ref().is_some_and(known) {
            self.tab = None;
        }
        self.tabs = Some(tabs);
        self.revision += 1;
        self.next(asks);
    }

    fn input(&self, input: Gesture) -> Option<Order> {
        let (thread_id, frame_id) = (self.thread?, self.frame.as_ref()?.id.clone());
        Some(Order::tell::<Input>(InputParams { thread_id, frame_id, input }))
    }

    /// Back, forward, again, and where the page is.
    fn bar(&mut self, ui: &mut Ui, view: &View, bar: Rect, orders: &mut Vec<Order>) {
        let (words, middle) = (view.set.words, bar.center().y);
        let ways = [
            (icon::ARROW_LEFT, words.say(BACK), Gesture::History { direction: Direction::Back }),
            (icon::ARROW_RIGHT, words.say(FORWARD), Gesture::History { direction: Direction::Forward }),
            (icon::REFRESH, words.say(RELOAD), Gesture::Reload),
        ];
        for (nth, (mark, name, gesture)) in ways.into_iter().enumerate() {
            let at = pos2(bar.left() + 24.0 + nth as f32 * 32.0, middle);
            if icon_button(ui, view.set, at, mark, 15.0, name, self.frame.is_some()) {
                orders.extend(self.input(gesture));
            }
        }
        let place =
            Rect::from_min_max(pos2(bar.left() + 108.0, middle - 16.0), pos2(bar.right() - 10.0, middle + 16.0));
        if field(ui, view.set, place, (icon::GLOBE, words.say(ADDRESS)), &mut self.address) {
            let url = self.address.trim();
            let here = ["localhost", "127."].iter().any(|own| url.starts_with(own));
            let scheme = if here { "http" } else { "https" };
            let url = if url.contains("://") { url.into() } else { format!("{scheme}://{url}") };
            orders.extend(self.input(Gesture::Navigate { url }));
        }
    }

    /// The tabs, when there are several. Says which was pressed.
    fn tabs(ui: &Ui, view: &View, place: Rect, tabs: &Tabs, chosen: Option<&String>) -> Option<String> {
        let (set, theme) = (view.set, view.set.theme);
        let wide = (place.width() / tabs.tabs.len() as f32).min(180.0);
        let mut pressed = None;
        for (nth, tab) in tabs.tabs.iter().enumerate() {
            let at = pos2(place.left() + nth as f32 * wide, place.top());
            let ground = Rect::from_min_size(at, vec2(wide - 4.0, place.height() - 6.0));
            let on = chosen.map_or(tab.active, |chosen| *chosen == tab.tab_id);
            let name = if tab.title.is_empty() { set.words.say(UNTITLED) } else { &tab.title };
            if press(ui, Id::unique(("page", &tab.tab_id)), ground, name, Look::Bare, theme).clicked() {
                pressed = Some(tab.tab_id.clone());
            }
            if on {
                ui.painter().rect_filled(ground, 6, theme.active);
            }
            let ink = if on { theme.foreground } else { theme.muted };
            let label = set.line(name, Theme::text(Face::Text, TEXT_META, ink), ground.width() - 16.0);
            ui.painter().galley(pos2(ground.left() + 8.0, ground.center().y - label.size().y / 2.0), label, ink);
        }
        pressed
    }

    fn picture(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) {
        if let Some(image) = self.came.take() {
            match &mut self.shown {
                Some(shown) => shown.set(image, TextureOptions::LINEAR),
                None => self.shown = Some(ui.ctx().load_texture("browser", image, TextureOptions::LINEAR)),
            }
        }
        let (Some(shown), Some(frame)) = (&self.shown, &self.frame) else {
            return crate::sheet::spinner(ui, room.center(), 5.0, view.set.theme.accent_text);
        };
        let size = vec2(frame.width as f32, frame.height as f32);
        let size = size * (room.size() / size).min_elem();
        let place = Rect::from_min_size(pos2(room.center().x - size.x / 2.0, room.top()), size);
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().image(shown.id(), place, whole, Color32::WHITE);
        let held = ui.interact(place, Id::unique("browser page"), Sense::click_and_drag());
        held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &frame.title));
        if held.has_focus() {
            ui.painter().rect_stroke(place, 0, Stroke::new(1.0, view.set.theme.accent), StrokeKind::Inside);
        }
        let done = gestures(ui, &held, place, (frame.width, frame.height));
        orders.extend(done.into_iter().filter_map(|gesture| self.input(gesture)));
        // The page is made as large as the panel, once that is still.
        let fits = (room.width() as u32, room.height() as u32);
        if self.fits != Some(fits) && !ui.input(|input| input.pointer.any_down()) {
            self.fits = Some(fits);
            orders.extend(self.input(Gesture::Viewport {
                width: fits.0,
                height: fits.1,
                fit: Some(true),
                follow: Some(true),
            }));
        }
    }
}

impl Pane for Browser {
    fn ask(&mut self, asks: &Asks) {
        (self.thread, self.asked, self.run) = (Some(asks.thread), false, self.run + 1);
        asks.ask::<Self, Status>(ThreadParams { thread_id: asks.thread }, |pane, tabs, asks| pane.put(tabs, asks));
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        let Ok(changed) = told.read::<Changed>() else {
            return;
        };
        if changed.thread_id == asks.thread {
            let Changed { live, tabs, .. } = changed;
            self.put(Ok(Tabs { live, tabs, available: true, reason: None }), asks);
        }
    }

    fn flip(&mut self, tab: &str, asks: &Asks) {
        (self.tab, self.frame, self.asked, self.run) = (Some(tab.into()), None, false, self.run + 1);
        self.next(asks);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let words = view.set.words;
        let whole = ui.max_rect();
        let tabs = match &self.tabs {
            Some(Ok(tabs)) if tabs.live && !tabs.tabs.is_empty() => tabs.clone(),
            other => {
                let said = match other {
                    Some(Ok(tabs)) => Some(tabs.reason.clone().unwrap_or_else(|| words.say(NO_BROWSER).into())),
                    Some(Err(problem)) => Some(problem.clone()),
                    None => None,
                };
                return self.page.show(ui, view, self.revision, orders, |rows| rows.missing(said.as_ref()));
            }
        };
        self.bar(ui, view, whole.with_max_y(whole.top() + BAR), orders);
        let mut top = whole.top() + BAR;
        if tabs.tabs.len() > 1 {
            let place = Rect::from_min_max(pos2(whole.left() + 10.0, top), pos2(whole.right() - 10.0, top + TABS));
            let pressed = Self::tabs(ui, view, place, &tabs, self.tab.as_ref());
            orders.extend(pressed.map(|tab| Order::Panel(super::Wish::Flip(tab))));
            top += TABS;
        }
        let room = whole.with_min_y(top);
        ui.scope_builder(UiBuilder::new().max_rect(room), |ui| self.picture(ui, view, room, orders));
    }
}

/// What a person did in the page since the last frame.
fn gestures(ui: &Ui, held: &Response, place: Rect, (width, height): (u32, u32)) -> Vec<Gesture> {
    let point = |at: Pos2| {
        let part = ((at - place.min) / place.size()).clamp(Vec2::ZERO, Vec2::splat(1.0));
        Point { x: part.x.into(), y: part.y.into() }
    };
    let mut done = Vec::new();
    if let Some(at) = held.interact_pointer_pos().filter(|_| held.clicked()) {
        held.request_focus();
        let count = if held.double_clicked() { 2 } else { 1 };
        let shift = ui.input(|input| input.modifiers.shift);
        done.push(Gesture::Tap { at: point(at), width, height, count: Some(count), shift });
    }
    let ends = ui.input(|input| input.pointer.press_origin().zip(input.pointer.latest_pos()));
    if held.drag_stopped()
        && let Some((from, to)) = ends
    {
        done.push(Gesture::Drag { from: point(from), to: point(to), width, height });
    }
    let by = ui.input(|input| input.smooth_scroll_delta());
    if let Some(at) = held.hover_pos().filter(|_| by != Vec2::ZERO) {
        let scale = width as f32 / place.width();
        let by = (-by * scale).clamp(Vec2::splat(-2000.0), Vec2::splat(2000.0));
        done.push(Gesture::Scroll { x: by.x.into(), y: by.y.into(), at: Some(point(at)) });
    }
    if held.has_focus() {
        // Escape gives the keyboard back to the window.
        let filter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(held.id, filter));
        done.extend(ui.input(|input| input.events.iter().filter_map(typed).collect::<Vec<_>>()));
    }
    done
}

fn typed(event: &Event) -> Option<Gesture> {
    match event {
        Event::Text(text) | Event::Paste(text) => Some(Gesture::Text { text: text.clone() }),
        Event::Key { key, pressed: true, modifiers, .. } => pressed(*key, *modifiers).map(|key| Gesture::Key { key }),
        _ => None,
    }
}

/// A key by its name in a browser. What it writes comes as text.
fn pressed(key: Key, held: Modifiers) -> Option<String> {
    let name = match key {
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::Enter | Key::Tab | Key::Backspace | Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown => {
            key.name()
        }
        _ if held.command => key.name(),
        _ => return None,
    };
    let held = [(held.command, "Control+"), (held.alt, "Alt+"), (held.shift, "Shift+")];
    let held: String = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    Some(held + if name.len() == 1 { name.to_lowercase() } else { name.to_string() }.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_has_the_name_a_browser_gives_it() {
        let held = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(pressed(Key::A, Modifiers::COMMAND).as_deref(), Some("Control+a"));
        assert_eq!(pressed(Key::ArrowDown, held).as_deref(), Some("Control+Shift+ArrowDown"));
        assert_eq!(pressed(Key::PageUp, Modifiers::NONE).as_deref(), Some("PageUp"));
        assert_eq!(pressed(Key::A, Modifiers::NONE), None, "a letter comes as text");
    }
}
