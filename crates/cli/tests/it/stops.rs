//! What was under way as Boite was closed, updated, killed or held up: it goes on with it, once.

use crate::{
    core::{Core, Folder, git, repository, runs, soon, words, write},
    mochis::{back_later, born, count, missed, routine, until},
    team::{alone, spawn_with},
};
use api::{
    ThreadId, Time,
    mochis::Snapshot,
    routines::{self, Outcome},
    team::{self, FolderState},
    turns::Resume,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};
#[cfg(unix)]
use std::{process::Command, time::Duration};
use tokio::join;
#[cfg(unix)]
use tokio::time::sleep;

/// Says that it began and holds. Whoever runs it once more hears of the ink.
fn holds_once(folder: &Folder) -> String {
    let begun = folder.path().join("begun");
    let begun = begun.display();
    if cfg!(windows) {
        format!("if (Test-Path '{begun}') {{ echo '3 percent' }} else {{ New-Item '{begun}'; Start-Sleep 50 }}")
    } else {
        format!("if [ -e '{begun}' ]; then echo '3 percent'; else : > '{begun}'; sleep 50; fi")
    }
}

/// The check of a routine that has no other moment to come.
async fn is_checked_again(end: impl AsyncFnOnce(Core)) {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let ink = routine(&core, id, json!({ "kind": "once", "at": Time::now().0 + 3_600_000 }), "/say It is low.").await;
    let check = json!({ "id": ink.id, "expectedRevision": ink.revision, "value": { "check": holds_once(&folder) } });
    core.ask::<routines::Save>(check).await;
    let core = back_later(core, &folder, &missed(&ink)).await;
    soon("its check runs", async || folder.path().join("begun").exists()).await;
    end(core).await;

    let mut core = Core::start(&folder).await;
    let is_done = |shown: &Snapshot| {
        shown.routines.iter().any(|routine| routine.id == ink.id && routine.last_outcome == Some(Outcome::Done))
    };
    until(&mut core, is_done).await;
    let told = core.messages(thread).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(told.contains("Output: \"3 percent\"") && !told.contains("check failed"), "{told}");
    let ran = "SELECT count(*) FROM turns WHERE data ->> '$.execution.operation' = 'routine'";
    assert_eq!(count(&folder, ran), 1);
    core.stop().await;
}

#[tokio::test]
async fn a_check_that_boite_was_closed_on_runs_again() {
    is_checked_again(Core::stop).await;
}

#[tokio::test]
async fn a_check_that_an_update_of_boite_cut_runs_again() {
    is_checked_again(Core::hand_over).await;
}

#[tokio::test]
async fn a_check_whose_core_was_killed_runs_again() {
    is_checked_again(Core::crash).await;
}

/// The machine was too busy to run the core until the time of the check was over, and its end was there to read.
#[cfg(unix)]
#[tokio::test]
async fn a_check_that_ended_while_the_core_was_held_up_was_not_stopped() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let ink = routine(&core, id, json!({ "kind": "once", "at": Time::now().0 + 3_600_000 }), "/say It is low.").await;
    let [begun, goes, ended] = ["begun", "goes", "ended"].map(|name| folder.path().join(name));
    let [first, wait, last] = [&begun, &goes, &ended].map(|file| file.display());
    let check = format!(": > \"{first}\"; while [ ! -e \"{wait}\" ]; do sleep 0.01; done; seq 9000; : > \"{last}\"");
    let check = json!({ "id": ink.id, "expectedRevision": ink.revision, "value": { "check": check } });
    core.ask::<routines::Save>(check).await;
    core.crash().await;
    folder.journal().execute_batch(&missed(&ink)).unwrap();
    let patience = Duration::from_millis(1500);
    let mut core = Core::start_with(&folder, [("BOITE_PATIENCE", patience.as_millis().to_string())]).await;
    soon("its check runs", async || begun.exists()).await;
    let signal = |name: &str| {
        let sent = Command::new("kill").args([name, &core.pid().to_string()]).status().unwrap();
        assert!(sent.success());
    };
    signal("-STOP");
    fs::write(&goes, "").unwrap();
    soon("its check ends", async || ended.exists()).await;
    sleep(patience).await;
    signal("-CONT");
    let is_over = |shown: &Snapshot| shown.routines.iter().any(|one| one.last_outcome.is_some());
    until(&mut core, is_over).await;
    let told = core.messages(thread).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(told.contains("check printed something new") && !told.contains("check failed"), "{told}");
    core.stop().await;
}

