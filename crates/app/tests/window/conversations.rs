//! What a person does with their conversations: they begin one, talk in it, answer what it asks, find it and put it away.

use super::{App, Core, Harness};
use egui::{Key, Modifiers, OutputCommand, accesskit::Role};
use egui_kittest::kittest::{NodeT, Queryable};
use std::fs;

#[test]
fn a_person_looks_at_the_subagents_of_a_conversation() {
    let Some(core) = Core::paced("crew", 60) else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn Count_the_station --title Station\nI wait for it");
    let mut window = core.window();
    // Its chip shows them under it, and its menu opens what the panel tells of each.
    window.click("1 subagent at work");
    window.see("Station");
    window.click("Conversation actions");
    window.click("Subagents");
    window.see("Result");
    window.press("Station");
    window.see("You are a Boite subagent");
}

#[test]
fn a_person_opens_a_conversation_and_talks_in_it() {
    let Some(core) = Core::start("talk") else { return };
    core.conversation("Rewrite the parser", "The first words");
    core.conversation("Another one", "Something else");
    let mut window = core.window();
    window.click("Rewrite the parser");
    window.see("The first words");
    window.ask("How long does it take?");
    // The one below in the list, by its key, then back.
    window.key(Modifiers::ALT, Key::ArrowDown);
    window.see("Something else");
    window.key(Modifiers::ALT, Key::ArrowUp);
    window.see("The first words");
}

#[test]
fn a_person_answers_what_the_agent_asks() {
    let Some(core) = Core::start("asks") else { return };
    core.conversation("Which database?", "/ask Which one should it use?");
    let mut window = core.window();
    window.click("Which database?");
    // Its words are those of the prompt too.
    window.see("Skip question");
    window.write("SQLite");
    window.gone("Which one should it use?");
    window.see("SQLite");
}

#[test]
fn a_person_allows_a_command_where_it_is_asked() {
    let Some(core) = Core::start("allow") else { return };
    core.conversation("Something else", "The one in view");
    core.conversation("Clean the cache", "/allow rm -rf target/tmp");
    let mut window = core.window();
    window.click("Something else");
    window.see("The one in view");
    // The list and the project say that something waits, and the answer is given in the conversation.
    window.see("site: 1 need you");
    window.until("the state of the row", |window| {
        let row = window.get_by_role_and_label(Role::Button, "Clean the cache");
        row.accesskit_node().description().is_some_and(|said| said.contains("Needs you"))
    });
    assert!(window.harness.query_by_label("Allow once").is_none());
    window.click("Clean the cache");
    window.until("the command, without its tool", |window| {
        window.query_all_by_label("rm -rf target/tmp").next().is_some()
    });
    window.click("Allow once");
    window.gone("Allow once");
    window.gone("site: 1 need you");
}

#[test]
fn a_person_reads_what_another_conversation_asks_while_the_window_is_open() {
    let Some(core) = Core::start("asks_elsewhere") else { return };
    core.conversation("The one in view", "Hello");
    let mut window = core.window();
    window.click("The one in view");
    window.see("Hello");
    core.conversation("Paint the shed", "/ask Which colour?");
    window.key(Modifiers::COMMAND, Key::K);
    window.until("what it asks", |window| {
        let mut rows = window.query_all_by_role_and_label(Role::Button, "Paint the shed");
        rows.any(|row| row.accesskit_node().description().is_some_and(|said| said == "Answer: Which colour?"))
    });
}

#[test]
fn what_is_done_leaves_the_list_and_its_count_brings_it_back() {
    let Some(core) = Core::start("done") else { return };
    core.conversation("The first", "Hello");
    core.conversation("The other one", "Good evening");
    let mut window = core.window();
    window.click("The first");
    window.gone("Stop");
    window.click("The other one");
    window.see("Good evening");
    window.gone("Stop");
    window.hover("The first");
    window.click("Mark done");
    window.click("site: 1 done");
    window.see("The first");
    window.click("site: 1 done");
    window.gone("The first");
}

