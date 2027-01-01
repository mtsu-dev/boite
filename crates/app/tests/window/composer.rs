//! What a person does with the box they write in.

use super::{Core, Window};
use api::{Time, messages::Part, settings};
use app::App;
use egui::{DroppedFile, Event, ImeEvent, Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{self, Queryable},
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[test]
fn a_person_changes_what_waits_and_what_was_written_stays() {
    let Some(core) = Core::start("queue") else { return };
    core.conversation("A slow one", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.click("A slow one");
    window.see("Stop");
    window.write("First of all");
    window.write("Then this");
    window.see("Edit this waiting message: First of all");
    window.click("Edit this waiting message: Then this");
    window.gone("Edit this waiting message: Then this");
    window.until("the prompt in the box", |window| {
        window.get_by_role(Role::MultilineTextInput).value().as_deref() == Some("Then this")
    });
    window.click("Delete this pending message");
    window.gone("Edit this waiting message: First of all");
    // Another window, on another device, has what this one wrote.
    window.wait();
    let mut other = core.window();
    other.until("the draft", |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.is_some_and(|field| field.value().as_deref() == Some("Then this"))
    });
    // They go on from its end.
    other.harness.get_by_role(Role::MultilineTextInput).type_text(" too");
    other.harness.step();
    let written = other.harness.get_by_role(Role::MultilineTextInput).value();
    assert_eq!(written.as_deref(), Some("Then this too"));
}

#[test]
fn what_is_sent_to_an_agent_at_work_waits_until_it_reads_it() {
    let Some(core) = Core::start("unread") else { return };
    // A call is over, and the next one runs for long.
    let thread = core.conversation("A long one", "[tool:1] Then\n[tool:600000]");
    let mut window = core.window();
    window.click("A long one");
    window.see("Stop");
    // What is sent between the two is read there.
    window.until("the long call", |_| {
        let open = core.does::<api::threads::Get>(json!({ "threadId": thread })).read().unwrap();
        let answer = open.shown.messages.last().unwrap().read().unwrap();
        answer.parts.iter().filter(|part| matches!(part.read(), Ok(Part::Tool(_)))).count() == 2
    });
    window.write("First of all");
    window.see("Edit this waiting message: First of all");
    window.write("Then this");
    window.see("Edit this waiting message: Then this");
    window.see("Edit this waiting message: First of all");
    // Another window has it as it is too, from its start.
    let mut other = core.window();
    other.see("Edit this waiting message: First of all");
    other.see("Edit this waiting message: Then this");
}

#[test]
fn the_enter_of_an_input_method_does_not_send() {
    let Some(core) = Core::start("letters") else { return };
    core.conversation("In Vietnamese", "First");
    let mut window = core.window();
    window.click("In Vietnamese");
    window.see("First");
    window.gone("Stop");
    let preedit = |text: &str| Event::Ime(ImeEvent::Preedit { text: text.into(), active_range_chars: None });
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.harness.event(preedit("d"));
    window.harness.step();
    // The Enter that chooses the letters, as systems that pass it on say it.
    window.harness.input_mut().events.extend([key(Key::Enter), Event::Ime(ImeEvent::Commit("đi".into()))]);
    window.harness.step();
    window.wait();
    let written = window.harness.get_by_role(Role::MultilineTextInput).value();
    assert_eq!(written.as_deref(), Some("đi"), "it is chosen, and still in the box");
    window.harness.key_press(Key::Enter);
    window.until("the answer", |window| window.query_all_by_label_contains("đi").count() > 1);
}

#[test]
fn an_undo_never_brings_in_the_text_of_another_conversation() {
    let Some(core) = Core::paced("undo-apart", 0) else { return };
    for title in ["The shed", "The bikes"] {
        core.rests(core.conversation(title, "Ready"));
    }
    let mut window = core.window();
    let written = |window: &Window| window.harness.get_by_role(Role::MultilineTextInput).value().unwrap_or_default();
    window.click("The shed");
    window.at_the_box();
    for text in ["Paint it", " in blue"] {
        window.harness.event(Event::Text(text.into()));
        // Longer than what an undo takes as one change.
        window.wait();
    }
    window.click("The bikes");
    window.at_the_box();
    window.wait();
    window.key(Modifiers::COMMAND, Key::Z);
    window.wait();
    assert_eq!(written(&window), "", "that was for the other one");
    window.click("The shed");
    window.until("what was written there", |window| {
        let value = window.query_by_role(Role::MultilineTextInput).and_then(|text| text.value());
        value.as_deref() == Some("Paint it in blue")
    });
}

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

#[test]
fn a_person_sends_files_and_a_command() {
    let Some(core) = Core::start("files") else { return };
    core.conversation("With files", "Ready");
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    fs::write(core.folder.join("site/large.bin"), vec![7_u8; 6 << 20]).unwrap();
    let mut window = core.window();
    window.click("With files");
    window.see("Ready");
    for name in ["notes.md", "large.bin"] {
        give(&mut window, &core, name);
    }
    window.click("Remove notes.md");
    window.gone("Remove notes.md");
    // A command is chosen from what its first letters can be, then the file goes with it.
    window.harness.get_by_role(Role::MultilineTextInput).type_text("/sh");
    window.harness.step();
    window.see("/shout");
    window.harness.key_press(Key::Enter);
    window.harness.step();
    let written = window.harness.get_by_role(Role::MultilineTextInput).value();
    assert_eq!(written.as_deref(), Some("/shout "));
    send_with(&mut window, "large.bin");
    window.see("large.bin");
}

/// Drops a file of the project on the window, in one frame.
pub fn throw(window: &mut Window, core: &Core, name: &str) {
    window.harness.input_mut().dropped_files.push(Arc::new(Dropped(core.folder.join("site").join(name))));
    window.harness.step();
}

/// The same, and waits until it is there.
pub fn give(window: &mut Window, core: &Core, name: &str) {
    throw(window, core, name);
    window.see(&format!("Remove {name}"));
}

/// Sends what is written with this file, which goes once the core has it. One more click could fall on "Stop", at the
/// same place.
pub fn send_with(window: &mut Window, name: &str) {
    let file = format!("Remove {name}");
    window.see(&file);
    window.click("Send");
    window.gone(&file);
}

#[test]
fn a_message_that_cannot_be_sent_again_comes_back_with_its_file() {
    let Some(core) = Core::start("resent") else { return };
    let thread = core.conversation("With a file", "Ready");
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    let mut window = core.window();
    window.click("With a file");
    window.see("Ready");
    window.gone("Stop");
    give(&mut window, &core, "notes.md");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Read them");
    window.harness.step();
    send_with(&mut window, "notes.md");
    let said = || kittest::By::new().role(Role::Label).label_contains("Read them");
    window.until("the question and its answer", |window| window.query_all(said()).count() == 2);
    window.gone("Stop");
    // Its agent has no account any more, so the core takes the message back and sends nothing.
    core.forget_account(thread);
    window.click("Retry this answer");
    window.until("the words in the box", |window| {
        window.get_by_role(Role::MultilineTextInput).value().as_deref() == Some("Read them")
    });
    window.see("Remove notes.md");
}

/// Enter waits for a file that is still on its way, even if the person opens another conversation meanwhile.
#[cfg(unix)]
#[test]
fn a_message_goes_with_its_file_once_its_person_is_elsewhere() {
    let Some(core) = Core::paced("file-and-away", 0) else { return };
    let thread = core.conversation("With a file", "Ready");
    core.rests(thread);
    let file = core.folder.join("site/notes.md");
    fs::write(&file, "# Notes").unwrap();
    let mut window = core.window();
    window.click("With a file");
    window.see("Ready");
    window.gone("Stop");
    core.stalled(|| {
        window.harness.input_mut().dropped_files.push(Arc::new(Dropped(file)));
        window.harness.get_by_role(Role::MultilineTextInput).type_text("Look at my notes");
        window.harness.run_steps(3);
        window.key(Modifiers::NONE, Key::Enter);
        window.harness.run_steps(2);
        window.key(Modifiers::COMMAND, Key::N);
        window.see("Start a conversation in");
        assert_eq!(window.text(), "", "the next one begins with nothing");
    });
    window.until("its answer", |_| {
        let open = core.does::<api::threads::Get>(json!({ "threadId": thread })).read().unwrap();
        open.shown.messages.last().unwrap().text().contains("Look at my notes")
    });
    window.see("Start a conversation in");
    window.click("With a file");
    let said = || kittest::By::new().role(Role::Label).label_contains("Look at my notes");
    window.until("the question and its answer", |window| window.query_all(said()).count() == 2);
    window.see("Open notes.md");
    assert_eq!(window.text(), "", "nothing of it is left to send");
}

#[test]
fn ctrl_enter_stays_in_an_existing_thread_and_opens_a_fresh_draft_from_a_draft() {
    let Some(core) = Core::start("ctrl-enter") else { return };
    let existing = core.conversation("Stay here", "First turn");
    core.rests(existing);
    let mut window = core.window();
    // From a draft, Ctrl+Enter sends and opens a fresh empty draft in the same project.
    window.see("Start a conversation in");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("From a draft");
    window.harness.step();
    window.key(Modifiers::COMMAND, Key::Enter);
    window.until("the created conversation", |_| core.threads().len() == 2);
    window.see("Start a conversation in");
    assert_eq!(window.text(), "", "a fresh draft opens empty");

    // In an existing conversation, Ctrl+Enter sends without leaving the conversation.
    window.click("Stay here");
    window.see("First turn");
    window.gone("Stop");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Follow up");
    window.harness.step();
    window.key(Modifiers::COMMAND, Key::Enter);
    let said = || kittest::By::new().role(Role::Label).label_contains("Follow up");
    window.until("the follow-up and its answer", |window| window.query_all(said()).count() == 2);
    window.see("First turn");
    assert!(window.harness.query_by_label_contains("Start a conversation in").is_none());
}

/// A file as the system of a person gives it.
#[derive(Debug)]
pub struct Dropped(pub PathBuf);

impl DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|error| error.to_string())
    }
}

