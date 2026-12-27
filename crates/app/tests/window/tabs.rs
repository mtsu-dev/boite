//! The conversations that are open side by side, over the one on screen.

use super::{Core, Window};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, Rect, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{By, NodeT, Queryable},
};

/// The place of a row of the list, once the list holds still. What else says its name is on its right.
fn row(window: &mut Window, name: &str) -> Rect {
    window.until(name, |window| window.query_all_by_role_and_label(Role::Button, name).next().is_some());
    let place = |window: &Window| {
        let rows = window.harness.query_all_by_role_and_label(Role::Button, name).map(|row| row.rect());
        rows.min_by_key(|row| row.left() as i32).unwrap()
    };
    loop {
        let before = place(window);
        window.harness.run_steps(3);
        if place(window) == before {
            return before;
        }
    }
}

/// The names of the tabs, from left to right.
fn tabs(window: &Harness<App>) -> Vec<String> {
    let mut tabs: Vec<_> = window.query_all_by_role(Role::Tab).collect();
    tabs.sort_by_key(|tab| tab.rect().left() as i32);
    let names = tabs.iter().filter_map(|tab| tab.accesskit_node().label());
    // After its title, its machine when there are several, and whether it was read.
    names.map(|name| name.split(", ").next().unwrap().to_string()).collect()
}

fn hit(window: &mut Window, place: Rect, button: PointerButton, modifiers: Modifiers) {
    let pos = place.center();
    window.harness.event(Event::PointerMoved(pos));
    window.harness.step();
    window.harness.event(Event::ModifiersChanged(modifiers));
    for pressed in [true, false] {
        window.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        window.harness.step();
    }
    window.harness.event(Event::ModifiersChanged(Modifiers::NONE));
    window.harness.step();
}

fn show(window: &mut Window, name: &str, said: &str) {
    let place = row(window, name);
    hit(window, place, PointerButton::Primary, Modifiers::NONE);
    window.see(said);
}

#[test]
fn conversations_stay_open_side_by_side() {
    let Some(core) = Core::paced("tabs", 0) else { return };
    for (name, said) in [("One", "Said first"), ("Two", "Said second"), ("Three", "Said third")] {
        let thread = core.conversation(name, said);
        core.rests(thread);
    }
    let mut window = core.window();
    window.see("Three");
    // With nothing to keep, it opens as ever.
    let place = row(&mut window, "One");
    hit(&mut window, place, PointerButton::Middle, Modifiers::NONE);
    window.see("Said first");
    assert!(tabs(&window.harness).is_empty());

    // Beside the one on screen, which stays there.
    let place = row(&mut window, "Two");
    hit(&mut window, place, PointerButton::Middle, Modifiers::NONE);
    let place = row(&mut window, "Three");
    hit(&mut window, place, PointerButton::Primary, Modifiers::COMMAND);
    assert_eq!(tabs(&window.harness), ["One", "Three", "Two"]);
    window.see("Said first");

    // By the keyboard: to the next one, which opens, then it closes and its neighbour shows.
    window.harness.get_by_role_and_label(Role::Tab, "One").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowRight);
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Said third");
    window.key(Modifiers::NONE, Key::Delete);
    window.see("Said second");
    assert_eq!(tabs(&window.harness), ["One", "Two"]);

    // One of the list takes the place of the one on screen.
    show(&mut window, "Three", "Said third");
    assert_eq!(tabs(&window.harness), ["One", "Three"]);
    drop(window);

    // They are there the next time, and go when only one is left.
    let mut window = core.window();
    window.see("Three");
    show(&mut window, "One", "Said first");
    assert_eq!(tabs(&window.harness), ["One", "Three"]);
    let place = window.harness.get_by_role_and_label(Role::Tab, "Three").rect();
    hit(&mut window, place, PointerButton::Middle, Modifiers::NONE);
    assert!(tabs(&window.harness).is_empty());

    // The menu of a row has the same, but for the one on screen.
    for (name, on) in [("One", false), ("Two", true)] {
        let place = row(&mut window, name);
        hit(&mut window, place, PointerButton::Secondary, Modifiers::NONE);
        window.see("Open in a new tab");
        let line = window.harness.get_by_label("Open in a new tab");
        assert_eq!(!line.accesskit_node().is_disabled(), on);
        let place = line.rect();
        if on {
            hit(&mut window, place, PointerButton::Primary, Modifiers::NONE);
        } else {
            window.key(Modifiers::NONE, Key::Escape);
            window.gone("Open in a new tab");
        }
    }
    assert_eq!(tabs(&window.harness), ["One", "Two"]);
}

#[test]
fn a_conversation_of_another_machine_has_its_tab_beside_those_of_this_one() {
    let Some(core) = Core::paced("tabs-two", 0) else { return };
    let Some(mut other) = Core::paced("tabs-two-other", 0) else { return };
    core.joins(&other);
    core.calls(&other, "Attic");
    core.rests(core.conversation("Here", "Hello from here"));
    other.rests(other.conversation("There", "Hello from there"));
    let mut window = core.window();
    window.see("There");
    show(&mut window, "Here", "Hello from here");
    let place = row(&mut window, "There");
    hit(&mut window, place, PointerButton::Middle, Modifiers::NONE);
    assert_eq!(tabs(&window.harness), ["Here", "There"]);
    window.see("Hello from here");
    // Its tab leads to that machine, where the same ones stay open.
    let place = window.harness.get(By::new().role(Role::Tab).label_contains("There, Attic")).rect();
    hit(&mut window, place, PointerButton::Primary, Modifiers::NONE);
    window.see("Hello from there");
    assert_eq!(tabs(&window.harness), ["Here", "There"]);
    show(&mut window, "Here", "Hello from here");
    assert_eq!(tabs(&window.harness), ["Here", "There"]);
    drop(window);

    // While that machine is off its tab waits for it.
    other.stop();
    let mut window = core.window();
    show(&mut window, "Here", "Hello from here");
    window.see("Attic is offline");
    other.returns();
    window.until("both tabs", |window| tabs(window) == ["Here", "There"]);
}
