//! A conversation that goes from one machine of a group to another. Either of them may be the Boite that this one takes
//! over from, and either may end at any moment: there is one that goes on with it, and never two.

mod projects;

use crate::{
    core::{Core, Folder, git, repository, script, sh, soon},
    group::{AsItIs, join},
};
use api::{
    ThreadId, Time, composer, moves, questions, settings,
    threads::{self, Thread},
    turns, wakes, worktrees,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{MAIN_SEPARATOR, Path, PathBuf},
    time::Duration,
};

/// A git that waits before one command for as long as the test wants, so that a core can end there.
const GIT: &str = r#"
hold="$(dirname "$0")/hold"
if [ -e "$hold" ] && [ ! -e "$hold.reached" ] && printf '%s' "$*" | grep -q -e "$(cat "$hold")"; then
  : > "$hold.reached"
  while [ -e "$hold" ]; do sleep 0.02; done
  [ ! -e "$hold.gone" ] || exit 1
fi
exec "$REAL_GIT" "$@"
"#;

/// A machine with a clone of the same project.
pub struct Machine {
    pub folder: Folder,
    pub core: Core,
    is_shipped: bool,
    pub id: String,
}

impl Machine {
    pub async fn start(is_shipped: bool) -> Option<Self> {
        let folder = Folder::new();
        let real = host::locate("git").unwrap();
        script(&folder.path().join("bin/git"), &GIT.replace("$REAL_GIT", &sh(&real)));
        let core = Self::run(&folder, is_shipped).await?;
        core.ask::<settings::Set>(json!({ "groupThreads": true })).await;
        Some(Self { folder, core, is_shipped, id: String::new() })
    }

    async fn run(folder: &Folder, is_shipped: bool) -> Option<Core> {
        if is_shipped { Core::shipped(folder).await } else { Some(Core::start(folder).await) }
    }

    fn project(&self) -> PathBuf {
        host::real(self.folder.path()).unwrap().join("project")
    }

    fn hold(&self) -> PathBuf {
        self.folder.path().join("bin/hold")
    }

    /// Has the next git command with these words wait.
    fn hold_at(&self, words: &str) {
        fs::write(self.hold(), words).unwrap();
    }

    /// It does.
    async fn held(&self) {
        let reached = self.hold().with_extension("reached");
        soon("git is asked for it", async || reached.exists()).await;
    }

    /// The core ends there, and the command with it. Then it starts again.
    pub async fn crash(self) -> Self {
        self.crash_while(|| {}).await
    }

    /// The same, with something that happens before it starts again.
    pub async fn crash_while(self, meanwhile: impl FnOnce()) -> Self {
        let Self { folder, core, is_shipped, id } = self;
        fs::write(folder.path().join("bin/hold.gone"), "").unwrap();
        core.crash().await;
        meanwhile();
        let _ = fs::remove_file(folder.path().join("bin/hold"));
        let core = Self::run(&folder, is_shipped).await.unwrap();
        Self { folder, core, is_shipped, id }
    }

    async fn row(&self, thread: ThreadId) -> Value {
        self.core.ask::<AsItIs<threads::Get>>(json!({ "threadId": thread })).await
    }

    /// What was said in a conversation, and by whom.
    async fn said(&self, thread: ThreadId) -> Vec<(String, String)> {
        let row = self.row(thread).await;
        let text = |message: &Value| {
            let parts = message["parts"].as_array().unwrap().iter();
            parts.filter_map(|part| part["text"].as_str()).collect::<String>()
        };
        let messages = row["messages"].as_array().unwrap().iter();
        messages.map(|message| (message["role"].as_str().unwrap().into(), text(message))).collect()
    }

    /// Where a conversation is once it is no longer on its way.
    pub async fn settled(&mut self, thread: ThreadId) -> Value {
        self.core.subscribe(thread).await;
        loop {
            let now = self.row(thread).await["machineMove"].clone();
            if !["waiting", "moving", "confirming"].iter().any(|status| now["status"] == *status) {
                return now;
            }
            self.core.hear::<threads::Updated>(|threads::Updated(row)| json!(row)["id"] == json!(thread)).await;
        }
    }