#[test]
fn a_person_chooses_a_model_its_effort_and_what_is_allowed() {
    let Some(core) = Core::start("choices") else { return };
    core.conversation("A choice", "Hello");
    let mut window = core.window();
    window.click("A choice");
    // The box of a new conversation has the same controls elsewhere.
    window.see("Hello");
    window.click("Effort: High");
    window.harness.key_press(Key::Home);
    window.see("Effort: Low");
    window.harness.key_press(Key::End);
    window.see("Effort: High");
    window.harness.key_press(Key::ArrowLeft);
    window.see("Effort: Low");
    window.harness.key_press(Key::Escape);
    window.harness.step();
    window.click("Permission: Ask first");
    window.see("Edit freely");
    window.take(Role::RadioButton, "Edit freely");
    window.see("Permission: Edit freely");
    // Another window has the same: the core knows it.
    window.wait();
    let mut other = core.window();
    other.see("Effort: Low");
    other.see("Permission: Edit freely");
}

#[test]
fn the_card_of_the_models_opens_on_the_favorites_and_one_press_takes_one() {
    let Some(core) = Core::paced("favorites", 0) else { return };
    core.conversation("A choice", "Hello");
    let mut window = core.window();
    window.click("A choice");
    window.see("Hello");
    window.click("Model: Echo");
    // Nothing has a star yet: it opens on the agent in use, whose models are searched.
    let searched = |window: &Harness<App>| window.query_all_by_role(Role::TextInput).count();
    window.until("the models of the agent", |window| searched(window) == 1);
    window.click("Add to favorites");
    window.see("Remove from favorites");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Remove from favorites");
    window.click("Model: Echo");
    window.see("Remove from favorites");
    window.see("Favorites");
    assert_eq!(searched(&window.harness), 0, "it opened on the agent");
    // The model has levels of effort, which are not here: nothing is left to do once it is taken.
    window.gone("Low");
    // The agent has the same name, on its tile at the left.
    window.hit("the model", |window| {
        let named = window.query_all_by_role_and_label(Role::Button, "Echo").map(|button| button.rect());
        named.max_by(|one, other| one.left().total_cmp(&other.left()))
    });
    window.gone("Remove from favorites");
    // One that its agent has no more says so, explains on click, and can lose its star.
    let star = json!({ "providerId": "echo", "model": { "id": "gone", "name": "A model of last year" } });
    core.call::<settings::Set>(json!({ "modelFavorites": { "at": Time::now().0 + 1000, "items": [star] } }));
    window.wait();
    window.click("Model: Echo");
    window.see("Unavailable");
    window.click("A model of last year");
    window.see("This favorite is no longer offered by the account. Choose another model.");
    window.see("Model: Echo");
    window.click("Remove from favorites");
    window.gone("A model of last year");
}

