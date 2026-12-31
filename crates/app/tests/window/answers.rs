//! What leaves for the agent when a question waits: the answer that a person made, once, and nothing else.

use super::{Core, Window, composer::give, settings::write};
use api::{
    ThreadId,
    composer::{Input, List},
    questions,
    threads::ThreadStatus,
};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::{Value, json};
use std::fs;

const FOLD: &str = "Fold the question and write a message";
const UNFOLD: &str = "Open the question";

/// What is in the box.
fn text(window: &Harness<App>) -> String {
    window.query_by_role(Role::MultilineTextInput).and_then(|field| field.value()).unwrap_or_default()
}

impl Core {
    fn is_at_work(&self, thread: ThreadId) -> bool {
        self.threads().iter().any(|one| one.id == thread && one.status != ThreadStatus::Idle)
    }

    /// Whether it has a box that is so.
    fn has_box(&self, is: impl Fn(&Input) -> bool) -> bool {
        let all = self.does::<List>(json!({})).read().unwrap();
        all.into_iter().filter_map(|record| record.value).any(|value| is(&value.input))
    }

    /// An agent of this conversation asks which of two, and has a page to show first.
    fn asks_with_a_page(&self, thread: ThreadId) {
        self.call::<questions::Ask>(json!({
            "threadId": thread, "text": "Which bike?", "options": ["Red one", "Blue one"],
            "open": "https://bikes.example/map",
        }));
    }
}

impl Window<'_> {
    fn enter(&mut self) {
        self.harness.get_by_role(Role::MultilineTextInput).focus();
        self.harness.step();
        self.key(Modifiers::NONE, Key::Enter);
    }
}

#[test]
fn escape_leaves_a_question_and_its_turn_alone() {
    let Some(core) = Core::paced("answers-escape", 0) else { return };
    let thread = core.conversation("Asks", "/wonder Which shelf?\n/pause 60000");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    window.starts_writing("The left");
    window.key(Modifiers::NONE, Key::Escape);
    window.wait();
    assert!(core.is_at_work(thread), "the turn is stopped by a key that ends the writing of an answer");
    assert_eq!(core.still_asks(thread), ["Which shelf?"]);
    // The box is for the agent again, and so is the key.
    window.click(FOLD);
    window.see(UNFOLD);
    window.key(Modifiers::NONE, Key::Escape);
    window.until("the end of the turn", |_| !core.is_at_work(thread));
}

