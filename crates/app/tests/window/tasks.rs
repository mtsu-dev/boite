//! What a person does in the task manager: finds an agent, opens it, ends it, and looks at another machine.

use super::{App, Core};
use api::threads::ThreadStatus;
use egui::accesskit::Role;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

fn has(window: &Harness<App>, title: &str) -> bool {
    window.query_by_role_and_label(Role::Button, title).is_some()
}

#[test]
fn a_person_finds_an_agent_and_opens_it() {
    // Both are still at their answer: one that rests holds nothing, and is not listed.
    let Some(core) = Core::paced("agents", 60_000) else { return };
    for title in ["Paint the shed", "Count the birds"] {
        core.conversation(title, "Hello there my friend");
    }
    let mut window = core.window();
    window.page("Task manager");
    window.see("Agents on ");
    window.see("1 of 1 machine online");
    window.see("Updated every 2 seconds");
    window.until("both", |window| has(window, "Paint the shed") && has(window, "Count the birds"));
    window.fill("Find an agent", "birds");
    window.until("the one", |window| !has(window, "Paint the shed") && has(window, "Count the birds"));
    window.click("Clear the search");
    window.until("both again", |window| has(window, "Paint the shed"));
    window.press("Sort by usage: Most memory");
    window.take(Role::CheckBox, "Most CPU");
    window.see("Sort by usage: Most CPU");
    window.fill("Find an agent", "nobody");
    window.see("No matching agents.");
    window.click("Clear the search");
    window.reach("Paint the shed");
    window.until("the conversation", |window| window.query_by_label("Back to conversations").is_none());
    window.see("Hello there my friend");
}

#[test]
fn an_agent_ends_once_its_person_said_so_twice() {
    // It is still at its answer while the page is looked at.
    let Some(core) = Core::paced("ends", 60_000) else { return };
    let id = core.conversation("Paint the shed", "One two three four");
    let status = || core.threads().iter().find(|thread| thread.id == id).map(|thread| thread.status);
    let mut window = core.window();
    window.page("Task manager");
    window.see("running");
    window.reach("Stop processes");
    window.see("Stop every process in this conversation?");
    window.reach("Cancel");
    window.gone("Stop every process in this conversation?");
    assert_eq!(status(), Some(ThreadStatus::Running), "one press only asks");
    window.reach("Stop processes");
    window.see("Stop every process in this conversation?");
    window.reach("Stop processes");
    window.until("its end", |_| status() != Some(ThreadStatus::Running));
    window.see("Nothing is running right now.");
}

#[test]
fn a_press_on_the_card_of_a_machine_lists_its_agents() {
    let (Some(core), Some(other)) = (Core::paced("cards", 60_000), Core::paced("cards-other", 60_000)) else { return };
    core.joins(&other);
    core.calls(&other, "Attic");
    core.conversation("Here", "Hello from here my friend");
    other.conversation("There", "Hello from there my friend");
    let mut window = core.window();
    window.see("There");
    window.page("Task manager");
    window.see("2 of 2 machines online");
    window.until("the agent of this one", |window| has(window, "Here") && !has(window, "There"));
    window.reach("Show the agents on Attic");
    window.until("those of the other", |window| has(window, "There") && !has(window, "Here"));
    window.see("Agents on Attic");
    let is_picked = |window: &Harness<App>| {
        let card = window.query_by_role_and_label(Role::Button, "Show the agents on Attic");
        card.is_some_and(|card| card.accesskit_node().is_selected() == Some(true))
    };
    window.until("its card is marked", is_picked);
}
