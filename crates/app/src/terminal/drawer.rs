//! The drawer under a conversation: its shells in tabs, one or a few at a time.

use super::{
    colours,
    deck::{Deck, Decks, TALL},
    lists::{Find, Recent},
    shell::Shells,
    view,
};
use crate::{
    app::{Order, View},
    composer,
    motion::glide,
    store::News,
    texts::Text,
    theme::{FRAME_GAP, RADIUS_LG, Theme},
};
use alacritty_terminal::term::TermMode;
use api::{
    ThreadId,
    terminals::{Close, List, ListParams, Terminal, TerminalId, TerminalParams},
};
use egui::{Context, CursorIcon, Event, Id, Key, Modifiers, Rect, Sense, StrokeKind, Ui, UiBuilder, lerp, pos2, vec2};
use std::sync::PoisonError;

const HEAD: f32 = 32.0;
const LEAST: f32 = 120.0;

/// What a person wants of the drawer.
#[derive(Clone, Copy, Debug)]
pub enum Wish {
    Toggle,
    New,
    /// One more beside the one that has the keyboard, or under it.
    Split(bool),
    Show(u8),
    Close(u8),
    /// Goes to a tab further on.
    Step(isize),
}

#[derive(Default)]
pub struct Drawer {
    thread: Option<ThreadId>,
    /// The shells that ran when the drawer opened, and the folder of each. Nothing until the core says.
    pub running: Option<Vec<(u8, String)>>,
    asked: bool,
    /// The keyboard goes to the shell in front as soon as it is there.
    calls: bool,
}

/// Where the drawer stands: its ground, and how tall it is once it is still.
pub type Place = (Rect, f32);

impl Drawer {
    /// Takes the foot of the page. Gives what is left of it, now and once the drawer is still.
    pub fn place(
        &mut self,
        ctx: &Context,
        decks: &Decks,
        thread: Option<ThreadId>,
        page: Rect,
    ) -> (Rect, f32, Option<Place>) {
        if thread != self.thread {
            *self = Self { thread, ..Self::default() };
        }
        let open = thread.and_then(|thread| decks.of(thread)).is_some_and(|deck| deck.open);
        let share = glide(ctx, Id::unique("drawer").with(thread), f32::from(u8::from(open)));
        if share == 0.0 {
            (self.running, self.asked) = (None, false);
            return (page, page.bottom(), None);
        }
        let tall = decks.tall.clamp(LEAST, (page.height() * 0.7).max(LEAST));
        let top = lerp(page.bottom() + FRAME_GAP..=page.bottom() - tall, share);
        let still = if open { page.bottom() - tall - FRAME_GAP } else { page.bottom() };
        let ground = Rect::from_min_size(pos2(page.left(), top), vec2(page.width(), tall));
        (page.with_max_y(top - FRAME_GAP), still, Some((ground, tall)))
    }

    /// The core said which shells run.
    pub fn listed(&mut self, decks: &mut Decks, thread: ThreadId, list: Vec<Terminal>) {
        if Some(thread) != self.thread {
            return;
        }
        let number = |id| if let TerminalId::Beside(_, number) = id { Some(number) } else { None };
        let mut running: Vec<_> = list.into_iter().filter_map(|shell| Some((number(shell.id)?, shell.cwd))).collect();
        running.sort_unstable();
        decks.at(thread).follow(&running.iter().map(|(number, _)| *number).collect::<Vec<_>>());
        self.running = Some(running);
    }

    /// The connection was lost: what runs is asked again.
    pub fn again(&mut self) {
        self.asked = false;
    }

    /// Does what a person wants. Gives what went wrong.
    pub fn grant(&mut self, ctx: &Context, wish: Wish, decks: &mut Decks, shells: &Shells) -> Option<Text> {
        let deck = decks.at(self.thread?);
        let mut problem = None;
        match wish {
            Wish::Toggle => deck.open = !deck.open,
            Wish::New | Wish::Split(_) => match (deck.next(), wish) {
                (None, _) => {
                    problem = Some(Text(
                        "This conversation already runs {} shells. Close one to open another.",
                        "Cette conversation fait déjà tourner {} shells. Fermez-en un pour en ouvrir un autre.",
                    ));
                }
                (Some(shell), Wish::Split(_)) if deck.tabs.is_empty() => deck.add(shell),
                (Some(shell), Wish::Split(stacked)) => deck.split(shell, stacked),
                (Some(shell), _) => deck.add(shell),
            },
            Wish::Show(shell) => deck.at = shell,
            Wish::Close(shell) => {
                deck.remove(shell);
                shells.forget(TerminalId::Beside(self.thread?, shell));
            }
            Wish::Step(by) => deck.step(by),
        }
        self.calls = deck.open;
        if !deck.open {
            ctx.memory_mut(|memory| memory.request_focus(composer::field()));
        }
        problem
    }

