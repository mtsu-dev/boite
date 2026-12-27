//! The pages of what this machine is linked to: the group with its devices, and the keys lent to agents.

use super::Core;
use api::{Empty, group, secrets};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use serde_json::json;

impl Core {
    fn group(&self) -> Option<group::Group> {
        self.runtime.block_on(self.client.call::<group::Get>(&Empty {})).unwrap()
    }
}

#[test]
fn a_person_lets_a_device_in() {
    let Some(core) = Core::start("devices") else { return };
    let mut window = core.window();
    window.page("Machines and updates");
    assert!(core.group().is_none());
    window.reach("Add a device");
    window.reach("Copy link");
    // The group is made with the first link.
    window.see("Group name");
    window.fill("Group name", "Workshop");
    window.until("its name", |_| core.group().is_some_and(|group| group.name == "Workshop"));
    window.reach("Close");
    window.gone("Copy link");
    window.until("a field that shows dots", |window| {
        window.query_by_role_and_label(Role::PasswordInput, "Link from another machine").is_some()
    });
    let Some(other) = Core::start("devices-other") else { return };
    let link = other.runtime.block_on(other.client.call::<group::AddDevice>(&Empty {})).unwrap().url;
    // To leave the field joins nothing: that gives the other machine full control, and takes the button.
    window.fill("Link from another machine", &link);
    window.wait();
    assert!(core.group().is_some_and(|group| group.name == "Workshop"));
    window.reach("Join");
    window.until("the other machine", |_| core.group().is_some_and(|group| group.cores.len() == 2));
    window.reach("Leave the group");
    window.reach("Confirm: Leave the group");
    window.until("the end of it", |_| core.group().is_none_or(|group| group.cores.len() < 2));
}

#[test]
fn a_person_takes_back_the_key_of_an_agent() {
    let Some(core) = Core::start("linked") else { return };
    let thread = core.conversation("A garden", "Hello");
    let mut window = core.window();
    core.rests(thread);
    window.page("Providers");
    // The agents come at once, and move what is under them.
    window.see("Mistral Vibe");
    let key = json!({ "threadId": thread, "values": ["green-and-long-enough"], "lifetime": "conversation" });
    let kept = core.runtime.block_on(core.client.raw("secrets.protect", &key)).unwrap();
    // It is lent with the message that names it.
    core.goes_on(thread, &format!("Use {}", kept["refs"][0].as_str().unwrap()));
    window.reach("Revoke");
    window.gone("Revoke");
    let held = core.runtime.block_on(core.client.call::<secrets::Held>(&Default::default())).unwrap();
    assert!(held.held.is_empty());
}
