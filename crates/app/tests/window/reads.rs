//! How a person reads a conversation, and the buttons they put away with the second button of the pointer.

use super::{Core, Window};
use egui::{Event, Modifiers, OutputCommand, PointerButton, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;
use std::cell::RefCell;

impl Window<'_> {
    /// Changes this in the settings, then goes back to the conversation.
    fn read_with(&mut self, switch: &str, title: &str) {
        self.page("General");
        self.flip(switch);
        self.click("Back to conversations");
        self.see(title);
    }
}

#[test]
fn changes_and_names_show_as_the_person_reads_them() {
    let Some(core) = Core::paced("reads", 0) else { return };
    let thread = core.conversation("Edits", "/call\n/show diff\n/call\nThe start is in src/app.ts now");
    core.rests(thread);
    let mut window = core.window();
    window.click("Edits");
    window.see("Show diff");
    let link = |window: &Window| window.harness.query_by_role_and_label(Role::Link, "src/app.ts").is_some();
    let alone = |window: &Window| window.harness.query_by_role_and_label(Role::Button, "Edited app.ts").is_some();
    window.wait();
    assert!(link(&window) && !alone(&window));

    window.read_with("Expand change previews by default", "Hide diff");
    window.click("Hide diff");
    window.see("Show diff");
    window.read_with("Group modified files in the conversation", "Edited app.ts");
    window.read_with("Chat files and previews", "Hide diff");
    window.wait();
    assert!(!link(&window) && alone(&window));
}

#[test]
fn a_button_is_put_away_where_it_stands() {
    let Some(core) = Core::paced("put-off-read", 0) else { return };
    core.conversation("Something", "Hello");
    let mut window = core.window();
    window.click("Something");
    window.beside("Add a project");
    window.click("Hide this button");
    window.gone("Add a project");
    window.beside("Account limits");
    window.click("Customize");
    window.see("Context gauge");
}

#[test]
fn copied_words_keep_their_formulas() {
    let Some(core) = Core::paced("copied-formulas", 0) else { return };
    core.conversation("Counts", "Before \\(a^2\\) between\n\n$$\n\\frac{a}{b}\n$$\n\nAfter it");
    let mut window = core.window();
    window.click("Counts");
    window.see("Retry this answer");
    window.wait();
    let place = |text: &str| window.harness.query_all_by_label_contains(text).last().unwrap().rect();
    let (from, to) = (place("Before "), place("After it"));
    let (from, to) = (from.left_center() + vec2(1.0, 0.0), to.right_center() - vec2(1.0, 0.0));
    window.harness.event(Event::PointerMoved(from));
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(button(from, true));
    window.harness.step();
    for at in [from.lerp(to, 0.5), to] {
        window.harness.event(Event::PointerMoved(at));
        window.harness.step();
    }
    window.harness.event(button(to, false));
    window.harness.step();
    window.harness.event(Event::Copy);
    window.until("the formulas among the words", |window| {
        let commands = &window.output().platform_output.commands;
        let copied = commands.iter().find_map(|command| match command {
            OutputCommand::CopyText(text) => Some(text),
            _ => None,
        });
        copied.is_some_and(|text| {
            let whole = ["Before \\(a^2\\) between", "\\frac{a}{b}", "After it"];
            let places: Vec<_> = whole.iter().filter_map(|part| text.find(part)).collect();
            places.len() == whole.len() && places.is_sorted()
        })
    });
}

#[test]
fn a_diagram_is_copied_as_a_picture() {
    let Some(core) = Core::paced("copied-diagram", 0) else { return };
    core.conversation("The map", "```mermaid\nflowchart LR\n  a[Map] --> b[Show]\n```\n\nIt is drawn");
    let mut window = core.window();
    window.click("The map");
    // The end of the answer draws it again.
    window.see("Retry this answer");
    window.click("Enlarge");
    window.click("Media actions");
    window.click("Copy image");
    let copied = RefCell::new(None);
    window.until("the diagram among what is copied", |window| {
        *copied.borrow_mut() = window.output().platform_output.commands.iter().find_map(|command| match command {
            OutputCommand::CopyImage(image) => Some(image.clone()),
            _ => None,
        });
        copied.borrow().is_some()
    });
    let image = copied.into_inner().unwrap();
    let ground = image.pixels()[0];
    let drawn = image.pixels().iter().filter(|point| **point != ground).count();
    assert!(image.width() > image.height() && drawn > 500, "{:?}, {drawn} points drawn", image.resolution());
    assert!(image.pixels().iter().all(|point| point.is_opaque()));
}