    /// The keys of the drawer while a shell has the keyboard. A program that has the whole screen keeps those that are
    /// a letter with Ctrl.
    pub fn keys(ui: &Ui, view: &View, id: TerminalId, orders: &mut Vec<Order>) {
        let Some(shell) = view.store.shells.get(id) else { return };
        let full = shell.live.lock().screen.mode().contains(TermMode::ALT_SCREEN);
        let pressed = |with: Modifiers, wanted: Key| {
            let is = |event: &Event| matches!(event, Event::Key { key, modifiers, pressed: true, .. } if *key == wanted && modifiers.matches_exact(with));
            ui.input_mut(|input| {
                let count = input.events.len();
                input.events.retain(|event| !is(event));
                input.events.len() < count
            })
        };
        let both = Modifiers::COMMAND | Modifiers::SHIFT;
        let look = &mut *shell.look.lock().unwrap_or_else(PoisonError::into_inner);
        if pressed(both, Key::F) {
            look.find = look.find.take().xor(Some(Find::default()));
        }
        if pressed(both, Key::H) {
            look.recent = look.recent.take().xor(Some(Recent::default()));
        }
        let TerminalId::Beside(_, number) = id else { return };
        let wishes = [
            (Modifiers::COMMAND, Key::N, Wish::New),
            (Modifiers::COMMAND, Key::D, Wish::Split(false)),
            (both, Key::D, Wish::Split(true)),
            (Modifiers::COMMAND, Key::W, Wish::Close(number)),
            (Modifiers::COMMAND, Key::PageDown, Wish::Step(1)),
            (Modifiers::COMMAND, Key::PageUp, Wish::Step(-1)),
        ];
        let kept = |with: Modifiers, key: Key| full && !with.shift && key.name().len() == 1;
        let wished = wishes.into_iter().filter(|(with, key, _)| !kept(*with, *key) && pressed(*with, *key));
        orders.extend(wished.flat_map(|(.., wish)| does(wish, id)));
    }

    /// Draws it, once the page is. Says whether how it stands was changed.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        decks: &mut Decks,
        (ground, tall): Place,
        orders: &mut Vec<Order>,
    ) -> bool {
        let (Some(thread), theme) = (self.thread, view.set.theme) else { return false };
        ui.painter().rect(
            ground,
            RADIUS_LG,
            colours::ground(theme),
            Theme::hairline(theme.frame_edge),
            StrokeKind::Inside,
        );
        if !std::mem::replace(&mut self.asked, true) {
            orders.push(Order::link(move |link| {
                let said = move |list| News::Shells(thread, list);
                link.ask::<List>(ListParams { thread_id: thread }, move |answer| News::or_refused(answer, said));
            }));
        }
        let changed = edge(ui, view, ground, &mut decks.tall);
        if self.running.is_none() {
            return changed;
        }
        let deck = decks.at(thread);
        let before = deck.clone();
        ui.scope_builder(UiBuilder::new().max_rect(ground).id_salt("drawer"), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(ground));
            self.head(ui, view, thread, deck, ground.with_max_y(ground.top() + HEAD), orders);
            let room = Rect::from_min_size(ground.min + vec2(1.0, HEAD), vec2(ground.width() - 2.0, tall - HEAD - 6.0));
            self.panes(ui, view, thread, deck, room, orders);
        });
        if !deck.open && before.open {
            ui.memory_mut(|memory| memory.request_focus(composer::field()));
        }
        changed || *deck != before
    }

    /// The tab in front: its shells, and the lines between them.
    fn panes(
        &mut self,
        ui: &mut Ui,
        view: &View,
        thread: ThreadId,
        deck: &mut Deck,
        room: Rect,
        orders: &mut Vec<Order>,
    ) {
        let front = deck.front();
        let Some(tab) = deck.tabs.get(front).cloned() else { return };
        let split = tab.panes.len() > 1;
        let along = |share: f32| if tab.stacked { lerp(room.y_range(), share) } else { lerp(room.x_range(), share) };
        let mut from = 0.0;
        for (nth, (number, share)) in tab.panes.iter().enumerate() {
            let (near, far) = (along(from), along(from + share));
            let place =
                if tab.stacked { room.with_min_y(near).with_max_y(far) } else { room.with_min_x(near).with_max_x(far) };
            self.pane(ui, view, TerminalId::Beside(thread, *number), deck, (place, split), orders);
            from += share;
            if let Some((_, next)) = tab.panes.get(nth + 1) {
                let line = if tab.stacked { place.with_min_y(far) } else { place.with_min_x(far) };
                if let Some(to) = parting(ui, view.set.theme, nth, line, tab.stacked) {
                    deck.tabs[front].part(nth, (to - near) / (along(from + next) - near));
                }
            }
        }
    }

    fn pane(
        &mut self,
        ui: &mut Ui,
        view: &View,
        id: TerminalId,
        deck: &mut Deck,
        (place, split): (Rect, bool),
        orders: &mut Vec<Order>,
    ) {
        let TerminalId::Beside(_, number) = id else { return };
        let inside = if split { place.shrink(1.0) } else { place };
        if !view::show(ui, view, id, &view.set.words.fill(NAMED, number), inside, orders) {
            view.store.shells.forget(id);
            deck.remove(number);
            self.calls = deck.open;
        }
        if number == deck.at && std::mem::take(&mut self.calls) {
            view::focus(ui.ctx(), id);
        }
        // The keyboard may still be on its way to another.
        if view::held(ui.ctx()) == Some(id) && !self.calls {
            deck.at = number;
            if split {
                ui.painter().rect_stroke(place, 0, Theme::hairline(view.set.theme.muted), StrokeKind::Inside);
            }
        }
    }
}

