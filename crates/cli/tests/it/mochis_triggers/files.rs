//! The files of a project that wake a mochi.

use super::{came_to, changed, made, project, the, told};
use crate::{
    core::{Core, Folder, soon, write},
    mochis::{born, snapshot, until},
    team::alone,
};
use api::triggers::{Outcome, Save, Unwatched};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio::time::sleep;

#[tokio::test]
async fn files_that_change_together_are_told_together() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (mochi, thread) = born(&mut core, &folder, "Pixel").await;
    let (at, project) = (folder.path().join("project"), project(&core, &folder).await);
    write(&at, ".gitignore", "secret.rs\n# not this\n");
    write(&at, "src/first.rs", "");
    let source = json!({ "kind": "file", "projectId": project, "patterns": ["src/**/*.rs", "*.md"], "debounceMs": 50 });
    let own = format!("/slow 20\nLook at this.\n/run touch {}/src/own.rs", at.display());
    // It is silent for longer than such a turn takes on a slow machine.
    let more = json!({ "prompt": own, "cooldownSeconds": 4 });
    let trigger = made(&core, mochi, source, more).await.trigger;
    // macOS tells late of what a turn wrote, which may be after its end.
    let others = |told: Value| {
        let mut paths = told["paths"].as_array().unwrap().clone();
        paths.retain(|path| !cfg!(target_os = "macos") || path != "src/own.rs");
        paths
    };
    let listens = async |core: &mut Core, name: &str| {
        soon("it listens", async || {
            write(&at, name, "x");
            the(&snapshot(core).await, &trigger).last_outcome == Some(Outcome::Fired)
        })
        .await;
        told(core, thread).await.1
    };
    assert_eq!(listens(&mut core, "src/on.rs").await, json!({ "kind": "file", "paths": ["src/on.rs"] }));

    // What comes while it is silent is gathered.
    write(&at, "src/deep/new/b.rs", "x");
    for name in ["src/target/no.rs", "src/secret.rs", "src/no.txt", "deep/no.md"] {
        write(&at, name, "x");
    }
    came_to(&mut core, &trigger, Outcome::Queued).await;
    fs::rename(at.join("src/first.rs"), at.join("src/second.rs")).unwrap();
    write(&at, "a.md", "x");
    let paths = others(told(&mut core, thread).await.1);
    assert_eq!(paths, ["a.md", "src/deep/new/b.rs", "src/first.rs", "src/second.rs"]);
    assert!(at.join("src/own.rs").exists(), "what it wrote itself is not told");

    // Off, it is told nothing, nor of that once it is on again.
    let trigger = the(&snapshot(&core).await, &trigger);
    let off = core.ask::<Save>(changed(&trigger, trigger.revision, json!({ "enabled": false }))).await.trigger;
    write(&at, "src/unseen.rs", "x");
    core.ask::<Save>(changed(&off, off.revision, json!({ "enabled": true }))).await;
    soon("it listens again", async || {
        write(&at, "src/back.rs", "x");
        the(&snapshot(&core).await, &trigger).last_fired_at > off.last_fired_at
    })
    .await;
    assert_eq!(others(told(&mut core, thread).await.1), ["src/back.rs"]);
    core.stop().await;
}

/// The system says that a file changed when it can. The turn that another one began may be under way by then.
#[tokio::test]
async fn what_changed_before_a_turn_and_is_told_during_it_begins_the_next() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (mochi, thread) = born(&mut core, &folder, "Pixel").await;
    let (at, project) = (folder.path().join("project"), project(&core, &folder).await);
    let source = json!({ "kind": "file", "projectId": project, "patterns": ["*.md"], "debounceMs": 50 });
    let prompt = format!("/slow 20\nLook at this.\n/run touch {}/own.md", at.display());
    let trigger = made(&core, mochi, source, json!({ "prompt": prompt })).await.trigger;
    soon("it listens", async || {
        write(&at, "on.md", "x");
        the(&snapshot(&core).await, &trigger).last_outcome == Some(Outcome::Fired)
    })
    .await;
    told(&mut core, thread).await;
    // Its cooldown is over, so that the next change begins a turn at once.
    sleep(Duration::from_secs(1)).await;

    // While the journal is held, the core cannot say what it has gathered, nor hear of more.
    let journal = folder.journal();
    journal.execute_batch("BEGIN IMMEDIATE").unwrap();
    write(&at, "first.md", "x");
    sleep(Duration::from_millis(500)).await;
    write(&at, "late.md", "x");
    // Windows gives a file the time of its last tick.
    sleep(Duration::from_millis(20)).await;
    journal.execute_batch("ROLLBACK").unwrap();
    for name in ["first.md", "late.md"] {
        assert_eq!(told(&mut core, thread).await.1["paths"], json!([name]));
    }
    core.stop().await;
}