/// What one conversation may do is not what the next one may.
#[test]
fn a_new_conversation_asks_first_as_the_last_one_did_when_it_began() {
    let Some(core) = Core::paced("permission-next", 0) else { return };
    let mut window = core.window();
    window.see("Permission: Ask first");
    window.ask("First words");
    window.see("Worked for");
    window.click("Permission: Ask first");
    window.see("Edit freely");
    window.take(Role::RadioButton, "Edit freely");
    window.see("Permission: Edit freely");
    window.ask("More words");
    window.click("New conversation");
    window.see("Start a conversation");
    window.see("Permission: Ask first");
    // Another window too, on another day.
    core.keeps(|kept| kept["mode"] == "default");
    drop(window);
    core.window().see("Permission: Ask first");
}

/// Two logins of one agent are not paid by the same person: the box says which one runs.
#[test]
fn a_person_with_two_accounts_reads_and_changes_the_one_in_use() {
    let Some(core) = Core::paced("two-accounts", 0) else { return };
    let account = serde_json::from_value(serde_json::json!({ "providerId": "echo", "label": "Evening" })).unwrap();
    core.runtime.block_on(core.client.call::<api::accounts::Add>(&account)).unwrap();
    core.conversation("A choice", "Hello");
    let mut window = core.window();
    window.click("A choice");
    window.see("Hello");
    // The agent's own login goes without its name.
    let alone = window.harness.get_by_role_and_label(Role::Button, "Model: Echo").rect().width();
    window.click("Model: Echo");
    window.see("Echo, Switch account");
    window.gone("Evening");
    window.click("Echo, Switch account");
    window.take(Role::CheckBox, "Evening");
    window.see("Model: Echo, Evening");
    window.see("Echo, Evening, Switch account");
    window.gone("Default");
    // A narrow box still says it: effort and permission give up their words first.
    window.harness.set_size(egui::vec2(820.0, 733.0));
    window.harness.run_steps(4);
    let named = window.harness.get_by_role_and_label(Role::Button, "Model: Echo, Evening").rect().width();
    assert!(named > alone + 30.0, "{named} against {alone}");
}

