//! How a person finds their way in the list: what is dragged, folded, put off and archived in it, and how long a frame
//! of a long one takes.

use super::{
    Core, Window,
    speed::{frame, told},
};
use api::{Empty, Time, accounts, mochis, projects, threads, turns};
use app::App;
use egui::{Event, Key, Modifiers, MouseWheelUnit, TouchPhase, accesskit::Role, pos2, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant},
};

impl Core {
    /// A project of its own, with as many conversations in which nothing was said.
    pub(super) fn quiet(&self, name: &str, count: usize) {
        let path = self.folder.join("projects").join(name);
        fs::create_dir_all(&path).unwrap();
        self.runtime.block_on(async {
            let params = projects::AddParams { path: path.display().to_string(), name: Some(name.into()) };
            let project = self.client.call::<projects::Add>(&params).await.unwrap().id;
            let accounts = self.client.call::<accounts::List>(&Empty {}).await.unwrap();
            let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap().id;
            for nth in 0..count {
                let params = json!({
                    "projectId": project, "providerId": "echo", "accountId": account, "title": format!("{name} {nth}"),
                });
                let params: threads::CreateParams = serde_json::from_value(params).unwrap();
                self.client.call::<threads::Create>(&params).await.unwrap();
            }
        });
    }
}

impl Window<'_> {
    /// Opens the search, and writes in it.
    pub(super) fn seek(&mut self, text: &str) {
        self.key(Modifiers::COMMAND, Key::K);
        self.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
        self.harness.run_steps(2);
        self.harness.get_by_role(Role::TextInput).type_text(text);
        self.harness.step();
    }

    /// Chooses a line of a menu that is on or off.
    pub(super) fn tick(&mut self, name: &str) {
        self.hit(name, |window| window.query_by_role_and_label(Role::CheckBox, name).map(|line| line.rect()));
    }

    /// Opens the menu of the button that begins with this, from the keyboard.
    #[track_caller]
    pub(super) fn menu(&mut self, name: &str) {
        self.see(name);
        self.harness.query_all_by_label_contains(name).next().unwrap().focus();
        self.harness.step();
        self.key(Modifiers::SHIFT, Key::F10);
        self.harness.step();
    }

    /// Writes something else in it.
    fn again(&mut self, text: &str) {
        self.key(Modifiers::COMMAND, Key::A);
        self.harness.get_by_role(Role::TextInput).type_text(text);
        self.harness.step();
    }
}

/// A hundred projects and three thousand conversations, scrolled and searched.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_list() {
    let Some(core) = Core::paced("speed-list", 0) else { return };
    (0..100).for_each(|nth| core.quiet(&format!("Project {nth}"), 30));
    let mut window = core.window();
    window.see("Project 99");
    window.wait();
    window.harness.event(Event::PointerMoved(pos2(150.0, 400.0)));
    let mut taken = Vec::new();
    for nth in 0..600 {
        let by = if nth % 300 < 150 { -60.0 } else { 60.0 };
        window.harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, by),
            phase: TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        frame(&mut window, &mut taken);
    }
    told("scrolling the list", taken);

    window.key(Modifiers::COMMAND, Key::K);
    window.harness.run_steps(3);
    let mut taken = Vec::new();
    for letter in "project 1".chars().cycle().take(90) {
        let long = window.harness.get_by_role(Role::TextInput).value().unwrap_or_default().len();
        if long == 9 {
            (0..9).for_each(|_| window.harness.key_press(Key::Backspace));
            frame(&mut window, &mut taken);
        }
        window.harness.get_by_role(Role::TextInput).type_text(&letter.to_string());
        (0..3).for_each(|_| frame(&mut window, &mut taken));
    }
    told("searching it", taken);

    window.key(Modifiers::NONE, Key::Escape);
    window.wait();
    // A frame that is asked for later comes later.
    let (mut frames, end) = (0, Instant::now() + Duration::from_secs(20));
    let mut next = end;
    while Instant::now() < end {
        match window.woken.recv_timeout(next.min(end).saturating_duration_since(Instant::now())) {
            Ok(delay) => next = next.min(Instant::now().checked_add(delay).unwrap_or(end)),
            Err(_) if next < end => {
                next = end;
                window.harness.step();
                frames += 1;
            }
            Err(_) => break,
        }
    }
    println!("left alone for 20 s: {frames} frames");
}

/// What the lines of the search say under their title.
fn about(window: &Harness<App>, title: &str, said: &str) -> bool {
    let mut lines = window.query_all_by_role_and_label(Role::Button, title);
    lines.any(|line| line.accesskit_node().description().is_some_and(|about| about == said))
}

#[test]
fn the_search_finds_a_file_a_colour_and_a_conversation_by_its_model() {
    let Some(core) = Core::paced("search-all", 0) else { return };
    core.rests(core.conversation("Répare la clôture", "Hello"));
    fs::create_dir_all(core.folder.join("site/garden")).unwrap();
    fs::write(core.folder.join("site/garden/tomatoes.md"), "Water them at night.\n").unwrap();
    let mut window = core.window();
    window.click("Répare la clôture");
    window.see("Hello");
    // Without its accents, and with why it answers when its title does not say it.
    window.seek("cloture repare");
    window.until("it", |window| window.query_all_by_role_and_label(Role::Button, "Répare la clôture").count() == 3);
    window.again("echo");
    window.until("why", |window| about(window, "Répare la clôture", "Model: Echo"));
    // A machine, a command that no key runs, and colours to wear.
    window.again("task manager");
    window.see("Task manager");
    window.again("nord");
    window.click("Nord");
    window.until("the colours", |window| window.query_by_role(Role::TextInput).is_none());
    window.seek("tomat");
    window.see("tomatoes.md");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Water them at night.");
}

