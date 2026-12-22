//! A shell on screen: its cells, its cursor, and what the keyboard and the pointer do to it.

use super::{
    colours,
    glyphs::Glyphs,
    keys,
    lines::{Drawn, lines},
    lists::{Find, Recent},
    live::{FAILED, Live, PASSED, READY, RUNS, State},
    shell::Shell,
};
use crate::{
    app::{Order, View},
    theme::{Face, Theme},
};
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point},
    term::{
        TermMode,
        search::{Match, RegexSearch},
    },
    vte::ansi::CursorShape,
};
use api::terminals::{Resize, ResizeParams, TerminalId, Write, WriteParams};
use egui::{
    Context, Event, EventFilter, FontId, Galley, IMEPurpose, Id, ImeEvent, Key, Modifiers, Painter, Pos2, Rect,
    Response, Role, Sense, StrokeKind, Ui, Vec2, WidgetInfo, output::IMEOutput, pos2, vec2,
};
use std::sync::{Arc, PoisonError, atomic::Ordering::Relaxed};

/// How long a size has to last before the shell hears of it.
const SETTLED: f64 = 0.08;
const BLINK: f64 = 0.53;
const ABOVE: f32 = 4.0;
/// Before the first column, without the dots of the commands and with them.
const BEFORE: f32 = 8.0;
const DOTS: f32 = 14.0;

/// What the window keeps of a shell it draws.
#[derive(Default)]
pub struct Look {
    glyphs: Glyphs,
    /// The lines as they were drawn last, and from what.
    kept: Option<(Drawn, Option<Arc<Galley>>)>,
    /// Since when it should have another size.
    resized: Option<f64>,
    /// What the wheel turned that makes no line yet.
    pub wheel: f32,
    early: String,
    /// What is being composed with several keys.
    composed: String,
    /// When something was last written, which stops the cursor from blinking.
    typed: f64,
    focused: bool,
    /// The button that a program was told of, and the last cell.
    pub button: Option<u8>,
    pub at: (usize, usize),
    pub link: Option<(Match, String)>,
    pub links: Option<RegexSearch>,
    pub find: Option<Find>,
    pub recent: Option<Recent>,
}

fn widget(id: TerminalId) -> Id {
    Id::unique("shell").with(id)
}

/// Gives a shell the keyboard.
pub fn focus(ctx: &Context, id: TerminalId) {
    ctx.memory_mut(|memory| memory.request_focus(widget(id)));
}

/// The shell that has the keyboard.
pub fn held(ctx: &Context) -> Option<TerminalId> {
    let id = ctx.data(|data| data.get_temp::<TerminalId>(Id::unique("shell held")))?;
    (ctx.memory(|memory| memory.focused()) == Some(widget(id))).then_some(id)
}

/// Keeps what is typed for the shell that has the keyboard: nothing else in the window sees it.
pub fn catch(ctx: &Context) {
    let typed = |event: &mut Event| {
        matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::PasteImage(_) | Event::Ime(_))
            || matches!(event, Event::Copy | Event::Cut)
    };
    let events: Vec<Event> = ctx.input_mut(|input| input.events.extract_if(.., typed).collect());
    ctx.data_mut(|data| data.insert_temp(Id::unique("shell typed"), events));
}

/// Draws a shell in this place, which attaches to it first. Says whether it still runs.
pub fn show(ui: &mut Ui, view: &View, id: TerminalId, name: &str, place: Rect, orders: &mut Vec<Order>) -> bool {
    let shells = &view.store.shells;
    let shell = shells.get(id).unwrap_or_else(|| {
        let opening = shells.clone();
        orders.push(Order::link(move |link| opening.open(link, id)));
        shells.expect(id, (80, 24))
    });
    shell.drawn.store(true, Relaxed);
    let look = &mut *shell.look.lock().unwrap_or_else(PoisonError::into_inner);
    let held = ui.interact(place, widget(id), Sense::click_and_drag());
    let runs = {
        let live = &mut *shell.live.lock();
        live.theme = Some(view.set.theme);
        held.widget_info(|| {
            let text = Some(live.screen.bounds_to_string(Point::new(Line(0), Column(0)), end(live)));
            WidgetInfo { current_text_value: text, ..WidgetInfo::labeled(Role::Terminal, true, name) }
        });
        let screen = &mut Screen { ui, view, id, live, look, held, place, orders };
        screen.show();
        screen.live.state != State::Over
    };
    lists(ui, view, id, &shell, look, place, orders);
    runs
}

/// What lies over a shell: a search in it, or what it ran.
fn lists(
    ui: &mut Ui,
    view: &View,
    id: TerminalId,
    shell: &Shell,
    look: &mut Look,
    place: Rect,
    orders: &mut Vec<Order>,
) {
    let live = &mut *shell.live.lock();
    let before = (look.find.is_some(), look.recent.is_some());
    look.find.take_if(|find| !find.show(ui, view.set, live, place));
    look.recent.take_if(|recent| !recent.show(ui, view, id, live, place, orders));
    if before != (look.find.is_some(), look.recent.is_some()) {
        focus(ui.ctx(), id);
    }
}

