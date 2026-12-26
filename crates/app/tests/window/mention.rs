//! What a message names: a file of the project, or another conversation.

use super::{Core, Window};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit::Role};
use egui_kittest::kittest::Queryable;

fn written(window: &Window) -> String {
    window.harness.get_by_role(Role::MultilineTextInput).value().unwrap_or_default()
}

/// Takes what is at one place to another, and lets go of it there.
fn drag(window: &mut Window, from: Pos2, to: Pos2, release: bool) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(Event::PointerMoved(from));
    window.harness.step();
    window.harness.event(button(from, true));
    window.harness.step();
    for way in [0.3, 0.7, 1.0] {
        window.harness.event(Event::PointerMoved(from + (to - from) * way));
        window.harness.step();
    }
    if release {
        window.harness.event(button(to, false));
        window.harness.step();
        window.harness.step();
    }
}

#[test]
fn a_conversation_is_named_in_the_message_of_another() {
    let Some(core) = Core::paced("mention", 0) else { return };
    let other = core.conversation("The older one", "First");
    core.conversation("The one in view", "Second");
    let mut window = core.window();
    window.click("The one in view");
    window.see("Second");
    window.gone("Stop");

    // It goes where the caret is.
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Read then sum up");
    window.harness.step();
    for _ in 0.." then sum up".len() {
        window.key(Modifiers::NONE, Key::ArrowLeft);
    }
    let row = |window: &Window, name: &str| window.harness.get_by_role_and_label(Role::Button, name).rect().center();
    let from = row(&window, "The older one");
    let field = window.harness.get_by_role(Role::MultilineTextInput).rect().center();
    drag(&mut window, from, field, true);
    let named = format!("@{other} (The older one) ");
    assert_eq!(written(&window), format!("Read {named} then sum up"));

    // Escape lets go of it, and it is dropped nowhere.
    drag(&mut window, from, field, false);
    window.key(Modifiers::NONE, Key::Escape);
    window.harness.event(Event::PointerButton {
        pos: field,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    window.harness.step();
    assert_eq!(written(&window).matches("@thr_").count(), 1);

    // The menu of its row does the same, and the one in view has no such line.
    for (name, offered) in [("The older one", true), ("The one in view", false)] {
        // The bar over the conversation in view says its name too.
        let rows = window.harness.query_all_by_role_and_label(Role::Button, name);
        rows.min_by_key(|row| row.rect().left() as i32).unwrap().focus();
        window.harness.step();
        window.key(Modifiers::SHIFT, Key::F10);
        window.see("Rename");
        // The button of the box has the same name.
        let lines = window.harness.query_all_by_role_and_label(Role::Button, "Add to the message");
        let line = lines.map(|line| line.rect()).find(|line| line.width() > 60.0);
        assert_eq!(line.is_some(), offered);
        if let Some(line) = line {
            drag(&mut window, line.center(), line.center(), true);
            window.gone("Rename");
            assert_eq!(written(&window).matches(&*named).count(), 2);
        }
    }
}

#[test]
fn a_file_that_is_not_there_is_said_to_be_missing() {
    let Some(core) = Core::paced("no-file", 0) else { return };
    core.conversation("Looking", "First");
    let mut window = core.window();
    window.click("Looking");
    window.see("First");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("See @nowhere-at-all");
    window.harness.step();
    window.see("No file matches");
}

#[test]
fn files_beyond_those_offered_are_counted() {
    let Some(core) = Core::paced("more-files", 0) else { return };
    core.conversation("Many", "First");
    let folder = core.folder.join("site");
    (0..12).for_each(|number| std::fs::write(folder.join(format!("counted-{number}.txt")), "").unwrap());
    let mut window = core.window();
    window.click("Many");
    window.see("First");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("See @counted");
    window.harness.step();
    window.see("5 more, keep typing");
}
