//! What the pieces of a sheet are known by from one frame to the next.

use super::{Act, Piece, Sheet};
use crate::{
    app::Order,
    markdown::lined,
    panel::{Surface, Wish},
    pictures::Picture,
    theme::icon,
};
use egui::{Id, IdMap};
use std::{
    fmt::{self, Debug, Write},
    hash::{DefaultHasher, Hasher},
};

/// A button is known by what it does, and by its place among those that do the same. So whatever comes before it while
/// a person holds it takes nothing from the press, other words leave it the keyboard, and what takes its place is not
/// pressed.
#[derive(Default)]
pub(super) struct Known {
    pieces: usize,
    parts: usize,
    asides: usize,
    pressed: IdMap<usize>,
}

impl Known {
    /// The next piece of the sheet with this `id`.
    pub fn of(&mut self, id: Id, piece: &Piece) -> Id {
        self.pieces += 1;
        let does = match piece {
            Piece::Press { about: Some(about), .. } | Piece::Tool { about: Some(about), .. } => return id.with(about),
            Piece::Press { name, order, .. } => does(order, name),
            Piece::Tool { icon, name, act, .. } => match act {
                // What holds something and what has it go on are one button, as the two marks of a todo.
                Act::Does(order) => match icon {
                    Some(icon::PAUSE | icon::PLAY | icon::CIRCLE | icon::CIRCLE_DOT) => does(order, ""),
                    _ => does(order, name),
                },
                Act::Offers(_) => spelled(&("offers", name)),
                Act::Tells => spelled(&"tells"),
            },
            // An address goes on while it is written.
            Piece::Link { .. } => spelled(&"link"),
            Piece::Sound { of, .. } => spelled(of),
            Piece::Film { film, .. } => spelled(&film.of),
            Piece::Part { .. } => {
                self.parts += 1;
                return id.with(("part", self.parts));
            }
            Piece::Aside { .. } => {
                self.asides += 1;
                return id.with(("aside", self.asides));
            }
            Piece::Text { .. } | Piece::Code { .. } | Piece::Told { .. } => return id.with(self.pieces),
            _ => return id,
        };
        let nth = self.pressed.entry(id.with(does)).or_default();
        *nth += 1;
        id.with((does, *nth))
    }
}

fn does(order: &Order, name: &str) -> u64 {
    match order {
        // Only their names say what for.
        Order::Ask(_) => spelled(&(order, name)),
        Order::Sure(_) => spelled(&("sure", name)),
        // What these are about can be long, and grows while it is written.
        Order::Copy(_) => spelled(&"copy"),
        Order::Page(_) => spelled(&"page"),
        Order::Enlarge(_) => spelled(&"enlarge"),
        // Its size is that of the room it has, and a line moves with what is written over it.
        Order::Look(picture, name) => spelled(&("look", Picture { side: 0, ..*picture }, name)),
        Order::Panel(Wish::Show(Surface::File(path))) => spelled(&("file", lined(path).0)),
        Order::On(seat, order) => spelled(&(seat, does(order, name))),
        _ => spelled(order),
    }
}

/// The same number for what is written the same.
fn spelled(what: &impl Debug) -> u64 {
    struct Hashed(DefaultHasher);

    impl Write for Hashed {
        fn write_str(&mut self, said: &str) -> fmt::Result {
            self.0.write(said.as_bytes());
            Ok(())
        }
    }

    let mut hashed = Hashed(DefaultHasher::new());
    let _ = write!(hashed, "{what:?}");
    hashed.0.finish()
}

/// What the button over all of a sheet is known by, to who gives it the keyboard.
pub fn whole() -> Id {
    Id::unique("a whole sheet")
}

impl Sheet {
    /// The last button is known by this alone, whatever it is called and does.
    pub fn known(&mut self, by: Id) {
        let last = self.pieces.iter_mut().rev().find_map(|piece| match piece {
            Piece::Press { about, .. } | Piece::Tool { about, .. } => Some(about),
            _ => None,
        });
        last.into_iter().for_each(|about| *about = Some(by));
    }

