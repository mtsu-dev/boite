//! A mochi that goes to live on another machine. Both are on this one, and hear each other on its loopback.

use super::{Core, Window};
use api::{
    group::{Create, Get as Grouped, Invite, Join},
    mochis::Get,
    questions,
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;
use serde_json::json;

/// Two machines of one group, the first with a mochi. The other goes by the same name, and by a number after it.
fn pair(name: &str) -> Option<(Core, Core, String)> {
    let near = Core::paced(&format!("{name}-near"), 0)?;
    let far = Core::paced(&format!("{name}-far"), 0)?;
    near.call::<Create>(json!({ "name": "Home" }));
    let invite = near.call::<Invite>(json!({})).invite;
    let group = far.call::<Join>(json!({ "invite": invite }));
    while near.call::<Grouped>(json!({})).unwrap().cores.len() < 2 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let there = format!("{} (2)", group.cores[0].name);
    near.mochi("Ada", None);
    Some((near, far, there))
}

impl Core {
    fn has(&self, name: &str) -> bool {
        self.call::<Get>(json!({})).profiles.iter().any(|one| one.own.name == name)
    }
}

impl Window<'_> {
    /// Chooses a machine in the settings of the mochi, which only asks.
    fn sends(&mut self, there: &str) {
        let line = |window: &egui_kittest::Harness<app::App>| {
            window.query_all_by_role(Role::Button).find_map(|button| {
                let label = egui_kittest::kittest::NodeT::accesskit_node(&button).label()?;
                label.starts_with("Machine: ").then_some(label)
            })
        };
        self.until("where it lives", |window| line(window).is_some());
        let line = line(&self.harness).unwrap();
        self.reach(&line);
        self.tick(there);
        self.see(&format!("Move Ada to {there}?"));
    }
}

#[test]
fn one_at_work_leaves_after_its_turn_unless_it_is_kept() {
    let Some((near, far, there)) = pair("leaves-later") else { return };
    let mut window = near.window();
    window.press("Ada, Done");
    window.see("Actions of Ada");
    window.write("/ask Thursday or Friday?");
    window.see("Ada, Needs you, Answer: Thursday or Friday?");
    window.press("Ada's settings");
    // What goes and what stays is said, and nothing is done yet.
    window.sends(&there);
    window.see("Ada is working: it moves to");
    window.see("Its whole brain goes to");
    window.click("Cancel");
    window.sends(&there);
    window.click("Move after this turn");
    let leaves = format!("Moves to {there} after this turn");
    window.see(&leaves);
    window.reach("Cancel move");
    window.gone(&leaves);
    window.sends(&there);
    window.click("Move after this turn");
    window.see(&leaves);
    assert!(near.has("Ada") && !far.has("Ada"));
    // Its turn ends, and it goes. Its settings close, for they are no longer here.
    let asked = near.call::<questions::List>(json!({})).remove(0);
    let answer = json!({ "threadId": asked.thread_id, "questionId": asked.id, "optionIds": [], "text": "Friday" });
    near.call::<questions::Answer>(answer);
    window.until("where it went", |_| far.has("Ada") && !near.has("Ada"));
    window.until("the end of its settings", |window| {
        window.query_by_role_and_label(Role::Button, "Back to the conversation").is_none()
    });
}

#[test]
fn one_at_rest_goes_from_its_menu() {
    let Some((near, far, there)) = pair("leaves-now") else { return };
    let mut window = near.window();
    window.press("Ada, Done");
    window.see("Actions of Ada");
    // The machines are asked for when the menu opens.
    window.click("Actions of Ada");
    window.click("Move to a machine");
    window.click(&there);
    window.see(&format!("Move Ada to {there}?"));
    window.key(Modifiers::NONE, Key::Escape);
    window.gone(&format!("Move Ada to {there}?"));
    assert!(near.has("Ada") && !far.has("Ada"));
    window.click("Actions of Ada");
    window.click("Move to a machine");
    window.click(&there);
    window.press("Move");
    window.until("where it went", |_| far.has("Ada") && !near.has("Ada"));
}