/// What git tells its hook of a branch of Boite, and of one that goes.
const ANY: &str = " refs/heads/boite/";
const GOES: &str = " 0* refs/heads/boite/";

/// Has git hold on to a branch as it makes it or takes it away. Gives the file that is there once it does, and the one
/// it waits for.
fn slow_branches(project: &Path, which: &str) -> [PathBuf; 2] {
    let files = ["it holds a branch", "it goes on"].map(|name| project.with_file_name(name));
    let [holds, goes_on] = files.each_ref().map(|file| file.to_string_lossy().replace('\\', "/"));
    let is_it = format!(r#"[ "$1" = prepared ] && grep -q '{which}'"#);
    let waits = format!("while [ -e '{holds}' ] && [ ! -e '{goes_on}' ]; do sleep 0.1; done");
    let hook = ".git/hooks/reference-transaction";
    write(project, hook, format!("#!/bin/sh\n{is_it} || exit 0\n: > '{holds}'\n{waits}\n"));
    host::make_program(&project.join(hook)).unwrap();
    files
}

/// What becomes of a git that holds on to a branch as Boite ends.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    /// It goes on as Boite waits for it, and is over by then. A busy machine can take longer, and it is cut.
    GoesOn,
    /// It holds on for longer than Boite waits, and is cut.
    IsCut,
    /// Boite was killed, and leaves it alone.
    IsAlone,
}

/// Ends Boite while git holds on to a branch.
async fn ends_meanwhile(
    core: Core,
    end: impl AsyncFnOnce(Core),
    folder: &Folder,
    [holds, goes_on]: [PathBuf; 2],
    held: Held,
) {
    soon("git holds a branch", async || holds.exists()).await;
    let (pid, log) = (core.pid(), folder.data().join("logs/core.ndjson"));
    let is_told = || held == Held::GoesOn && fs::read_to_string(&log).unwrap().contains("ended: ");
    let has_ended = || is_told() || !runs(pid);
    let go_on = async {
        soon("Boite ended", async || has_ended()).await;
        fs::write(goes_on, "").unwrap();
    };
    join!(end(core), go_on);
}

/// Whether git has put all there is in the one worktree.
fn is_made(project: &Path) -> bool {
    let known = fs::read_dir(project.join(".git/worktrees")).into_iter().flatten();
    known.flatten().any(|one| one.path().join("index").exists() && !one.path().join("locked").exists())
}

/// A child whose worktree git had begun to make. The next core makes one that was cut anew.
async fn has_its_worktree(end: impl AsyncFnOnce(Core), held: Held) {
    let folder = Folder::new();
    let project = repository(&folder);
    let files = slow_branches(&project, ANY);
    let core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let task = "/shell echo mind the tests > notes.txt";
    let child = spawn_with(&core, parent, task, json!({ "worktree": true })).await;
    ends_meanwhile(core, end, &folder, files, held).await;
    if held == Held::IsAlone {
        soon("git made the rest", async || is_made(&project)).await;
    }

    let core = Core::start(&folder).await;
    // After a stop it waits for a person.
    if let Some(cut) = core.row(child).await.recovery {
        core.ask::<Resume>(json!({ "threadId": child, "turnId": cut.turn_id })).await;
    }
    let own = async || core.ask::<team::Get>(json!({ "threadId": parent })).await.agents[0].worktree.clone().unwrap();
    soon("what it left is known", async || own().await.dirty.is_some()).await;
    let own = own().await;
    let head = git(&project, &["rev-parse", "HEAD"]);
    assert_eq!((own.state, own.dirty, own.base), (FolderState::Kept, Some(true), Some(head)));
    core.stop().await;
}