    /// The same for the first, but for its tools.
    pub fn first(&mut self, by: Id) {
        let first = self.pieces.iter_mut().find_map(|piece| match piece {
            Piece::Press { about, .. } => Some(about),
            _ => None,
        });
        first.into_iter().for_each(|about| *about = Some(by));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ask::Ask,
        sheet::{Look, Setter},
        theme::Theme,
        words::Words,
    };
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Ui, pos2, vec2};
    use egui_kittest::{Harness, kittest::Queryable};
    use std::{cell::Cell, rc::Rc};

    type Button = (f32, &'static str, Order);

    fn window(draws: impl Fn(&Setter, &mut Sheet, &mut Vec<Order>) + 'static) -> Harness<'static, Vec<Order>> {
        let draw = move |ui: &mut Ui, orders: &mut Vec<Order>| {
            // Its letters are there from the second frame on.
            if ui.ctx().cumulative_frame_nr() == 0 {
                return Theme::install(ui.ctx());
            }
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: Words::of("en") };
            let mut sheet = Sheet::default();
            draws(&set, &mut sheet, orders);
            sheet.draw(ui, Id::unique("a sheet"), Pos2::ZERO, orders);
        };
        let mut window = Harness::new_ui_state(draw, Vec::new());
        window.run_steps(3);
        window
    }

    /// What comes of a press on the button there, when they are `after` that by the time it ends.
    fn pressed(left: f32, before: Vec<Button>, after: Vec<Button>, about: bool) -> String {
        let is_held = Rc::new(Cell::new(false));
        let held = is_held.clone();
        let mut window = window(move |_, sheet, _| {
            for (left, name, order) in if held.get() { &after } else { &before } {
                let place = Rect::from_min_size(pos2(*left, 5.0), vec2(40.0, 30.0));
                sheet.press(place, *name, Look::Outline, order.clone());
            }
            if about {
                sheet.about(Id::unique("a question"));
            }
        });
        for pressed in [true, false] {
            let (pos, button, modifiers) = (pos2(left + 20.0, 20.0), PointerButton::Primary, Modifiers::NONE);
            window.event(Event::PointerMoved(pos));
            window.event(Event::PointerButton { pos, button, pressed, modifiers });
            window.step();
            is_held.set(true);
            window.step();
        }
        format!("{:?}", window.state())
    }

    #[test]
    fn a_press_is_for_what_was_there_and_for_nothing_else() {
        let on = |left, name, does: &str| (left, name, Order::Write(does.into()));
        let drops = |left, name| (left, name, Order::Ask(Ask::by("drops", |_| {})));
        let open = || on(0.0, "Open", "open");
        let does = r#"[Write("open")]"#;
        let more = vec![on(100.0, "Changes", "changes"), open()];
        assert_eq!(pressed(0.0, vec![open()], more, false), does, "another comes before it");
        assert_eq!(pressed(0.0, vec![open()], vec![on(0.0, "2 files", "open")], false), does, "its words change");
        let reads = |first| {
            let first = on(0.0, first, "1");
            vec![first, on(100.0, "Review 2: reads", "2"), on(200.0, "Review 3: reads", "3")]
        };
        let went = pressed(100.0, reads("Review 1: reads"), reads("Review 1: done"), false);
        assert_eq!(went, r#"[Write("2")]"#, "the words of one like it change");
        for about in [false, true] {
            let before = vec![open(), on(100.0, "Skip", "skip")];
            assert_eq!(pressed(0.0, before, vec![on(0.0, "Skip", "skip")], about), "[]", "another is in its place");
        }
        let both = vec![drops(0.0, "Drop this"), drops(100.0, "Drop that")];
        assert_eq!(pressed(0.0, both, vec![drops(0.0, "Drop that")], false), "[]", "so is one that asks the same");
    }

    #[test]
    fn a_button_that_each_press_turns_over_keeps_the_keyboard() {
        let mut window = window(|set, sheet, orders| {
            let does = || Act::Does(Order::Ask(Ask::by("controls", |_| {})));
            let (is_on, mut tools) = (orders.len() % 2 == 0, Sheet::default());
            // It is out of sight without the keyboard, and another comes before it.
            if !is_on {
                tools.tool(set, pos2(60.0, 20.0), icon::CHECK, "Finish", does());
            }
            let (mark, name) = if is_on { (icon::PAUSE, "Pause") } else { (icon::PLAY, "Resume") };
            tools.tool(set, pos2(20.0, 20.0), mark, name, does());
            sheet.aside(Rect::from_min_size(pos2(0.0, 100.0), vec2(100.0, 40.0)), tools);
        });
        window.key_press(Key::Tab);
        window.run_steps(2);
        for _ in 0..3 {
            window.key_press(Key::Enter);
            window.run_steps(2);
        }
        assert_eq!(window.state().len(), 3);
        assert!(window.get_by_label("Resume").is_focused());
    }
}