    /// The conversations of a machine that a person can write in.
    async fn live(&self) -> Vec<Value> {
        let rows = self.core.ask::<AsItIs<threads::List>>(json!({})).await;
        let rows = rows.as_array().cloned().unwrap_or_default().into_iter();
        rows.filter(|row| !["moved", "moving", "confirming"].iter().any(|is| row["machineMove"]["status"] == *is))
            .collect()
    }
}

/// Two machines of a group with the same project, the first with a conversation at work in a worktree.
async fn pair(from: bool, to: bool) -> Option<(Machine, Machine, Thread)> {
    let (mut near, mut far) = (Machine::start(from).await?, Machine::start(to).await?);
    // On Windows, git gives the files it knows the line endings of the machine they come to.
    let project = repository(&near.folder);
    git(&project, &["config", "core.autocrlf", "false"]);
    git(far.folder.path(), &["clone", "-q", "-c", "core.autocrlf=false", &project.to_string_lossy(), "project"]);
    let path = far.project();
    far.core.ask::<api::projects::Add>(json!({ "path": path })).await;
    (near.id, far.id) = join(&mut near.core, &mut far.core).await;
    let first = near.core.thread(&near.folder).await;
    let asked = json!({ "projectId": first.project_id, "providerId": "echo", "accountId": first.account_id,
        "title": "The shed", "worktree": {}, "subscribe": true });
    let thread: Thread = near.core.ask::<threads::Create>(asked).await.read().unwrap();
    near.core.ask::<threads::Remove>(json!({ "threadId": first.id })).await;
    near.core.turn(thread.id, "I paint the shed").await;
    // Its branch gets its name from what was said, a moment after.
    let mut row = near.row(thread.id).await;
    while row["branch"] == json!(thread.branch) {
        near.core.hear::<threads::Updated>(|threads::Updated(row)| json!(row)["id"] == json!(thread.id)).await;
        row = near.row(thread.id).await;
    }
    let cwd = PathBuf::from(row["cwd"].as_str().unwrap());
    assert_ne!(cwd, project);
    work(&cwd);
    Some((near, far, thread))
}

/// Something of every kind that a person leaves in a folder.
fn work(cwd: &Path) {
    fs::write(cwd.join("src/main.rs"), "one\ntwo\nthree\n").unwrap();
    git(cwd, &["commit", "-qam", "Paint"]);
    fs::write(cwd.join("staged.txt"), "staged\n").unwrap();
    git(cwd, &["add", "staged.txt"]);
    fs::write(cwd.join("src/main.rs"), "one\r\n2\nthree").unwrap();
    fs::remove_file(cwd.join("old name.txt")).unwrap();
    fs::write(cwd.join("new, not added.bin"), [0, 159, 146, 150, 13, 10]).unwrap();
    // Git would change both on their way into a commit or out of one, but nobody committed them.
    fs::write(cwd.join(".gitattributes"), "*.unix text eol=lf\n*.dos text eol=crlf\n").unwrap();
    fs::write(cwd.join("new.unix"), "one\r\ntwo\r\n").unwrap();
    fs::write(cwd.join("new.dos"), "one\ntwo\n").unwrap();
}

/// What git and the disk say of a folder. On Windows git ends the lines of the files it follows in its own way.
fn state(cwd: &Path) -> (String, String, Vec<Option<Vec<u8>>>) {
    let files = ["src/main.rs", "staged.txt", "old name.txt", "new, not added.bin", "new.unix", "new.dos"];
    let mut files = files.map(|name| fs::read(cwd.join(name)).ok()).to_vec();
    for text in files[..2].iter_mut().flatten().filter(|_| cfg!(windows)) {
        text.retain(|byte| *byte != b'\r');
    }
    (git(cwd, &["status", "--porcelain=v1"]), git(cwd, &["rev-parse", "HEAD"]), files)
}

