//! Several questions that wait at once in a conversation: one has the box, and a person goes from one to another. What
//! is written answers the one that they see and no other, or is a message.

use super::{Core, Window};
use api::{ThreadId, permissions, questions, turns};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

const ASKS: &str = "/wonder Which shelf?\n/wonder Which colour?\n/wonder Which day?\n/hear\nDone.";

impl Core {
    /// What a conversation still asks, in the order it was asked.
    pub(super) fn still_asks(&self, thread: ThreadId) -> Vec<String> {
        let all = self.call::<questions::List>(json!({}));
        let mut its: Vec<_> = all.into_iter().filter(|asked| asked.thread_id == thread).collect();
        its.sort_by_key(|asked| asked.created_at.0);
        its.into_iter().map(|asked| asked.text).collect()
    }

    /// Has the agent of a conversation that is free do this, for a minute more.
    pub(super) fn sets_off(&self, thread: ThreadId, prompt: &str) {
        let prompt = format!("{prompt}\n/pause 60000");
        self.call::<turns::Start>(json!({ "threadId": thread, "prompt": prompt }));
    }
}

impl Window<'_> {
    /// Writes in the box, without sending it.
    pub(super) fn starts_writing(&mut self, text: &str) {
        self.harness.get_by_role(Role::MultilineTextInput).type_text(text);
        self.harness.step();
    }

    /// What the box holds, and what it says while it holds nothing.
    pub(super) fn in_box(&self) -> (String, String) {
        let field = self.harness.get_by_role(Role::MultilineTextInput);
        let hint = field.accesskit_node().placeholder().unwrap_or_default().to_string();
        (field.value().unwrap_or_default(), hint)
    }
}

#[test]
fn a_person_goes_from_one_question_to_another() {
    let Some(core) = Core::paced("several", 0) else { return };
    let thread = core.conversation("Asks", ASKS);
    let mut window = core.window();
    window.click("Asks");
    window.see("Question 1 of 3");
    window.see("Next: Which colour?");
    // Round, both ways.
    window.click("Previous question");
    window.see("Question 3 of 3");
    assert!(window.harness.query_all_by_label_contains("Next: ").next().is_none(), "none is after the last");
    window.click("Next question");
    window.see("Question 1 of 3");
    window.click("Next question");
    window.see("Next: Which day?");
    // The one on screen is answered, then the one after it has the box, not the first.
    window.write("Green");
    window.see("Question 2 of 2");
    assert_eq!(core.still_asks(thread), ["Which shelf?", "Which day?"]);
    window.write("On Monday");
    window.until("the answer", |_| core.still_asks(thread) == ["Which shelf?"]);
    // One alone needs no way to another.
    window.gone("Next question");
    window.see("Skip question");
}

#[test]
fn what_is_written_for_a_question_waits_with_it() {
    let Some(core) = Core::paced("several-back", 0) else { return };
    core.quiet("Garden", 1);
    let thread = core.conversation("Asks", ASKS);
    let mut window = core.window();
    window.click("Asks");
    window.see("Question 1 of 3");
    window.click("Previous question");
    window.see("Question 3 of 3");
    window.starts_writing("On Monday");
    window.click("Garden 0");
    window.gone("Previous question");
    window.click("Asks");
    window.see("Question 3 of 3");
    assert_eq!(window.in_box().0, "On Monday");
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the answer", |_| core.still_asks(thread) == ["Which shelf?", "Which colour?"]);
}

#[test]
fn a_question_leaves_what_is_being_written_alone() {
    let Some(core) = Core::paced("several-writes", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("Asks");
    window.see("Hello");
    window.starts_writing("And the red ones?");
    core.sets_off(thread, "/wonder Which shelf?");
    // It shows, and Enter sends the message as it was to be.
    window.see("Skip question");
    window.key(Modifiers::NONE, Key::Enter);
    window.until("an empty box", |window| {
        window.get_by_role(Role::MultilineTextInput).value().unwrap_or_default().is_empty()
    });
    window.see("And the red ones?");
    window.wait();
    assert_eq!(core.still_asks(thread), ["Which shelf?"]);
    // The person is done: the box is for the question.
    window.gone("Answer in writing");
    assert_eq!(window.in_box().1, "Type your answer");
    window.write("The left one");
    window.until("the answer", |_| core.still_asks(thread).is_empty());
}

#[test]
fn a_question_that_the_box_leaves_is_answered_on_its_card() {
    let Some(core) = Core::paced("several-card", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("Asks");
    window.see("Hello");
    window.starts_writing("And the red ones?");
    core.sets_off(thread, "/choose");
    window.see("Answer in writing");
    // Nothing is picked: nothing leaves.
    window.click("Answer");
    window.see("Pick an option first");
    assert_eq!(core.still_asks(thread).len(), 1);
    window.click("Long");
    window.click("Answer");
    window.until("the answer", |_| core.still_asks(thread).is_empty());
    assert_eq!(window.in_box().0, "And the red ones?", "it is still there to be sent");
}

/// A question that is a text of its own scrolls on its card, beside the button that folds it.
#[test]
fn a_question_longer_than_its_room_is_still_folded() {
    let Some(core) = Core::paced("several-long", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    // The most that a question may hold.
    let text = "Which of the shelves along this wall do we keep, and ".repeat(37);
    core.call::<questions::Ask>(json!({ "threadId": thread, "text": text, "options": ["The left one"] }));
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    window.wait();
    window.click("Fold the question and write a message");
    window.gone("Skip question");
}

#[test]
fn a_call_has_the_keys_of_the_box_while_a_question_is_folded() {
    let Some(core) = Core::paced("several-call", 0) else { return };
    let thread = core.conversation("Asks", "/wonder Which shelf?\n/permit\n/pause 60000");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    let calls = || core.call::<permissions::List>(json!({})).len();
    window.until("the call", |_| calls() == 1);
    window.see("Allow once");
    // The question has the box: nothing written, Enter does nothing.
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    assert_eq!(calls(), 1);
    window.click("Fold the question and write a message");
    window.gone("Skip question");
    window.until("what a message does", |window| {
        let field = window.get_by_role(Role::MultilineTextInput);
        field.accesskit_node().placeholder().is_some_and(|hint| hint.starts_with("Or decline, tell"))
    });
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the call to be allowed", |_| calls() == 0);
    assert_eq!(core.still_asks(thread), ["Which shelf?"]);
}

#[test]
fn a_subagent_is_answered_where_it_asks() {
    let Some(core) = Core::paced("several-child", 0) else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn /ask now? --title Station\nI wait for it");
    let asked = || core.call::<questions::List>(json!({}));
    let mut window = core.window();
    window.click("Count the bikes");
    window.see("Asked by Station");
    // What is written to the one that gave the work goes to it.
    window.write("And the red ones?");
    window.until("the message", |window| window.query_all_by_label_contains("And the red ones?").next().is_some());
    window.wait();
    assert_eq!(asked().len(), 1);
    window.click("Open");
    window.gone("Asked by Station");
    window.see("Skip question");
    window.write("Yes, now");
    window.until("the answer", |_| asked().is_empty());
}
