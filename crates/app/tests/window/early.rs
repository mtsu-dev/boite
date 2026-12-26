//! What a person sends before the core knows which agents its machine has.

use super::{Core, Window};
use api::{Empty, composer, projects};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// A core on a machine where one agent waits for a file to say its version, which decides whether it is there.
pub fn slow(name: &str) -> Option<(Core, PathBuf)> {
    let core = Core::among(name, 0, |folder| {
        let program = folder.join("bin/opencode");
        fs::create_dir(folder.join("bin")).unwrap();
        let waits = "#!/bin/sh\nwhile [ ! -e \"$0.said\" ]; do sleep 0.05; done\necho 1.0.0\n";
        fs::write(&program, waits).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin:/bin", folder.join("bin").display());
        vec![("BOITE_HOST_AGENTS", "1".into()), ("PATH", path), ("BOITE_WEB", "127.0.0.1:9".into())]
    })?;
    let said = core.folder.join("bin/opencode.said");
    Some((core, said))
}

/// Sends it, and only then lets the agent say its version.
fn send_early(window: &mut Window, text: &str, said: &Path) {
    window.write(text);
    window.harness.run_steps(3);
    assert!(window.harness.query_by_label_contains("No agent is ready").is_none(), "nobody knows that yet");
    fs::write(said, "").unwrap();
}

#[test]
fn a_prompt_waits_for_the_agents_and_goes_by_itself() {
    let Some((core, said)) = slow("early") else { return };
    let path = core.folder.join("site").display().to_string();
    let params = projects::AddParams { path, name: None };
    core.runtime.block_on(core.client.call::<projects::Add>(&params)).unwrap();
    let mut window = core.window();
    window.see("Start a conversation in");
    send_early(&mut window, "A first subject", &said);
    window.until("the answer", |window| window.query_all_by_label_contains("A first subject").count() > 2);
    assert_eq!(core.threads().len(), 1);
}

#[test]
fn a_question_beside_the_turn_waits_for_the_agents_too() {
    let Some((core, said)) = slow("early-aside") else { return };
    // The core says which agents it has after five seconds, whether they answered or not: no turn takes a part of them.
    core.rests(core.conversation("The work", "Hello"));
    let mut window = core.window();
    window.click("The work");
    window.see("Hello");
    window.gone("Stop");
    send_early(&mut window, "/btw what is this folder?", &said);
    window.see("Side question");
}

#[test]
fn a_prompt_that_waits_outlives_its_window() {
    let Some((core, _said)) = slow("early-kept") else { return };
    core.rests(core.conversation("The work", "Hello"));
    let prompt = "/btw what is this folder?";
    let kept = || {
        let all = core.runtime.block_on(core.client.call::<composer::List>(&Empty {})).unwrap();
        all.read().unwrap().into_iter().filter_map(|record| record.value).any(|value| value.input.text == prompt)
    };
    let mut window = core.window();
    window.click("The work");
    window.see("Hello");
    window.gone("Stop");
    window.write(prompt);
    window.until("the core to keep it", |_| kept());
    window.wait();
    assert_eq!(window.text(), "", "it is sent, as far as the person knows");
    assert!(kept());
    drop(window);

    let mut window = core.window();
    window.click("The work");
    window.see("Hello");
    window.until("the prompt", |window| {
        window.query_by_role(Role::MultilineTextInput).and_then(|text| text.value()).as_deref() == Some(prompt)
    });
}