/// The box stands by its own height there, and must not have every frame drawn again.
#[test]
fn a_new_conversation_at_rest_is_drawn_once_a_frame() {
    let Some(core) = Core::paced("once", 0) else { return };
    core.conversation("One", "Hello");
    let mut window = core.window();
    window.click("One");
    window.click("New conversation");
    window.see("Start a conversation in");
    for wide in [1280.0, 1111.0, 1024.0, 947.0, 820.0] {
        window.harness.set_size(egui::vec2(wide, 733.0));
        window.harness.run_steps(4);
        let before = window.harness.ctx.cumulative_pass_nr();
        window.harness.run_steps(3);
        assert_eq!(window.harness.ctx.cumulative_pass_nr() - before, 3, "{wide} wide");
    }
}

#[test]
fn the_arrows_go_through_a_menu_and_leave_the_box_alone() {
    let Some(core) = Core::paced("arrows", 0) else { return };
    let thread = core.conversation("By hand", "Said before");
    core.rests(thread);
    let mut window = core.window();
    window.click("By hand");
    window.see("Worked for");
    window.click("Permission: Ask first");
    window.see("Edit freely");
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.until("the last line", |window| window.get_by_role_and_label(Role::RadioButton, "Ask first").is_focused());
    window.key(Modifiers::NONE, Key::ArrowUp);
    window
        .until("the one before", |window| window.get_by_role_and_label(Role::RadioButton, "Edit freely").is_focused());
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Permission: Edit freely");
    window.until("the box, which has the keyboard and nothing of before", |window| {
        let field = window.get_by_role(Role::MultilineTextInput);
        field.is_focused() && field.value().unwrap_or_default().is_empty()
    });
}