#[test]
fn the_search_stays_in_one_project_until_the_person_leaves_it() {
    let Some(core) = Core::paced("search-within", 0) else { return };
    core.quiet("Garden", 2);
    core.quiet("Kitchen", 2);
    let mut window = core.window();
    window.see("Kitchen 1");
    window.seek("garden");
    let shown = |name: &'static str| {
        move |window: &Harness<App>| window.query_all_by_role_and_label(Role::Button, name).count()
    };
    // In the list, then in the search.
    let line = |window: &Harness<App>| {
        let mut lines = window.query_all_by_role_and_label(Role::Button, "Garden").skip(1);
        lines.next().map(|line| line.rect())
    };
    window.hit("the project", line);
    window.see("Back to results");
    window.until("its own", |window| (shown("Garden 0")(window), shown("Kitchen 0")(window)) == (2, 1));
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Back to results");
    let written = window.harness.get_by_role(Role::TextInput).value();
    assert_eq!(written.as_deref(), Some("garden"), "what was written before is there again");
}

#[test]
fn what_was_put_away_comes_back_from_the_end_of_the_list() {
    let Some(core) = Core::paced("put-away", 0) else { return };
    core.quiet("Attic", 1);
    core.quiet("Garden", 3);
    let id = |title: &str| core.threads().iter().find(|thread| thread.title == title).unwrap().id;
    let later = Time(Time::now().0 + 7_200_000);
    core.call::<threads::Snooze>(json!({ "threadId": id("Garden 0"), "until": later }));
    core.call::<threads::Archive>(json!({ "threadId": id("Garden 1"), "archived": true }));
    let attic = core.call::<projects::List>(json!({})).iter().find(|project| project.name == "Attic").unwrap().id;
    core.call::<projects::Archive>(json!({ "projectId": attic, "archived": true }));

    let mut window = core.window();
    window.see("Garden 2");
    assert!(window.harness.query_by_label("Garden 0").is_none(), "it is put off");
    window.click("Hidden until later · 1");
    window.see("Garden 0");
    window.click("Archived projects · 1");
    window.click("Restore Attic");
    window.gone("Archived projects · 1");
    window.see("Attic 0");
    // Without its projects, the list names the days, and has the archived ones of all of them at its end.
    window.click("Display options");
    window.tick("Recent");
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Garden 2");
    window.click("Archived · 1");
    window.see("Garden 1");
}

#[test]
fn the_cards_of_the_mochis_say_who_waits_and_have_a_menu() {
    let Some(core) = Core::paced("faces", 0) else { return };
    for (name, prompt) in [("Fern", "/ask Which pot?"), ("Moss", "Good morning")] {
        let mochi = core.mochi(name, None);
        let thread = core.call::<mochis::Open>(json!({ "agentId": mochi })).thread_id;
        // Its first words are its own.
        core.rests(thread);
        core.call::<turns::Start>(json!({ "threadId": thread, "prompt": prompt }));
    }
    let mut window = core.window();
    // Their first words were not read either.
    window.see("2 mochis have replies to read");
    window.click("1 mochi needs you");
    window.press("Fern");
    window.see("Which pot?");
    window.menu("Moss");
    window.click("Pin");
    let pinned = |known: &mochis::Snapshot| known.profiles.iter().any(|profile| profile.own.pinned == Some(true));
    while !pinned(&core.call::<mochis::Get>(json!({}))) {
        window.wait();
    }
    window.menu("Moss");
    window.see("Unpin");
    window.key(Modifiers::NONE, Key::Escape);
    // Their name folds them, and still says who waits.
    window.click("Mochis");
    window.until("the end of the cards", |window| window.query_all_by_label_contains("Moss").next().is_none());
    window.see("1 mochi needs you");
}

#[test]
fn a_notch_of_the_wheel_moves_the_list_as_far_as_a_browser_does() {
    let Some(core) = Core::paced("list-notch", 0) else { return };
    (0..60).for_each(|nth| core.quiet(&format!("Project {nth}"), 1));
    let mut window = core.window();
    window.see("Project 59");
    window.harness.event(Event::PointerMoved(pos2(150.0, 400.0)));
    window.wait();
    let place = |window: &Window, nth: usize| window.height_of(&format!("Project {nth}"));
    let seen = |at: &f32| (450.0..600.0).contains(at);
    let nth = (0..60).find(|nth| place(&window, *nth).as_ref().is_some_and(seen)).expect("a row in the middle");
    let before = place(&window, nth).unwrap();
    window.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, -1.0),
        phase: TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    // A second at the pace of the tests, far more than it takes.
    window.harness.run_steps(60);
    let whole = before - place(&window, nth).unwrap();
    let page = window.harness.ctx.content_rect().height() - 44.0;
    let web = match std::env::consts::OS {
        "windows" => 100.0,
        "macos" => 40.0,
        _ => page.powf(2.0 / 3.0),
    };
    assert!((whole - web).abs() < 1.5, "it went {whole}, and a browser {web}");
}
