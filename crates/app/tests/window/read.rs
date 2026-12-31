//! What a person does with an answer: follows what it names, opens what it brings, and reads what it draws.

use super::{
    Core, Window,
    speed::{frame, told},
};
use api::threads;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role};
use egui_kittest::kittest::{self, NodeT, Queryable};
use std::{
    env, fs,
    process::Command,
    time::{Duration, Instant},
};

/// Where the window has its sounds heard instead of the speakers.
const HEARD: &str = "BOITE_SPEAKER";
/// Where, in its home, a test has what the system would open.
pub const OPENS: &str = "opens";

impl Window<'_> {
    /// Presses the last link that says this.
    pub(super) fn follow(&mut self, name: &str) {
        let link = || kittest::By::new().role(Role::Link).label(name);
        self.hit(name, |window| window.query_all(link()).last().map(|link| link.rect()));
    }

    /// Clicks the button of this name that is nearest to a text: the panel beside it has one of the same name.
    fn press_near(&mut self, text: &str, name: &str) {
        let button = || kittest::By::new().role(Role::Button).label(name);
        self.hit(name, |window| {
            let near = window.query_all_by_label_contains(text).last()?.rect().center();
            let far = |place: &egui::Rect| place.center().distance(near);
            window.query_all(button()).map(|it| it.rect()).min_by(|one, two| far(one).total_cmp(&far(two)))
        });
    }
}

#[test]
fn a_person_follows_what_an_answer_names() {
    let Some(core) = Core::paced("follow", 0) else { return };
    let other = core.conversation("The other one", "Where the bikes are counted");
    let said =
        format!("Read [the notes](notes/today.md:3), [the count](notes/count.txt:300), or gone/none.rs, or {other}.");
    core.conversation("What it names", &said);
    fs::create_dir_all(core.folder.join("site/notes")).unwrap();
    fs::write(core.folder.join("site/notes/today.md"), "# Bikes\n\nEleven at the station.").unwrap();
    fs::write(core.folder.join("site/notes/count.txt"), "One bike\n".repeat(400)).unwrap();
    let mut window = core.window();
    window.click("What it names");
    window.follow("the notes");
    window.until("the source", |window| {
        super::written::text_of(window).is_some_and(|text| text.contains("Eleven at the station."))
    });
    window.follow("the count");
    window.until("line 300", |window| {
        window.query_by_label("File contents").is_some_and(|text| text.rect().top() < -3000.0)
    });
    window.follow("gone/none.rs");
    window.see("Not found on this computer");
    // What it says is where it was looked for, and can be copied.
    let whole = core.folder.join("site").join("gone").join("none.rs").display().to_string();
    window.see(&whole);
    for name in ["Copy path", "Copied", "Close"] {
        window.press_near(&whole, name);
    }
    window.gone("Not found on this computer");

    let link = || kittest::By::new().role(Role::Link).label("the notes");
    let pos = window.harness.query_all(link()).last().unwrap().rect().center();
    for pressed in [true, false] {
        let (button, modifiers) = (PointerButton::Secondary, Modifiers::NONE);
        window.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
    }
    window.harness.step();
    window.click("Copy relative path");
    window.gone("Copy relative path");

    window.follow(&other.to_string());
    window.see("Where the bikes are counted");
}

#[test]
fn a_person_reads_what_an_answer_draws() {
    let Some(core) = Core::paced("drawn", 0) else { return };
    let lines = "1. Count the bikes | at the station\n* Write **eleven**";
    let said = format!("Here:\n\n```steps\n{lines}\n```\n\n```decisions\nAll of them | only the *red* ones\n```");
    let said = format!("{said}\n\nSo \\(a^2\\) holds, not \\(b^{{\\), and:\n$$\n\\frac{{a}}{{b}}\n$$");
    core.conversation("What it draws", &said);
    let mut window = core.window();
    window.click("What it draws");
    // Until it is whole, the choices are a block of the answer, with a "Code" of its own.
    window.see("1 choice you didn't ask for");
    // As it was written it has stars.
    window.see("Write eleven");
    window.click("Code");
    window.gone("Write eleven");
    window.click("Block");
    window.see("Write eleven");

    for formula in ["a^2", "\\frac{a}{b}"] {
        window.until(formula, |window| window.query_by_label(formula).is_some());
    }
    window.see("This formula could not be read: ");

    window.click("1 choice you didn't ask for");
    window.see("All of them");
    window.click("Take the other reading: only the red ones");
    window.until("the other reading in the box", |window| {
        let field = window.get_by_role(Role::MultilineTextInput);
        field.value().as_deref() == Some("Take the other reading: only the *red* ones")
    });
}