#[test]
fn escape_stops_a_loop_between_two_turns() {
    let Some(core) = Core::paced("answers-loop", 0) else { return };
    let thread = core.conversation("Counts", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("Counts");
    window.see("Hello");
    window.gone("Stop");
    window.write("/loop 30m Count the bikes");
    window.see("Count the bikes");
    window.until("its first turn", |window| {
        !core.is_at_work(thread) && window.query_by_role_and_label(Role::Button, "Pause").is_some()
    });
    window.wait();
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Pause");
}

#[test]
fn what_is_picked_leaves_though_a_message_waits() {
    let Some(core) = Core::paced("answers-queue", 0) else { return };
    let thread = core.conversation("Asks", "/choose\n/pause 60000");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    window.click(FOLD);
    window.see(UNFOLD);
    window.write("And the red ones?");
    let waits = |core: &Core| core.has_box(|input| input.queued.iter().any(|one| one.text == "And the red ones?"));
    window.until("the message to wait", |_| waits(&core));
    window.click(UNFOLD);
    window.click("Long");
    window.enter();
    window.until("the answer", |_| core.still_asks(thread).is_empty());
    window.see("answered long");
}

#[test]
fn a_message_that_waits_goes_before_what_is_picked_while_the_agent_works() {
    let Some(core) = Core::paced("answers-order", 0) else { return };
    let thread = core.conversation("Asks", "Hello\n/pause 60000");
    let mut window = core.window();
    window.click("Asks");
    window.see("Hello");
    window.write("And the red ones?");
    let waits = |core: &Core| core.has_box(|input| !input.queued.is_empty());
    window.until("the message to wait", |_| waits(&core));
    window.see("Edit this waiting message: And the red ones?");
    // This one comes while the person writes something else, and has the box once they are done.
    window.starts_writing("A");
    // What is begun in the same millisecond can be its answer.
    window.wait();
    core.asks_with_a_page(thread);
    window.see("Blue one");
    window.key(Modifiers::NONE, Key::Backspace);
    window.click("Blue one");
    window.enter();
    window.until("the message to leave", |_| !waits(&core));
    window.gone("Edit this waiting message: And the red ones?");
    assert_eq!(core.still_asks(thread), ["Which bike?"], "one thing leaves at a time");
    window.enter();
    window.until("the answer", |_| core.still_asks(thread).is_empty());
}

#[test]
fn every_way_to_answer_is_on_the_card_however_narrow_it_is() {
    let Some(core) = Core::paced("answers-narrow", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    core.asks_with_a_page(thread);
    let kept = core.folder.join("data/window.json");
    let french = ["Replier la question et écrire un message", "Déplier la question", "Ouvrir la page"];
    let french = ("french", french, ["Répondre par écrit", "Passer la question", "Répondre"]);
    let english = ("english", [FOLD, UNFOLD, "Open the page"], ["Answer in writing", "Skip question", "Answer"]);
    for (language, [fold, unfold, page], [writes, skip, answer]) in [english, french] {
        let mut left: Value = serde_json::from_slice(&fs::read(&kept).unwrap()).unwrap();
        left["look"]["language"] = json!(language);
        // The conversation alone, which a panel beside it makes as narrow.
        left["hidden"] = json!(true);
        left["last"] = json!({ "machine": null, "on": { "thread": thread } });
        write(&kept, &left);
        let mut window = core.window();
        window.see("Which bike?");
        window.click(fold);
        window.click(unfold);
        window.see(writes);
        for wide in [1000.0, 700.0, 480.0, 410.0, 360.0] {
            window.harness.set_size(vec2(wide + 56.0, 800.0));
            window.harness.run_steps(4);
            let place = |name: &str| window.harness.get_by_role_and_label(Role::Button, name).rect();
            let card = place("Red one");
            let all = [page, writes, skip, answer].map(|name| (name, place(name)));
            for (name, at) in all {
                let is_in = at.left() >= card.left() - 6.0 && at.right() <= card.right() + 6.0;
                assert!(is_in, "{name} is at {at}, {wide} wide, beside the options at {card}");
            }
            for two in all.windows(2) {
                let ((_, one), (_, next)) = (two[0], two[1]);
                assert!(one.right() < next.left() || one.bottom() < next.top(), "{two:?}, {wide} wide");
            }
        }
    }
}

#[test]
fn the_way_to_answer_stays_under_the_pointer() {
    let Some(core) = Core::paced("answers-pointer", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("Asks");
    window.see("Hello");
    window.starts_writing("And the red ones?");
    core.sets_off(thread, "/choose");
    window.see("Answer in writing");
    // The box has a button of this name too, once it answers.
    let pos = window.harness.get_by_role_and_label(Role::Button, "Answer").rect().center();
    window.hover("Skip question");
    window.key(Modifiers::NONE, Key::Enter);
    window.click("Long");
    window.harness.event(Event::PointerMoved(pos));
    // Longer than the box waits for more words before it takes a question.
    (0..3).for_each(|_| window.wait());
    for pressed in [true, false] {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        window.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        window.harness.step();
    }
    window.until("the answer", |_| core.still_asks(thread).is_empty());
    window.see("answered long");
}

#[test]
fn the_box_takes_a_question_once_the_pointer_is_gone() {
    let Some(core) = Core::paced("answers-gone", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("Asks");
    window.see("Hello");
    window.starts_writing("And the red ones?");
    core.sets_off(thread, "/choose");
    window.hover("Skip question");
    window.see("Answer in writing");
    window.key(Modifiers::NONE, Key::Enter);
    (0..3).for_each(|_| window.wait());
    window.see("Answer in writing");
    window.harness.event(Event::PointerMoved(pos2(700.0, 60.0)));
    window.harness.step();
    window.gone("Answer in writing");
    assert_eq!(core.still_asks(thread).len(), 1);
}

#[test]
fn half_an_answer_is_one_after_a_start() {
    let Some(core) = Core::paced("answers-start", 0) else { return };
    let thread = core.conversation("Asks", "/wonder Which shelf?\n/pause 60000");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    window.starts_writing("The left one");
    window.until("the core to have it", |_| core.has_box(|input| input.text == "The left one"));
    drop(window);
    let mut window = core.window();
    window.see("Skip question");
    window.until("what was written", |window| text(window) == "The left one");
    window.enter();
    window.until("the answer", |_| core.still_asks(thread).is_empty());
}

/// The key that sends and goes on is Enter where there is nothing to go on from, also while a file is on its way.
#[cfg(unix)]
#[test]
fn an_answer_is_one_by_the_key_that_goes_on() {
    let Some(core) = Core::paced("answers-on", 0) else { return };
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    let thread = core.conversation("Asks", "/wonder Which shelf?\n/pause 60000");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    core.stalled(|| {
        give(&mut window, &core, "notes.md");
        window.harness.get_by_role(Role::MultilineTextInput).type_text("The left one");
        window.harness.run_steps(3);
        window.key(Modifiers::COMMAND, Key::Enter);
        window.harness.run_steps(3);
    });
    window.until("the answer", |_| core.still_asks(thread).is_empty());
    window.until("an empty box", |window| text(window).is_empty());
    window.see("The left one");
    assert!(window.harness.query_by_label_contains("Start a conversation in").is_none(), "its turn is left alone");
    assert!(core.is_at_work(thread) && !core.has_box(|input| !input.queued.is_empty()), "it waits as a message");
}

/// It is for the box, and for who sees it and writes there.
#[test]
fn the_key_that_goes_on_does_nothing_elsewhere() {
    let Some(core) = Core::paced("answers-elsewhere", 0) else { return };
    let thread = core.conversation("Asks", "/wonder Which shelf?");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    window.starts_writing("The left one");
    let goes_on = |window: &mut Window| {
        window.key(Modifiers::COMMAND, Key::Enter);
        window.harness.run_steps(3);
    };
    // A menu, and the page that it opens.
    window.click("New mochi");
    window.see("Engine settings");
    goes_on(&mut window);
    window.press("New mochi");
    window.see("Back to the conversation");
    goes_on(&mut window);
    window.click("Back to the conversation");
    window.see("Skip question");
    window.key(Modifiers::COMMAND, Key::F);
    window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.run_steps(2);
    goes_on(&mut window);
    window.key(Modifiers::NONE, Key::Escape);
    window.wait();
    assert_eq!(core.still_asks(thread), ["Which shelf?"]);
    assert_eq!(text(&window.harness), "The left one");
    goes_on(&mut window);
    window.until("the answer", |_| core.still_asks(thread).is_empty());
}

#[test]
fn a_message_is_still_one_after_a_start() {
    let Some(core) = Core::paced("answers-message", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("Asks");
    window.see("Hello");
    window.starts_writing("And the red ones?");
    window.until("the core to have it", |_| core.has_box(|input| input.text == "And the red ones?"));
    core.sets_off(thread, "/wonder Which shelf?");
    window.see("Answer in writing");
    drop(window);
    let mut window = core.window();
    window.see("Answer in writing");
    window.enter();
    window.until("an empty box", |window| text(window).is_empty());
    window.wait();
    assert_eq!(core.still_asks(thread), ["Which shelf?"]);
}

#[test]
fn an_answer_leaves_once_with_all_that_it_has() {
    let Some(core) = Core::paced("answers-once", 0) else { return };
    // Each is read by itself: a few of them take a few frames.
    let files = ["one.txt", "two.txt", "three.txt", "four.txt"];
    files.iter().for_each(|name| fs::write(core.folder.join("site").join(name), *name).unwrap());
    let thread = core.conversation("Asks", "/choose\n/pause 60000");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    files.iter().for_each(|name| give(&mut window, &core, name));
    window.starts_writing("With the bell");
    window.until("the core to have both", |_| {
        core.has_box(|input| input.text == "With the bell" && input.attachments.len() == files.len())
    });
    window.click("Long");
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.wait();
    // The second one comes before the files are read for the first.
    window.key(Modifiers::NONE, Key::Enter);
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the answer", |_| core.still_asks(thread).is_empty());
    window.wait();
    assert_eq!(text(&window.harness), "", "it came back: the pick left alone");
    window.see("With the bell");
}

#[test]
fn a_question_with_steps_lists_them_and_is_answered_as_any_other() {
    const HEAD: &str = "The first half of the test ran whole, at 60 orders a minute, and the second half is left to run \
                        without a restart this time.";
    const LAST: &str = "Press Send.";
    let Some(core) = Core::paced("answers-steps", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    let text = format!("{HEAD} 1) Open the orders. 2) Wait 1 minute. 3) {LAST}");
    let asked = json!({ "threadId": thread, "text": text, "options": ["Done", "Another error"] });
    core.call::<questions::Ask>(asked);
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    let place = |window: &Window, name: &str| window.harness.get_by_label(name).rect();
    let (first, last) = (place(&window, "Open the orders."), place(&window, LAST));
    assert!(first.bottom() < last.top() && first.left() == last.left(), "a step a line: {first}, {last}");
    assert!(last.bottom() < place(&window, "Done").top(), "the choices are under the steps");
    // The question alone is left of a folded card, and is what the core never cut.
    window.click(FOLD);
    window.gone(LAST);
    assert_eq!(window.is_drawn(HEAD), 2, "the folded card has its title, as the bar of the window does");
    assert_eq!(core.still_asks(thread), [text]);
    window.click(UNFOLD);
    window.see(LAST);
    window.click("Another error");
    window.enter();
    window.until("the answer", |_| core.still_asks(thread).is_empty());
    window.gone("Skip question");
    // What the agent is told quotes the question: a person reads one line of it, and what they answered.
    // The echo says it again on the left, which may be there as soon.
    let is_theirs = |window: &Harness<App>| {
        window.query_all_by_label("Another error").any(|said| said.rect().left() > first.left())
    };
    window.until("the answer as they gave it", is_theirs);
    assert!(!window.says("> The first half"));
    // Where it was asked, a line opens on the question and its steps.
    window.press("Asked you: The first half");
    window.see(LAST);
}

#[test]
fn a_long_question_scrolls_between_its_title_and_its_choices() {
    let Some(core) = Core::paced("answers-long", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    let wide = "The bikes of last year stand on all of them, and every one that is sold leaves room for a new one of this \
                year, which comes in March.";
    let lines: Vec<_> = (1..=40).map(|line| format!("Shelf {line} has its bikes.")).collect();
    let text = format!("Which shelf do I empty?\n\n{wide}\n\n{}", lines.join("\n\n"));
    core.call::<questions::Ask>(json!({ "threadId": thread, "text": text, "options": ["Left", "Right"] }));
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    for (across, tall) in [(1280.0, 800.0), (880.0, 560.0)] {
        window.harness.set_size(vec2(across, tall));
        window.harness.run_steps(4);
        let field = window.harness.get_by_role(Role::MultilineTextInput).rect();
        let choice = window.harness.get_by_role_and_label(Role::Button, "Right").rect();
        let title = window.harness.get_by_label("Which shelf do I empty?").rect();
        assert!(title.top() > 0.0 && field.bottom() < tall, "{title} and {field} are in a window {tall} high");
        assert!(title.bottom() < choice.top() && choice.bottom() < field.top(), "{title}, {choice}, {field}");
        let said = window.harness.get_by_label(wide).rect();
        assert!(said.right() < across - 20.0, "{said} is wrapped again in a window {across} wide");
    }
}