#[test]
fn what_is_under_the_box_stands_apart_however_narrow_the_window_is() {
    let Some(core) = Core::start("narrow") else { return };
    let thread = core.conversation("A choice", "/context 1700\nHello");
    core.rests(thread);
    let mut window = core.window();
    window.click("A choice");
    window.see("Hello");
    window.until("how full it is", |window| window.query_by_label_contains("Context: 15% left").is_some());
    window.harness.get_by_role(Role::MultilineTextInput).type_text("More");
    window.see("Send");
    for wide in [1280.0, 900.0, 760.0, 680.0, 620.0] {
        window.harness.set_size(egui::vec2(wide, 700.0));
        window.harness.run_steps(3);
        let button = |name| kittest::By::new().role(Role::Button).label_contains(name);
        let place = |name| window.harness.get(button(name)).rect();
        let choices = ["Model: Echo", "Effort: High", "Permission: Ask first"];
        let all = [&["Add to the message"], &choices[..], &["Context: 15% left", "Send"]].concat();
        for two in all.windows(2) {
            let (left, right) = (place(two[0]).right(), place(two[1]).left());
            assert!(left <= right, "{wide} wide: {} ends at {left}, {} begins at {right}", two[0], two[1]);
        }
    }
}

/// A tall text puts the top of the box far from the row under it.
#[test]
fn a_card_stands_right_over_its_control_however_tall_the_box_is() {
    let Some(core) = Core::paced("over-control", 0) else { return };
    core.conversation("A long prompt", "Hello");
    let mut window = core.window();
    window.click("A long prompt");
    window.see("Hello");
    let cards =
        [("Permission: Ask first", Role::RadioButton, "Edit freely"), ("Add to the message", Role::Button, "Commands")];
    // From a line of the card to the control that opened it.
    let apart = |window: &mut Window| {
        cards.map(|(control, kind, inside)| {
            window.click(control);
            window.until(inside, |window| window.query_by_role_and_label(kind, inside).is_some());
            window.wait();
            let control = window.harness.get_by_role_and_label(Role::Button, control).rect();
            let line = window.harness.get_by_role_and_label(kind, inside).rect();
            window.harness.key_press(Key::Escape);
            window.harness.step();
            window.gone(inside);
            control.top() - line.bottom()
        })
    };
    let tall = |window: &Window| window.harness.get_by_role(Role::MultilineTextInput).rect().height();
    let (short, before) = (apart(&mut window), tall(&window));
    let words = "A few words that fill the line of the box. ".repeat(30);
    window.harness.get_by_role(Role::MultilineTextInput).type_text(&words);
    window.wait();
    assert!(tall(&window) > before + 60.0, "{} after {before}", tall(&window));
    let long = apart(&mut window);
    for (short, long) in short.into_iter().zip(long) {
        assert!(short >= 0.0 && (short - long).abs() < 1.0, "{long} over the control, and {short} in a small box");
    }
}

