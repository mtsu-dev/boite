//! An answer is told where it was asked, and what was refused is over. The programs are scripts of `sh`, so these tests
//! run where there is one.

use super::{
    Core, Window,
    programs::{codex, script},
    settings::write,
};
use api::{Empty, installs::InstallState, mcp, providers};
use egui::accesskit::Role;
use egui_kittest::kittest::{By, Queryable};
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

impl Core {
    /// Adds a server with this many tools, which answers nothing before a file is there.
    fn server(&self, name: &str, tools: usize, waits: &Path) {
        let program = self.folder.join(name);
        let tools: Vec<_> =
            (0..tools).map(|nth| json!({ "name": format!("t{nth}"), "inputSchema": { "type": "object" } })).collect();
        let about = json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} },
            "serverInfo": { "name": name, "version": "1" } });
        let what = format!(
            r#"while [ ! -f "{}" ]; do sleep 0.1; done
while read -r line; do
  id=$(printf %s "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo '{{"jsonrpc":"2.0","id":'$id',"result":{about}}}' ;;
    *'"tools/list"'*) echo '{{"jsonrpc":"2.0","id":'$id',"result":{}}}' ;;
  esac
done"#,
            waits.display(),
            json!({ "tools": tools }),
        );
        script(&program, &what);
        let params = json!({ "name": name, "transport": "stdio", "command": program, "args": [], "enabled": true,
            "scope": "global", "projectIds": [] });
        let params = serde_json::from_value(params).unwrap();
        self.runtime.block_on(self.client.call::<mcp::Save>(&params)).unwrap();
    }

    pub fn agents(&self) -> Vec<providers::Provider> {
        let all = self.runtime.block_on(self.client.call::<providers::List>(&Empty {})).unwrap();
        all.loaded.iter().map(|one| one.read().unwrap()).collect()
    }

    fn install(&self, agent: &str) -> Option<InstallState> {
        self.agents().into_iter().find(|one| one.id == agent).unwrap().install
    }
}

impl Window<'_> {
    /// Tests the first server that is not under test.
    fn test_first(&mut self) {
        self.hit("Test", |window| {
            window.query_all_by_role_and_label(Role::Button, "Test").next().map(|button| button.rect())
        });
    }

    /// Whether the tools that a test found show under a server and above the next.
    fn tells(&self, tools: &str, above: &str, below: Option<&str>) -> bool {
        let top = |name: &str| self.harness.get_by_role_and_label(Role::Switch, name).rect().top();
        let told = self.harness.get(By::new().role(Role::Button).label_contains(tools)).rect().top();
        told > top(above) && below.is_none_or(|below| told < top(below))
    }
}

#[test]
fn a_test_is_told_under_the_server_it_is_of() {
    let Some(core) = Core::start("asked-servers") else { return };
    let go = core.folder.join("go");
    core.server("Red", 2, &go);
    // This one waits for nothing: its file is itself.
    core.server("Blue", 1, &core.folder.join("Blue"));
    let mut window = core.window();
    window.page("MCP Servers");
    window.test_first();
    window.see("Testing");
    window.test_first();
    window.see("1 tool");
    assert!(window.tells("1 tool", "Blue", None));
    assert!(window.harness.query_by_label("Testing").is_some());
    fs::write(&go, "").unwrap();
    window.see("2 tools");
    assert!(window.tells("2 tools", "Red", Some("Blue")) && window.tells("1 tool", "Blue", None));
    // A test that was left by going elsewhere holds nothing back.
    fs::remove_file(&go).unwrap();
    window.test_first();
    window.see("Testing");
    window.click("Limits");
    window.see("Resume conversations after a usage limit");
    window.click("MCP Servers");
    window.see("Add custom server");
    window.gone("Testing");
    fs::write(&go, "").unwrap();
    window.test_first();
    window.see("2 tools");
}

#[test]
fn a_reset_is_used_once_and_says_so_until_the_answer() {
    let Some(core) = codex("asked-reset") else { return };
    let mut window = core.window();
    window.page("Limits");
    window.see("2 banked resets");
    window.reach("Use reset");
    window.reach("Use one reset");
    window.see("Using reset");
    window.wait();
    assert!(window.harness.query_by_role_and_label(Role::Button, "Use reset").is_none());
    fs::write(core.folder.join(".codex/go"), "").unwrap();
    window.see("Reset applied");
    window.gone("Using reset");
    window.see("Use reset");
    assert_eq!(fs::read_to_string(core.folder.join(".codex/spent")).unwrap().lines().count(), 1);
}

