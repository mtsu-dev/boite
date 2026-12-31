//! What waits for a person, and what they are told of it.

use super::{Core, STUCK, Window};
use api::{questions, threads, trash};
use app::{
    App,
    notices::{Errand, Heard, Hears, Notice},
};
use egui::{Event, Key, Modifiers, ViewportCommand, ViewportId, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;
use std::{
    cell::RefCell,
    fmt::Write,
    fs,
    rc::Rc,
    sync::atomic::Ordering::Relaxed,
    thread,
    time::{Duration, Instant},
};

#[path = "late.rs"]
mod late;

const KEY: &str = "a value that nobody may see";

impl Window<'_> {
    /// Puts the pointer on the row of a conversation, and stays there though it moves in the list as the news come.
    fn points_at(&mut self, title: &str) {
        let start = Instant::now();
        loop {
            self.hover(title);
            let row = self.harness.query_by_role_and_label(Role::Button, title).map(|row| row.rect());
            let at = self.harness.ctx.input(|input| input.pointer.latest_pos());
            let is_on = row.zip(at).is_some_and(|(row, at)| row.contains(at));
            if is_on && self.harness.query_by_label("Conversation actions").is_some() {
                return;
            }
            assert!(start.elapsed() < STUCK, "{title} never has its buttons");
        }
    }
}

fn written(window: &Harness<App>) -> Option<String> {
    window.query_by_role(Role::MultilineTextInput)?.value()
}

#[test]
fn a_person_lends_a_key_that_shows_nowhere() {
    let Some(core) = Core::paced("secret", 0) else { return };
    let mut window = core.window();
    core.conversation("Needs a key", "/run boite secret ask API_KEY --why to_call_the_weather\nThank you");
    window.click("Needs a key");
    window.see("to_call_the_weather");
    window.see("Send for 1 hour");
    window.until("the field", |window| window.query_by_role(Role::PasswordInput).is_some());
    window.click("Toggle the sidebar");
    window.fits(&["Send for 1 hour", "Conversation", "Decline"]);
    window.click("Toggle the sidebar");
    window.harness.get_by_role(Role::PasswordInput).focus();
    window.harness.step();
    window.harness.event(Event::Paste(KEY.into()));
    window.harness.step();
    window.harness.step();
    let drawn = format!("{:#?}", window.harness.root());
    assert!(!drawn.contains(KEY), "it is a row of dots");
    // Leaving the field sends nothing: only Enter there does, or the button.
    window.key(Modifiers::NONE, Key::Tab);
    window.wait();
    assert!(window.harness.query_by_label_contains("API_KEY kept until").is_none());
    window.harness.get_by_role(Role::PasswordInput).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    // The rest of what a slow keyboard types lands nowhere.
    window.harness.event(Event::Text(KEY.into()));
    window.harness.step();
    window.see("API_KEY kept until");
    window.gone("Send for 1 hour");
    assert_eq!(written(&window.harness).unwrap_or_default(), "");
    window.click("Erase API_KEY now");
    window.see("API_KEY erased");

    core.conversation("Another key", "/run boite secret ask OTHER --why to_look\nToo bad");
    window.click("Another key");
    window.click("Decline");
    window.see("OTHER declined");
    let drawn = format!("{:#?}", window.harness.root());
    assert!(!drawn.contains(KEY));
}

