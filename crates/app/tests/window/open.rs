//! What a person does in a conversation that is open: finds words in it, reads what came, answers what it asks, and
//! learns why it stopped.

use super::{Core, STUCK, Window, composer::give};
use api::{Method, ThreadId, branches, questions, turns};
use app::App;
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::{Value, from_value, json};
use std::{
    fmt::Write,
    fs, thread,
    time::{Duration, Instant},
};

impl Core {
    pub(super) fn does<M: Method>(&self, params: Value) -> M::Answer {
        self.runtime.block_on(self.client.call::<M>(&from_value(params).unwrap())).unwrap()
    }

    /// Says something more in a conversation, from elsewhere, once it is free.
    pub(super) fn says(&self, id: ThreadId, prompt: &str) {
        self.rests(id);
        self.does::<turns::Start>(json!({ "threadId": id, "prompt": prompt }));
        self.rests(id);
    }
}

impl Window<'_> {
    /// Writes where the keyboard is.
    fn letters(&mut self, text: &str) {
        self.harness.event(Event::Text(text.into()));
        self.harness.step();
        self.harness.step();
    }

    /// Turns the wheel over the conversation.
    fn turns(&mut self, by: f32) {
        self.turns_at(egui::pos2(700.0, 300.0), by);
    }

    /// Turns it over what is there.
    pub(super) fn turns_at(&mut self, at: egui::Pos2, by: f32) {
        self.harness.event(Event::PointerMoved(at));
        let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Modifiers::NONE);
        let source = MouseWheelSource::Wheel;
        self.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, by), phase, modifiers, source });
        self.harness.run_steps(10);
    }
}

/// So many lines, each with its number.
fn lines(count: usize) -> String {
    (1..=count).fold("/say ".to_string(), |mut text, line| {
        write!(text, "Line number {line} of the report.  ").unwrap();
        text
    })
}

fn has_button(window: &Harness<App>, name: &str) -> bool {
    window.query_by_role_and_label(Role::Button, name).is_some()
}

#[test]
fn a_person_finds_words_in_a_conversation() {
    let Some(core) = Core::paced("found", 0) else { return };
    core.rests(core.conversation("Long", "/say A Needle here, a needle there."));
    let mut window = core.window();
    window.click("Long");
    window.see("A Needle here");
    window.key(Modifiers::COMMAND, Key::F);
    window.see("Find in conversation");
    window.letters("needle");
    // Twice in the prompt and twice in the answer, and it begins at the last one.
    window.see("4 of 4");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("1 of 4");
    window.key(Modifiers::SHIFT, Key::Enter);
    window.see("4 of 4");
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.until("the list", |window| window.query_all_by_label_contains("a needle there").count() > 2);
    window.key(Modifiers::NONE, Key::Escape);
    window.see("4 of 4");
    window.letters("less");
    window.see("No match");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Find in conversation");
    assert!(window.harness.get_by_role(Role::MultilineTextInput).is_focused(), "the box has the keyboard again");
}

#[test]
fn a_word_that_is_looked_for_in_a_long_answer_is_marked_and_in_sight() {
    let Some(core) = Core::paced("found-far", 0) else { return };
    core.rests(core.conversation("Long", &lines(400).replace("number 200 of", "number 200, where the needle is, of")));
    let mut window = core.window();
    window.click("Long");
    window.see("Line number 400");
    window.key(Modifiers::COMMAND, Key::F);
    window.see("Find in conversation");
    window.letters("needle");
    window.see("2 of 2");
    // The one that a person is at has half of the accent under it.
    let is_mark = |shape: &egui::Shape| {
        let egui::Shape::Rect(rect) = shape else { return false };
        rect.corner_radius == egui::CornerRadius::same(3) && (120..136).contains(&rect.fill.a())
    };
    let whole = window.harness.ctx.content_rect();
    window.until("the mark", |window| {
        let shapes = &window.output().shapes;
        shapes.iter().any(|one| is_mark(&one.shape) && whole.contains_rect(one.shape.visual_bounding_rect()))
    });
}

