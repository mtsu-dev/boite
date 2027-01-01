//! An app that an agent keeps in the panel: a person opens it, decides what it reads, and deletes it. Its page is one
//! that the system draws: `tests/page.rs` opens it.

use super::{
    Core, Window,
    speed::{frame, left_alone, told},
};
use api::{
    ThreadId,
    mochis::Get,
    panel_apps::{Ask, Create, List, PanelApp, Read, Update},
};
use app::App;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::{Value, json};
use std::time::Duration;

const DETAILS: &str = "App details";
const PENDING: &str = "Awaiting approval (1)";

/// Whether it is in front, where it can be closed.
fn tab(window: &Harness<App>, name: &str) -> bool {
    window.query_by_role_and_label(Role::Button, &format!("Close {name}")).is_some()
}

impl Core {
    fn puts_app(&self, thread: ThreadId) -> PanelApp {
        let what =
            json!({ "threadId": thread, "name": "Gift list", "mission": "Who gets which bike", "html": "<b>1</b>" });
        self.runtime.block_on(self.client.call::<Create>(&serde_json::from_value(what).unwrap())).unwrap()
    }

    fn reads_app(&self, thread: ThreadId, app: &PanelApp) -> PanelApp {
        let of = json!({ "threadId": thread, "id": app.summary.id });
        self.runtime.block_on(self.client.call::<Read>(&serde_json::from_value(of).unwrap())).unwrap()
    }

    fn app_wants(&self, thread: ThreadId, app: &PanelApp, spec: Value) {
        let of = json!({ "threadId": thread, "id": app.summary.id, "spec": spec });
        self.runtime.block_on(self.client.call::<Ask>(&serde_json::from_value(of).unwrap())).unwrap();
    }
}

impl Window<'_> {
    /// Opens the details, which a system without pages shows from the start.
    fn details(&mut self, name: &str) {
        self.see(name);
        let draws = app::web::draws();
        if draws && self.harness.query_by_label("Delete app").is_none() {
            self.click(name);
        }
    }
}

#[test]
fn a_person_decides_what_an_app_of_an_agent_reads() {
    let Some(core) = Core::paced("panel-app", 0) else { return };
    let thread = core.conversation("Keep the gifts", "Here");
    let other = core.conversation("Look at the bikes", "There");
    for thread in [thread, other] {
        core.rests(thread);
    }
    core.set(json!({ "panelApps": true }));
    let mut window = core.window();
    window.click("Keep the gifts");
    let app = core.puts_app(thread);
    // It comes by itself where it was made.
    window.until("its tab", |window| tab(window, "Gift list"));
    window.details(DETAILS);
    window.see("Who gets which bike");
    if !app::web::draws() {
        window.see(app::web::MISSING.0);
    }

    core.app_wants(thread, &app, json!({ "kind": "thread" }));
    window.details(PENDING);
    window.see("Conversation status and timestamps");
    window.click("Allow");
    window.see("Allow Gift list to read this source?");
    assert!(!core.reads_app(thread, &app).sources[0].approved, "asking allows nothing");
    window.click("Cancel");
    window.gone("Allow Gift list to read this source?");
    window.click("Allow");
    window.see("Allow Gift list to read this source?");
    window.until("two of them", |window| window.query_all_by_role_and_label(Role::Button, "Allow").count() == 2);
    window.press("Allow");
    window.see(DETAILS);
    window.see("Revoke");
    assert!(core.reads_app(thread, &app).sources[0].approved);
    // The core reads it once it may.
    window.until("what it reads", |_| core.reads_app(thread, &app).sources[0].value.is_some());

    // Once pinned, the other conversations of the project have it in the panel that is empty.
    window.click("Pin to project");
    window.see("Unpin from project");
    window.click("Look at the bikes");
    window.until("the end of its tab", |window| !tab(window, "Gift list"));
    window.click("Panel");
    window.see("Panel apps");
    window.press("Gift list");
    window.until("its tab there", |window| tab(window, "Gift list"));
    // The list of the surfaces has it too, by what it is for.
    window.click("Close Gift list");
    window.until("the end of its tab", |window| !tab(window, "Gift list"));
    // The panel closed with its last tab.
    window.click("Panel");
    window.key(Modifiers::NONE, Key::F);
    window.see("Filter the folders you opened");
    window.finds("who gets WHICH");
    window.until("its tab again", |window| tab(window, "Gift list"));

    let next =
        json!({ "threadId": thread, "id": app.summary.id, "version": 1, "name": "Gifts", "mission": "Who gives what" });
    core.runtime.block_on(core.client.call::<Update>(&serde_json::from_value(next).unwrap())).unwrap();
    window.until("its new name", |window| tab(window, "Gifts"));
    window.details(DETAILS);
    window.see("Who gives what");
    window.click("Delete app");
    window.see("Delete Gifts?");
    window.fits(&["Delete", "Cancel"]);
    window.click("Delete");
    window.until("the end of its tab", |window| !tab(window, "Gifts"));
    let left = json!({ "threadId": thread });
    assert!(
        core.runtime.block_on(core.client.call::<List>(&serde_json::from_value(left).unwrap())).unwrap().is_empty()
    );
}