#[tokio::test]
async fn a_worktree_that_boite_was_closed_on_is_there_for_its_agent() {
    has_its_worktree(Core::stop, Held::IsCut).await;
}

#[tokio::test]
async fn a_worktree_that_an_update_of_boite_met_is_there_for_its_agent() {
    has_its_worktree(Core::hand_over, Held::GoesOn).await;
}

#[tokio::test]
async fn a_worktree_whose_core_was_killed_is_there_for_its_agent() {
    has_its_worktree(Core::crash, Held::IsAlone).await;
}

/// Ends Boite as git takes the worktree of a child away that left nothing. Gives the parent, the worktree and its branch.
async fn ends_as_one_goes(end: &impl AsyncFn(Core), held: Held) -> (Folder, ThreadId, PathBuf, String) {
    for _ in 0..20 {
        let folder = Folder::new();
        let project = repository(&folder);
        let files = slow_branches(&project, GOES);
        let core = alone(&folder).await;
        let parent = core.thread(&folder).await.id;
        let child = spawn_with(&core, parent, "nothing to do", json!({ "worktree": true })).await;
        let row = core.row(child).await;
        let branch = row.branch.unwrap();
        ends_meanwhile(core, end, &folder, files, held).await;
        // Windows keeps a folder that another program looks into. It goes later then, and the parent has heard before.
        let is_told = count(&folder, "SELECT count(*) FROM letters") > 0;
        let was_cut = held == Held::GoesOn && !git(&project, &["branch", "--list", &branch]).is_empty();
        if !is_told && !was_cut {
            return (folder, parent, PathBuf::from(row.cwd), branch);
        }
    }
    panic!("Boite never ended as git took it away");
}

async fn has_no_worktree(end: impl AsyncFn(Core), held: Held) {
    let (folder, parent, path, branch) = ends_as_one_goes(&end, held).await;
    let project = folder.path().join("project");
    let branches = || git(&project, &["branch", "--list", &branch]);
    if held == Held::IsAlone {
        soon("git took it away", async || branches().is_empty()).await;
    }
    let name = path.file_name().unwrap().to_str().unwrap();
    let aside = path.with_file_name(format!(".boite-removing-{name}"));
    if held == Held::GoesOn {
        // As it is a moment earlier.
        git(&project, &["worktree", "add", "-q", "-b", &branch, aside.join("checkout").to_str().unwrap()]);
    }

    let core = Core::start(&folder).await;
    let team = async || core.ask::<team::Get>(json!({ "threadId": parent })).await;
    soon("its parent hears of it", async || !team().await.messages.is_empty()).await;
    let team = team().await;
    let own = team.agents[0].worktree.clone().unwrap();
    assert_eq!((own.state, &own.error), (FolderState::Removed, &None));
    assert!(team.messages[0].text.ends_with(&own.line()), "{}", team.messages[0].text);
    assert_eq!((path.exists(), aside.exists(), branches()), (false, false, String::new()));
    core.stop().await;
}

#[tokio::test]
async fn a_worktree_that_was_going_as_boite_was_closed_is_gone() {
    has_no_worktree(Core::stop, Held::IsCut).await;
}

#[tokio::test]
async fn a_worktree_that_was_going_as_boite_was_updated_is_gone() {
    has_no_worktree(Core::hand_over, Held::GoesOn).await;
}

#[tokio::test]
async fn a_worktree_that_was_going_as_its_core_was_killed_is_gone() {
    has_no_worktree(Core::crash, Held::IsAlone).await;
}