#[test]
fn a_person_goes_to_what_came_while_they_read() {
    let Some(core) = Core::paced("unread", 0) else { return };
    let id = core.conversation("Reads", &lines(300));
    core.rests(id);
    let mut window = core.window();
    window.click("Reads");
    window.see("Line number 300");
    window.turns(600.0);
    // The answer was not read yet.
    window.see("1 new message");
    core.says(id, "Come and see");
    window.see("3 new messages");
    window.hit("3 new messages", |window| window.query_by_label("3 new messages").map(|link| link.rect()));
    window.gone("3 new messages");
    window.gone("Jump to newest");
}

#[test]
fn a_person_sends_what_came_of_a_fork() {
    let Some(core) = Core::paced("forked", 0) else { return };
    let id = core.conversation("The source", "Hello");
    core.rests(id);
    let open = core.does::<api::threads::Get>(json!({ "threadId": id })).read().unwrap();
    let message = open.shown.messages.last().unwrap().read().unwrap().head.id;
    core.does::<branches::Fork>(json!({ "threadId": id, "messageId": message }));
    let fork = core.threads().into_iter().find(|thread| thread.fork_origin.is_some()).unwrap();
    let named = json!({ "threadId": fork.id, "title": "The branch" });
    core.does::<api::threads::Update>(named);
    let mut window = core.window();
    window.click("The branch");
    window.see("Forked from");
    window.click("Send conclusions back");
    // The keyboard is in what it opened.
    window.letters("It works with less flour");
    window.see("24/4000");
    let send = |window: &Harness<App>| {
        window.query_all_by_role_and_label(Role::Button, "Send conclusions back").last().map(|one| one.rect())
    };
    window.hit("Send conclusions back", send);
    window.see("Conclusions sent to the original conversation");
    window.hit("The source", |window| {
        window.query_all_by_role_and_label(Role::Button, "The source").last().map(|one| one.rect())
    });
    window.see("It works with less flour");
}

#[test]
fn a_person_answers_with_a_file() {
    let Some(core) = Core::paced("answered", 0) else { return };
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    core.conversation("Asks", "/ask Which notes?");
    let mut window = core.window();
    window.click("Asks");
    window.until("the question", |window| has_button(window, "Skip question"));
    give(&mut window, &core, "notes.md");
    window.wait();
    window.write("These ones");
    window.gone("Remove notes.md");
    window.gone("Skip question");
    // What stays of the question says what went with the answer.
    window.click("You answered: These ones");
    window.see("Which notes?");
    window.see("Files given: notes.md");
}

#[test]
fn a_mochi_waits_for_a_go() {
    let Some(core) = Core::paced("decided", 0) else { return };
    core.conversation("A garden", "Hello");
    core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Copy");
    window.write("/run boite ask Publish? site:ink.dev --decide --not-done mail");
    window.see("Exactly what goes:");
    window.see("Not done: mail");
    assert!(has_button(&window.harness, "Not yet"));
    // An agent that answers at once takes the line out of a window of the usual height.
    window.harness.set_size(vec2(1280.0, 1400.0));
    window.click("Go ahead");
    window.see("Go given Publish?");
    window.gone("Go ahead");
}

#[test]
fn a_goal_that_was_removed_comes_back() {
    let Some(core) = Core::paced("goal-back", 60) else { return };
    core.rests(core.conversation("A long work", "Hello"));
    let mut window = core.window();
    window.click("A long work");
    window.see("Hello");
    window.write("/goal Every test passes");
    window.click("Pause");
    window.see("Paused");
    window.click("Remove");
    window.see("Removed goal \"Every test passes\"");
    window.click("Undo");
    window.see("Paused");
    window.click("Remove");
    // It goes for good once nobody took it back.
    window.gone("Undo");
    window.until("no goal", |window| !has_button(window, "Remove"));
}

