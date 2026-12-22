//! The pages of what this machine is linked to: the servers of tools, and the group with its devices.

use super::{Core, Window};
use api::{Empty, group, mcp};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use std::{fs, os::unix::fs::PermissionsExt};

/// A server of two tools that has a key in its environment, and ends without it.
const SERVER: &str = r#"#!/bin/sh
test "$PAINT_KEY" = green || exit 3
while read -r line; do
  id=$(printf %s "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"paint\",\"version\":\"1\"}}}" ;;
    *'"tools/list"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"tools\":[{\"name\":\"mix\",\"inputSchema\":{\"type\":\"object\"}},{\"name\":\"dry\",\"inputSchema\":{\"type\":\"object\"}}]}}" ;;
  esac
done
"#;

impl Core {
    fn servers(&self) -> Vec<mcp::Server> {
        self.runtime.block_on(self.client.call::<mcp::List>(&Empty {})).unwrap().servers
    }

    fn group(&self) -> Option<group::Group> {
        self.runtime.block_on(self.client.call::<group::Get>(&Empty {})).unwrap()
    }
}

impl Window<'_> {
    /// Nothing of this name is left, be it a line or its field.
    fn shut(&mut self, name: &str) {
        self.until(&format!("the end of {name}"), |window| window.query_all_by_label(name).next().is_none());
    }

    fn page_of(&mut self, name: &str) {
        self.click("Settings");
        self.click(name);
    }
}

#[test]
fn a_person_adds_a_server_and_tests_it() {
    let Some(core) = Core::start("servers") else { return };
    let program = core.folder.join("paint");
    fs::write(&program, SERVER).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let mut window = core.window();
    window.page_of("MCP servers");
    window.see("Read and edit files inside a directory you choose. Needs Node.js (npx) on this machine.");
    window.reach("Add custom server");
    window.fill("Server name", "Paint");
    // What is missing is said, and nothing is sent.
    window.reach("Save");
    window.see("Fill in Command.");
    window.fill("Command", &program.display().to_string());
    window.reach("Add variable");
    window.fill("Key 1", "PAINT_KEY");
    window.flip("Secret 1");
    window.fill("Value 1", "green");
    window.reach("Save");
    window.shut("Server name");
    let made = core.servers().remove(0);
    assert!(made.enabled && made.secret_env_keys == ["PAINT_KEY"] && made.env.is_empty());
    window.reach("Test");
    window.see("mix, dry");
    // The key stays when nothing is written in its place, and goes with its line.
    window.reach("Edit");
    window.fill("Server name", "Paint shop");
    window.reach("Save");
    window.shut("Server name");
    assert_eq!(core.servers()[0].secret_env_keys, ["PAINT_KEY"]);
    window.see("Paint shop");
    window.reach("Edit");
    window.press("Remove PAINT_KEY");
    window.reach("Save");
    window.shut("Server name");
    assert!(core.servers()[0].secret_env_keys.is_empty());
    window.reach("Test");
    window.until("why it failed", |window| {
        window.query_by_label_contains("Paint shop stopped before it answered").is_some()
    });
    window.flip("Paint shop");
    window.until("the server off", |_| !core.servers()[0].enabled);
}

#[test]
fn a_person_lets_a_device_in() {
    let Some(core) = Core::start("devices") else { return };
    let mut window = core.window();
    window.page_of("Machines and updates");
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
