//! A prompt goes ahead of the copy of the files it starts from, and what changes them waits for that copy.

use super::{bash, env, set};
use crate::{
    core::{Core, repository, script, sh, soon, write},
    stage::{Line, Say, Stage},
};
use api::{
    ThreadId,
    branches::FilesStatus,
    messages::Role,
    turns::{Turn, TurnStatus},
};
use serde_json::json;
use std::{fs, path::PathBuf, time::Duration};
use tokio::{join, time::sleep};

struct Slow {
    folder: crate::core::Folder,
    stage: Stage,
    core: Core,
    thread: ThreadId,
    project: PathBuf,
    /// Git finds nothing out for a copy while it is there.
    held: PathBuf,
}

/// A conversation with the agent in a repository, after a first turn.
async fn slow(script: impl IntoIterator<Item = Line>) -> Option<Slow> {
    let first = vec![Say::Text("Hello.")];
    let (folder, stage) = set([first].into_iter().chain(script)).await?;
    let (project, held) = (repository(&folder), folder.path().join("held"));
    let git = sh(&host::locate("git").unwrap());
    let [is_held, counted, made] =
        [&held, &folder.path().join("counted"), &project.join("made.txt")].map(|path| sh(path));
    // While they are counted, the third copy waits for a call.
    let waits = format!(
        "case \"$*\" in *--modified*)
           while [ -e '{is_held}' ]; do sleep 0.02; done
           if [ -e '{counted}' ]; then
             echo >> '{counted}'
             while [ $(wc -l < '{counted}') -gt 2 ] && [ ! -e '{made}' ]; do sleep 0.02; done
           fi;;
         esac"
    );
    self::script(&folder.path().join("bin/git"), &format!("{waits}\nexec '{git}' \"$@\""));
    let mut core = Core::start_with(&folder, env(&folder, &stage, "")).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "claude").await.id;
    core.change(thread, json!({ "permissionMode": "bypassPermissions" })).await;
    assert_eq!(core.turn(thread, "hello").await.status, TurnStatus::Done);
    Some(Slow { folder, stage, core, thread, project, held })
}

impl Slow {
    /// Prompts while no copy can be made, and gives the turn once the model has its prompt.
    async fn ahead(&self, prompt: &str) -> Turn {
        let asked = self.stage.asked().len();
        fs::write(&self.held, "").unwrap();
        let turn = self.core.prompt(self.thread, prompt).await;
        soon("the model has the prompt before the copy is made", async || self.stage.asked().len() > asked).await;
        turn
    }

    /// The core is gone at once, and another is there.
    async fn crash(self) -> Self {
        self.core.crash().await;
        let core = Core::start_with(&self.folder, env(&self.folder, &self.stage, "")).await;
        core.subscribe(self.thread).await;
        Self { core, ..self }
    }

    async fn copies_after(&self, wait: Duration) {
        sleep(wait).await;
        fs::remove_file(&self.held).unwrap();
    }

    /// Goes back to before the prompt of that number, and says how many files went back.
    async fn back(&self, nth: usize) -> usize {
        let prompt = self.core.said_by(Role::User, self.thread).await[nth];
        let back = self.core.rewind(self.thread, prompt).await.files.unwrap();
        assert_eq!(back.status, FilesStatus::Restored, "{:?}", back.reason);
        back.count as usize
    }
}