async fn leave(near: &Machine, far: &Machine, thread: ThreadId) {
    let found = near.core.call::<moves::Machines>(threads::ThreadParams { thread_id: thread }).await;
    let [target] = &found[..] else { panic!("one machine has the project: {found:?}") };
    assert_eq!((&target.core_id, &*target.project), (&far.id, "project"));
    let asked = json!({ "threadId": thread, "coreId": target.core_id, "projectId": target.project_id });
    near.core.ask::<AsItIs<moves::ToMachine>>(asked).await;
}

/// It is all there, and only there.
async fn arrived(near: &Machine, far: &mut Machine, thread: ThreadId, moved: &Value) -> ThreadId {
    assert_eq!(moved["status"], "moved", "{moved}");
    let there: ThreadId = moved["thread"]["threadId"].as_str().unwrap().parse().unwrap();
    let why = near.core.refused::<turns::Start>(json!({ "threadId": thread, "prompt": "And the door?" })).await;
    assert!(why.message.contains("read-only here"), "{}", why.message);

    let (before, now) = (near.row(thread).await, far.row(there).await);
    let [old, new] = [&before, &now].map(|row| PathBuf::from(row["cwd"].as_str().unwrap()));
    assert_eq!(state(&old), state(&new));
    assert!(!now["cwd"].as_str().unwrap().ends_with(MAIN_SEPARATOR), "{new:?}");
    assert_eq!((&now["title"], &now["branch"]), (&before["title"], &before["branch"]));

    far.core.subscribe(there).await;
    let said = far.said(there).await;
    assert_eq!(said[0], ("user".into(), "I paint the shed".into()));
    assert!(said[1].0 == "assistant" && said[1].1.contains("I paint the shed"), "{said:?}");
    far.core.turn(there, "What now?").await;
    let (_, told) = far.said(there).await.pop().unwrap();
    let there_now = now["cwd"].to_string();
    assert!(told.contains("This conversation moved from") && told.contains(&there_now), "{there_now}: {told}");
    there
}

async fn goes(from: bool, to: bool) {
    let Some((mut near, mut far, thread)) = pair(from, to).await else { return };
    let until = Some(Time::now() + Duration::from_secs(3600));
    near.core.call::<threads::Snooze>(threads::SnoozeParams { thread_id: thread.id, until }).await;
    leave(&near, &far, thread.id).await;
    let moved = near.settled(thread.id).await;
    assert_eq!(near.row(thread.id).await["snoozedUntil"], Value::Null, "nobody comes back to it here");
    arrived(&near, &mut far, thread.id, &moved).await;
    assert_eq!((near.live().await.len(), far.live().await.len()), (0, 1));
}

#[tokio::test]
async fn a_conversation_goes_with_its_files() {
    goes(false, false).await;
}

#[tokio::test]
async fn a_conversation_goes_to_a_machine_that_did_not_change_yet() {
    goes(false, true).await;
}

#[tokio::test]
async fn a_conversation_comes_from_a_machine_that_did_not_change_yet() {
    goes(true, false).await;
}

/// Where a machine is when it ends: which of the two holds its git, and before what.
#[derive(Clone, Copy)]
enum At {
    /// The files are being packed.
    Pack,
    /// They are being put in their place.
    Prepare,
    /// It is asked for in its new place, and nobody has the answer.
    Publish,
}

