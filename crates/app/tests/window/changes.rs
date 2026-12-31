//! What a person reads of the changes, in one document.

use super::{
    Core, Window,
    speed::{frame, left_alone, told},
};
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Sense, TouchPhase, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;
use std::{fmt::Write, fs, process::Command, time::Duration};

impl Core {
    /// Makes a repository of the folder of the project, with all it has.
    pub(super) fn commits(&self) {
        let own = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "core.autocrlf=false"];
        for args in [&["init", "-q"][..], &["add", "."], &["commit", "-qm", "first"]] {
            let done = Command::new("git").arg("-C").arg(self.folder.join("site")).args(own).args(args).output();
            assert!(done.unwrap().status.success());
        }
    }

    pub(super) fn write(&self, name: &str, text: &str) {
        fs::write(self.folder.join("site").join(name), text).unwrap();
    }
}

impl Window<'_> {
    fn chooses(&mut self, way: &str) {
        self.press("View: ");
        let choice = |window: &egui_kittest::Harness<app::App>| {
            window.query_by_role_and_label(Role::CheckBox, way).map(|choice| choice.rect())
        };
        self.hit(way, choice);
        self.key(Modifiers::NONE, Key::Escape);
    }

    /// Goes to a file by the list of them, whose lines are narrower than those of the document under it.
    fn goes(&mut self, file: &str) {
        self.click("Changed files");
        self.hit(file, |window| {
            let mut all = window.query_all_by_role_and_label(Role::Button, file).map(|button| button.rect());
            all.find(|place| place.width() < 600.0)
        });
    }
}

#[test]
fn a_person_reads_every_change_in_one_document() {
    let Some(core) = Core::paced("document", 0) else { return };
    let lines: String = (1..=90).map(|nth| format!("bike {nth}\n")).collect();
    core.write("bikes.txt", &lines);
    core.write("spaces.txt", "if open {\n  count()\n}\n");
    core.commits();
    core.write("bikes.txt", &lines.replace("bike 50\n", "bike fifty\n"));
    core.write("spaces.txt", "if open {\n    count()\n}\n");
    core.write("stations.txt", &"a station\n".repeat(80));
    core.conversation("What changed", "Look at it");
    let mut window = core.window();
    window.click("What changed");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    // Nothing is opened by hand, and what did not change is counted.
    window.see("+ bike fifty");
    window.see("- bike 50");
    window.see("+     count()");
    let near = |window: &Window, text| window.harness.query_all_by_label(text).count();
    assert_eq!(near(&window, "bike 49"), 1, "one column says once what did not change");
    // Its file opens where it changed: that line is lit in the middle.
    window.hover("bikes.txt");
    window.hit("Open", |window| {
        window.query_all_by_role_and_label(Role::Button, "Open").next().map(|button| button.rect())
    });
    let top = |window: &egui_kittest::Harness<app::App>| {
        let field = window.query_by_role_and_label(Role::MultilineTextInput, "File contents")?;
        Some(field.rect().top() + 49.5 * 20.0)
    };
    let middle = 40.0 + 800.0 / 2.0;
    window.until("the line", |window| top(window).is_some_and(|line| (line - middle).abs() < 60.0));
    window.key(Modifiers::COMMAND, Key::W);
    // Two columns, once there is room for them.
    window.click("Maximize the panel");
    window.chooses("Side by side");
    window.until("two columns", |window| window.query_all_by_label("bike 49").count() == 2);
    window.chooses("Ignore whitespace changes");
    window.see("Only whitespace changed.");
    // Straight to the last file, which stays at the top as its lines pass.
    window.goes("stations.txt");
    window.gone("+ bike fifty");
    window.see("+ a station");
    window.wait();
    let head = |window: &Window| window.harness.get_by_role_and_label(Role::Button, "stations.txt").rect();
    window.harness.event(Event::PointerMoved(head(&window).center() + vec2(0.0, 200.0)));
    let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Modifiers::NONE);
    let source = MouseWheelSource::Unknown;
    window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, -290.0), phase, modifiers, source });
    window.wait();
    let (head, mut behind, mut below) = (head(&window).shrink(1.0), 0, 0);
    window.harness.ctx.viewport(|viewport| {
        let widgets = &viewport.prev_pass.widgets;
        let all = widgets.layer_ids().flat_map(|layer| widgets.get_layer(layer));
        for line in all.filter(|one| one.sense == Sense::hover() && one.rect.height() < 30.0) {
            let place = line.interact_rect;
            behind += usize::from(place.is_positive() && place.intersects(head));
            below += usize::from(place.is_positive() && place.top() >= head.bottom());
        }
    });
    assert!(behind == 0 && below > 5, "{behind} lines are behind the head of their file, {below} under it");
    window.click("stations.txt");
    window.until("its lines folded", |window| window.query_all_by_label("+ a station").next().is_none());
    // It is written for the person to send, and the way to read is kept.
    window.click("Restore the panel");
    window.click("Review");
    let written = |window: &egui_kittest::Harness<app::App>| {
        window.get_by_role(Role::MultilineTextInput).value().unwrap_or_default()
    };
    window.until("the request", |window| written(window).starts_with("Review the uncommitted changes"));
    drop(window);
    let mut window = core.window();
    window.see("Only whitespace changed.");
}

