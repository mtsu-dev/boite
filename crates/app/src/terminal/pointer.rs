//! What the pointer does to a shell: it selects, scrolls, opens an address, or is the program's that asks for it.

use super::{keys, lines::seen, view::Screen};
use crate::app::Order;
use alacritty_terminal::{
    grid::Scroll,
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, search::RegexSearch},
};
use egui::{Context, CursorIcon, Event, Key, Modifiers, PointerButton, Pos2, Vec2};

impl Screen<'_, '_> {
    pub fn pointer(&mut self, ctx: &Context, origin: Pos2, cell: Vec2) {
        let Some(at) = self.held.interact_pointer_pos().or_else(|| self.held.hover_pos()) else {
            self.look.link = None;
            return;
        };
        let (columns, lines) = self.live.size();
        let by = (at - origin) / cell;
        let place = ((by.x.max(0.0) as usize).min(columns - 1), (by.y.max(0.0) as usize).min(lines - 1));
        let (mode, with) = (*self.live.screen.mode(), self.ui.input(|input| input.modifiers));
        let told = mode.intersects(TermMode::MOUSE_MODE) && !with.shift;
        let offset = self.live.screen.grid().display_offset() as i32;
        let point = Point::new(Line(place.1 as i32 - offset), Column(place.0));
        self.wheel(cell, told, place);
        self.links(point, with);
        if told {
            crate::pan::keep(ctx);
            return self.tell(mode, with, place);
        }
        let side = if by.x.fract() < 0.5 { Side::Left } else { Side::Right };
        let kinds = [
            (self.held.triple_clicked(), SelectionType::Lines),
            (self.held.double_clicked(), SelectionType::Semantic),
            (self.held.drag_started_by(PointerButton::Primary), SelectionType::Simple),
        ];
        if let Some((_, kind)) = kinds.into_iter().find(|(begins, _)| *begins) {
            self.live.screen.selection = Some(Selection::new(kind, point, side));
        } else if self.held.dragged_by(PointerButton::Primary) {
            let beyond = i32::from(at.y < origin.y) - i32::from(at.y > self.place.bottom());
            if beyond != 0 {
                self.live.screen.scroll_display(Scroll::Delta(beyond));
                ctx.request_repaint();
            }
            self.live.screen.selection.iter_mut().for_each(|selection| selection.update(point, side));
        } else if self.held.clicked() {
            self.live.screen.selection = None;
        } else if self.held.secondary_clicked() && !self.copy() {
            // winit knows nothing of what was copied on a phone.
            #[cfg(target_os = "android")]
            crate::browser::pasting::pastes(ctx);
            #[cfg(not(target_os = "android"))]
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        } else {
            return;
        }
        self.live.version += 1;
    }

    /// The wheel is for the program that asks, moves in one that has the whole screen, else shows what was printed.
    fn wheel(&mut self, cell: Vec2, told: bool, at: (usize, usize)) {
        if !self.held.contains_pointer() {
            return;
        }
        let turned = self.ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta).y);
        self.look.wheel += turned / cell.y;
        let lines = self.look.wheel.trunc();
        if lines == 0.0 {
            return;
        }
        self.look.wheel -= lines;
        let (mode, count) = (*self.live.screen.mode(), lines.abs() as usize);
        if told {
            let button = if lines > 0.0 { 64 } else { 65 };
            let one = keys::mouse(button, true, Modifiers::NONE, mode, at).unwrap_or_default();
            self.write(one.repeat(count));
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let key = if lines > 0.0 { Key::ArrowUp } else { Key::ArrowDown };
            self.write(keys::bytes(key, Modifiers::NONE, mode).unwrap_or_default().repeat(count));
        } else {
            self.live.screen.scroll_display(Scroll::Delta(lines as i32));
            self.live.version += 1;
        }
    }

    /// Tells the program what the pointer does.
    fn tell(&mut self, mode: TermMode, with: Modifiers, at: (usize, usize)) {
        let code = |button: PointerButton| match button {
            PointerButton::Primary => Some(0),
            PointerButton::Middle => Some(1),
            PointerButton::Secondary => Some(2),
            _ => None,
        };
        let pressed = |event: &Event| match event {
            Event::PointerButton { button, pressed, .. } => Some((code(*button)?, *pressed)),
            _ => None,
        };
        let presses: Vec<_> = self.ui.input(|input| input.events.iter().filter_map(pressed).collect());
        let moved = std::mem::replace(&mut self.look.at, at) != at;
        let follows =
            mode.contains(TermMode::MOUSE_MOTION) || mode.contains(TermMode::MOUSE_DRAG) && self.look.button.is_some();
        let mut data = String::new();
        if moved && follows && presses.is_empty() {
            data += &keys::mouse(32 + self.look.button.unwrap_or(3), true, with, mode, at).unwrap_or_default();
        }
        for (button, down) in presses {
            // A press elsewhere is not for it.
            if down && !self.held.contains_pointer() || !down && self.look.button.is_none() {
                continue;
            }
            self.look.button = down.then_some(button);
            data += &keys::mouse(button, down, with, mode, at).unwrap_or_default();
        }
        self.write(data);
    }

    /// The address under the pointer, while Ctrl is held.
    fn links(&mut self, at: Point, with: Modifiers) {
        self.look.link = None;
        if !with.command || !self.held.hovered() {
            return;
        }
        let said = self.live.screen.grid()[at].hyperlink().map(|link| (at..=at, link.uri().to_string()));
        self.look.link = said.or_else(|| {
            let links = self.look.links.take().or_else(|| RegexSearch::new(r#"https?://[^\s<>"'`]+"#).ok());
            let links = self.look.links.insert(links?);
            let found = seen(self.live, links).into_iter().find(|found| found.contains(&at))?;
            let url = self.live.screen.bounds_to_string(*found.start(), *found.end());
            Some((found, url.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']).to_string()))
        });
        // Nothing else that a program writes is opened.
        self.look.link.take_if(|(_, url)| !url.starts_with("https://") && !url.starts_with("http://"));
        if let Some((_, url)) = &self.look.link {
            self.ui.set_cursor_icon(CursorIcon::PointingHand);
            self.orders.extend(self.held.clicked().then(|| Order::Visit(url.clone())));
        }
    }
}