fn end(live: &Live) -> Point {
    Point::new(live.screen.bottommost_line(), live.screen.last_column())
}

pub struct Screen<'a, 'b> {
    pub ui: &'a mut Ui,
    view: &'a View<'b>,
    id: TerminalId,
    pub live: &'a mut Live,
    pub look: &'a mut Look,
    pub held: Response,
    pub place: Rect,
    pub orders: &'a mut Vec<Order>,
}

impl Screen<'_, '_> {
    fn show(&mut self) {
        let ctx = self.ui.ctx().clone();
        if self.look.glyphs.ready(&ctx, self.view.set.theme) {
            self.look.kept = None;
        }
        let cell = self.look.glyphs.cell;
        let before = if self.live.marked() { DOTS } else { BEFORE };
        let room = Rect::from_min_max(self.place.min + vec2(before, ABOVE), self.place.max);
        self.fit(room.size(), cell);
        if let Some(until) = self.live.settle() {
            ctx.request_repaint_after(until - std::time::Instant::now());
        }
        if self.live.state == State::Open {
            let early = std::mem::take(&mut self.look.early);
            self.write(early);
        }
        self.keyboard(&ctx, room);
        self.pointer(&ctx, room.min, cell);
        self.draw(&ctx, room.min, cell);
    }

    /// Has the shell take the size of its place, once that stays the same.
    fn fit(&mut self, room: Vec2, cell: Vec2) {
        let size = (((room.x / cell.x) as usize).clamp(2, 1000), ((room.y / cell.y) as usize).clamp(1, 500));
        if size == self.live.size() {
            self.look.resized = None;
            return;
        }
        let now = self.ui.input(|input| input.time);
        let since = *self.look.resized.get_or_insert(now);
        let left = SETTLED - (now - since);
        if self.live.state == State::Opening {
            self.live.resize(size);
        } else if left <= 0.0 {
            self.live.resize(size);
            let (cols, rows) = (size.0 as u16, size.1 as u16);
            self.orders.push(Order::call::<Resize>(ResizeParams { id: self.id, cols, rows }));
        } else {
            self.ui.ctx().request_repaint_after_secs(left as f32);
        }
    }

    /// What is typed before the shell is there waits for it.
    pub fn write(&mut self, data: String) {
        if self.live.state == State::Opening {
            self.look.early += &data;
        } else if !data.is_empty() {
            self.orders.push(Order::call::<Write>(WriteParams { id: self.id, data }));
        }
    }