#[test]
fn a_favorite_whose_model_was_renamed_resolves_through_its_alias() {
    let started = Core::among("favorite-alias", 0, |folder| {
        let profile = json!({
            "executable": [{ "kind": "file", "value": super::program().unwrap() }],
            "isolation": {},
        });
        let models = json!([
            { "id": "echo", "name": "Echo", "default": true },
            {
                "id": "gemini-4-neon",
                "name": "Gemini 4 Neon",
                "effort": {
                    "default": "high",
                    "levels": [
                        { "id": "high", "label": "High" },
                        { "id": "xhigh", "label": "Extra high" },
                    ],
                },
                "aliases": [
                    { "id": "gemini-4-neon-xhigh", "effort": "xhigh" },
                    { "id": "gemini-4-neon-high", "effort": "high" },
                ],
            },
        ]);
        let agent = json!({
            "schemaVersion": 1, "id": "aliaser", "name": "Aliaser", "shortName": "Aliaser", "protocol": "echo",
            "models": models,
            "capabilities": { "approvals": true, "hooks": false, "checkpoint": false, "images": true,
                "planMode": false, "resume": true },
            "auth": { "kind": "none", "session": [] },
            "roots": ["{isolationDir}"],
            "profiles": { std::env::consts::OS: profile },
        });
        let path = folder.join("data/providers/aliaser.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec(&agent).unwrap()).unwrap();
        vec![]
    });
    let Some(core) = started else { return };
    // A thread stored directly under an alias ID without an explicit effort still shows the alias effort.
    let project = core.does::<api::projects::Add>(json!({ "path": core.folder.join("site") })).id;
    let accounts = core.does::<api::accounts::List>(json!({}));
    let account = accounts.iter().find(|account| account.provider_id == "aliaser").unwrap().id;
    core.does::<api::threads::Create>(json!({
        "projectId": project, "title": "Aliased thread", "providerId": "aliaser",
        "accountId": account, "model": "gemini-4-neon-xhigh", "permissionMode": "default",
    }));
    let stars = json!([
        { "providerId": "aliaser", "model": { "id": "gemini-4-neon-xhigh", "name": "Gemini 4 Neon (XHigh)" } },
        { "providerId": "aliaser", "model": { "id": "gemini-4-neon", "name": "Gemini 4 Neon" } },
        { "providerId": "aliaser", "model": { "id": "gemini-4-neon-high", "name": "Gemini 4 Neon (High)" } },
    ]);
    core.call::<settings::Set>(json!({ "modelFavorites": { "at": 1, "items": stars } }));
    let mut window = core.window();
    window.see("Start a conversation");
    // Initial draft inherits the last thread's aliased choice and resolves both its name and alias effort.
    window.see("Model: Gemini 4 Neon");
    window.see("Effort: Extra high");

    // Re-picking the canonical model from its provider list keeps the alias effort instead of dropping to High.
    window.click("Model: Gemini 4 Neon");
    window.see("Favorites");
    window.click("Aliaser");
    window.click("Gemini 4 Neon");
    window.see("Model: Gemini 4 Neon");
    window.see("Effort: Extra high");

    // Switch to Echo on the draft so picking the aliased favorite exercises a real model change.
    window.click("Model: Gemini 4 Neon");
    window.see("Favorites");
    window.click("Echo");
    window.harness.get_all_by_label("Echo").last().unwrap().click();
    window.harness.step();
    window.see("Model: Echo");

    // The aliased favorite resolves to the canonical model and is selectable, never marked Unavailable.
    window.click("Model: Echo");
    window.see("Favorites");
    window.see("Gemini 4 Neon");
    window.gone("Unavailable");
    window.harness.get_all_by_label("Gemini 4 Neon").next().unwrap().click();
    window.harness.step();
    window.see("Model: Gemini 4 Neon");
    window.see("Effort: Extra high");

    // Unstarring the canonical model from its provider list clears both the canonical entry and its default-effort alias in one click.
    window.click("Model: Gemini 4 Neon");
    window.see("Favorites");
    window.click("Aliaser");
    window.see("Remove from favorites");
    window.click("Remove from favorites");
    window.until("canonical and default-effort alias removed together", |_| {
        let kept = core.settings();
        let ids: Vec<_> = kept.model_favorites.items.0.iter().map(|item| item.model.id.0.as_str()).collect();
        ids == ["gemini-4-neon-xhigh"]
    });
    window.key(Modifiers::NONE, Key::Escape);

    // Opening the thread stored under the xhigh alias with no explicit effort displays Extra high, not the default High.
    window.click("Aliased thread");
    window.see("Model: Gemini 4 Neon");
    window.see("Effort: Extra high");

    // A disabled provider's favorite is hidden; an unavailable agent's favorite shows Unavailable and explains on click.
    let later = json!([
        { "providerId": "aliaser", "model": { "id": "gemini-4-neon-xhigh", "name": "Gemini 4 Neon (XHigh)" } },
        { "providerId": "claude", "model": { "id": "claude-old", "name": "Claude Old" } },
    ]);
    core.call::<settings::Set>(json!({ "modelFavorites": { "at": Time::now().0 + 60_000, "items": later } }));
    core.call::<api::providers::SetEnabled>(json!({ "providerId": "aliaser", "enabled": false }));
    window.click("Model: Gemini 4 Neon");
    window.see("Favorites");
    window.see("Claude Old");
    window.see("Unavailable");
    window.gone("Gemini 4 Neon");
    window.click("Claude Old");
    window.see("This agent is not available on this machine.");
}