#[test]
fn many_files_are_closed_until_one_is_wanted() {
    let Some(core) = Core::paced("changes-many", 0) else { return };
    core.write("stations.txt", "a station\n");
    core.commits();
    (10..=41).for_each(|nth| core.write(&format!("bike-{nth}.txt"), &format!("racks of {nth}\n")));
    core.conversation("What changed", "Look at it");
    let mut window = core.window();
    window.click("What changed");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    window.see("bike-12.txt");
    window.wait();
    assert!(window.harness.query_by_label("+ racks of 10").is_none(), "their names alone are there");
    window.click("bike-11.txt");
    window.see("+ racks of 11");
    window.click("bike-11.txt");
    window.gone("+ racks of 11");
    // One that is taken from the list of them opens where it is.
    window.goes("bike-12.txt");
    window.see("+ racks of 12");
}

#[test]
fn a_file_that_did_not_change_takes_nobody_to_it_later() {
    let Some(core) = Core::paced("aimed", 0) else { return };
    core.write("bikes.txt", "bike 1\n");
    core.write("quiet.txt", "nothing yet\n");
    core.commits();
    core.write("bikes.txt", &"a bike\n".repeat(200));
    let id = core.conversation("What changed", "Look at it");
    core.rests(id);
    let mut window = core.window();
    window.click("What changed");
    window.see("Look at it");
    core.says(id, "/run boite diff quiet.txt");
    window.see("+ a bike");
    // Both lists came by then.
    window.wait();
    core.write("quiet.txt", &"something\n".repeat(200));
    core.says(id, "Go on");
    window.click("Changed files");
    window.until("the file in the list", |window| {
        window.query_all_by_role_and_label(Role::Button, "quiet.txt").next().is_some()
    });
    window.key(Modifiers::NONE, Key::Escape);
    window.wait();
    let seen = |text| window.harness.query_all_by_label(text).next().is_some();
    assert!(seen("+ a bike") && !seen("+ something"), "the page moved while the person read");
}

/// As many files as start open, scrolled from the first to the last.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_changes() {
    let Some(core) = Core::paced("speed-changes", 0) else { return };
    let text = |of: &str| {
        (0..250).fold(String::new(), |mut text, nth| {
            writeln!(text, "    let {of}_{nth} = stations.iter().filter(|station| station.racks > {nth}).count();")
                .unwrap();
            text
        })
    };
    (0..30).for_each(|nth| core.write(&format!("file-{nth:03}.rs"), &text("one")));
    core.commits();
    let (mut changed, new) = (String::new(), text("two"));
    // Half of the lines of the first files changed, and the others are new.
    for (nth, (old, new)) in text("one").lines().zip(new.lines()).enumerate() {
        writeln!(changed, "{}", if nth % 2 == 0 { old } else { new }).unwrap();
    }
    (0..30).for_each(|nth| core.write(&format!("file-{nth:03}.rs"), if nth < 15 { &changed } else { &new }));
    core.conversation("What changed", "Look at it");
    let mut window = core.window();
    window.harness.set_size(vec2(1440.0, 900.0));
    window.click("What changed");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    window.see("+     let two_1 ");
    window.click("Maximize the panel");
    for way in ["Wrap lines", "Side by side", "No wrap"] {
        window.chooses(way);
        window.goes("file-000.rs");
        window.wait();
        let at = window.harness.get_by_label("Changed files").rect().center() + vec2(200.0, 300.0);
        window.harness.event(Event::PointerMoved(at));
        let mut taken = Vec::new();
        for _ in 0..1500 {
            let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Modifiers::NONE);
            let source = MouseWheelSource::Unknown;
            window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, -1500.0), phase, modifiers, source });
            frame(&mut window, &mut taken);
        }
        told(way, taken);
        assert!(window.harness.query_all_by_label_contains("file-029.rs").next().is_some(), "it came to the end");
    }
    left_alone(&mut window, Duration::from_secs(20));
}
