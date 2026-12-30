//! What stays in sight of a turn, and what is behind its line.

use super::{Core, STUCK, Window};
use api::{MochiId, ThreadId, mochis::Open, questions, routines, threads::ThreadStatus, turns::CancelRetry};
use app::App;
use egui::{Event, Key, Modifiers, Rect, accesskit::Role, pos2};
use egui_kittest::{
    Harness, Node,
    kittest::{By, NodeT, Queryable},
};
use serde_json::json;
use std::time::{Duration, Instant};

/// It says what it does before each command, then what came of them.
const FIXES: &str = "First I read.\n/tool read\nNow I write.\n/tool write\nIt is fixed.";
/// It asks, and has work left until something is said to it.
const ASKS: &str = "First I look.\n/tool look\n/tool count\nThen I ask.\n/wonder Which shelf?\n/hear\nDone.";
const LINE: &str = "Worked for";
/// What it chose is among its steps.
const CHOOSES: &str = "First I look.\n```decisions\nAll of them | only the red ones\n```\n/tool look\nIt is done.";

/// How many texts say this: a prompt has every word of the answer, since this agent repeats it.
fn said(window: &Harness<App>, text: &str) -> usize {
    window.query_all(By::new().role(Role::Label).label_contains(text)).count()
}

/// Whether the agent says this in sight, and not only the prompt that has it do so.
fn is_said(window: &Harness<App>, text: &str) -> bool {
    let all = window.query_all(By::new().role(Role::Label).label_contains(text));
    all.filter_map(|node| node.accesskit_node().label())
        .any(|label| label.starts_with(text) && !label.contains("/tool"))
}

/// The buttons whose name begins so: another one says how long the turn worked too, among other things.
fn buttons<'a>(window: &'a Harness<App>, text: &'a str) -> impl Iterator<Item = Rect> + 'a {
    let all = window.query_all(By::new().role(Role::Button).label_contains(text));
    let named = move |node: &Node| node.accesskit_node().label().is_some_and(|label| label.starts_with(text));
    all.filter(named).map(|button| button.rect())
}

fn is_button(window: &Harness<App>, text: &str) -> bool {
    buttons(window, text).next().is_some()
}

impl Window<'_> {
    /// Opens the steps of the last turn, or closes them.
    pub(super) fn steps(&mut self) {
        self.hit(LINE, |window| buttons(window, LINE).last());
    }

    /// Goes on to the end of the conversation until this shows: where it opens depends on what was read by then, and what
    /// is under the edge is not laid out.
    #[track_caller]
    fn down_to(&mut self, what: &str) {
        let start = Instant::now();
        while self.harness.query_all_by_label_contains(what).next().is_none() {
            assert!(start.elapsed() < STUCK, "never seen: {what}, in {:#?}", self.harness.root());
            self.turns_at(pos2(700.0, 300.0), -3000.0);
            let _ = self.woken.recv_timeout(Duration::from_millis(50));
        }
    }
}

impl Core {
    fn works(&self, thread: ThreadId) -> bool {
        self.threads().iter().any(|one| one.id == thread && one.status == ThreadStatus::Running)
    }

    /// Wakes a mochi with this, as its routine does at its hour, and waits until it is over.
    fn wakes(&self, mochi: MochiId, thread: ThreadId, prompt: &str) {
        self.rests(thread);
        self.runs(mochi, prompt);
        self.rests(thread);
    }

