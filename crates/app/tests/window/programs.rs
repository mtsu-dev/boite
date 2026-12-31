//! What a person does with programs of the test: an agent, a server of tools. They are scripts of `sh`, so these tests
//! run where there is one.

#[path = "glance.rs"]
mod glance;

use super::{Core, Window, givesup::signer, settings::write};
use api::{Empty, accounts, mcp, providers, settings::ProxyMode};
use egui::{MissingGlyphPolicy, accesskit::Role};
use egui_kittest::kittest::{By, Queryable};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::Path,
    thread,
};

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
}

impl Window<'_> {
    /// Nothing of this name is left, be it a line or its field.
    fn shut(&mut self, name: &str) {
        self.until(&format!("the end of {name}"), |window| window.query_all_by_label(name).next().is_none());
    }
}

/// A program of the test, in the place of one that a person would have.
pub fn script(file: &Path, what: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, format!("#!/bin/sh\n{what}\n")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

const CODEX: &str = r#"
while read -r line; do
  id=$(printf %s "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *rateLimits/read*)
      while [ -f "$CODEX_HOME/hold" ]; do sleep 0.1; done
      echo "{\"id\":$id,\"result\":$(cat "$CODEX_HOME/limits.json")}" ;;
    *ResetCredit/consume*)
      echo one >> "$CODEX_HOME/spent"
      while [ ! -f "$CODEX_HOME/go" ]; do sleep 0.1; done
      echo "{\"id\":$id,\"result\":{\"outcome\":\"reset\"}}" ;;
    *initialize\"*) echo "{\"id\":$id,\"result\":{}}" ;;
    *model/list*) echo "{\"id\":$id,\"result\":{\"data\":[{\"id\":\"gpt-6\"}]}}" ;;
  esac
done"#;

/// A core beside a Codex with 40% of its week left, and two resets that wait for a file.
pub fn codex(name: &str) -> Option<Core> {
    // The internet is a port where nothing listens.
    codex_on(name, "127.0.0.1:9".into())
}

/// The same, with what stands at this address for the internet.
pub fn codex_on(name: &str, web: String) -> Option<Core> {
    let core = Core::among(name, 15, |folder| {
        let at = folder.join(".codex");
        script(&folder.join("bin/codex"), CODEX);
        write(&at.join("auth.json"), &json!({}));
        let window = |used: u32, minutes: u32| json!({ "usedPercent": used, "windowDurationMins": minutes, "resetsAt": 4_070_908_800_i64 });
        let reset =
            |id: &str| json!({ "id": id, "status": "available", "resetType": "codexRateLimits", "expiresAt": null });
        let limits = json!({
            "rateLimits": { "primary": window(100, 300), "secondary": window(60, 10080) },
            "rateLimitResetCredits": { "availableCount": 2, "credits": [reset("one"), reset("two")] },
        });
        write(&at.join("limits.json"), &limits);
        let path = format!("{}:/usr/bin:/bin", folder.join("bin").display());
        // The agent is the one put here.
        let home = at.display().to_string();
        vec![("BOITE_HOST_AGENTS", "1".into()), ("CODEX_HOME", home), ("PATH", path), ("BOITE_WEB", web)]
    })?;
    // The core also looks where agents are put on this system, and the computer that runs the tests may have some.
    for agent in core.agents().into_iter().filter(|agent| !["codex", "echo"].contains(&&*agent.id)) {
        core.call::<providers::SetEnabled>(json!({ "providerId": agent.id, "enabled": false }));
    }
    Some(core)
}

#[test]
fn a_person_reads_what_is_left_of_a_subscription() {
    let Some(core) = codex("limits") else { return };
    core.quiet("site", 0);
    let mut window = core.window();
    // The gauge is named after the account once the core has read it, which can come before the first click.
    window.press("Default, Weekly: 40% left");
    window.press("Default: 40% left");
    window.harness.run_steps(2);
    window.see("Weekly: 40% left");
    window.see("5 hours: 0% left");
    window.click("Limits page");
    window.see("Resume conversations after a usage limit");
}

#[test]
fn a_person_signs_in_to_an_agent() {
    let started = Core::among("accounts", 15, |folder| {
        let signs = folder.join("signs");
        let login = r#"
            echo "Open https://agent.example/oauth?state=1"
            read code
            test "$code" = right || { echo "Wrong code"; exit 3; }
            echo "{}" > "$HERMES_HOME/auth.json""#;
        script(&signs, login);
        signer(folder, &signs);
        Vec::new()
    });
    let Some(core) = started else { return };
    let mut window = core.window();
    window.signer();
    let code = "Code or address the page ends on";
    window.until(code, |window| window.query_by_role_and_label(Role::PasswordInput, code).is_some());
    let field = window.harness.get_by_role_and_label(Role::PasswordInput, code);
    field.focus();
    field.type_text("right");
    window.harness.step();
    window.key(egui::Modifiers::NONE, egui::Key::Enter);
    window.see("Add another account");
    window.wait();
    let accounts = core.runtime.block_on(core.client.call::<accounts::List>(&Empty {})).unwrap();
    let signed = accounts.iter().find(|account| account.provider_id == "signer").unwrap();
    assert_eq!(signed.status, accounts::AccountStatus::Ok);
}

#[test]
fn a_person_adds_a_server_and_tests_it() {
    let Some(core) = Core::start("servers") else { return };
    let program = core.folder.join("paint");
    fs::write(&program, SERVER).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let mut window = core.window();
    window.page("MCP Servers");
    window.see("Read and edit files inside a directory you choose.");
    window.see("Needs Node.js (npx) on this machine.");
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
    window.press("2 tools");
    window.see("mix");
    window.see("dry");
    // The key stays when nothing is written in its place, and goes with its line.
    window.reach("Edit");
    window.fill("Server name", "Paint shop");
    window.reach("Save");
    window.shut("Server name");
    assert_eq!(core.servers()[0].secret_env_keys, ["PAINT_KEY"]);
    window.see("Paint shop");
    window.reach("Edit");
    window.reach("Remove PAINT_KEY");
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
fn a_person_adds_an_agent_by_its_command() {
    let Some(core) = Core::start("local") else { return };
    let program = core.folder.join("gardener");
    fs::write(&program, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let mut window = core.window();
    window.page("Providers");
    // The agents come at once, and move what is under them.
    window.see("Mistral Vibe");
    window.reach("Add");
    window.fill("Name", "Gardener");
    window.reach("Add provider");
    window.see("Fill in Command.");
    window.fill("Command", &program.display().to_string());
    window.fill("Arguments", "--acp");
    window.reach("Add variable");
    window.fill("Value 1", "green");
    // The core says why it refuses one, and what is written stays.
    window.reach("Add provider");
    window.until("why it is refused", |window| window.query_by_label_contains("has a value but no name").is_some());
    window.reach("Remove Variable");
    window.reach("Add provider");
    window.shut("Add provider");
    window.see("Gardener");
}

#[test]
fn a_person_follows_an_account_and_is_told_when_little_is_left() {
    let Some(core) = codex("tracked") else { return };
    let quota = || {
        let params = accounts::QuotasParams { refresh: false, request_id: None };
        let all = core.runtime.block_on(core.client.call::<accounts::Quotas>(&params)).unwrap();
        all.into_iter().find(|quota| quota.provider_id == "codex").unwrap()
    };
    let mut window = core.window();
    window.page("Limits");
    window.click("Pin model quotas");
    window.see("Unpin model quotas");
    assert_eq!(core.kept()["pinned"], true);
    window.click("Alerts");
    // The same shares are offered for each period, and the week is the last.
    window.press("25%");
    window.see("Alerts: Weekly: 25% left");
    assert_eq!(json!(quota().alerts), json!({ "weekly": [25] }));
    window.reach("Rename");
    window.fill("Account name", "Work");
    window.click("Save");
    let named = "Codex \u{b7} Work";
    window.until(named, |window| window.query_by_role_and_label(Role::Switch, named).is_some());
    let followed = || By::new().role(Role::Switch).label_contains("Codex");
    window.hit("the account", |window| window.query(followed()).map(|switch| switch.rect()));
    window.gone("Alerts: Weekly: 25% left");
    assert!(!quota().enabled);
}

/// A web where every address answers that version 2.0.0 is out. It ends with the test.
fn web() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let mut asked = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            asked.find(String::is_empty);
            let said = r#"{ "version": "2.0.0" }"#;
            let head = format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}", said.len());
            let _ = write!(stream, "{head}\r\n\r\n{said}");
        }
    });
    address
}

