//! A person works in the shells of a conversation, which are real ones.

use super::{Core, STUCK, Window};
use app::App;
use egui::{Event, Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// Shells with nothing of the person who runs this. The `sh` of macOS takes its prompt from a file of the system.
fn plain(_: &Path) -> Vec<(&'static str, String)> {
    let shell = if cfg!(target_os = "macos") { "/bin/dash" } else { "/bin/sh" };
    vec![("SHELL", shell.into()), ("PS1", "$ ".into()), ("ENV", String::new())]
}

/// What is on the screen of a shell.
fn screen(window: &Harness<App>, name: &str) -> Option<String> {
    window.query_by_role_and_label(Role::Terminal, name)?.accesskit_node().value()
}

impl Window<'_> {
    fn types(&mut self, line: &str) {
        self.harness.event(Event::Text(line.into()));
        self.key(Modifiers::NONE, Key::Enter);
    }

    /// Until the first shell shows a line that says just this.
    fn reads(&mut self, line: &str) {
        self.until(line, |window| {
            screen(window, "Terminal 1").is_some_and(|screen| screen.lines().any(|shown| shown.trim_end() == line))
        });
    }

    /// Draws one frame, with its triangles. Says how long that takes.
    fn costs(&mut self) -> Duration {
        let began = Instant::now();
        self.harness.step();
        let shapes = self.harness.output().shapes.clone();
        self.harness.ctx.tessellate(shapes, 1.0);
        began.elapsed()
    }

    /// Opens the drawer by its key, up to the first words of the shell.
    fn drawer(&mut self) {
        self.key(Modifiers::COMMAND, Key::J);
        self.reads("$");
    }
}

#[test]
fn a_person_runs_commands_under_a_conversation() {
    let Some(core) = Core::among("shell", 15, plain) else { return };
    core.conversation("Build it", "Hello");
    let mut window = core.window();
    window.click("Build it");
    let gear = |window: &Window| window.harness.get_by_role_and_label(Role::Button, "Settings").rect();
    let before = gear(&window);
    window.drawer();
    assert_eq!(gear(&window), before, "the drawer is under the conversation, not under the list");
    window.types("echo six $((3 + 4)) bikes");
    window.reads("six 7 bikes");
    // The tab says where the shell is, as soon as this one says it.
    window.see("Terminal 1, site");
    window.types(r"printf '\033]7;file:///srv/station\033\\'");
    window.see("Terminal 1, station");
    // A program with a screen of its own gives this one back.
    window.types(r"printf '\033[?1049h\033[2J\033[Hall of it\n'; read answer; printf '\033[?1049l'; echo back $answer");
    window.reads("all of it");
    assert!(!screen(&window.harness, "Terminal 1").unwrap().contains("six 7 bikes"));
    window.types("again");
    window.reads("back again");
    window.reads("six 7 bikes");
    // Its cursor blinks while it has the keyboard. Without it the window is at rest, but for a clock that counts minutes.
    window.harness.ctx.memory_mut(|memory| memory.focused().into_iter().for_each(|held| memory.surrender_focus(held)));
    let start = Instant::now();
    while let Ok(wait) = window.woken.recv_timeout(Duration::from_millis(700)) {
        assert!(start.elapsed() < STUCK, "it never rests");
        if wait < Duration::from_secs(5) {
            window.harness.step();
        }
    }
    window.take(Role::Terminal, "Terminal 1");
    // It goes on while nobody looks at it.
    window.types("sleep 0.3; echo later > done");
    window.key(Modifiers::COMMAND, Key::J);
    window.until("the end of the drawer", |window| screen(window, "Terminal 1").is_none());
    window.until("the end of what it runs", |_| {
        fs::read_to_string(core.folder.join("site/done")).is_ok_and(|said| said == "later\n")
    });
    window.key(Modifiers::COMMAND, Key::J);
    window.reads("back again");
    window.types("exit");
    window.until("the end of the shell", |window| screen(window, "Terminal 1").is_none());
}

#[test]
fn a_person_works_in_several_shells() {
    let Some(core) = Core::among("shells", 15, plain) else { return };
    core.conversation("Build it", "Hello");
    let mut window = core.window();
    window.click("Build it");
    window.drawer();
    window.types("name=first");
    window.key(Modifiers::COMMAND, Key::D);
    window.until("the second beside it", |window| {
        screen(window, "Terminal 2").is_some_and(|screen| screen.contains('$'))
            && screen(window, "Terminal 1").is_some()
    });
    window.types("echo of $name.");
    window.until("the words of the second", |window| {
        screen(window, "Terminal 2").is_some_and(|screen| screen.contains("\nof ."))
    });
    window.key(Modifiers::COMMAND, Key::N);
    window.until("the third alone", |window| {
        screen(window, "Terminal 3").is_some_and(|screen| screen.contains('$'))
            && screen(window, "Terminal 1").is_none()
    });
    window.key(Modifiers::COMMAND, Key::W);
    window.until("the end of the third", |window| screen(window, "Terminal 3").is_none());
    // Those that ran are there again in a window that begins, as they stood.
    drop(window);
    let mut window = core.window();
    window.until("both", |window| screen(window, "Terminal 1").is_some() && screen(window, "Terminal 2").is_some());
    window.reads("$ name=first");
    // A panel that has all of the window leaves none of them under it.
    window.click("Panel");
    window.click("Maximize the panel");
    window.until("the panel alone", |window| screen(window, "Terminal 1").is_none());
    window.click("Restore the panel");
    window.reads("$ name=first");
}