#[test]
fn a_pasted_key_goes_to_the_agent_by_a_reference() {
    let Some(core) = Core::paced("pasted", 0) else { return };
    let mut window = core.window();
    core.conversation("Pastes a key", "Hello");
    window.click("Pastes a key");
    window.see("Hello");
    let key = format!("sk-{}", "sample".repeat(6));
    let paste = |window: &mut Window| {
        window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
        window.harness.get_by_role(Role::MultilineTextInput).focus();
        window.harness.step();
        window.harness.event(Event::Paste(format!("Use {key} there")));
        window.harness.step();
        window.see("API key detected");
        assert_eq!(written(&window.harness).unwrap_or_default(), "", "nothing is pasted before the answer");
        assert!(!format!("{:#?}", window.harness.root()).contains(&key), "it is masked");
    };
    paste(&mut window);
    window.fits(&["Once", "This turn", "1 hour", "Conversation", "Close"]);
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("API key detected");
    assert_eq!(written(&window.harness).unwrap_or_default(), "");

    paste(&mut window);
    window.click("Show key 1");
    window.see("Hide key 1");
    // The keyboard is on what protects it.
    window.click("Protect the key");
    window.gone("API key detected");
    let text = written(&window.harness).unwrap_or_default();
    assert!(text.starts_with("Use secret:sec_paste_") && text.ends_with(" there"), "{text}");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Use secret:sec_paste_");
}

/// What the window had shown on the system, which shows nothing here, and the way to press on one.
#[derive(Clone, Default)]
pub(super) struct Desk(Rc<RefCell<(Vec<Errand>, Option<Hears>)>>);

impl Desk {
    pub(super) fn put(&self, app: App) -> App {
        let desk = self.clone();
        app.telling(Box::new(move |errand, hears| {
            let mut kept = desk.0.borrow_mut();
            kept.0.push(errand);
            kept.1 = Some(hears.clone());
        }))
    }

    pub(super) fn shown(&self) -> Vec<Notice> {
        let shown = |errand: &Errand| if let Errand::Show(notice) = errand { Some(notice.clone()) } else { None };
        self.0.borrow().0.iter().filter_map(shown).collect()
    }

    /// Each notice so far, as a person reads it.
    pub(super) fn told(&self) -> Vec<String> {
        self.shown().iter().map(|notice| format!("{}: {}", notice.title, notice.body)).collect()
    }

    /// The last count of those that wait.
    pub(super) fn counts(&self) -> Option<usize> {
        let count = |errand: &Errand| if let Errand::Count(count) = errand { Some(*count) } else { None };
        self.0.borrow().0.iter().rev().find_map(count)
    }

    pub(super) fn hears(&self, heard: Heard) {
        let hears = self.0.borrow().1.clone();
        hears.expect("a desk that was used")(heard);
    }
}

#[test]
fn a_person_is_told_of_what_happens_elsewhere() {
    let Some(core) = Core::paced("notices", 0) else { return };
    let before = core.conversation("Before the window", "/ask Is it old?");
    let start = Instant::now();
    while core.does::<questions::List>(json!({})).iter().all(|asked| asked.thread_id != before) {
        assert!(start.elapsed() < STUCK, "nothing is asked");
        thread::sleep(Duration::from_millis(2));
    }
    let front = core.conversation("In front", "Hello");
    core.rests(front);
    let desk = Desk::default();
    let mut window = core.window_of(|app| desk.put(app));
    window.click("In front");
    window.see("Hello");
    window.see("Before the window");
    window.until("the count of those that wait", |_| desk.0.borrow().0.contains(&Errand::Count(1)));

    core.conversation("Elsewhere", "/say **Bread** is `ready`");
    window.until("the end of a turn", |_| !desk.told().is_empty());
    assert_eq!(desk.told(), ["Elsewhere: Bread is ready"], "nothing of what was there before");
    // What is said in the conversation in front is on the screen already.
    window.ask("Good morning");
    core.conversation("A question", "/ask Which one?");
    window.until("a question", |_| desk.told().len() > 1);
    assert_eq!(desk.told()[1..], ["A question: Which one?"]);
    // But not once the window lost the keyboard.
    window.harness.input_mut().focused = false;
    window.harness.step();
    // This agent repeats all it is told, and how to answer comes first.
    window.write("/say Good evening");
    window.until("the end of the turn in front", |_| desk.told().len() > 2);
    assert_eq!(desk.told()[2..], ["In front: Good evening"]);
    window.harness.input_mut().focused = true;

    // An open conversation is no proof that its person saw what it asks.
    window.write("/allow rm -rf target");
    window.until("a permission", |_| desk.told().len() > 3);
    assert_eq!(desk.told()[3..], ["In front: Shell: rm -rf target"]);
    window.click("Allow once");
    window.until("the notice goes", |_| desk.0.borrow().0.iter().any(|errand| matches!(errand, Errand::Close(_))));

    let asked = desk.0.borrow().0.iter().find_map(|errand| match errand {
        Errand::Show(notice) if notice.title == "A question" => Some(notice.to),
        _ => None,
    });
    desk.hears(Heard::Pressed(asked.expect("the question")));
    window.click("Skip question");
    window.gone("Skip question");
}

