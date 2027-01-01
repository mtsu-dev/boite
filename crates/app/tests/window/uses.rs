//! What a mochi may use, and the domains of one that was made of others.

use crate::{Core, Window, hands::is_greyed};
use api::{MochiId, domains, mcp, merges::Merge};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
};

/// A server of this machine with a tool that only reads and one that does not say so.
fn kitchen() -> String {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = door.local_addr().unwrap().to_string();
    thread::spawn(move || door.incoming().for_each(|stream| drop(answer(stream.unwrap()))));
    address
}

fn answer(stream: TcpStream) -> std::io::Result<()> {
    let mut read = BufReader::new(stream);
    let (mut long, mut line) = (0, String::new());
    while read.read_line(&mut line)? > 2 {
        if let Some(said) = line.to_lowercase().strip_prefix("content-length:") {
            long = said.trim().parse().unwrap_or(0);
        }
        line.clear();
    }
    let mut body = vec![0; long];
    read.read_exact(&mut body)?;
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let empty = json!({ "type": "object", "properties": {} });
    let result = match asked["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": "2025-06-18", "capabilities": { "tools": {} },
            "serverInfo": { "name": "kitchen", "version": "1" },
        }),
        Some("tools/list") => json!({ "tools": [
            { "name": "look", "inputSchema": empty, "annotations": { "readOnlyHint": true } },
            { "name": "mix", "inputSchema": empty },
        ] }),
        _ => Value::Null,
    };
    let (status, said) = match asked.get("id") {
        Some(id) => (200, json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()),
        None => (202, String::new()),
    };
    let head = format!("HTTP/1.1 {status} Said\r\nContent-Type: application/json\r\nConnection: close\r\n");
    write!(read.into_inner(), "{head}Content-Length: {}\r\n\r\n{said}", said.len())
}

impl Core {
    fn connector(&self, id: MochiId) -> mcp::Connector {
        self.call::<mcp::Connectors>(json!({ "agentId": id.to_string() })).connectors.remove(0)
    }

    fn domains(&self, id: MochiId) -> Vec<domains::Domain> {
        self.call::<domains::List>(json!({ "agentId": id })).domains
    }
}

#[test]
fn a_mochi_uses_the_servers_a_person_lets_it_use() {
    let Some(core) = Core::paced("uses-servers", 0) else { return };
    let olive = core.mochi("Olive", None);
    let address = kitchen();
    let server = json!({
        "name": "Kitchen", "transport": "http", "url": format!("http://{address}/mcp?key=a-made-up-key"),
        "enabled": true, "scope": "global", "projectIds": [],
    });
    core.call::<mcp::Save>(server);
    let mut window = core.window();
    window.press("Olive, Done");
    window.press("Olive's settings");
    // Where it connects is said, and never the key that its address has.
    window.see(&format!("Connects to {address}."));
    assert!(window.harness.query_by_label_contains("a-made-up-key").is_none());
    window.see("Test it to see what it can do.");
    window.reach("Test");
    window.see("Reads 1");
    window.see("Writes 1");
    assert!(core.connector(olive).tools.is_some_and(|tools| tools.len() == 2));
    let was = core.connector(olive).on;
    window.picks(Role::Switch, "Let Olive use Kitchen");
    window.until("the other", |_| core.connector(olive).on != was);
}

impl Window<'_> {
    /// Opens the card of the first domain: each has a button of this name.
    fn edits(&mut self) {
        let first = |window: &egui_kittest::Harness<app::App>| {
            window.query_all_by_role_and_label(Role::Button, "Edit").next().map(|edit| edit.rect())
        };
        self.until("Edit", |window| first(window).is_some());
        self.harness.get_all_by_role_and_label(Role::Button, "Edit").next().unwrap().scroll_to_me();
        self.harness.run_steps(30);
        self.hit("Edit", first);
    }
}

/// Two that became one, which is open at its settings.
fn merged<'a>(core: &'a Core) -> (MochiId, Window<'a>) {
    let ids = ["Ada", "Bea"].map(|name| core.mochi(name, None));
    core.mochis_rest();
    let made = core.call::<Merge>(json!({ "agentIds": ids, "into": ids[0], "name": "Ops" }));
    let mut window = core.window();
    window.press("Ops, Done");
    window.press("Ops's settings");
    window.see("formerly Ada");
    core.mochis_rest();
    (made.agent_id, window)
}

#[test]
fn a_domain_is_changed_on_its_card_and_what_is_typed_is_never_lost() {
    let Some(core) = Core::paced("uses-domains", 0) else { return };
    let (ops, mut window) = merged(&core);
    window.see("formerly Bea");
    window.edits();
    window.fill("Rules of this domain", "Water at dawn.");
    window.reach("Save");
    window.until("the notebook", |_| core.domains(ops)[0].instructions.trim() == "Water at dawn.");
    window.until("the end of the card", |window| {
        window.query_all_by_role_and_label(Role::MultilineTextInput, "Rules of this domain").next().is_none()
    });
    // One that changed elsewhere is refused, and what was typed stays until the person lets go of it.
    window.edits();
    let now = core.domains(ops).remove(0);
    window.fill("Rules of this domain", "Water at noon.");
    core.call::<domains::Save>(json!({
        "agentId": ops, "notebook": now.entry.notebook, "expectedRevision": now.revision, "name": "Garden",
        "role": "The garden.", "instructions": now.instructions, "rules": now.rules,
    }));
    window.see("Its notebook changed since this card read it");
    assert!(is_greyed(&window.harness, "Save"));
    let typed = |window: &Window| {
        let field = window.harness.query_by_role_and_label(Role::MultilineTextInput, "Rules of this domain");
        field.and_then(|field| egui_kittest::kittest::NodeT::accesskit_node(&field).value())
    };
    assert_eq!(typed(&window).as_deref(), Some("Water at noon."));
    assert_eq!(core.domains(ops)[0].instructions.trim(), "Water at dawn.");
    window.reach("Reload");
    window.reach("Confirm: Reload");
    window.until("the notebook as it is", |window| {
        window.query_all_by_label_contains("Its notebook changed since this card read it").next().is_none()
    });
    assert_eq!(typed(&window).map(|text| text.trim().to_string()).as_deref(), Some("Water at dawn."));
    // A line that the notebook would take for a heading is not sent.
    window.fill("Rules of this domain", "## Memory");
    window.see("A field holds a heading of the notebook");
}
