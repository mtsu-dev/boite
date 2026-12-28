//! What a person writes goes to the core when they say so, and not when they leave the field: they may give up.

use super::{Core, Window, settings::write};
use api::{
    Empty,
    accounts::{self, Account, AccountStatus},
    mochis::Get,
    settings::{Set, UserAgentMode},
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use std::{env, fs, path::Path};

impl Core {
    pub fn accounts(&self) -> Vec<Account> {
        self.runtime.block_on(self.client.call::<accounts::List>(&Empty {})).unwrap()
    }

    pub fn set(&self, what: Value) {
        self.runtime.block_on(self.client.call::<Set>(&serde_json::from_value(what).unwrap())).unwrap();
    }
}

/// An agent of the test that signs in with this program.
pub fn signer(folder: &Path, login: &Path) {
    let profile = json!({
        "executable": [{ "kind": "file", "value": super::program().unwrap() }],
        "isolation": { "HERMES_HOME": "{isolationDir}" },
    });
    let agent = json!({
        "schemaVersion": 1, "id": "signer", "name": "Signer", "shortName": "Signer", "protocol": "echo",
        "models": [{ "id": "default", "name": "Default" }],
        "capabilities": { "approvals": true, "hooks": false, "checkpoint": false, "images": true,
            "planMode": false, "resume": true },
        "auth": { "kind": "oauth-cli", "session": ["auth.json"] },
        "login": { "command": [login] },
        "roots": ["{isolationDir}"],
        "profiles": { env::consts::OS: profile },
    });
    write(&folder.join("data/providers/signer.json"), &agent);
}

impl Window<'_> {
    /// Opens the line of the agent that signs in, and presses that.
    pub fn signer(&mut self) {
        self.show_signer();
        self.press("Sign in");
    }

    fn show_signer(&mut self) {
        self.page("Providers");
        self.reach("Details: Signer");
        // The line of another agent offers it too, above.
        self.harness.get_all_by_role_and_label(Role::Button, "Sign in").last().unwrap().scroll_to_me();
        self.harness.run_steps(30);
    }
}

#[test]
fn a_profile_and_what_it_says_it_is_wait_for_a_person() {
    let Some(core) = Core::start("gives-up-browser") else { return };
    let mut window = core.window();
    window.page("Browser");
    window.fill("New profile name", "Work");
    window.click("Add profile");
    let name = || core.settings().browser_profiles.0[0].name.0.clone();
    window.click("Rename");
    window.fill("New name for Work", "Studio");
    window.click("Cancel");
    window.click("Rename");
    window.wait();
    assert_eq!(name(), "Work");
    // One that cannot be stays there to be corrected.
    window.fill("New name for Work", "Private");
    window.click("Save");
    window.see("Choose a name of 1 to 40 characters");
    let field = window.harness.get_by_role_and_label(Role::TextInput, "New name for Work");
    assert_eq!(field.value().as_deref(), Some("Private"));
    window.fill("New name for Work", "Studio");
    window.click("Save");
    window.until("the new name", |_| name() == "Studio");
    if cfg!(windows) {
        // The app of the desktop is the browser there, and says itself what it is.
        return;
    }
    window.click("User-Agent");
    window.fill("Agent User-Agent for Studio", "Mozilla/5.0 (of the test)");
    window.see("This is a full User-Agent");
    window.take(Role::RadioButton, "Replace entire value");
    window.harness.step();
    window.reach("Save");
    let agent = || core.settings().browser_profiles.0[0].user_agent.clone();
    window.until("the whole of it", |_| {
        agent()
            .is_some_and(|agent| agent.mode == UserAgentMode::Replace && agent.value.0 == "Mozilla/5.0 (of the test)")
    });
}

#[test]
fn an_account_keeps_its_name_when_its_person_gives_up() {
    let Some(core) = Core::start("gives-up-account") else { return };
    let account = core.accounts().into_iter().find(|account| account.provider_id == "echo").unwrap();
    let options = "Account options for Default";
    let mut window = core.window();
    window.page("Providers");
    window.reach("Details: Echo");
    window.reach(options);
    window.press("Rename");
    window.fill("Account name", "Wrong");
    window.click("Cancel");
    window.gone("Save");
    window.wait();
    let label = || core.accounts().into_iter().find(|one| one.id == account.id).unwrap().label;
    assert_eq!(label(), account.label);
    window.reach(options);
    window.press("Rename");
    window.fill("Account name", "Mine");
    window.click("Save");
    window.until("the new name", |_| label() == "Mine");
    window.gone("Save");
}