/// Its files are as old as they were: only the folder says that it came.
#[tokio::test]
async fn a_folder_that_a_turn_moves_wakes_nobody() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (mochi, thread) = born(&mut core, &folder, "Pixel").await;
    let (at, project) = (folder.path().join("project"), project(&core, &folder).await);
    let source = json!({ "kind": "file", "projectId": project, "patterns": ["**/*.md"], "debounceMs": 50 });
    let trigger = made(&core, mochi, source, json!({})).await.trigger;
    soon("it listens", async || {
        write(&at, "on.md", "x");
        the(&snapshot(&core).await, &trigger).last_outcome == Some(Outcome::Fired)
    })
    .await;
    told(&mut core, thread).await;
    let (from, to) = (at.join("inbox"), at.join("done"));
    // The turn goes on while the system tells of it.
    let prompt = format!("Look at this.\n/run mv {} {}\n/pause 500", from.display(), to.display());
    let trigger = the(&snapshot(&core).await, &trigger);
    core.ask::<Save>(changed(&trigger, trigger.revision, json!({ "prompt": prompt }))).await;
    // Its cooldown is over, so that the next change begins a turn at once.
    sleep(Duration::from_secs(1)).await;

    write(&at, "inbox/deep/a.md", "x");
    assert_eq!(told(&mut core, thread).await.1["paths"], json!(["inbox/deep/a.md"]));
    assert!(to.join("deep/a.md").exists() && !from.exists());
    write(&at, "next.md", "x");
    assert_eq!(told(&mut core, thread).await.1["paths"], json!(["next.md"]));
    core.stop().await;
}

/// Windows gives a folder no other name while a program is in it, and Git looks at a project now and then.
async fn moved(from: &Path, to: &Path) {
    soon("the folder has another name", async || fs::rename(from, to).is_ok()).await;
}

/// The project is a folder that comes and goes: a disk, a share.
#[tokio::test]
async fn a_folder_that_was_away_is_watched_again_and_a_link_in_its_place_is_not() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (mochi, thread) = born(&mut core, &folder, "Pixel").await;
    let (at, away) = (folder.path().join("project"), folder.path().join("away"));
    let source =
        json!({ "kind": "file", "projectId": project(&core, &folder).await, "patterns": [], "debounceMs": 50 });
    let trigger = made(&core, mochi, source, json!({})).await.trigger;
    moved(&at, &away).await;
    host::link_folder(&away, &at).unwrap();
    until(&mut core, |shown| the(shown, &trigger).watch_unavailable).await;
    write(&away, "unseen.md", "x");
    fs::remove_file(&at).or_else(|_| fs::remove_dir(&at)).unwrap();
    moved(&away, &at).await;
    until(&mut core, |shown| !the(shown, &trigger).watch_unavailable).await;
    write(&at, "seen.md", "x");
    assert_eq!(told(&mut core, thread).await.1["paths"], json!(["seen.md"]));

    // What waits of a folder is let go with it. The one that takes its place is watched next.
    core.prompt(thread, "/ask Ready?").await;
    let asked = core.hear::<api::questions::Asked>(|asked| asked.0.thread_id == thread).await.0;
    write(&at, "late.md", "x");
    came_to(&mut core, &trigger, Outcome::Queued).await;
    moved(&at, &away).await;
    fs::create_dir(&at).unwrap();
    came_to(&mut core, &trigger, Outcome::Skipped).await;
    core.ask::<api::questions::Skip>(json!({ "threadId": thread, "questionId": asked.id })).await;
    until(&mut core, |shown| !the(shown, &trigger).watch_unavailable).await;
    write(&away, "old.md", "x");
    write(&at, "new.md", "x");
    assert_eq!(told(&mut core, thread).await.1["paths"], json!(["new.md"]));
    core.stop().await;
}

/// Linux watches each folder by itself, and has only so many to give. The others watch one with all that is in it.
#[cfg_attr(not(target_os = "linux"), ignore = "the system watches as many folders as there are")]
#[tokio::test]
async fn there_is_an_end_to_the_folders_that_are_watched() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (mochi, _) = born(&mut core, &folder, "Pixel").await;
    let at = folder.path().join("project");
    let source =
        json!({ "kind": "file", "projectId": project(&core, &folder).await, "patterns": [], "debounceMs": 50 });
    let trigger = made(&core, mochi, source, json!({})).await.trigger;
    (0..600).for_each(|nth| fs::create_dir(at.join(format!("{nth}"))).unwrap());
    let shown = until(&mut core, |shown| the(shown, &trigger).watch_unavailable).await;
    assert_eq!(the(&shown, &trigger).watch_unavailable_reason, Some(Unwatched::Limit));
    core.stop().await;
}