/// The line between two shells. Gives where the pointer drags it.
fn parting(ui: &Ui, theme: &Theme, nth: usize, line: Rect, stacked: bool) -> Option<f32> {
    let held = ui.interact(line.expand(3.0), Id::unique("split").with(nth), Sense::drag());
    let (wide, cursor) = if stacked {
        (vec2(0.0, 0.5), CursorIcon::ResizeVertical)
    } else {
        (vec2(0.5, 0.0), CursorIcon::ResizeHorizontal)
    };
    ui.painter().rect_filled(line.expand2(wide), 0, theme.border);
    if held.hovered() || held.dragged() {
        ui.set_cursor_icon(cursor);
    }
    let pointer = held.interact_pointer_pos().filter(|_| held.dragged())?;
    Some(if stacked { pointer.y } else { pointer.x })
}

pub const NAMED: Text = Text("Terminal {}", "Terminal {}");

/// Has the drawer do it, and the core too when a shell closes.
pub fn does(wish: Wish, id: TerminalId) -> impl Iterator<Item = Order> {
    let closes = matches!(wish, Wish::Close(_)).then(|| Order::call::<Close>(TerminalParams { id }));
    closes.into_iter().chain([Order::Terminal(wish)])
}

/// The top of the drawer, which makes it taller by the pointer or by the arrows. Says whether it did.
fn edge(ui: &Ui, view: &View, ground: Rect, tall: &mut f32) -> bool {
    let grip =
        Rect::from_center_size(ground.center_top() - vec2(0.0, FRAME_GAP / 2.0), vec2(ground.width(), FRAME_GAP));
    let held = ui.interact(grip, Id::unique("drawer edge"), Sense::click_and_drag());
    let name = view.set.words.say(Text("Resize the terminal", "Redimensionner le terminal"));
    held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, name));
    let key = |key| held.has_focus() && ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let keys = 16.0 * (f32::from(u8::from(key(Key::ArrowUp))) - f32::from(u8::from(key(Key::ArrowDown))));
    let by = keys - if held.dragged() { held.drag_delta().y } else { 0.0 };
    if held.double_clicked() {
        *tall = TALL;
    } else if by != 0.0 {
        *tall = (ground.height() + by).max(LEAST);
    }
    if held.hovered() || held.dragged() || held.has_focus() {
        ui.set_cursor_icon(CursorIcon::ResizeVertical);
        ui.painter().rect_filled(grip.shrink2(vec2(RADIUS_LG as f32, 3.0)), 1, view.set.theme.accent);
    }
    held.drag_stopped() || held.double_clicked() || keys != 0.0
}