#[test]
fn a_code_goes_when_a_person_sends_it() {
    let script = |code: &str| {
        if cfg!(windows) {
            format!(
                "@echo off\r\necho Open https://agent.example/oauth?state=1\r\nset /p code=\r\nif not \"%code%\"==\"{code}\" exit /b 3\r\necho {{}} > \"%HERMES_HOME%\\auth.json\"\r\n"
            )
        } else {
            format!(
                "#!/bin/sh\necho 'Open https://agent.example/oauth?state=1'\nread code\ntest \"$code\" = {code} || exit 3\necho '{{}}' > \"$HERMES_HOME/auth.json\"\n"
            )
        }
    };
    let started = Core::among("gives-up-code", 15, |folder| {
        let login = folder.join(if cfg!(windows) { "signs.cmd" } else { "signs" });
        fs::write(&login, script("right")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&login, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        signer(folder, &login);
        Vec::new()
    });
    let Some(core) = started else { return };
    let mut window = core.window();
    window.signer();
    let code = "Code or address the page ends on";
    window.fill(code, "wrong");
    window.wait();
    window.fill(code, "right");
    window.reach("Send");
    window.see("Add another account");
    window.until("the account", |_| {
        core.accounts().iter().any(|one| one.provider_id == "signer" && one.status == AccountStatus::Ok)
    });
}

#[test]
fn a_sign_in_that_cannot_start_leaves_no_account() {
    let started = Core::among("gives-up-start", 15, |folder| {
        signer(folder, &folder.join("nowhere"));
        vec![("BOITE_POLICY_FILE", folder.join("policy.json").display().to_string())]
    });
    let Some(core) = started else { return };
    let own = || core.accounts().into_iter().filter(|one| one.provider_id == "signer").count();
    let before = own();
    let mut window = core.window();
    window.show_signer();
    // An account can be made of an agent that is forbidden from here on, and nobody signs in to it.
    write(&core.folder.join("policy.json"), &json!({ "providers": { "deny": ["signer"] } }));
    window.press("Sign in");
    window.click("Close");
    window.until("no account of it", |_| own() == before);
}

#[test]
fn the_way_back_to_an_outside_agent_waits_for_a_person() {
    let Some(core) = Core::paced("gives-up-remote", 0) else { return };
    core.mochi("Olive", None);
    core.set(json!({ "remoteAccess": true }));
    let known = || core.runtime.block_on(core.client.call::<Get>(&Default::default())).unwrap().remote_accesses;
    let mut window = core.window();
    window.press("Olive, Done");
    window.press("Olive's settings");
    window.fill("Add remote access", "Hosted");
    window.wait();
    assert!(known().is_empty());
    window.reach("Add");
    window.until("the access", |_| known().len() == 1);
    window.fill("Notify URL", "https://hook.example/reply");
    window.wait();
    assert!(known()[0].notify.url.is_none());
    window.reach("Save");
    window.until("its address", |_| known()[0].notify.url.is_some());
    window.fill("Notify header", "Authorization: Bearer abc");
    window.wait();
    assert!(!known()[0].notify.has_header);
    window.reach("Save");
    window.until("its header", |_| known()[0].notify.has_header);
    // It goes at the second press.
    window.reach("Clear");
    window.wait();
    assert!(known()[0].notify.has_header);
    window.press("Clear");
    window.until("no header", |_| !known()[0].notify.has_header);
}

#[test]
fn an_account_goes_once_its_person_knows_what_uses_it() {
    let Some(core) = Core::start("gives-up-removal") else { return };
    core.rests(core.conversation("Still here", "One turn"));
    let account = core.accounts().into_iter().find(|account| account.provider_id == "echo").unwrap();
    let options = "Account options for Default";
    let mut window = core.window();
    window.page("Providers");
    window.reach("Details: Echo");
    let told = "1 conversation still uses this account";
    let asks = |window: &mut Window| {
        window.reach(options);
        window.press("Remove");
        window.see(told);
    };
    asks(&mut window);
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Keep");
    window.see(options);
    asks(&mut window);
    window.click("Keep");
    window.gone("Keep");
    // Going elsewhere is giving up too.
    asks(&mut window);
    window.click("Limits");
    window.see("Resume conversations after a usage limit");
    window.click("Providers");
    window.reach("Details: Echo");
    window.see(options);
    assert!(window.harness.query_by_label("Keep").is_none());
    assert!(core.accounts().iter().any(|one| one.id == account.id));
    asks(&mut window);
    window.click("Remove");
    window.until("no account", |_| core.accounts().iter().all(|one| one.id != account.id));
}

#[test]
fn the_path_of_a_program_links_nothing_by_itself() {
    let Some(core) = Core::start("gives-up-path") else { return };
    let path = core.folder.join("agy").display().to_string();
    let mut window = core.window();
    window.page("Providers");
    window.reach("Details: Antigravity");
    window.fill("Full path to agy", &path);
    window.wait();
    assert!(window.harness.query_by_label("Close").is_none());
    // It is the one that was written that is looked for.
    window.reach("Connect my work account");
    window.see(&format!("Boite cannot find {path}"));
}

#[test]
fn the_key_of_a_gateway_waits_for_a_person() {
    let Some(core) = Core::start("gives-up-gateway") else { return };
    let mut window = core.window();
    window.page("Limits");
    window.reach("Configure proxy");
    let key = "API key (optional)";
    window.fill(key, "fixture-key");
    window.wait();
    window.reach("Save");
    // The field is empty again, so there is nothing more to save.
    window.gone("Save");
    window.reach("Remove");
    window.see("Confirm: Remove");
    // What is changed before the core answers goes on from what was changed before it.
    #[cfg(unix)]
    {
        use api::settings::ProxyKind;
        let kind = "CLIProxyAPI";
        window.harness.get_by_role_and_label(Role::RadioButton, kind).scroll_to_me();
        window.harness.run_steps(30);
        core.stalled(|| {
            window.take(Role::RadioButton, kind);
            window.flip("Use a subscription proxy");
        });
        let proxy = || core.settings().subscription_proxy.map(|proxy| (proxy.enabled, proxy.kind));
        window.until("both changes", |_| proxy() == Some((true, ProxyKind::CliProxyApi)));
    }
}