#[test]
fn a_person_stops_an_answer_and_begins_a_conversation() {
    let Some(core) = Core::start("stop") else { return };
    core.conversation("A slow one", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.click("A slow one");
    window.click("Stop");
    window.gone("Stop");
    window.click("New conversation");
    window.see("Start a conversation in");
    window.write("A new subject");
    window.until("the answer", |window| window.query_all_by_label_contains("A new subject").count() > 2);
}

#[test]
fn a_person_finds_a_conversation_by_what_was_said() {
    let Some(core) = Core::start("search") else { return };
    let parser = core.conversation("Rewrite the parser", "The word is pamplemousse");
    // The window asks once, and the core finds what is written by then.
    core.rests(parser);
    core.conversation("Another one", "Something else");
    let mut window = core.window();
    window.click("Another one");
    window.see("Something else");
    window.key(Modifiers::COMMAND, Key::K);
    window.harness.step();
    window.harness.step();
    window.harness.get_by_role(Role::TextInput).type_text("pamplemousse");
    // Both were in the list before. The title of the open conversation is a button too.
    window.until("only that conversation", |window| {
        let shown = |name| window.query_all_by_role_and_label(Role::Button, name).count();
        (shown("Rewrite the parser"), shown("Another one")) == (2, 2)
    });
    window.harness.key_press(Key::Enter);
    window.harness.step();
    window.see("The word is pamplemousse");
    // By a word of its title and the name of its project.
    window.key(Modifiers::COMMAND, Key::K);
    window.harness.step();
    window.harness.step();
    window.harness.get_by_role(Role::TextInput).type_text("site another");
    window.until("the other one alone", |window| {
        let shown = |name| window.query_all_by_role_and_label(Role::Button, name).count();
        // It is the open one now, and the search has no line for it.
        (shown("Rewrite the parser"), shown("Another one")) == (2, 2)
    });
}

#[test]
fn a_person_adds_a_first_folder_and_begins_there() {
    let Some(core) = Core::start("first") else { return };
    fs::create_dir_all(core.folder.join("house/garden")).unwrap();
    let mut window = core.window();
    window.see("Project: Drafts");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("What is in there?");
    window.harness.step();
    window.click("Work in a folder of mine");
    window.see("Choose this folder");
    window.click("house");
    window.click("garden");
    window.gone("garden");
    window.click("Choose this folder");
    window.see("Project: garden");
    window.until("what was written", |window| {
        window.get_by_role(Role::MultilineTextInput).value().as_deref() == Some("What is in there?")
    });
    window.harness.key_press(Key::Enter);
    window.until("the answer", |window| window.query_all_by_label_contains("What is in there?").count() > 2);
}

#[test]
fn a_person_answers_a_command_with_a_key() {
    let Some(core) = Core::start("keys") else { return };
    core.conversation("Clean the cache", "/allow rm -rf target/tmp\n/allow rm -rf target");
    let mut window = core.window();
    window.click("Clean the cache");
    let asks = |command: &str| {
        let command = command.to_string();
        move |window: &Harness<App>| window.query_all_by_label(&command).next().is_some()
    };
    window.until("the first command", asks("rm -rf target/tmp"));
    window.see("Allow once");
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the second one", asks("rm -rf target"));
    // What is written is an answer of its own, and the key sends it.
    window.see("Allow once");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Allow once");
    window.see("denied");
    window.see("allowed");
}

#[test]
fn a_person_copies_a_conversation_in_markdown() {
    let Some(core) = Core::start("export") else { return };
    core.conversation("Rewrite the parser", "The first words");
    let mut window = core.window();
    window.click("Rewrite the parser");
    window.see("The first words");
    window.click("Conversation actions");
    window.click("Folder and branch");
    window.click("Export");
    window.click("Copy Markdown");
    window.until("the text in the clipboard", |window| {
        let copied = window.output().platform_output.commands.iter().find_map(|command| match command {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        copied.is_some_and(|text| text.starts_with("# Rewrite the parser\n") && text.contains("\nThe first words\n"))
    });
}

#[test]
fn a_draft_is_marked_before_its_conversation_is_opened() {
    let Some(core) = Core::start("unsent") else { return };
    core.conversation("With a draft", "The first words");
    core.conversation("The one in view", "Something else");
    let mut window = core.window();
    window.click("With a draft");
    window.see("The first words");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Not sent yet");
    window.wait();
    window.click("The one in view");
    window.see("Something else");
    window.wait();
    drop(window);
    let mut window = core.window();
    window.until("the mark of the draft", |window| {
        let row = window.query_by_role_and_label(Role::Button, "With a draft");
        row.is_some_and(|row| row.accesskit_node().description().is_some_and(|said| said.contains("Unsent draft")))
    });
}