#[test]
fn a_person_keeps_a_plan() {
    let Some(core) = Core::paced("plan", 0) else { return };
    let plan = "# Plan\n\n- [x] Count the bikes\n- [ ] Write it down";
    // With something to do, it says nothing else than what it is told.
    core.conversation("What it means to do", &format!("/alive\n{plan}"));
    let mut window = core.window();
    window.click("What it means to do");
    window.see("1 of 2");
    for name in ["plan-plan.md", "plan-plan-2.md"] {
        window.click("Save to folder");
        window.see(&format!("Saved as {name}"));
        assert_eq!(fs::read_to_string(core.folder.join("site").join(name)).unwrap(), plan);
    }
}

#[test]
fn a_person_sees_what_opened_a_turn() {
    let Some(core) = Core::paced("opened", 0) else { return };
    let thread = core.conversation("What opened it", "/leave 100 Eleven bikes came back\nI will count them.");
    let mut window = core.window();
    window.click("What opened it");
    window.see("Background work finished");
    window.gone("Stop");

    let chosen = serde_json::from_value(serde_json::json!({ "threadId": thread, "effort": "high" })).unwrap();
    core.runtime.block_on(core.client.call::<threads::Update>(&chosen)).unwrap();
    window.see("Used from your next message");
    window.ask("And tomorrow?");
    window
        .until("a turn on the other effort", |window| window.query_all_by_label_contains("Used from").next().is_none());
    window.see("default → high");
}

