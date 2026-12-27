//! The category of the mochis at the head of the list: how many it shows, and the order that the person gives them.

use super::{Core, Window};
use api::mochis;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role, vec2};
use egui_kittest::kittest::{By, Queryable};
use serde_json::json;

const NAMES: [&str; 6] = ["Ada", "Bix", "Cleo", "Dune", "Echo", "Fern"];

impl Window<'_> {
    /// The mochis from the top of the list down, by the first letter of their name.
    fn cards(&self) -> String {
        let top = |name: &str| {
            let name = format!("{name}, ");
            Some(self.harness.query(By::new().role(Role::Button).label_contains(&name))?.rect().top())
        };
        let mut cards: Vec<_> = NAMES.iter().filter_map(|name| Some((top(name)?, &name[..1]))).collect();
        cards.sort_by(|one, other| one.0.total_cmp(&other.0));
        cards.into_iter().map(|(_, name)| name).collect()
    }

    /// Lets it live until they stand so.
    fn stand(&mut self, order: &str) {
        for _ in 0..40 {
            if self.cards() == order {
                return;
            }
            self.wait();
        }
        assert_eq!(self.cards(), order);
    }
}

#[test]
fn the_mochis_keep_the_order_a_person_gives_them() {
    let Some(core) = Core::paced("category", 0) else { return };
    for name in NAMES {
        let mochi = core.mochi(name, None);
        // Its first words are its own, and it stands among those at rest once it said them.
        core.rests(core.call::<mochis::Open>(json!({ "agentId": mochi })).thread_id);
    }
    let mut window = core.window();
    // Four of those at rest, then a bar for the others.
    window.stand("ABCD");
    window.click("2 more at rest");
    window.stand("ABCDEF");
    // The keyboard moves the one it is on, by one place or to an end.
    window.harness.get(By::new().role(Role::Button).label_contains("Ada, ")).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.stand("BACDEF");
    window.key(Modifiers::NONE, Key::End);
    window.stand("BCDEFA");
    // The pointer takes one over the others.
    let middle = |name: &str| {
        let card = By::new().role(Role::Button).label_contains(name);
        window.harness.get(card).rect().center()
    };
    let (from, to) = (middle("Echo, "), middle("Bix, ") - vec2(0.0, 12.0));
    let button = |pressed| {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        Event::PointerButton { pos: if pressed { from } else { to }, button, pressed, modifiers }
    };
    let way = (0..=12).map(|step| Event::PointerMoved(from.lerp(to, step as f32 / 12.0)));
    let start = [Event::PointerMoved(from), button(true)];
    for event in start.into_iter().chain(way).chain([Event::PointerMoved(to), button(false)]) {
        window.harness.event(event);
        window.harness.step();
    }
    window.stand("EBCDFA");
    // What it said was not read; the press that ended the drag opened nothing.
    window.see("6 mochis have replies to read");
    // Folded again, the bar has the last ones of this order.
    window.click("Show less");
    window.stand("EBCD");
    window.see("2 more at rest");
    // Its name folds it, and still says what is to be read.
    window.click("Mochis");
    window.stand("");
    window.see("6 mochis have replies to read");
}
