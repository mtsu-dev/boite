//! The first time this window opens where another app was before: what the person chose there is here.

use super::{Core, Window};
use api::composer::{ListPage, PageParams};
use egui::{
    Key, Modifiers,
    accesskit::{Role, Toggled},
};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::{Value, json};
use std::fs;

const ROW: &str = "Rewrite the parser";

fn holds(window: &mut Window, text: &str) {
    window.until(&format!("{text:?} in the box"), |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.is_some_and(|field| field.value().unwrap_or_default() == text)
    });
}

/// Goes to how it looks, where this is the tone that is chosen.
fn wears(window: &mut Window, tone: &str) {
    window.click("Réglages");
    window.click("Apparence");
    window.until(&format!("{tone:?} chosen"), |window| {
        let one = window.query_by_role_and_label(Role::RadioButton, tone);
        one.is_some_and(|one| one.accesskit_node().toggled() == Some(Toggled::True))
    });
}

/// What the app kept, by the names it had, as it left it for this window.
fn choices(core: &Core) -> String {
    let thread = core.threads()[0].clone();
    let project = thread.project_id;
    let data = core.folder.join("data").display().to_string();
    let own = json!(["local", "atelier", data]);
    let boxes = format!("boite.unsent.v1:{own}");
    let input = json!({ "text": "Half a sentence", "editing": null, "attachments": [], "queued": [] });
    let draft =
        json!({ "id": "an-older-draft", "createdAt": 1_700_000_000_000_i64, "projectId": project, "worktree": false });
    let choices = [
        ("boite.theme".into(), "light".into()),
        ("boite.locale".into(), "fr".into()),
        ("boite.onboarding".into(), json!({ "version": 2, "at": 1 }).to_string()),
        ("boite.telemetryAsk".into(), "later".into()),
        // Else a project where all was read is put with the others that rest.
        ("boite.recent.v1".into(), json!({ "groupOtherProjects": false }).to_string()),
        ("boite.pinned-quotas.v1".into(), json!({ "pinned": true }).to_string()),
        (format!("boite.foldedProjects.v1:{own}"), json!([project]).to_string()),
        (format!("{boxes}:entry:{}", json!(["inputs", thread.id])), json!({ "updatedAt": 9, "value": input }).to_string()),
        (
            format!("{boxes}:entry:{}", json!(["drafts", "an-older-draft"])),
            json!({ "updatedAt": 9, "value": { "draft": draft, "choice": null, "input": { "text": "An idea for later" } } })
                .to_string(),
        ),
    ];
    let choices: serde_json::Map<String, Value> =
        choices.into_iter().map(|(key, text): (String, String)| (key, text.into())).collect();
    json!({ "version": 1, "choices": choices }).to_string()
}

/// All that the core keeps of what is written.
fn records(core: &Core) -> String {
    let page = core.runtime.block_on(core.client.call::<ListPage>(&PageParams::default())).unwrap();
    serde_json::to_string(&page).unwrap()
}

#[test]
fn what_was_chosen_in_the_app_before_is_here() {
    let Some(core) = Core::paced("carried", 0) else { return };
    core.conversation(ROW, "The first words");
    let data = core.folder.join("data");
    let copy = choices(&core);
    fs::write(data.join("app-choices.json"), &copy).unwrap();
    fs::remove_file(data.join("window.json")).unwrap();

    let mut window = core.window();
    window.see("Nouvelle conversation");
    // The project was folded: this opens it.
    window.click("site");
    window.see("An idea for later");
    window.click(ROW);
    holds(&mut window, "Half a sentence");
    window.until("what the core never had, in the core", |_| {
        let kept = records(&core);
        kept.contains("Half a sentence") && kept.contains("An idea for later")
    });
    core.keeps(|kept| kept["folded"] == json!([]));
    let kept: Value = serde_json::from_slice(&fs::read(data.join("window.json")).unwrap()).unwrap();
    assert!(kept["pinned"] == true && kept["toured"].as_u64() > Some(0) && kept["hushed"] == true);
    wears(&mut window, "Clair");
    window.take(Role::RadioButton, "Sombre");
    core.keeps(|kept| kept["look"]["theme"] == "dark");
    drop(window);

    // What changed since is not taken back by the copy, which nobody touched.
    let mut window = core.window();
    // It opens on the page where the other was left.
    window.see("Sombre");
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Nouvelle conversation");
    window.click(ROW);
    holds(&mut window, "Half a sentence");
    wears(&mut window, "Sombre");
    assert!(!data.join("window-carried.json").exists(), "all of it found its place");
    assert_eq!(fs::read_to_string(data.join("app-choices.json")).unwrap(), copy);
}
