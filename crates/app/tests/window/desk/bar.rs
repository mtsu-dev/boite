//! What a person does with the window itself: its bar, its end, and what they drop on it.

use super::{Core, Window, window};
use app::{App, Desk, desk::bar::Frame};
use egui::{
    Event, HoveredFile, Key, Modifiers, PointerButton, Pos2, ResizeDirection, ViewportCommand, ViewportEvent,
    ViewportId, accesskit::Role, pos2,
};
use egui_kittest::{
    Harness,
    kittest::{self, Queryable},
};
use std::{fs, sync::Arc};

/// A place of the bar where nothing is.
const EMPTY: Pos2 = pos2(900.0, 23.0);

fn ours(core: &Core, language: &'static str) -> Window<'static> {
    window(Desk { frame: Frame::Ours, ..Desk::plain(core.folder.join("data")) }, language)
}

/// Whether the last frame asked this of the system.
fn asked(harness: &Harness<App>, command: &ViewportCommand) -> bool {
    harness.output().viewport_output[&ViewportId::ROOT].commands.contains(command)
}

fn pointer(window: &mut Window, pos: Pos2, pressed: bool) {
    let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
    window.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
    window.harness.step();
}

fn point(window: &mut Window, pos: Pos2) {
    window.harness.event(Event::PointerMoved(pos));
    window.harness.step();
}

/// Pulls from there, and says whether the system was asked for this.
fn pull(window: &mut Window, from: Pos2, command: &ViewportCommand) -> bool {
    point(window, from);
    pointer(window, from, true);
    // An edge is pulled from the press on, the bar once the pointer moves: a click there is something else.
    let edge = asked(&window.harness, command);
    point(window, from + egui::vec2(-20.0, 20.0));
    let done = edge || asked(&window.harness, command);
    pointer(window, from, false);
    done
}

/// The system asks the window to go, as its own shortcuts do. Says whether it goes.
fn leaves(window: &mut Window) -> bool {
    let viewports = &mut window.harness.input_mut().viewports;
    viewports.entry(ViewportId::ROOT).or_default().events.push(ViewportEvent::Close);
    window.harness.step();
    let stays = asked(&window.harness, &ViewportCommand::CancelClose);
    window.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().events.clear();
    !stays
}

#[test]
fn a_person_moves_the_window_by_its_bar_and_has_its_buttons() {
    let Some(core) = Core::start("bar") else { return };
    let mut window = ours(&core, "en");
    window.see("Settings");
    assert!(pull(&mut window, EMPTY, &ViewportCommand::StartDrag));
    assert!(pull(&mut window, pos2(1278.0, 400.0), &ViewportCommand::BeginResize(ResizeDirection::East)));
    assert!(pull(&mut window, pos2(2.0, 798.0), &ViewportCommand::BeginResize(ResizeDirection::SouthWest)));
    // A button of the bar is no place to pull it by.
    let button = window.harness.get_by_role_and_label(Role::Button, "Settings").rect().center();
    assert!(!pull(&mut window, button, &ViewportCommand::StartDrag));
    window.key(Modifiers::NONE, Key::Escape);
    for (name, command) in [
        ("Minimize", ViewportCommand::Minimized(true)),
        ("Maximize", ViewportCommand::Maximized(true)),
        ("Close", ViewportCommand::Close),
    ] {
        window.click(name);
        assert!(asked(&window.harness, &command), "{name}");
    }
    // A frame that egui lays out twice takes two steps of the clock here, which can part the clicks of a double one.
    window.harness.ctx.options_mut(|options| options.input_options.max_double_click_delay = 1.0);
    // Long enough after the click on the button, which would make it a third one.
    window.harness.run_steps(12);
    point(&mut window, EMPTY);
    for pressed in [true, false, true, false] {
        pointer(&mut window, EMPTY, pressed);
    }
    assert!(asked(&window.harness, &ViewportCommand::Maximized(true)));
    window.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().maximized = Some(true);
    window.click("Restore");
    assert!(asked(&window.harness, &ViewportCommand::Maximized(false)));
    assert!(!pull(&mut window, pos2(1278.0, 400.0), &ViewportCommand::BeginResize(ResizeDirection::East)));
}

#[test]
fn closing_asks_first_while_an_agent_works() {
    let Some(core) = Core::paced("closing", 300) else { return };
    let mut window = ours(&core, "en");
    window.see("Settings");
    assert!(leaves(&mut window), "nothing works");
    let thread = core.conversation("At work", &"word ".repeat(40));
    window.see("At work");
    let mut asks = false;
    // The list knows of the work a moment after the conversation.
    while !asks {
        window.wait();
        asks = !leaves(&mut window);
    }
    window.see("1 agent is still working or waiting. Are you sure you want to close Boite?");
    window.click("Keep open");
    window.gone("Close Boite?");
    assert!(!leaves(&mut window));
    window.key(Modifiers::NONE, Key::Enter);
    assert!(!asked(&window.harness, &ViewportCommand::Close), "a slip of the hand");
    window.gone("Close Boite?");
    assert!(!leaves(&mut window));
    window.click("Close Boite");
    assert!(asked(&window.harness, &ViewportCommand::Close));
    assert!(leaves(&mut window), "once they are sure");
    assert!(core.threads().iter().any(|one| one.id == thread), "the core stays");
}

#[test]
fn the_keyboard_leaves_when_held_or_pressed_twice() {
    let Some(core) = Core::start("hold") else { return };
    let mut window = ours(&core, "fr");
    window.see("Réglages");
    let key = |window: &mut Window, pressed| {
        window.harness.event(Event::Key {
            key: Key::Q,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        });
        window.harness.event(Event::ModifiersChanged(if pressed { Modifiers::COMMAND } else { Modifiers::NONE }));
        window.harness.step();
    };
    let closes = |window: &Window| asked(&window.harness, &ViewportCommand::Close);
    key(&mut window, true);
    assert!(!closes(&window));
    let hint = format!("Maintenez {}+Q pour quitter", if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" });
    window.see(&hint);
    key(&mut window, false);
    window.gone(&hint);
    for _ in 0..8 {
        window.harness.step();
    }
    key(&mut window, true);
    window.until("the end of the hold", |window| asked(window, &ViewportCommand::Close));
    key(&mut window, false);
    for _ in 0..8 {
        window.harness.step();
    }
    key(&mut window, true);
    key(&mut window, false);
    key(&mut window, true);
    assert!(closes(&window), "twice");
}

#[test]
fn a_folder_that_is_dropped_becomes_a_project() {
    let Some(core) = Core::start("dropped") else { return };
    let mut window = ours(&core, "en");
    window.has_begun();
    let folder = core.folder.join("site");
    let held = |path: &std::path::Path| HoveredFile { path: Some(path.into()), ..HoveredFile::default() };
    fs::write(folder.join("notes.md"), "# Notes").unwrap();
    window.harness.input_mut().hovered_files = vec![held(&folder.join("notes.md"))];
    window.harness.step();
    window.see("Drop to attach");
    window.harness.input_mut().hovered_files = vec![held(&folder)];
    window.harness.step();
    window.see("Drop to add a project");
    window.harness.input_mut().hovered_files.clear();
    window.harness.input_mut().dropped_files.push(Arc::new(crate::composer::Dropped(folder)));
    window.harness.step();
    window.gone("Drop to add a project");
    window.see("site");
}

/// A picture over all of the window has its own buttons under those of the window, which stay over everything.
#[test]
fn the_buttons_of_a_picture_are_not_under_those_of_the_window() {
    let Some(core) = Core::paced("under-bar", 0) else { return };
    image::RgbImage::from_pixel(200, 60, image::Rgb([40, 90, 160])).save(core.folder.join("site/street.png")).unwrap();
    // Its picture moves under the answer once the turn is over.
    core.rests(core.conversation("What it saw", "/run boite attach street.png\nHere it is."));
    let mut window = ours(&core, "en");
    window.click("What it saw");
    window.opens_picture("street.png", egui::vec2(200.0, 60.0));
    window.see("200 × 60");
    for wide in [1280.0, 700.0] {
        window.harness.set_size(egui::vec2(wide, 700.0));
        window.harness.run_steps(3);
        let bar = window.harness.get_by_role_and_label(Role::Button, "Minimize").rect();
        for name in ["Download", "Media actions"] {
            // The picture has some of its own in the conversation, further down.
            let tools = window.harness.query_all_by_role_and_label(Role::Button, name).map(|tool| tool.rect());
            let tool = tools.min_by(|one, other| one.top().total_cmp(&other.top())).unwrap();
            assert!(tool.top() >= bar.bottom(), "{wide} wide: {name} is at {tool}, the bar ends at {}", bar.bottom());
        }
    }
    let closes = || kittest::By::new().role(Role::Button).label("Close");
    window.hit("the lower of the two that close", |window| {
        let all = window.query_all(closes()).map(|button| button.rect());
        all.max_by(|one, other| one.top().total_cmp(&other.top()))
    });
    window.gone("200 × 60");
}