#[test]
fn a_conversation_that_is_over_says_so() {
    let Some(core) = Core::paced("listed", 0) else { return };
    let id = core.conversation("Finished work", "Hello");
    core.rests(id);
    let mut window = core.window();
    window.click("Finished work");
    window.see("Hello");
    core.does::<api::threads::Archive>(json!({ "threadId": id, "archived": true }));
    window.see("This conversation is ");
    assert!(window.harness.query_by_role(Role::MultilineTextInput).is_none(), "nothing can be sent");
    // Its folder went elsewhere: it says so when something is to be done there. Windows keeps a folder where it is as long
    // as an agent works in it, and this one is on its way out.
    let start = Instant::now();
    while let Err(problem) = fs::rename(core.folder.join("site"), core.folder.join("moved")) {
        assert!(start.elapsed() < STUCK, "{problem}");
        thread::sleep(Duration::from_millis(5));
    }
    window.click("Reopen");
    window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    window.write("Go on");
    window.see("This conversation's folder is gone");
    fs::rename(core.folder.join("moved"), core.folder.join("site")).unwrap();
    window.click("Check again");
    window.gone("Check again");
    window.see("Hello");
}

#[test]
fn a_question_offers_its_choices() {
    let Some(core) = Core::paced("chosen", 0) else { return };
    core.conversation("Chooses", "/choose");
    let mut window = core.window();
    window.click("Chooses");
    window.see("Which shape should the echo take?");
    window.click("Skip question");
    window.see("Not answered: Which shape should the echo take?");
}

#[test]
fn a_question_that_its_agent_took_back_says_so() {
    let Some(core) = Core::paced("withdrawn", 0) else { return };
    let thread = core.conversation("Asks", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("Asks");
    let card = json!({ "threadId": thread, "text": "status", "options": ["Mistaken"] });
    let id = core.does::<questions::Ask>(card).question_id;
    window.see("Mistaken");
    core.does::<questions::Withdraw>(json!({ "threadId": thread, "questionId": id }));
    window.see("Withdrawn by the agent: status");
    window.gone("Mistaken");
}

#[test]
fn what_was_answered_is_one_line_that_opens_on_its_question() {
    let Some(core) = Core::paced("answered-line", 0) else { return };
    let thread = core.conversation("Chooses", "/choose");
    let mut window = core.window();
    window.click("Chooses");
    window.see("Which shape should the echo take?");
    // A press picks and sends nothing: a person can change their mind.
    window.click("Long");
    window.wait();
    window.click("Short");
    window.key(Modifiers::NONE, Key::Enter);
    core.rests(thread);
    window.gone("Which shape should the echo take?");
    window.click("You answered: Short");
    window.see("Which shape should the echo take?");
}

#[test]
fn a_permission_that_nobody_answered_is_not_said_to_be_denied() {
    let Some(core) = Core::paced("unanswered", 0) else { return };
    let thread = core.conversation("Cleans", "/allow rm -rf target");
    let mut window = core.window();
    window.click("Cleans");
    window.see("Allow once");
    core.does::<turns::Stop>(json!({ "threadId": thread }));
    core.rests(thread);
    window.gone("Allow once");
    window.see("Not answered: Run a command");
    assert!(window.harness.query_by_label_contains("Denied").is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn a_person_hears_of_what_was_stopped_for_its_memory() {
    let Some(core) = Core::paced("hog", 0) else { return };
    core.does::<api::settings::Set>(json!({ "threadMemoryCapMb": 100 }));
    // One line without an end, which `tail` has to keep whole.
    let hog = "sleep 1; { head -c 300000000 /dev/zero; while printf x; do sleep 1; done; } | tail -n 1";
    fs::write(core.folder.join("site/hog.sh"), hog).unwrap();
    core.rests(core.conversation("Elsewhere", "Hello"));
    let mut window = core.window();
    window.click("Elsewhere");
    window.see("Hello");
    let id = core.conversation("Bakes", "/run sh hog.sh");
    // It is said beside any conversation, and stays until it is put away.
    window.see("A process was stopped to free memory");
    window.see("This conversation exceeded its 100 MB memory limit.");
    window.click("Memory settings");
    window.see("Protect available memory");
    window.gone("Memory settings");
    core.does::<turns::Stop>(json!({ "threadId": id }));
}
