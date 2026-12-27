//! What the pages say of the machine: its problems, what is kept of the conversations and what runs on it.

use super::{
    Core,
    speed::{frame, left_alone, told},
};
use api::{logs, settings::TranscriptMode};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;
use std::{
    env, fs,
    path::Path,
    process::Command,
    time::{Duration, SystemTime},
};

impl super::Window<'_> {
    /// Opens a page that is under the others in the list.
    fn far(&mut self, name: &str) {
        self.click("Settings");
        self.reach(name);
    }
}

#[test]
fn a_file_of_the_problems_names_no_folder_of_the_person() {
    let Some(core) = Core::start("problems") else { return };
    let folder = core.folder.join("site").display().to_string();
    let line = json!({
        "level": "error", "at": api::Time::now(), "source": "ui", "event": "ui.error",
        "message": format!("No picture at {folder}/holidays.png"),
    });
    core.call::<logs::Report>(json!({ "records": [line] }));
    let began = SystemTime::now();
    let mut window = core.window();
    window.far("Diagnostics");
    window.see("last seen now");
    window.flip("Agents can read anonymized logs");
    window.until("the logs are shut", |_| !core.settings().agent_log_access);
    window.click("The interface hit an error.");
    window.see("No picture at ");
    window.click("Export");
    window.until("the file", |window| window.query_all_by_label_contains("Saved in").next().is_some());
    let saved = fs::read_dir(env::home_dir().unwrap().join("Downloads")).unwrap().flatten();
    let saved = saved.filter(|file| file.file_name().to_string_lossy().starts_with("boite-diagnostics"));
    let saved = saved.filter(|file| file.metadata().unwrap().modified().unwrap() >= began);
    let texts: Vec<_> = saved.map(|file| fs::read_to_string(file.path()).unwrap()).collect();
    let text = texts.iter().find(|text| text.contains("No picture at")).expect("the problem is in the file");
    assert!(!text.contains(&folder), "{text}");
}

#[test]
fn a_report_waits_for_the_person_to_come_back() {
    let Some(core) = Core::start("report") else { return };
    let mut window = core.window();
    window.far("Diagnostics");
    window.click("Report a problem");
    window.fill("Title", "abc");
    window.see("A title needs at least 4 characters.");
    window.fill("Title", "The list is empty");
    window.see("Say what happened to preview the issue.");
    window.fill("What happened", "I opened it and saw nothing");
    window.reach("Experiments");
    window.until("another page", |window| {
        window.query_by_role_and_label(Role::MultilineTextInput, "What happened").is_none()
    });
    window.reach("Diagnostics");
    window.until("what was written", |window| {
        let field = window.query_by_role_and_label(Role::MultilineTextInput, "What happened");
        field.and_then(|field| field.accesskit_node().value()).as_deref() == Some("I opened it and saw nothing")
    });
}

#[test]
fn a_person_sees_what_a_mode_does_before_it_is_theirs() {
    let Some(core) = Core::start("ages") else { return };
    let mut window = core.window();
    window.page("General");
    window.until("the modes", |window| window.query_by_role_and_label(Role::RadioButton, "Classic").is_some());
    window.harness.get_by_role_and_label(Role::RadioButton, "Classic").scroll_to_me();
    window.harness.run_steps(30);
    window.harness.get_by_role_and_label(Role::RadioButton, "Classic").click();
    window.see("After that · Kept for audits");
    window.see("Nothing to free today");
    assert_eq!(core.settings().transcript_storage, None, "it is only looked at");
    window.reach("Apply");
    window.until("the mode", |_| {
        core.settings().transcript_storage.is_some_and(|kept| kept.mode == TranscriptMode::Classic)
    });
    window.gone("Apply");

    window.harness.get_by_role_and_label(Role::RadioButton, "Custom").click();
    window.fill("Deleted conversation, erased", "9999");
    window.see("Enter a whole number between 0 and 3650 days.");
    window.fill("Deleted conversation, erased", "20");
    window.see("Deleted for 20 days · Erased");
    window.reach("Apply");
    window.until("the days", |_| {
        let custom = core.settings().transcript_storage.and_then(|kept| kept.custom);
        custom.and_then(|custom| custom.deleted_erase_days).is_some_and(|days| days.0 == 20)
    });
}

#[test]
fn a_person_sees_the_load_of_the_machine_and_tries_what_is_not_finished() {
    let Some(core) = Core::among("load", 0, |_| vec![("BOITE_KEEP_AWAKE", "0".into())]) else { return };
    let mut window = core.window();
    window.far("Task manager");
    window.until("the memory", |window| window.query_by_label_contains(" of ").is_some());
    window.see("Nothing is running right now.");
    window.reach("Memory and processes");
    window.until("what stops the programs left behind", |window| {
        let line = window.query_by_role_and_label(Role::Switch, "Stop what agents leave running");
        line.is_some_and(|line| line.accesskit_node().is_disabled() != cfg!(windows))
    });
    let why = window.harness.query_all_by_label("Works only on a Windows machine.").count();
    assert_eq!(why, if cfg!(windows) { 0 } else { 2 }, "a line that does nothing here says why");
    window.see("This machine has no sleep inhibitor Boite can hold, so it may still sleep.");
    window.reach("Experiments");
    window.flip("Panel apps");
    window.until("the panel", |_| core.settings().panel_apps);
    window.flip("Project categories");
    window.until("the categories", |_| core.kept()["experiments"] == json!(["categories"]));
}

/// A project of git, with one worktree that holds nothing and one with a file that nobody committed.
fn worktrees(folder: &Path) -> Vec<(&'static str, String)> {
    let git = |args: &[&str]| {
        let own = ["-c", "user.name=Ada", "-c", "user.email=ada@example.org"];
        let done = Command::new("git").arg("-C").arg(folder.join("site")).args(own).args(args).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };
    git(&["init", "-b", "main"]);
    git(&["commit", "--allow-empty", "-m", "First"]);
    for name in ["rested", "begun"] {
        git(&["worktree", "add", "-b", name, &folder.join(name).display().to_string()]);
    }
    fs::write(folder.join("begun/notes.txt"), "not kept yet").unwrap();
    Vec::new()
}

#[test]
fn a_worktree_that_holds_work_is_asked_about_before_it_goes() {
    let Some(core) = Core::among("worktrees", 0, worktrees) else { return };
    core.conversation("In the folder", "Hello");
    let mut window = core.window();
    window.page("General");
    window.reach("Show");
    window.see("uncommitted changes");
    window.reach("Remove the clean ones (1)");
    window.until("the clean one is gone", |_| !core.folder.join("rested").exists());
    window.gone("rested");
    assert!(core.folder.join("begun/notes.txt").exists(), "work is not swept");
    window.reach("Remove");
    window.see("Remove begun anyway?");
    assert!(core.folder.join("begun/notes.txt").exists(), "one press only asks");
}

/// The pages of the machine: opening and scrolling each, then left alone. What moves there comes every two seconds.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_machine() {
    let Some(core) = Core::start("speed-machine") else { return };
    core.conversation("What this costs", "Hello");
    let mut window = core.window();
    window.click("Settings");
    for name in ["System", "Memory and processes", "Task manager", "Experiments", "Diagnostics", "General"] {
        window.reach(name);
        let mut taken = Vec::new();
        for nth in 0..60 {
            if nth == 20 {
                // The page glides to its last button.
                window.harness.get_all_by_role(Role::Button).last().unwrap().scroll_to_me();
            }
            frame(&mut window, &mut taken);
        }
        told(name, taken);
        left_alone(&mut window, Duration::from_secs(if name == "Task manager" { 20 } else { 6 }));
    }
}