#[test]
fn a_shell_says_how_its_commands_ended() {
    let Some(core) = Core::among("marks", 15, plain) else { return };
    core.conversation("Build it", "Hello");
    let mut window = core.window();
    window.click("Build it");
    window.drawer();
    // This shell marks nothing by itself.
    fs::write(
        core.folder.join("site/marks"),
        r#"printf '\033]133;A\033\\$ \033]133;B\033\\make all\n'
printf '\033]133;C\033\\'
read answer
printf '\033]133;D;2\033\\'
"#,
    )
    .unwrap();
    window.types(". ./marks");
    window.see("Terminal 1, make all");
    window.types("");
    window.see("Terminal 1, site");
    window.harness.get_by_label("Terminal 1, site").hover();
    window.see("The last command failed (exit 2)");
}

#[test]
fn a_shell_that_ends_takes_the_keys_that_were_for_it() {
    let Some(core) = Core::among("ended", 0, plain) else { return };
    core.rests(core.conversation("Done before", "Hello"));
    core.conversation("Cleans", "/allow rm -rf target\n/choose");
    let mut window = core.window();
    window.click("Cleans");
    window.see("Allow once");
    window.drawer();
    // Ctrl+Z is for the program, whatever could be taken back in the window.
    window.hover("Done before");
    window.click("Mark done");
    window.see("Undo");
    let shell = |window: &Harness<App>| Some(window.query_by_role_and_label(Role::Terminal, "Terminal 1")?.rect());
    window.hit("the shell", shell);
    window.types("cat");
    // It runs once it says again what is written to it.
    window.types("again");
    window.until("the words of the program", |window| {
        screen(window, "Terminal 1")
            .is_some_and(|screen| screen.lines().filter(|line| line.trim_end() == "again").count() == 2)
    });
    window.key(Modifiers { ctrl: true, ..Modifiers::COMMAND }, Key::Z);
    window.until("the program that sleeps", |window| {
        screen(window, "Terminal 1").is_some_and(|screen| screen.contains("[1]"))
    });
    assert!(core.threads().iter().all(|thread| thread.title != "Done before"), "it stays away");
    window.types("exit 0");
    // One that has a job left says so first.
    window.types("exit 0");
    window.until("the end of the shell", |window| shell(window).is_none());
    window.harness.step();
    for key in [Key::Enter, Key::Escape] {
        window.key(Modifiers::NONE, key);
    }
    window.wait();
    window.see("Allow once");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Which shape should the echo take?");
}

/// How long a file of 50 MB takes to go by, and what a frame costs meanwhile: `--ignored --nocapture`, best alone.
#[test]
#[ignore = "it measures"]
fn a_flood_leaves_the_window_at_its_rate() {
    let Some(core) = Core::among("flood", 15, plain) else { return };
    core.conversation("Build it", "Hello");
    let line = |number: usize| format!("{number:07} \x1b[3{}mcompiling\x1b[0m {}\n", number % 8, "x".repeat(74));
    fs::write(core.folder.join("site/big"), (0..530_000).map(line).collect::<String>()).unwrap();
    let mut window = core.window();
    window.click("Build it");
    window.drawer();
    window.types("cat big; echo over");
    let (start, mut frames) = (Instant::now(), Vec::new());
    while !screen(&window.harness, "Terminal 1").is_some_and(|screen| screen.contains("\nover")) {
        assert!(start.elapsed() < Duration::from_secs(100), "it never ends");
        window.woken.recv_timeout(Duration::from_secs(20)).unwrap();
        while window.woken.try_recv().is_ok() {}
        frames.push(window.costs());
        thread::sleep(Duration::from_millis(16).saturating_sub(frames[frames.len() - 1]));
    }
    let took = start.elapsed();
    let still = (0..100).map(|_| window.costs()).collect();
    for (what, mut frames) in [("while it goes by", frames), ("once it is over", still)] {
        frames.sort();
        let at = |part: usize| frames[(frames.len() - 1) * part / 100];
        eprintln!("{what}: {} frames, {:?} median, {:?} p95, {:?} at most", frames.len(), at(50), at(95), at(100));
    }
    eprintln!("50 MB in {took:?}");
}

#[test]
fn a_shell_leaves_the_window_the_keys_that_mean_nothing_in_it() {
    let Some(core) = Core::among("shell-keys", 0, plain) else { return };
    for (title, says) in [("One", "The first word"), ("Two", "The second word")] {
        core.rests(core.conversation(title, says));
    }
    let mut window = core.window();
    window.click("One");
    window.see("The first word");
    window.drawer();
    // A letter with Ctrl is for what runs there.
    let ctrl = if cfg!(target_os = "macos") { Modifiers::CTRL } else { Modifiers::COMMAND };
    window.key(ctrl, Key::K);
    window.harness.run_steps(3);
    assert!(window.harness.query_by_role(Role::TextInput).is_none(), "the search opened over a shell");
    window.key(Modifiers::ALT, Key::Num1);
    window.see("The second word");
}