/// An app in the panel with its details, or all there is of one on a system without pages: opened, scrolled, beside
/// what a person writes, and 20 s left alone.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_an_app() {
    let Some(core) = Core::paced("speed-app", 0) else { return };
    let thread = core.conversation("Keep the gifts", "Here");
    core.rests(thread);
    core.set(json!({ "panelApps": true }));
    let mut window = core.window();
    window.click("Keep the gifts");
    let app = core.puts_app(thread);
    (0..8).for_each(|_| core.app_wants(thread, &app, json!({ "kind": "thread" })));
    let mut taken = Vec::new();
    window.until("its tab", |window| tab(window, "Gift list"));
    window.see("Awaiting approval (8)");
    for _ in 0..20 {
        window.harness.get_by_role_and_label(Role::Button, "Awaiting approval (8)").click();
        (0..10).for_each(|_| frame(&mut window, &mut taken));
    }
    told("its details open and close", taken);
    let mut taken = Vec::new();
    for _ in 0..200 {
        window.harness.get_by_role(Role::MultilineTextInput).type_text("a");
        frame(&mut window, &mut taken);
    }
    told("a letter beside it", taken);
    window.harness.key_press(Key::Escape);
    left_alone(&mut window, Duration::from_secs(20));
}

/// The core has no app to say for a conversation that is over: the window does not ask, and shows no refusal.
#[test]
fn a_conversation_that_is_over_is_not_asked_for_its_apps() {
    let Some(core) = Core::paced("panel-app-over", 0) else { return };
    let over = core.conversation("Finished work", "Here");
    let other = core.conversation("Look at the bikes", "There");
    for thread in [over, other] {
        core.rests(thread);
    }
    let mut window = core.window();
    window.click("Finished work");
    window.see("Here");
    core.does::<api::threads::Archive>(json!({ "threadId": over, "archived": true }));
    window.see("This conversation is ");
    // The window asks for the apps of the conversation on screen once they are turned on.
    core.set(json!({ "panelApps": true }));
    window.wait();
    window.click("Look at the bikes");
    core.puts_app(other);
    // What the core refused before that was told by now.
    window.until("its tab", |window| tab(window, "Gift list"));
    let refused = window.harness.query_all_by_label_contains("expected an active conversation").count();
    assert_eq!(refused, 0);
}

/// The conversation of a mochi is in no project: its app comes there too, without what is said of a project.
#[test]
fn an_app_of_a_mochi_comes_beside_its_conversation() {
    let Some(core) = Core::paced("panel-app-mochi", 0) else { return };
    core.mochi("Olive", None);
    core.mochis_rest();
    let thread = core.call::<Get>(json!({})).sessions[0].thread_id;
    core.set(json!({ "panelApps": true }));
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Actions of Olive");
    let app = core.puts_app(thread);
    window.until("its tab", |window| tab(window, "Gift list"));
    core.app_wants(thread, &app, json!({ "kind": "file", "path": "gifts.json" }));
    window.details(PENDING);
    window.see("File of this conversation");
    window.see("Delete app");
    assert!(window.harness.query_by_label("Pin to project").is_none());
    // The list of the surfaces has it once its tab is closed.
    window.click("Close Gift list");
    window.until("the end of its tab", |window| !tab(window, "Gift list"));
    window.finds("who gets WHICH");
    window.until("its tab again", |window| tab(window, "Gift list"));
}