#[tokio::test]
async fn a_call_waits_for_the_copy_that_its_prompt_went_ahead_of() {
    let script = [vec![bash("echo two > made.txt")], vec![Say::Text("Done.")]];
    let Some(mut slow) = slow(script).await else { return };
    write(&slow.project, "mine.txt", "mine");
    let turn = slow.ahead("make a file").await;
    sleep(Duration::from_millis(500)).await;
    let made = slow.project.join("made.txt");
    assert!(!made.exists(), "it ran before its files were copied");
    fs::remove_file(&slow.held).unwrap();
    assert_eq!(slow.core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(made.exists());

    assert_eq!(slow.back(1).await, 1);
    assert!(!made.exists() && slow.project.join("mine.txt").exists());
    slow.core.stop().await;
}

/// The core that makes the copy goes, and the one after it makes it before anything runs, and for a turn that is over.
#[tokio::test]
async fn the_next_core_makes_the_copy() {
    let script = [vec![bash("echo two > made.txt")], vec![Say::Text("Done.")], vec![Say::Text("Nothing to do.")]];
    let Some(slow) = slow(script).await else { return };
    let turn = slow.ahead("make a file").await;
    let made = slow.project.join("made.txt");
    let mut slow = slow.crash().await;
    sleep(Duration::from_millis(500)).await;
    assert!(!made.exists(), "it ran before its files were copied");
    slow.copies_after(Duration::ZERO).await;
    assert_eq!(slow.core.finished_since(&turn).await.status, TurnStatus::Done);
    assert!(made.exists());

    let turn = slow.ahead("what is there to do?").await;
    assert_eq!(slow.core.finished(turn.id).await.status, TurnStatus::Done);
    let slow = slow.crash().await;
    slow.copies_after(Duration::ZERO).await;
    assert_eq!(slow.back(1).await, 1);
    assert!(!made.exists());
    slow.core.stop().await;
}

/// The agent that was told the prompt is gone, and the one that is told it again waits as well.
#[tokio::test]
async fn another_agent_waits_for_the_copy() {
    let script = [vec![bash("echo two > made.txt")], vec![Say::Text("Done.")]];
    let Some(slow) = slow(script).await else { return };
    slow.core.stop().await;
    // It cannot go on with a conversation that is not there.
    fs::remove_dir_all(slow.folder.path().join("home/.claude/projects")).unwrap();
    let core = Core::start_with(&slow.folder, env(&slow.folder, &slow.stage, "")).await;
    core.subscribe(slow.thread).await;
    let mut slow = Slow { core, ..slow };
    let turn = slow.ahead("make a file").await;
    let made = slow.project.join("made.txt");
    sleep(Duration::from_millis(500)).await;
    assert!(!made.exists(), "it ran before its files were copied");
    slow.copies_after(Duration::ZERO).await;
    assert_eq!(slow.core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(made.exists());
    assert_eq!(slow.back(1).await, 1);
    assert!(!made.exists());
    slow.core.stop().await;
}

#[tokio::test]
async fn a_turn_ends_before_its_copy_is_made() {
    let script = [
        vec![bash("echo two > stopped.txt")],
        vec![Say::Text("Nothing to do.")],
        vec![bash("echo two > made.txt")],
        vec![Say::Text("Done.")],
        vec![Say::Text("Nothing more to do.")],
    ];
    let Some(mut slow) = slow(script).await else { return };
    // One that is stopped while its call waits.
    let turn = slow.ahead("make a file").await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!(slow.core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    fs::remove_file(&slow.held).unwrap();
    // One that calls nothing.
    let turn = slow.ahead("what is there to do?").await;
    assert_eq!(slow.core.finished(turn.id).await.status, TurnStatus::Done);
    fs::remove_file(&slow.held).unwrap();

    assert_eq!(slow.core.turn(slow.thread, "make another").await.status, TurnStatus::Done);
    assert!(slow.project.join("made.txt").exists() && !slow.project.join("stopped.txt").exists());
    // One that is taken back at once.
    let turn = slow.ahead("what else?").await;
    assert_eq!(slow.core.finished(turn.id).await.status, TurnStatus::Done);
    let (back, ()) = join!(slow.back(1), slow.copies_after(Duration::from_millis(300)));
    assert_eq!(back, 1, "the four turns go back together");
    assert!(!slow.project.join("made.txt").exists());
    slow.core.stop().await;
}

/// The turn that begins as the core starts has one copy: another would have what its calls did since.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_turn_that_begins_after_a_power_cut_goes_back_whole() {
    let script =
        [vec![Say::Wait(Duration::from_secs(60))], vec![bash("echo two > made.txt")], vec![Say::Text("Done.")]];
    let Some(slow) = slow(script).await else { return };
    slow.core.prompt(slow.thread, "take your time").await;
    slow.core.queue_up(slow.thread, "make a file").await;
    soon("the model has the prompt", async || slow.stage.asked().len() > 1).await;
    // And known to be: a core that goes before that has the next one make it again.
    let copies = "SELECT count(*) FROM checkpoints
                   WHERE NOT EXISTS (SELECT 1 FROM documents WHERE id GLOB 'copying/*')";
    let is_copied = async || slow.folder.journal().query_row(copies, [], |row| row.get::<_, u32>(0)).unwrap() > 1;
    soon("its files are copied", is_copied).await;
    slow.core.crash().await;
    Core::fell(&slow.folder);
    // The first copy is of what the turn left, the second is for the one that waited.
    let counted = slow.folder.path().join("counted");
    fs::write(&counted, "").unwrap();
    let core = Core::start_with(&slow.folder, env(&slow.folder, &slow.stage, "")).await;
    let made = slow.project.join("made.txt");
    let slow = Slow { core, ..slow };
    soon("the file is made", async || made.exists()).await;
    slow.core.rests(slow.thread).await;
    fs::remove_file(counted).unwrap();
    assert_eq!(slow.back(2).await, 1);
    assert!(!made.exists(), "the copy was made after the call");
    slow.core.stop().await;
}

/// What a command of the agent runs is no call: it has its files copied first.
#[tokio::test]
async fn a_command_waits_for_the_copy() {
    let Some(mut slow) = slow([vec![Say::Text("Compacted.")]]).await else { return };
    fs::write(&slow.held, "").unwrap();
    let turn = slow.core.prompt(slow.thread, "/compact").await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(slow.stage.asked().len(), 1, "it was told before its files were copied");
    fs::remove_file(&slow.held).unwrap();
    assert_eq!(slow.core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(slow.stage.asked().len() > 1);
    slow.core.stop().await;
}
