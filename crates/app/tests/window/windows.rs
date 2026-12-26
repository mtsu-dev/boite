//! What an agent does on a screen, here one in memory with a real program on it.

use super::{Core, STUCK};
use api::{threads::ThreadParams, windows::List};
use egui::accesskit::Role;
use egui_kittest::kittest::{By, NodeT, Queryable};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

/// The programs of a screen nobody sees, which end with it. The first is the screen.
struct Screen(Vec<Child>, String);

impl Screen {
    fn open() -> Option<Self> {
        let mut server = Command::new("Xvfb");
        // It would begin anew when a core that looked at it leaves, and end the program that is about to come.
        server.args(["-displayfd", "1", "-screen", "0", "800x600x24", "-nolisten", "tcp", "-noreset"]);
        let Ok(mut server) = server.stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
            eprintln!("skipped: Xvfb is not installed here");
            return None;
        };
        let mut name = String::from(":");
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut name).unwrap();
        let mut screen = Self(vec![server], name.trim().into());
        let mut program = Command::new("xmessage");
        program.args(["-geometry", "300x200", "What is in it"]).env("DISPLAY", &screen.1).stderr(Stdio::null());
        let Ok(program) = program.spawn() else {
            eprintln!("skipped: xmessage is not installed here");
            return None;
        };
        screen.0.push(program);
        Some(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        for child in self.0.iter_mut().rev() {
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }
}

/// A core that sees the window of the program, and a conversation in it.
fn begun(screen: &Screen, name: &str) -> Option<Core> {
    let display = screen.1.clone();
    let core = Core::among(name, 15, |_| {
        vec![("DISPLAY", display), ("WAYLAND_DISPLAY", String::new()), ("XDG_SESSION_TYPE", String::from("x11"))]
    })?;
    let thread_id = core.conversation("Something else", "The one in view");
    // Nothing says that a window of the system opened.
    let start = Instant::now();
    while core.runtime.block_on(core.client.call::<List>(&ThreadParams { thread_id })).unwrap().windows.is_empty() {
        assert!(start.elapsed() < STUCK, "the program never opened its window");
        sleep(Duration::from_millis(50));
    }
    Some(core)
}

#[test]
fn a_person_lets_an_agent_look_at_a_window() {
    let Some(screen) = Screen::open() else { return };
    let Some(core) = begun(&screen, "windows") else { return };
    core.conversation("Look at it", "/run boite window screenshot --process xmessage");
    let mut window = core.window();
    window.click("Something else");
    window.see("The one in view");
    // It counts as something that waits, though the conversation was never opened here.
    window.see("site: 1 waiting on you");
    window.click("Look at it");
    window.see("wants to capture xmessage");
    window.click("Activity, Needs you: 1");
    let asked =
        || By::new().predicate(|node| node.description().is_some_and(|said| said == "Wants to capture: xmessage"));
    window.until("what it asks", |window| window.query_all(asked()).next().is_some());
    window.click("Allow once");
    window.gone("Allow once");
    window.gone("site: 1 waiting on you");
    // The page says that it ended, beside the list.
    window.press("Look at it");
    window.see("Allowed once: xmessage");
    window.click("Open the capture of xmessage");
    window.until("the picture", |window| window.query_by_role_and_label(Role::Image, "xmessage").is_some());
}

#[test]
fn a_person_sees_the_window_that_an_agent_shows() {
    let Some(screen) = Screen::open() else { return };
    let Some(core) = begun(&screen, "watch") else { return };
    core.conversation("Look at it", "/run boite window watch --process xmessage");
    let mut window = core.window();
    window.click("Look at it");
    window.click("Always for this project");
    // The panel opens by itself, and shows nothing before the person wants it to.
    window.see("Nothing is captured until you show it.");
    window.click("Show");
    window.until("the picture", |window| {
        window
            .query_by_role_and_label(Role::Image, "Live view of xmessage")
            .is_some_and(|picture| picture.accesskit_node().bounding_box().is_some_and(|place| place.width() > 100.0))
    });
    window.click("Close");
    window.see("No window is open in this conversation.");
    // What the person allowed is in the settings, where it is taken back.
    window.click("Settings");
    window.click("Machines and updates");
    window.see("xmessage");
    window.reach("Remove");
    window.reach("Confirm: Remove");
    window.see("No app is allowed yet.");
}
