//! What a person sees of the work of agents, and does about it.

use super::Core;
use app::App;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

#[test]
fn a_person_opens_what_an_agent_did() {
    let Some(core) = Core::start("runs") else { return };
    core.conversation("Two commands", "/tool one\n/tool two\nBoth are done");
    let mut window = core.window();
    window.click("Two commands");
    window.see("Worked for");
    assert!(window.harness.query_by_label_contains("echo one").is_none(), "nothing is open at first");
    window.steps();
    window.press("Ran 2 commands");
    assert!(window.harness.query_by_label_contains("$ echo one").is_none(), "a step is only its line");
    window.click("echo one");
    window.see("$ echo one");
    window.press("Ran 2 commands");
    window.until("the end of the steps", |window| window.query_all_by_label_contains("echo one").next().is_none());
    // One alone is counted too: what it ran is in its card.
    core.conversation("One command", "/tool three\nIt is done");
    window.click("One command");
    window.see("It is done");
    window.see("Worked for");
    assert!(window.harness.query_by_label_contains("echo three").is_none(), "nothing is open at first");
    window.steps();
    window.press("Ran 1 command");
    window.see("$ echo three");
}

#[test]
fn a_person_looks_into_the_wave_of_a_turn() {
    let Some(core) = Core::paced("wave", 1) else { return };
    core.conversation("Two commands", "/tool one\n/tool two\nBoth are done");
    let mut window = core.window();
    window.click("Two commands");
    window.see("Worked for");
    window.switch("Wave");
    // The arrows go over the steps of the wave, from its end, and Enter opens the one they are on.
    let wave = |window: &Harness<App>| window.get_by_role_and_label(Role::Slider, "The work of this turn").value();
    let there = |window: &Harness<App>| window.query_by_role_and_label(Role::Slider, "The work of this turn").is_some();
    window.until("the wave", there);
    window.harness.get_by_role_and_label(Role::Slider, "The work of this turn").focus();
    window.harness.step();
    for _ in 0..4 {
        if wave(&window.harness).as_deref() == Some("echo two") {
            break;
        }
        window.key(Modifiers::NONE, Key::ArrowLeft);
    }
    assert_eq!(wave(&window.harness).as_deref(), Some("echo two"));
    window.key(Modifiers::NONE, Key::Enter);
    window.see("$ echo two");
    window.press("Fold");
    window.until("the end of the steps", |window| window.query_by_label_contains("$ echo two").is_none());
    // Once something else was asked it is a sign, that opens as its wave and then as its steps. A thought that
    // lasts gives the second turn a sign too: this one is known by what it did.
    window.ask("What else?");
    for opens in ["Show the wave of this turn", "Show the steps"] {
        window.until(opens, |window| {
            let mut signs = window.query_all_by_label_contains("Ran 2 commands");
            signs.any(|sign| sign.accesskit_node().label().is_some_and(|label| label.ends_with(opens)))
        });
        window.press("Ran 2 commands");
    }
    window.see("echo one");
}

#[test]
fn a_person_takes_a_prompt_back_and_forks() {
    let Some(core) = Core::start("back") else { return };
    core.conversation("Take it back", "The first words");
    let mut window = core.window();
    window.click("Take it back");
    window.gone("Stop");
    window.click("Fork from here");
    window.click("Fork into a new conversation");
    // The copy opens by itself, and has the same buttons: its name is then over it too.
    window.until("the copy", |window| window.query_all_by_label("Take it back (fork)").count() == 2);
    window.click("Edit and send again from here");
    window.until("the prompt in the field", |window| {
        window.get_by_role(Role::MultilineTextInput).value().is_some_and(|text| text.contains("The first words"))
    });
}

#[test]
fn a_person_reads_what_a_turn_took_and_goes_back_to_a_prompt() {
    let Some(core) = Core::paced("rail", 1) else { return };
    let long: String = (1..=80).map(|line| format!("Line {line} of the first prompt\n")).collect();
    core.conversation("Go back up", &long);
    let mut window = core.window();
    window.click("Go back up");
    window.until("the end of the turn", |window| window.query_all_by_label_contains("Worked for").count() > 0);
    window.ask("The second prompt");
    window.until("two answers", |window| window.query_all_by_label_contains("input tokens").count() > 0);
    window.see("Go to message 2: The second prompt");
    window.press("Go to message 1: Line 1 of the first prompt");
    window.until("the first prompt again", |window| window.query_all_by_label("The second prompt").next().is_none());
}

#[test]
fn a_person_follows_a_team() {
    let Some(core) = Core::start("team") else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn Count_the_station --title Station\nI wait for it");
    let mut window = core.window();
    window.click("Count the bikes");
    // It is done, its letter came, and its card stays where it was given the work.
    window.see("Received from Station");
    window.until("the end of both turns", |window| window.query_all_by_label_contains("Worked for").count() == 2);
    // What was said since then pushed the card up.
    window.key(Modifiers::NONE, Key::PageUp);
    window.press("Station: Done");
    window.gone("Received from Station");
    window.see("Count_the_station");
    window.key(Modifiers::ALT, Key::ArrowLeft);
    // The card of the team comes a moment after what was said, and moves what is under it.
    window.see("Station: Done");
    window.click("Received from Station");
    window.gone("Received from Station");
}

#[test]
fn a_person_reads_the_score_of_a_team() {
    let Some(core) = Core::start("score") else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn /ask now? --title Station\nI wait for it");
    let mut window = core.window();
    window.click("Count the bikes");
    window.see("Station: Needs you");
    // Its question comes as a letter that the agent answers, under the score, which goes up out of view.
    window.see("in total");
    window.switch("Score");
    // What came of the command takes more lines where the folders have longer names.
    for _ in 0..3 {
        window.key(Modifiers::NONE, Key::PageUp);
        window.harness.run_steps(10);
    }
    window.press("Open the score");
    // The card and the line over the box name it too.
    window.press("Station, ");
    window.see("Given by");
}

#[test]
fn subagents_fold_with_the_chip_that_shows_them() {
    let Some(core) = Core::paced("fold", 60) else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn Count_the_station --title Station\nI wait for it");
    let mut window = core.window();
    window.click("1 subagent at work");
    window.see("Station");
    window.gone("1 subagent at work");
    window.gone("Station");
}