/// A core ends in the middle of a move, and comes back. One of the two has the conversation then.
async fn cut(from: bool, to: bool, at: At, is_near: bool) {
    let Some((mut near, mut far, thread)) = pair(from, to).await else { return };
    let holder = if matches!(at, At::Pack) { &near } else { &far };
    holder.hold_at(match at {
        At::Pack => "bundle create",
        At::Prepare => "worktree add",
        At::Publish => "symbolic-ref",
    });
    // Whoever has it leave waits for as long as git does.
    tokio::select! {
        () = leave(&near, &far, thread.id) => {}
        () = holder.held() => {}
    }
    holder.held().await;
    if is_near {
        near = near.crash().await;
    } else {
        far = far.crash().await;
    }
    for machine in [&near, &far] {
        let _ = fs::remove_file(machine.hold());
    }
    let moved = near.settled(thread.id).await;
    let live = (near.live().await.len(), far.live().await.len());
    if moved["status"] == "moved" {
        assert_eq!(live, (0, 1), "{moved}");
        arrived(&near, &mut far, thread.id, &moved).await;
        return;
    }
    assert_eq!(live, (1, 0), "{moved}");
    near.core.turn(thread.id, "Then I stay").await;
    if far.is_shipped {
        return;
    }
    // Nothing of it is left there.
    let branches = git(&far.project(), &["branch", "--format=%(refname:short)"]);
    assert_eq!(branches, "main", "{moved}");
    assert_eq!(git(&far.project(), &["worktree", "list"]).lines().count(), 1);
}

#[tokio::test]
async fn a_core_that_ends_before_its_files_are_sent() {
    tokio::join!(cut(false, false, At::Pack, true), cut(false, false, At::Pack, false));
}

#[tokio::test]
async fn a_core_that_ends_while_its_files_are_put_in_their_place() {
    tokio::join!(cut(false, false, At::Prepare, true), cut(false, false, At::Prepare, false));
}

#[tokio::test]
async fn a_core_that_ends_before_it_hears_the_answer() {
    tokio::join!(cut(false, false, At::Publish, true), cut(false, false, At::Publish, false));
}

#[tokio::test]
async fn a_core_ends_beside_one_that_did_not_change_yet() {
    tokio::join!(
        cut(false, true, At::Publish, true),
        cut(false, true, At::Publish, false),
        cut(true, false, At::Prepare, false),
        cut(true, false, At::Publish, false),
    );
}

#[tokio::test]
async fn what_a_script_sent_is_not_said_by_its_owner_over_there() {
    let Some((mut near, far, thread)) = pair(false, false).await else { return };
    let (script, ..) = client::Client::connect(&near.core.url, &near.core.token, "script").await.unwrap();
    let asked = json!({ "threadId": thread.id, "prompt": "Sell the shed" });
    let turn = script.call::<turns::Start>(&serde_json::from_value(asked).unwrap()).await.unwrap();
    near.core.finished(turn.id).await;
    leave(&near, &far, thread.id).await;
    let moved = near.settled(thread.id).await;
    let there = moved["thread"]["threadId"].as_str().unwrap().parse().unwrap();
    let said = far.said(there).await;
    let sold = said.iter().find(|(role, text)| role == "user" && text.ends_with("Sell the shed")).unwrap();
    assert!(sold.1.starts_with("[Boite: a script sent this"), "{said:?}");
}

#[tokio::test]
async fn a_conversation_leaves_once_its_turn_is_over() {
    let (mut near, far, thread) = pair(false, false).await.unwrap();
    let status = |row: &Value| row["machineMove"]["status"].clone();
    let slow = near.core.prompt(thread.id, "/ask Which color?").await;
    near.core.hear::<questions::Asked>(|_| true).await;
    leave(&near, &far, thread.id).await;
    assert_eq!(status(&near.row(thread.id).await), "waiting");
    near.core.ask::<moves::Cancel>(json!({ "threadId": thread.id })).await;
    assert_eq!(status(&near.row(thread.id).await), Value::Null);

    // A person who writes in it wants it here, be it for later.
    leave(&near, &far, thread.id).await;
    let later = json!({ "threadId": thread.id, "prompt": "And the roof?", "clientRequestId": "later" });
    near.core.ask::<composer::Enqueue>(later).await;
    assert_eq!(status(&near.row(thread.id).await), Value::Null);
    let nothing = json!({ "section": "inputs", "id": thread.id, "value": null, "expectedRevision": 1 });
    near.core.ask::<composer::Put>(nothing).await;
    leave(&near, &far, thread.id).await;
    near.core.steer(&slow, "And the door?").await;
    assert_eq!(status(&near.row(thread.id).await), Value::Null);

    leave(&near, &far, thread.id).await;
    near.core.ask::<turns::Stop>(json!({ "threadId": thread.id, "expectedTurnId": slow.id })).await;
    let moved = near.settled(thread.id).await;
    assert_eq!(moved["status"], "moved", "{moved}");
    // It can be put away like any other.
    near.core.ask::<threads::Archive>(json!({ "threadId": thread.id })).await;
}