/// A phone takes away the notifications of what waits no more, by what its machine says of all of it.
#[test]
fn what_was_asked_while_the_line_was_cut_still_waits() {
    let Some(core) = Core::paced("notices-cut", 0) else { return };
    let door = core.guarded();
    let desk = Desk::default();
    let mut window = core.window_of(|app| desk.put(app));
    let waits = |from: usize| -> Vec<Vec<String>> {
        let all = |errand: &Errand| if let Errand::Waits { all, .. } = errand { Some(all.clone()) } else { None };
        desk.0.borrow().0.iter().skip(from).filter_map(all).collect()
    };
    window.until("all that waits", |_| !waits(0).is_empty());
    door.is_deaf.store(true, Relaxed);
    core.conversation("A question", "/ask Which one?");
    let start = Instant::now();
    while core.does::<questions::List>(json!({})).is_empty() {
        assert!(start.elapsed() < STUCK, "nothing is asked");
        thread::sleep(Duration::from_millis(2));
    }
    let from = desk.0.borrow().0.len();
    door.is_deaf.store(false, Relaxed);
    door.cuts();
    window.until("what waits by now", |_| !waits(from).is_empty());
    let asked = format!("request-{}", core.does::<questions::List>(json!({}))[0].id);
    assert!(waits(from).iter().all(|all| *all == [asked.clone()]), "{:?}", waits(from));
}

#[test]
fn a_press_waits_until_what_it_leads_to_is_known() {
    let Some(core) = Core::paced("early-press", 0) else { return };
    core.rests(core.conversation("In front", "Hello"));
    let desk = Desk::default();
    let mut window = core.window_of(|app| desk.put(app));
    window.click("In front");
    window.see("Hello");
    let id = core.conversation("Elsewhere", "/say Bread is ready");
    window.until("the end of a turn", |_| !desk.told().is_empty());
    core.rests(id);
    core.call::<threads::Remove>(json!({ "threadId": id }));
    window.gone("Elsewhere");
    // A phone hears the press before what its core said while it slept.
    desk.hears(Heard::Pressed(desk.shown()[0].to));
    window.until("the window shows, had it hidden", |window| {
        window.output().viewport_output[&ViewportId::ROOT].commands.contains(&ViewportCommand::Visible(true))
    });
    window.see("Hello");
    core.call::<trash::Restore>(json!({ "threadId": id }));
    window.see("Bread is ready");
}

#[test]
fn a_person_chooses_what_they_are_told_of() {
    let Some(core) = Core::paced("kinds", 0) else { return };
    let desk = Desk::default();
    let mut window = core.window_of(|app| desk.put(app));
    core.rests(core.conversation("First", "Hello"));
    window.see("First");
    window.page("General");
    window.flip("Finished");
    core.rests(core.conversation("Not told", "Hello"));
    core.conversation("Told", "/ask Which one?");
    window.until("the question", |_| desk.told().iter().any(|told| told.starts_with("Told")));
    assert!(!desk.told().iter().any(|told| told.starts_with("Not told")));

    // Nothing can show them: the switch says so, and takes its kinds with it.
    desk.hears(Heard::Unable);
    window.see("This computer cannot show notifications");
    window.until("the kinds go", |window| window.query_by_role_and_label(Role::Switch, "Finished").is_none());
    window.flip("Notify me when a conversation finishes or asks something");
    window.until("the kinds are back", |window| window.query_by_role_and_label(Role::Switch, "Finished").is_some());
    window.until("it is tried", |_| desk.0.borrow().0.contains(&Errand::Try));
}