/// Where files are saved, and where sounds go, is said by the environment of the whole process: a test runs again in one
/// of its own, with a home of its own and no speaker. What the system would open is only written down there, but on
/// Windows. Says whether this is the one.
pub fn apart(test: &str) -> bool {
    if env::var_os(HEARD).is_some() {
        return true;
    }
    let home = env::temp_dir().join(format!("boite-app-home-{}-{}", test.replace("::", "-"), std::process::id()));
    fs::create_dir(&home).unwrap();
    let opens = home.join(OPENS);
    fs::create_dir(&opens).unwrap();
    #[cfg(unix)]
    for name in ["open", "xdg-open"] {
        let script = opens.join(name);
        fs::write(&script, "#!/bin/sh\necho \"$1\" >> \"$HOME/opens/said\"\n").unwrap();
        fs::set_permissions(script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    let paths = env::var_os("PATH").unwrap_or_default();
    let paths = env::join_paths([opens].into_iter().chain(env::split_paths(&paths))).unwrap();
    let mut again = Command::new(env::current_exe().unwrap());
    again.args([test, "--exact", "--nocapture", "--include-ignored"]).env(HEARD, "none");
    let ended = again.env("HOME", &home).env("USERPROFILE", &home).env("PATH", paths).status().unwrap();
    fs::remove_dir_all(home).unwrap();
    assert!(ended.success(), "{ended}");
    false
}

/// A minute of nothing, in 8 bits at 8 kHz.
fn sound() -> Vec<u8> {
    let (rate, size) = (8_000_u32, 480_000_u32);
    let mut file = [&b"RIFF"[..], &(size + 36).to_le_bytes(), b"WAVEfmt ", &16_u32.to_le_bytes()].concat();
    file.extend([1_u16, 1].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([rate, rate].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([1_u16, 8].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([&b"data"[..], &size.to_le_bytes()].concat());
    file.extend(vec![128; size as usize]);
    file
}

#[test]
fn a_person_keeps_a_file_and_hears_a_sound() {
    if !apart("read::a_person_keeps_a_file_and_hears_a_sound") {
        return;
    }
    let Some(core) = Core::paced("keep", 0) else { return };
    let site = core.folder.join("site");
    fs::write(site.join("bell.wav"), sound()).unwrap();
    fs::write(site.join("bikes.csv"), "station,11\n").unwrap();
    core.conversation("What it made", "/run boite attach bell.wav\n/run boite attach bikes.csv\nHere they are.");
    let mut window = core.window();
    window.click("What it made");
    window.see("Open bikes.csv");
    // The end of the turn draws its files again, somewhere else.
    window.see("Worked for");
    window.hit("Download", |window| {
        let all = window.query_all(kittest::By::new().role(Role::Button).label("Download"));
        all.map(|button| button.rect()).max_by(|one, other| one.top().total_cmp(&other.top()))
    });
    window.see("Saved in Downloads");
    window.see("Show in folder");
    let saved = env::home_dir().unwrap().join("Downloads/bikes.csv");
    assert_eq!(fs::read_to_string(saved).unwrap(), "station,11\n");

    window.click("Play: bell.wav");
    let at = |window: &egui_kittest::Harness<app::App>| {
        let line = window.query_by_role_and_label(Role::Slider, "Position in bell.wav")?;
        line.accesskit_node().numeric_value()
    };
    window.until("the first second of it", |window| at(window).is_some_and(|second| second > 0.5));
    window.click("Pause: bell.wav");
    window.click("Play: bell.wav");
    window.hit("its middle", |window| {
        let line = window.query_by_role_and_label(Role::Slider, "Position in bell.wav")?;
        Some(line.rect())
    });
    window.until("its middle", |window| at(window).is_some_and(|second| (29.0..40.0).contains(&second)));

    // How loud it is stays for the next sound and the next day.
    let level = |window: &egui_kittest::Harness<app::App>| {
        window.query_by_role_and_label(Role::Slider, "Volume")?.accesskit_node().numeric_value()
    };
    assert_eq!(level(&window.harness), Some(100.0));
    window.hit("half as loud", |window| Some(window.query_by_role_and_label(Role::Slider, "Volume")?.rect()));
    window.until("half as loud", |window| level(window).is_some_and(|level| (45.0..55.0).contains(&level)));
    window.click("Mute");
    window.see("Unmute");
    assert_eq!(level(&window.harness), Some(0.0));
    window.until("it is kept", |_| level_kept(&core).1);
    let half = level_kept(&core).0;
    assert!((45..55).contains(&half), "{half}");
    drop(window);
    // It opens where the person was.
    let mut window = core.window();
    window.click("Unmute");
    window.see("Mute");
    assert_eq!(level(&window.harness), Some(half as f64));
    window.until("what was chosen last", |_| level_kept(&core) == (half, false));
}

/// How loud the window was left, and whether it was muted.
fn level_kept(core: &Core) -> (u64, bool) {
    let loud = &core.kept()["loud"];
    (loud["level"].as_u64().unwrap_or(100), loud["muted"].as_bool().unwrap_or_default())
}

#[test]
fn a_person_looks_at_a_picture_near() {
    if !apart("read::a_person_looks_at_a_picture_near") {
        return;
    }
    let Some(core) = Core::paced("near", 0) else { return };
    for (name, wide) in [("street.png", 200), ("bikes.png", 150)] {
        image::RgbImage::from_pixel(wide, 60, image::Rgb([40, 90, 160]))
            .save(core.folder.join("site").join(name))
            .unwrap();
    }
    core.conversation("What it saw", "/run boite attach street.png\n/run boite attach bikes.png\nHere they are.");
    let mut window = core.window();
    window.click("What it saw");
    window.until("the second picture", |window| {
        window.query_all(kittest::By::new().role(Role::Button).label("bikes.png")).next().is_some()
    });
    // The end of the turn draws them again, somewhere else.
    window.see("Worked for");
    window.hit("the first picture", |window| {
        let all = window.query_all(kittest::By::new().role(Role::Button).label("street.png"));
        all.map(|button| button.rect()).max_by(|one, other| one.area().total_cmp(&other.area()))
    });
    window.see("200 × 60");
    window.see("1 of 2");
    window.key(Modifiers::NONE, Key::ArrowRight);
    window.see("150 × 60");
    window.see("2 of 2");
    window.key(Modifiers::COMMAND, Key::S);
    window.see("Saved in Downloads");
    let saved = env::home_dir().unwrap().join("Downloads/bikes.png");
    assert_eq!(fs::read(saved).unwrap(), fs::read(core.folder.join("site/bikes.png")).unwrap());
    window.click("Zoom in");
    window.click("Fit image");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Zoom in");
}

#[test]
fn a_picture_that_an_answer_names_is_seen_there() {
    if !apart("read::a_picture_that_an_answer_names_is_seen_there") {
        return;
    }
    let Some(core) = Core::paced("named", 0) else { return };
    for (name, wide) in [("site/street.png", 200), ("a far one.png", 150)] {
        let picture = image::RgbImage::from_pixel(wide, 60, image::Rgb([40, 90, 160]));
        picture.save(core.folder.join(name)).unwrap();
    }
    let far = core.folder.join("a far one.png").to_string_lossy().replace('\\', "/");
    let answer = [
        "/run boite attach street.png",
        "/tool ok",
        "The first one:",
        "",
        "![Avant : l'accueil](street.png)",
        "",
        &format!("![Une autre]({far})"),
        "",
        "[![Une](street.png) ![Deux](gone.svg)](https://example.com)",
        "",
        "![Perdue](gone.png)",
        "",
        "And that is all.",
    ];
    core.conversation("What it named", &answer.join("\n"));
    let mut window = core.window();
    window.click("What it named");
    for picture in ["street.png", "a far one.png"] {
        window.until(picture, |window| window.query_all_by_role_and_label(Role::Button, picture).next().is_some());
    }
    // Until it is known whether a picture is there, a link stands for it. The one to what nobody read yet may stay.
    window.until("no link that stands for a picture", |window| {
        let mut links = window.query_all_by_role(Role::Link).map(|link| link.accesskit_node().label());
        links.all(|label| label.is_some_and(|label| label.ends_with("new messages")))
    });
    // Its card under the answer is there before the picture has its place in it.
    window.until("each where the answer names it", |window| {
        let tops = ["street.png", "a far one.png", "Open Perdue"]
            .map(|label| window.query_all_by_label(label).map(|one| one.rect().top()).fold(f32::MAX, f32::min));
        tops[0] < tops[1] && tops[1] <= tops[2] && tops[2] < f32::MAX
    });
}

/// All that an answer can draw, and words between.
const DRAWN: &str = "## The stations\n\nThe map reads **forty stations** and shows *thirty-eight*, see `src/app.ts` and \
\\(a_1^2 + \\frac{b}{c}\\) in all.\n\n```ts\nexport function open(all: Station[]) {\n  // Those with a rack.\n  return \
all.filter((one) => one.racks > 0);\n}\n```\n\n```mermaid\nflowchart LR\n  a[Map] --> b{Open?}\n  b -->|yes| c[Show]\n  \
b -->|no| d[Grey]\n```\n\n```mermaid\nsequenceDiagram\n  Map->>City: hours?\n  City-->>Map: nine to six\n```\n\n\
```steps\nCount the bikes | at the station\n* Write them down\n```\n\n```bars\nNorth | 24\nQuay | 31\n```\n\n```stats\n\
Stations | 40\nRacks | 812\n```\n\n$$\n\\sum_{i=1}^{n} \\sqrt{x_i} = \\left(\\frac{a}{b}\\right)\n$$\n\n| Station | Racks \
|\n| --- | ---: |\n| North | 24 |\n| Quay | 31 |\n\nThe hours come from the city, and not from us.\n\n";

/// What of this program is in memory, in MB.
fn held() -> usize {
    let read = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = read.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    line.and_then(|line| line.trim().split(' ').next()?.parse::<usize>().ok()).unwrap_or_default() / 1024
}

/// Waits until the window wants a frame now, and not only in a while. Returns whether it did in this time.
fn wanted(window: &Window, most: Duration) -> bool {
    let end = Instant::now() + most;
    let mut due = end + Duration::from_millis(1);
    loop {
        let left = due.min(end).saturating_duration_since(Instant::now());
        match window.woken.recv_timeout(left) {
            Ok(wish) => due = due.min(Instant::now().checked_add(wish).unwrap_or(due)),
            Err(_) => return due <= end,
        }
        if due <= Instant::now() {
            window.woken.try_iter().for_each(drop);
            return true;
        }
    }
}

/// A long answer that streams with all that can be drawn, then the same left alone for 20 s.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_a_drawn_answer() {
    let Some(core) = Core::paced("speed-drawn", 0) else { return };
    let rests = core.conversation("At rest", "Nothing");
    core.rests(rests);
    let mut window = core.window();
    window.click("At rest");
    window.see("Nothing");
    println!("before: {} MB", held());
    let comes = core.conversation("It comes", &format!("/slow 8\n{}", DRAWN.repeat(10)));
    window.click("It comes");
    let (start, mut taken) = (Instant::now(), Vec::new());
    let mut looked = Instant::now();
    let mut runs = true;
    while runs && start.elapsed() < Duration::from_secs(50) {
        if wanted(&window, Duration::from_millis(100)) {
            frame(&mut window, &mut taken);
        }
        if looked.elapsed() > Duration::from_secs(1) {
            looked = Instant::now();
            let idle = threads::ThreadStatus::Idle;
            runs = core.threads().iter().any(|thread| thread.id == comes && thread.status != idle);
        }
    }
    told("an answer with all of it", taken);
    println!("after: {} MB", held());
    core.rests(comes);
    window.wait();
    let (start, mut frames) = (Instant::now(), 0);
    while let Some(left) = Duration::from_secs(20).checked_sub(start.elapsed()) {
        if wanted(&window, left) {
            window.harness.step();
            frames += 1;
        }
    }
    println!("left alone for 20 s: {frames} frames");
}