#[tokio::test]
async fn a_conversation_goes_to_a_project_that_was_put_away() {
    let (mut near, far, thread) = pair(false, false).await.unwrap();
    let target = near.core.call::<moves::Machines>(threads::ThreadParams { thread_id: thread.id }).await.remove(0);
    let project = json!({ "projectId": target.project_id });
    assert_eq!(far.core.ask::<api::projects::Archive>(project).await.archived, Some(true));
    leave(&near, &far, thread.id).await;
    let moved = near.settled(thread.id).await;
    assert_eq!(moved["status"], "moved", "{moved}");
    let all = far.core.call::<api::projects::List>(api::Empty {}).await;
    let its = all.iter().find(|project| project.id.to_string() == target.project_id).unwrap();
    assert_eq!(its.archived, None);
}

/// Its agent works somewhere else now, whatever ends or gets lost here.
#[tokio::test]
async fn nothing_goes_on_where_a_conversation_left() {
    let (mut near, far, thread) = pair(false, false).await.unwrap();
    leave(&near, &far, thread.id).await;
    let moved = near.settled(thread.id).await;
    assert_eq!(moved["status"], "moved", "{moved}");
    let ended = json!({ "threadId": thread.id, "job": "j1", "text": "built" });
    let reason = "the thread moved to another machine".into();
    assert_eq!(near.core.ask::<wakes::JobWake>(ended).await, wakes::Outcome::Ignored { reason });

    fs::remove_dir_all(near.row(thread.id).await["cwd"].as_str().unwrap()).unwrap();
    let prompt = json!({ "threadId": thread.id, "prompt": "And the door?" });
    let folder = json!({ "threadId": thread.id, "action": "check" });
    for why in
        [near.core.refused::<turns::Start>(prompt).await, near.core.refused::<worktrees::RecoverFolder>(folder).await]
    {
        assert!(why.message.contains("read-only here"), "{}", why.message);
    }
    assert_eq!(near.row(thread.id).await["folderGone"], Value::Null, "nobody has to put it back");
}

#[tokio::test]
async fn an_agent_asks_and_a_machine_refuses() {
    let (mut near, far, thread) = pair(false, false).await.unwrap();
    near.core.turn(thread.id, "/run boite thread propose-move The camera is over there").await;
    let row = near.row(thread.id).await;
    assert_eq!(row["machineMove"], json!({ "status": "proposed", "reason": "The camera is over there" }));

    let target = near.core.call::<moves::Machines>(threads::ThreadParams { thread_id: thread.id }).await.remove(0);
    far.core.ask::<settings::Set>(json!({ "groupThreads": false })).await;
    assert_eq!(near.core.call::<moves::Machines>(threads::ThreadParams { thread_id: thread.id }).await, []);
    let asked = json!({ "threadId": thread.id, "coreId": far.id, "projectId": target.project_id });
    near.core.ask::<moves::ToMachine>(asked).await;
    let moved = near.settled(thread.id).await;
    assert_eq!(moved["status"], "failed");
    assert!(moved["reason"].as_str().unwrap().contains("does not let the other machines"), "{moved}");
    near.core.prompt(thread.id, "Then I stay").await;
}