    /// The same for one that fails. It would try again in a minute, which a person has it leave: it stays in error.
    fn fails(&self, mochi: MochiId, thread: ThreadId, prompt: &str) {
        self.runs(mochi, prompt);
        let start = Instant::now();
        while !self.threads().iter().any(|one| one.id == thread && one.retry.is_some()) {
            assert!(start.elapsed() < STUCK, "it never plans to try again after {prompt}");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.call::<CancelRetry>(json!({ "threadId": thread }));
    }

    fn runs(&self, mochi: MochiId, prompt: &str) {
        let value = json!({ "agentId": mochi, "name": "Watch", "prompt": prompt, "enabled": true,
            "schedule": { "kind": "daily", "time": "08:15", "timezone": "UTC" } });
        let routine = self.call::<routines::Save>(json!({ "value": value })).id;
        self.call::<routines::Run>(json!({ "routineId": routine, "requestId": routine.to_string() }));
    }
}

#[test]
fn the_steps_of_a_turn_are_behind_its_line() {
    let Some(core) = Core::paced("turns", 0) else { return };
    core.rests(core.conversation("Fixes", FIXES));
    core.rests(core.conversation("Elsewhere", "Hello"));
    let mut window = core.window();
    window.click("Fixes");
    let closed = |window: &Harness<App>| said(window, "It is fixed.") == 2 && said(window, "First I read.") == 1;
    let open = |window: &Harness<App>| said(window, "First I read.") == 2 && said(window, "Now I write.") == 2;
    window.until("the answer alone", closed);
    assert!(!is_button(&window.harness, "Ran 1 command"));
    window.steps();
    window.until("the steps", open);
    assert!(is_button(&window.harness, "Ran 1 command"));
    // What a person opened stays open where they come back to.
    window.click("Elsewhere");
    window.until("the other one", |window| said(window, "Hello") == 2);
    window.click("Fixes");
    window.until("the steps", open);
    window.steps();
    window.until("the answer alone", closed);
}

#[test]
fn what_is_looked_for_opens_the_steps_that_have_it() {
    let Some(core) = Core::paced("turns-found", 0) else { return };
    core.rests(core.conversation("Fixes", FIXES));
    let mut window = core.window();
    window.click("Fixes");
    window.until("the answer", |window| said(window, "It is fixed.") == 2);
    window.key(Modifiers::COMMAND, Key::F);
    window.see("Find in conversation");
    window.harness.event(Event::Text("I read".into()));
    window.harness.step();
    window.see("2 of 2");
    window.until("the step", |window| said(window, "First I read.") == 2);
    // They were opened for that alone.
    window.key(Modifiers::NONE, Key::Escape);
    window.until("the answer alone", |window| said(window, "First I read.") == 1);
}

#[test]
fn a_question_that_holds_nobody_waits_while_the_turn_goes_on() {
    let Some(core) = Core::paced("turns-asks", 0) else { return };
    let thread = core.conversation("Asks", ASKS);
    let mut window = core.window();
    window.click("Asks");
    window.see("Which shelf?");
    window.see("Skip question");
    // Its line counts on: nobody waits. What it said shows, and what it did by its count until that line is pressed.
    window.until("the time of the turn", |window| is_button(window, "Working for"));
    window.until("what it did", |window| is_said(window, "First I look.") && is_button(window, "Ran 2 commands"));
    assert!(core.works(thread));
    window.hit("its line", |window| buttons(window, "Working for").last());
    window.until("its steps", |window| is_button(window, "echo look") && is_button(window, "echo count"));
    assert!(!is_button(&window.harness, "Ran 2 commands"));
    window.write("The left one");
    window.until("the answer", |_| core.call::<questions::List>(json!({})).is_empty());
    window.gone("Skip question");
    // It goes to the turn that asked, which ends with it.
    window.until("its end", |_| !core.works(thread));
}

#[test]
fn a_turn_can_be_stopped_while_its_question_has_the_box() {
    let Some(core) = Core::paced("turns-stop", 0) else { return };
    let thread = core.conversation("Asks", ASKS);
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    window.click("Stop agent");
    window.until("its end", |_| !core.works(thread));
    window.gone("Stop agent");
}

#[test]
fn a_turn_can_be_stopped_while_something_is_written() {
    let Some(core) = Core::paced("turns-writes", 0) else { return };
    let thread = core.conversation("Counts", "It counts.\n/hear\nDone.");
    let mut window = core.window();
    window.click("Counts");
    // The button of the box stops it, until it has something to send.
    window.see("Stop");
    assert!(!is_button(&window.harness, "Stop agent"));
    window.harness.get_by_role(Role::MultilineTextInput).type_text("And the red ones?");
    window.harness.step();
    window.click("Stop agent");
    window.until("its end", |_| !core.works(thread));
    window.gone("Stop agent");
    let field = window.harness.get_by_role(Role::MultilineTextInput).value();
    assert_eq!(field.as_deref(), Some("And the red ones?"));
}

#[test]
fn the_time_a_turn_stood_on_the_person_is_said_while_it_goes_on() {
    let Some(core) = Core::paced("turns-waited", 0) else { return };
    let thread = core.conversation("Asks", "/ask Which shelf?\n/hear\nDone.");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    // Less than a second is not worth a word.
    window.wait();
    window.write("The left one");
    window.until("how long it stood", |window| said(window, "waited ") == 1);
    assert!(core.works(thread));
}

#[test]
fn a_request_worked_on_over_two_turns_has_one_time() {
    let Some(core) = Core::paced("turns-total", 0) else { return };
    core.conversation("Lights", "/leave 1200 The lights are on\n/say I look at them");
    let mut window = core.window();
    window.click("Lights");
    window.until("the time of both", |window| said(window, "in total") == 1);
}

#[test]
fn what_is_looked_for_opens_the_choices_of_an_answer() {
    let Some(core) = Core::paced("turns-chose", 0) else { return };
    core.rests(core.conversation("Chooses", CHOOSES));
    let mut window = core.window();
    window.click("Chooses");
    window.until("the answer", |window| said(window, "It is done.") == 2);
    window.key(Modifiers::COMMAND, Key::F);
    window.see("Find in conversation");
    window.harness.event(Event::Text("red ones".into()));
    window.harness.step();
    // In the prompt, and in the note, which nothing showed.
    window.see("2 of 2");
    window.see("Take the other reading: only the red ones");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Take the other reading: only the red ones");
}

#[test]
fn attempts_of_a_mochi_that_failed_are_one_card_whatever_they_did_first() {
    let Some(core) = Core::paced("turns-failed", 0) else { return };
    let mochi = core.mochi("Olive", None);
    let thread = core.call::<Open>(json!({ "agentId": mochi })).thread_id;
    core.rests(thread);
    core.fails(mochi, thread, "/tool mail\n/fail No network");
    core.fails(mochi, thread, "/tool mail\n/fail No network at all");
    let mut window = core.window();
    window.press("Olive, ");
    window.down_to("2 failed attempts");
    window.press("2 failed attempts");
    window.until("each of them", |window| said(window, "No network") > said(window, "No network at all"));
}

#[test]
fn a_mochi_that_wakes_for_nothing_has_one_line() {
    let Some(core) = Core::paced("turns-quiet", 0) else { return };
    let mochi = core.mochi("Olive", None);
    let thread = core.call::<Open>(json!({ "agentId": mochi })).thread_id;
    core.wakes(mochi, thread, "/tool mail\n/say [quiet] Inbox empty");
    core.wakes(mochi, thread, "/tool mail\n/say [quiet] No parcel either");
    let mut window = core.window();
    window.press("Olive, Done");
    window.down_to("Checked 2 times, last: No parcel either");
    assert!(window.harness.query_by_label_contains("[quiet]").is_none());
    assert!(buttons(&window.harness, LINE).count() < 2, "but for its first words");
    window.press("Checked 2 times");
    // One for each.
    window.down_to("Checked: Inbox empty");
    window.down_to("Checked: No parcel either");
    window.press("Checked: No parcel either");
    window.down_to("Ran 1 command");
    // What is for the person comes as an answer, and parts the lines after it from those before.
    core.wakes(mochi, thread, "/say Two letters for you");
    window.down_to("Two letters for you");
    core.wakes(mochi, thread, "/tool mail\n/say [quiet] Nothing since");
    window.down_to("Checked: Nothing since");
}
