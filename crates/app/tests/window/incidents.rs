//! What went wrong in the projects, on its page.

use super::{Core, Window};
use api::{
    Empty,
    incidents::{Create, CreateParams, Incident, IncidentStatus, List, ListParams, Priority, Scope},
    projects, settings,
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, Queryable};
use serde_json::json;

impl Core {
    fn scope(&self) -> Scope {
        let known = self.runtime.block_on(self.client.call::<projects::List>(&Empty {})).unwrap();
        Scope { project_id: Some(known[0].id), thread_id: None }
    }

    pub(super) fn report(&self, title: &str, priority: Priority) {
        let (scope, title, priority) = (self.scope(), title.into(), Some(priority));
        let params = CreateParams { scope, title, priority, ..CreateParams::default() };
        self.runtime.block_on(self.client.call::<Create>(&params)).unwrap();
    }

    pub(super) fn incidents(&self) -> Vec<Incident> {
        let params = ListParams { scope: self.scope(), ..ListParams::default() };
        self.runtime.block_on(self.client.call::<List>(&params)).unwrap().incidents
    }
}

#[test]
fn a_person_reports_what_is_wrong_and_says_how_it_was_fixed() {
    let Some(core) = Core::start("incidents") else { return };
    let thread = core.conversation("The build", "Say something");
    core.rests(thread);
    let mut window = core.window();
    window.switch("Incidents");
    window.click("Incidents");
    window.see("Nothing is broken right now");
    window.click("New incident");
    window.fill("What is wrong?", "The build fails");
    window.fill("Tags, separated by spaces", "CI, build");
    window.click("Report it");
    // It opens beside the list.
    window.see("Take it");
    let made = core.incidents();
    assert_eq!((made.len(), &*made[0].title, made[0].priority), (1, "The build fails", Priority::P2));
    assert_eq!(made[0].tags, ["ci", "build"]);
    window.click("Take it");
    window.see("Let it go");
    window.click("Resolve");
    let how = "How was it fixed?";
    window.until(how, |window| window.query_by_role_and_label(Role::MultilineTextInput, how).is_some());
    window.harness.get_by_role_and_label(Role::MultilineTextInput, how).focus();
    window.harness.get_by_role_and_label(Role::MultilineTextInput, how).type_text("Too short");
    window.harness.step();
    window.see("At least 10 characters");
    window.harness.get_by_role_and_label(Role::MultilineTextInput, how).type_text(", so pinned the version");
    window.harness.step();
    window.click("Mark resolved");
    window.see("Reopen");
    let done = core.incidents();
    assert_eq!(done[0].status, IncidentStatus::Resolved);
    assert!(done[0].resolution.as_ref().unwrap().text.contains("pinned the version"));
    // A step back leaves the one that was open, then the page.
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Reopen");
    window.part("Resolved  1");
    window.press("!1 The build fails");
    window.see("Reopen");
}

#[test]
fn an_incident_that_an_agent_reports_shows_at_once() {
    let Some(core) = Core::start("reported") else { return };
    let thread = core.conversation("The tests", "Say something");
    core.rests(thread);
    let mut window = core.window();
    window.switch("Incidents");
    window.click("Incidents");
    window.see("Nothing is broken right now");
    core.report("A slow test", Priority::P3);
    core.report("Nothing starts", Priority::P0);
    window.see("2 active");
    window.see("1 urgent");
    let top = |window: &Window, name: &str| window.harness.get_by_role_and_label(Role::Button, name).rect().top();
    assert!(top(&window, "!2 Nothing starts") < top(&window, "!1 A slow test"));
    // The keys walk through the list.
    window.key(Modifiers::NONE, Key::J);
    window.key(Modifiers::NONE, Key::J);
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the slow one", |window| window.query_by_label("A slow test").is_some());
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("A slow test");
    window.press("P3");
    window.gone("!2 Nothing starts");
    window.press("P3");
    window.fill("Search: words, !12, p0", "starts");
    window.gone("!1 A slow test");
    window.see("!2 Nothing starts");
}

#[test]
fn what_a_person_began_to_say_stays_where_they_said_it() {
    let Some(core) = Core::start("half-said") else { return };
    let thread = core.conversation("The build", "Say something");
    core.rests(thread);
    let mut window = core.window();
    window.switch("Incidents");
    core.report("The build fails", Priority::P2);
    core.report("The tests fail", Priority::P2);
    window.click("Incidents");
    window.press("!1 The build fails");
    window.click("Resolve");
    window.fill("How was it fixed?", "Pinned the version of the compiler");
    // The other one is asked for its own reason, and Escape leaves it at once.
    window.press("!2 The tests fail");
    window.see("Take it");
    window.gone("Mark resolved");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Take it");
    // What is reported meanwhile is still there after a look elsewhere.
    window.click("New incident");
    window.fill("What is wrong?", "The door is stuck");
    // It is under what is being written, and the page glides there.
    let row = "!1 The build fails";
    window.harness.query_all(By::new().role(Role::Button).label_contains(row)).last().unwrap().scroll_to_me();
    window.harness.run_steps(30);
    window.press(row);
    window.see("Mark resolved");
    let value = |window: &Window, role, name: &str| window.harness.get_by_role_and_label(role, name).value();
    let said = value(&window, Role::MultilineTextInput, "How was it fixed?");
    assert_eq!(said.as_deref(), Some("Pinned the version of the compiler"));
    window.reach("New incident");
    window.see("Report it");
    assert_eq!(value(&window, Role::TextInput, "What is wrong?").as_deref(), Some("The door is stuck"));
    // The answer to it is not lost with the page.
    window.reach("Report it");
    window.click("New conversation");
    window.see("Start a conversation in");
    window.click("Incidents");
    window.see("Take it");
    assert_eq!(core.incidents().len(), 3);
}

#[test]
fn a_project_that_comes_while_the_page_is_open_is_read_too() {
    let Some(core) = Core::start("later") else { return };
    let mut window = core.window();
    window.switch("Incidents");
    window.gone("Display options");
    window.key(Modifiers::COMMAND, Key::S);
    window.click("Incidents");
    window.see("Nothing is broken right now");
    let thread = core.conversation("The build", "Say something");
    core.rests(thread);
    core.report("The build fails", Priority::P2);
    window.see("!1 The build fails");
}

#[test]
fn a_person_takes_all_filters_off_at_once() {
    let Some(core) = Core::start("unfiltered") else { return };
    core.call::<settings::Set>(json!({ "incidents": true }));
    let thread = core.conversation("The build", "Say something");
    core.rests(thread);
    core.report("The build fails", Priority::P2);
    let mut window = core.window();
    window.click("Incidents");
    window.see("!1 The build fails");
    assert!(window.harness.query_by_label("Clear the filters").is_none());
    // The tabs and the search share the line in halves.
    let wide = |role, name| window.harness.get_by_role_and_label(role, name).rect().width();
    let (tabs, search) = (wide(Role::TabList, "Status"), wide(Role::TextInput, "Search: words, !12, p0"));
    assert!((search - tabs).abs() < 30.0, "{tabs} for the tabs, {search} for the search");
    window.click("P0");
    window.see("No incident matches");
    window.click("Agents");
    window.click("Clear the filters");
    window.see("!1 The build fails");
    window.gone("Clear the filters");
}