/// A core whose one agent of its own says that it is version 1.0.0, while the web says 2.0.0 is out.
fn potter(name: &str) -> Option<Core> {
    Core::among(name, 15, |folder| {
        let program = folder.join("potter");
        script(&program, r#"test "$1" = --version && echo potter 1.0.0"#);
        let profile = json!({
            "executable": [{ "kind": "file", "value": program }],
            "update": { "args": ["update"], "latestNpm": "@some/potter" },
        });
        let agent = json!({
            "schemaVersion": 1, "id": "potter", "name": "Potter", "shortName": "Potter", "protocol": "echo",
            "models": [{ "id": "default", "name": "Default" }],
            "capabilities": { "approvals": true, "hooks": false, "checkpoint": false, "images": true,
                "planMode": false, "resume": true },
            "auth": { "kind": "none" }, "roots": ["{isolationDir}"],
            "profiles": { std::env::consts::OS: profile },
        });
        write(&folder.join("data/providers/potter.json"), &agent);
        vec![("BOITE_WEB", web())]
    })
}

/// What the updaters say is in one card, under the button that asks them.
#[test]
fn a_person_looks_for_newer_agents_and_says_no_to_a_version() {
    let Some(core) = potter("looked") else { return };
    let mut window = core.window();
    // The arrow between two versions is in the fonts of the system, which a test has none of.
    window.harness.ctx.set_missing_glyph_policy(MissingGlyphPolicy::Tofu);
    window.page("Providers");
    window.see("Mistral Vibe");
    window.reach("Check for updates");
    window.see("Checked at");
    window.see("1.0.0 → 2.0.0");
    window.reach("Skip");
    window.see("2.0.0 skipped");
    window.reach("Offer it again");
    window.see("1.0.0 → 2.0.0");
}

/// The agents go through a gateway from the page they are on.
#[test]
fn a_person_sends_the_agents_through_a_gateway_from_their_page() {
    let Some(core) = Core::start("proxied") else { return };
    let mut window = core.window();
    window.page("Providers");
    window.see("Mistral Vibe");
    window.see("Sends Claude and Codex through one gateway");
    window.flip("Use a subscription proxy");
    let mode = || core.settings().subscription_proxy.map(|proxy| (proxy.enabled, proxy.mode));
    window.until("the proxy", |_| mode().is_some_and(|(enabled, _)| enabled));
    window.see("API URL");
    let mode_of = "Douane on this machine";
    window.until(mode_of, |window| window.query_by_role_and_label(Role::RadioButton, mode_of).is_some());
    window.harness.get_by_role_and_label(Role::RadioButton, mode_of).scroll_to_me();
    window.harness.run_steps(30);
    window.take(Role::RadioButton, mode_of);
    window.until("the plugin", |_| mode() == Some((true, Some(ProxyMode::Local))));
    window.see("The Douane plugin is not installed on this machine.");
    window.reach("Open Plugins");
    window.see("Douane");
}