    fn keyboard(&mut self, ctx: &Context, room: Rect) {
        let mode = *self.live.screen.mode();
        if self.held.clicked() || self.held.drag_started() || self.held.secondary_clicked() {
            self.held.request_focus();
        }
        let focused = self.held.has_focus() && self.ui.input(|input| input.focused);
        if std::mem::replace(&mut self.look.focused, focused) != focused && mode.contains(TermMode::FOCUS_IN_OUT) {
            self.write(if focused { "\x1b[I" } else { "\x1b[O" }.into());
        }
        if !focused {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(Id::unique("shell held"), self.id));
        let all = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(widget(self.id), all));
        let at = self.live.screen.grid().cursor.point;
        let cell = self.look.glyphs.cell;
        let cursor = room.min + vec2(at.column.0 as f32 * cell.x, at.line.0 as f32 * cell.y);
        ctx.output_mut(|output| {
            let cursor_rect = Rect::from_min_size(cursor, vec2(1.0, cell.y));
            let (purpose, rect) = (IMEPurpose::Terminal, self.place);
            output.ime = Some(IMEOutput { purpose, rect, cursor_rect, should_interrupt_composition: false });
        });
        let events = ctx.data_mut(|data| data.remove_temp::<Vec<Event>>(Id::unique("shell typed"))).unwrap_or_default();
        let alt = self.ui.input(|input| input.modifiers.alt && !input.modifiers.ctrl);
        let data: String = events.into_iter().map(|event| self.typed(event, alt, mode)).collect();
        if !data.is_empty() {
            self.look.typed = self.ui.input(|input| input.time);
            self.live.screen.selection = None;
            self.live.screen.scroll_display(Scroll::Bottom);
            self.live.version += 1;
            self.write(data);
        }
    }

    /// What the shell reads for this.
    fn typed(&mut self, event: Event, alt: bool, mode: TermMode) -> String {
        match event {
            Event::Text(text) if alt => format!("\x1b{text}"),
            Event::Text(text) => text,
            Event::Paste(text) => keys::paste(&text, mode),
            // The program reads the picture where it was copied.
            Event::PasteImage(_) => "\x16".into(),
            Event::Cut => "\x18".into(),
            Event::Copy if self.copy() || cfg!(target_os = "macos") => String::new(),
            Event::Copy => "\x03".into(),
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                self.look.composed = text;
                String::new()
            }
            Event::Ime(ImeEvent::Commit(text)) => {
                self.look.composed.clear();
                text
            }
            Event::Key {
                key: key @ (Key::ArrowUp | Key::ArrowDown),
                pressed: true,
                modifiers: Modifiers::CTRL | Modifiers::COMMAND,
                ..
            } if self.live.marked() && !mode.contains(TermMode::ALT_SCREEN) => {
                self.live.jump(key == Key::ArrowUp);
                String::new()
            }
            Event::Key { key, pressed: true, modifiers, .. } if self.look.composed.is_empty() => {
                keys::bytes(key, modifiers, mode).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    /// Copies what is selected, if something is.
    pub fn copy(&mut self) -> bool {
        let Some(text) = self.live.screen.selection_to_string().filter(|text| !text.is_empty()) else { return false };
        let text = text.chars().filter(|letter| !(READY..=FAILED).contains(letter)).collect();
        self.orders.push(Order::Copy(text));
        self.live.screen.selection = None;
        self.live.version += 1;
        true
    }

    fn draw(&mut self, ctx: &Context, origin: Pos2, cell: Vec2) {
        let theme = self.view.set.theme;
        let cursor = self.live.screen.renderable_content().cursor;
        let offset = self.live.screen.grid().display_offset() as i32;
        let line = cursor.point.line.0 + offset;
        let shape = if line < self.live.size().1 as i32 { cursor.shape } else { CursorShape::Hidden };
        let shows = shape != CursorShape::Hidden && self.lit(ctx);
        let block = shape == CursorShape::Block && self.look.focused && shows;
        let (found, near) = self.look.find.as_mut().map_or_else(Default::default, |find| find.seen(self.live));
        let drawn = Drawn {
            version: self.live.version,
            block: block.then_some(cursor.point),
            link: self.look.link.as_ref().map(|(place, _)| place.clone()),
            found,
            near,
        };
        let kept = self.look.kept.take().filter(|(before, _)| *before == drawn);
        let (_, galley) = self.look.kept.insert(kept.unwrap_or_else(|| {
            let lines = lines(self.live, theme, &drawn);
            (drawn, self.look.glyphs.screen(ctx, theme, &lines))
        }));
        let painter = self.ui.painter_at(self.place);
        if let Some(galley) = galley.clone() {
            painter.galley(origin, galley, theme.foreground);
        }
        for line in 0..self.live.size().1 as i32 {
            let ink = match self.live.sign_of(Line(line - offset)).filter(|_| self.live.marked()) {
                Some(RUNS) => theme.accent,
                Some(PASSED) => colours::passed(theme),
                Some(FAILED) => colours::failed(theme),
                _ => continue,
            };
            painter.circle_filled(pos2(self.place.left() + 7.0, origin.y + (line as f32 + 0.5) * cell.y), 3.0, ink);
        }
        let at = Rect::from_min_size(origin + vec2(cursor.point.column.0 as f32, line as f32) * cell, cell);
        self.cursor(&painter, at, shape, shows);
        self.bar(offset);
    }

    /// The cursor, or what is being composed there.
    fn cursor(&self, painter: &Painter, at: Rect, shape: CursorShape, shows: bool) {
        let theme = self.view.set.theme;
        if !self.look.composed.is_empty() {
            let font = FontId::new(super::glyphs::SIZE, Face::Mono.into());
            let galley = painter.layout_no_wrap(self.look.composed.clone(), font, theme.foreground);
            let under = Rect::from_min_size(at.min, vec2(galley.size().x, at.height()));
            painter.rect_filled(under, 0, theme.surface_3);
            painter.hline(under.x_range(), under.bottom() - 1.0, Theme::hairline(theme.foreground));
            painter.galley(at.min, galley, theme.foreground);
        } else if shape != CursorShape::Hidden && !self.look.focused {
            painter.rect_stroke(at, 0, Theme::hairline(theme.foreground), StrokeKind::Inside);
        } else if shows && shape == CursorShape::Beam {
            painter.rect_filled(at.with_max_x(at.left() + 2.0), 0, theme.foreground);
        } else if shows && shape == CursorShape::Underline {
            painter.rect_filled(at.with_min_y(at.bottom() - 2.0), 0, theme.foreground);
        }
    }

    /// Whether the cursor shows now. It blinks while it has the keyboard, and only then.
    fn lit(&self, ctx: &Context) -> bool {
        if !self.look.focused || !self.live.screen.cursor_style().blinking {
            return true;
        }
        let since = self.ui.input(|input| input.time) - self.look.typed;
        let turns = (since / BLINK).floor();
        ctx.request_repaint_after_secs(((turns + 1.0) * BLINK - since) as f32 + 0.001);
        turns as i64 % 2 == 0
    }

    /// Where the view is in all that was printed.
    fn bar(&self, offset: i32) {
        let (all, shown) = (self.live.screen.total_lines() as f32, self.live.size().1 as f32);
        if all <= shown || !self.held.contains_pointer() && offset == 0 {
            return;
        }
        let track = self.place.with_min_x(self.place.right() - 8.0).shrink(1.0);
        let tall = (track.height() * shown / all).max(20.0);
        let top = track.top() + (track.height() - tall) * (1.0 - offset as f32 / (all - shown));
        let grip = Rect::from_min_size(pos2(track.left(), top), vec2(track.width(), tall));
        self.ui.painter().rect_filled(grip, 3, self.view.set.theme.border);
    }
}