#[test]
fn a_person_sees_what_an_agent_brings() {
    let Some(core) = Core::paced("brings", 0) else { return };
    fs::create_dir_all(core.folder.join("site/notes/old")).unwrap();
    let long = (1..=400).fold(String::new(), |mut text, line| {
        writeln!(text, "Line {line}").unwrap();
        text
    });
    fs::write(core.folder.join("site/notes/long.txt"), long).unwrap();
    fs::write(core.folder.join("site/notes/old/first.txt"), "The first one").unwrap();
    let id = core.conversation("Shows things", "Hello");
    core.rests(id);
    let mut window = core.window();
    window.click("Shows things");
    window.see("Hello");
    window.write("/run boite show notes/long.txt:300");
    window.until("line 300", |window| {
        let text = window.query_by_label("File contents");
        text.is_some_and(|text| text.rect().top() < -3000.0)
    });
    // The folder that is named is open, with what is in it.
    core.says(id, "/run boite open files notes/old");
    window.see("first.txt");
}

#[test]
fn a_person_takes_back_what_they_did() {
    let Some(core) = Core::paced("undone", 0) else { return };
    let [first, second] = ["First", "Second"].map(|title| {
        let thread = core.conversation(title, "Hello");
        core.rests(thread);
        thread
    });
    let away = |id| {
        let all = core.does::<threads::List>(json!({ "includeArchived": true })).read().unwrap();
        all.iter().any(|thread| thread.id == id && thread.archived)
    };
    let mut window = core.window();
    window.hover("First");
    window.click("Mark done");
    window.see("Marked \"First\" done. Deleted on ");
    // The box has the keyboard, and nothing was written there since.
    assert!(away(first));
    window.key(Modifiers::COMMAND, Key::Z);
    window.gone("Undo");
    window.until("it is back", |_| !away(first));

    // Two in a row are one way back.
    for title in ["First", "Second"] {
        window.points_at(title);
        window.click("Conversation actions");
        window.press("Archive");
        window.see(&format!("Archived {}", if title == "First" { "\"First\"" } else { "2 conversations" }));
    }
    assert!(away(first) && away(second));
    window.click("Undo");
    window.until("both are back", |_| !away(first) && !away(second));

    // What was deleted comes back on screen.
    window.hover("Second");
    window.click("Conversation actions");
    window.press("Delete");
    window.press("Delete \"Second\"");
    window.see("Deleted \"Second\". Restore it from");
    window.click("Undo");
    window.see("Hello");
    // It lets go of it by itself.
    window.hover("First");
    window.click("Mark done");
    window.see("Marked \"First\" done");
    window.gone("Undo");
    assert!(away(first));
}

#[test]
fn a_person_reads_all_of_what_went_wrong() {
    let Some(core) = Core::paced("wrong", 0) else { return };
    core.rests(core.conversation("In front", "Hello"));
    let desk = Desk::default();
    let mut window = core.window_of(|app| desk.put(app));
    window.click("In front");
    window.see("Hello");
    core.conversation("Breaks", "/fail The oven is cold");
    // A failure waits until it is read, wherever that is counted.
    window.see("Activity, 1 needs you");
    window.until("the same on the window", |_| desk.counts() == Some(1));
    // The card says where, and goes there: the conversation says why.
    window.see("Failed");
    window.click("Open conversation");
    window.gone("Open conversation");
    window.see("The oven is cold");
    window.gone("Activity, 1 needs you");
    window.until("the same on the window", |_| desk.counts() == Some(0));
}