#[test]
fn an_account_goes_first_and_those_out_of_sight_keep_their_place() {
    let Some(core) = codex("asked-order") else { return };
    core.set(json!({ "quotaOrder": ["one-that-hides", "another"] }));
    let account = core.accounts().into_iter().find(|account| account.provider_id == "codex").unwrap();
    let mut window = core.window();
    window.page("Limits");
    window.see("Weekly: 40% left");
    window.click("Providers");
    window.reach("Details: Codex");
    window.reach("Account options for Default");
    window.press("Show its limits first");
    let wanted = json!([account.id, "one-that-hides", "another"]);
    window.until("the new order", |_| json!(core.settings().quota_order) == wanted);
}

#[test]
fn two_alerts_pressed_at_once_are_both_kept() {
    let Some(core) = codex("asked-alerts") else { return };
    let mut window = core.window();
    window.page("Limits");
    window.click("Alerts");
    window.press("50%");
    window.press("25%");
    window.press("10%");
    window.see("Weekly: 50%, 25%, 10% left");
}

/// An agent that Boite is said to have brought, and whose program is not there.
fn broken(folder: &Path) {
    let home = folder.join("data/agents/mason");
    let release = home.join("releases/1.0.0");
    write(
        &release.join(".install-complete.json"),
        &json!({ "version": "1.0.0", "files": ["mason"], "installedAt": 1 }),
    );
    std::os::unix::fs::symlink(&release, home.join("current")).unwrap();
    let profile = json!({
        "executable": [{ "kind": "file", "value": folder.join("nowhere") }],
        "isolation": { "HERMES_HOME": "{isolationDir}" },
        "install": { "version": "1.0.0", "url": "https://agent.example/mason", "sha256": "a".repeat(64),
            "archiveBytes": 9, "format": "binary", "files": [{ "path": "mason", "bytes": 9, "executable": true }] },
    });
    let agent = json!({
        "schemaVersion": 1, "id": "mason", "name": "Mason", "shortName": "Mason", "protocol": "echo",
        "models": [{ "id": "default", "name": "Default" }],
        "capabilities": { "approvals": true, "hooks": false, "checkpoint": false, "images": true,
            "planMode": false, "resume": true },
        "auth": { "kind": "oauth-cli", "session": ["auth.json"] },
        "login": { "command": [folder.join("nowhere")] },
        "roots": ["{isolationDir}"],
        "profiles": { std::env::consts::OS: profile },
    });
    write(&folder.join("data/providers/mason.json"), &agent);
}

#[test]
fn a_repair_that_was_refused_brings_nothing_back_later() {
    for refused in [false, true] {
        let started = Core::among(&format!("asked-repair-{refused}"), 15, |folder| {
            broken(folder);
            // Whatever is asked of the internet finds nobody.
            vec![("BOITE_WEB", "127.0.0.1:9".into())]
        });
        let Some(core) = started else { return };
        let home = core.folder.join("data/agents/mason");
        let lock = |mode| fs::set_permissions(&home, fs::Permissions::from_mode(mode)).unwrap();
        let mut window = core.window();
        window.page("Providers");
        window.reach("Details: Mason");
        if !refused {
            window.reach("Reinstall");
            // The install is tried, and fails for want of an internet.
            window.until("an install", |_| matches!(core.install("mason"), Some(InstallState::Failed { .. })));
            continue;
        }
        lock(0o555);
        if fs::write(home.join("probe"), "").is_ok() {
            eprintln!("skipped: nothing is refused to the owner of this machine");
            lock(0o755);
            return;
        }
        window.reach("Reinstall");
        window.click("Close");
        lock(0o755);
        window.reach("Advanced settings");
        window.reach("Uninstall");
        window.press("Uninstall");
        window.until("no install", |_| !matches!(core.install("mason"), Some(InstallState::Installed { .. })));
        window.wait();
        assert!(matches!(core.install("mason"), Some(InstallState::Absent { .. })), "{:?}", core.install("mason"));
    }
}
