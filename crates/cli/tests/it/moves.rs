//! A conversation that goes from one machine of a group to another. Either of them may be the Boite that this one takes
//! over from, and either may end at any moment: there is one that goes on with it, and never two.

use crate::{
    core::{Core, Folder},
    group::{AsItIs, join},
    workspace::{ask, git, refused},
};
use api::{
    ThreadId, moves, projects, settings,
    threads::{self, Thread},
    turns,
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::{sleep, timeout};

/// A git that waits before one command for as long as the test wants, so that a core can end there.
const GIT: &str = r#"#!/bin/sh
hold="$(dirname "$0")/hold"
if [ -e "$hold" ] && [ ! -e "$hold.reached" ] && printf '%s' "$*" | grep -q -e "$(cat "$hold")"; then
  : > "$hold.reached"
  while [ -e "$hold" ]; do sleep 0.02; done
  [ ! -e "$hold.gone" ] || exit 1
fi
exec /usr/bin/git "$@"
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
        let bin = folder.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("git"), GIT).unwrap();
        fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).unwrap();
        let core = Self::run(&folder, is_shipped).await?;
        ask::<settings::Set>(&core, json!({ "groupThreads": true })).await;
        Some(Self { folder, core, is_shipped, id: String::new() })
    }

    async fn run(folder: &Folder, is_shipped: bool) -> Option<Core> {
        let path = format!("{}:/usr/bin:/bin", folder.path().join("bin").display());
        if is_shipped {
            Core::shipped_with(folder, [("PATH", path)]).await
        } else {
            Some(Core::start_with(folder, [("PATH", path)]).await)
        }
    }

    fn project(&self) -> PathBuf {
        self.folder.path().canonicalize().unwrap().join("project")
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
        let wait = async {
            while !reached.exists() {
                sleep(Duration::from_millis(10)).await;
            }
        };
        timeout(Duration::from_secs(30), wait).await.expect("git is asked for it");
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
        self.core.call::<AsItIs<threads::Get>>(serde_json::from_value(json!({ "threadId": thread })).unwrap()).await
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
        ask::<threads::Subscribe>(&self.core, json!({ "threadId": thread })).await;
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
        let rows = self.core.call::<AsItIs<threads::List>>(serde_json::from_value(json!({})).unwrap()).await;
        let rows = rows.as_array().cloned().unwrap_or_default().into_iter();
        rows.filter(|row| !["moved", "moving", "confirming"].iter().any(|is| row["machineMove"]["status"] == *is))
            .collect()
    }
}

/// Two machines of a group with the same project, the first with a conversation at work in a worktree.
async fn pair(from: bool, to: bool) -> Option<(Machine, Machine, Thread)> {
    let (mut near, mut far) = (Machine::start(from).await?, Machine::start(to).await?);
    let project = crate::workspace::repository(&near.folder);
    git(far.folder.path(), &["clone", "-q", &project.to_string_lossy(), "project"]);
    let path = far.project();
    ask::<projects::Add>(&far.core, json!({ "path": path })).await;
    (near.id, far.id) = join(&mut near.core, &mut far.core).await;
    let first = near.core.thread(&near.folder).await;
    let asked = json!({ "projectId": first.project_id, "providerId": "echo", "accountId": first.account_id,
        "title": "The shed", "worktree": {}, "subscribe": true });
    let thread: Thread =
        near.core.call::<threads::Create>(serde_json::from_value(asked).unwrap()).await.read().unwrap();
    ask::<threads::Remove>(&near.core, json!({ "threadId": first.id })).await;
    let turn = near.core.prompt(thread.id, "I paint the shed").await.id;
    near.core.finished(turn).await;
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
}

/// What git and the disk say of a folder.
fn state(cwd: &Path) -> (String, String, Vec<Option<Vec<u8>>>) {
    let files = ["src/main.rs", "staged.txt", "old name.txt", "new, not added.bin"];
    let files = files.map(|name| fs::read(cwd.join(name)).ok()).to_vec();
    (git(cwd, &["status", "--porcelain=v1"]), git(cwd, &["rev-parse", "HEAD"]), files)
}

async fn leave(near: &Machine, far: &Machine, thread: ThreadId) {
    let found = near.core.call::<moves::Machines>(threads::ThreadParams { thread_id: thread }).await;
    let [target] = &found[..] else { panic!("one machine has the project: {found:?}") };
    assert_eq!((&target.core_id, &*target.project), (&far.id, "project"));
    let asked = json!({ "threadId": thread, "coreId": target.core_id, "projectId": target.project_id });
    near.core.call::<AsItIs<moves::ToMachine>>(serde_json::from_value(asked).unwrap()).await;
}

/// It is all there, and only there.
async fn arrived(near: &Machine, far: &mut Machine, thread: ThreadId, moved: &Value) -> ThreadId {
    assert_eq!(moved["status"], "moved", "{moved}");
    let there: ThreadId = moved["thread"]["threadId"].as_str().unwrap().parse().unwrap();
    let why = refused::<turns::Start>(&near.core, json!({ "threadId": thread, "prompt": "And the door?" })).await;
    assert!(why.message.contains("read-only here"), "{}", why.message);

    let (before, now) = (near.row(thread).await, far.row(there).await);
    let [old, new] = [&before, &now].map(|row| PathBuf::from(row["cwd"].as_str().unwrap()));
    assert_eq!(state(&old), state(&new));
    assert_eq!((&now["title"], &now["branch"]), (&before["title"], &before["branch"]));

    ask::<threads::Subscribe>(&far.core, json!({ "threadId": there })).await;
    let said = far.said(there).await;
    assert_eq!(said[0], ("user".into(), "I paint the shed".into()));
    assert!(said[1].0 == "assistant" && said[1].1.contains("I paint the shed"), "{said:?}");
    let turn = far.core.prompt(there, "What now?").await.id;
    far.core.finished(turn).await;
    let (_, told) = far.said(there).await.pop().unwrap();
    assert!(told.contains("This conversation moved from") && told.contains(&*new.to_string_lossy()), "{told}");
    there
}

async fn goes(from: bool, to: bool) {
    let Some((mut near, mut far, thread)) = pair(from, to).await else { return };
    leave(&near, &far, thread.id).await;
    let moved = near.settled(thread.id).await;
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
    leave(&near, &far, thread.id).await;
    let holder = if matches!(at, At::Pack) { &near } else { &far };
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
    let turn = near.core.prompt(thread.id, "Then I stay").await.id;
    near.core.finished(turn).await;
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
async fn a_conversation_leaves_once_its_turn_is_over() {
    let (mut near, far, thread) = pair(false, false).await.unwrap();
    let status = |row: &Value| row["machineMove"]["status"].clone();
    let slow = near.core.prompt(thread.id, "/ask Which color?").await.id;
    leave(&near, &far, thread.id).await;
    assert_eq!(status(&near.row(thread.id).await), "waiting");
    ask::<moves::Cancel>(&near.core, json!({ "threadId": thread.id })).await;
    assert_eq!(status(&near.row(thread.id).await), Value::Null);

    // A person who writes in it wants it here.
    leave(&near, &far, thread.id).await;
    let next = near.core.prompt(thread.id, "And the door?").await.id;
    assert_eq!(status(&near.row(thread.id).await), Value::Null);

    leave(&near, &far, thread.id).await;
    ask::<turns::Stop>(&near.core, json!({ "threadId": thread.id, "expectedTurnId": next })).await;
    ask::<turns::Stop>(&near.core, json!({ "threadId": thread.id, "expectedTurnId": slow })).await;
    let moved = near.settled(thread.id).await;
    assert_eq!(moved["status"], "moved", "{moved}");
    // It can be put away like any other.
    ask::<threads::Archive>(&near.core, json!({ "threadId": thread.id })).await;
}

#[tokio::test]
async fn an_agent_asks_and_a_machine_refuses() {
    let (mut near, far, thread) = pair(false, false).await.unwrap();
    let turn = near.core.prompt(thread.id, "/run boite thread propose-move The camera is over there").await.id;
    near.core.finished(turn).await;
    let row = near.row(thread.id).await;
    assert_eq!(row["machineMove"], json!({ "status": "proposed", "reason": "The camera is over there" }));

    let target = near.core.call::<moves::Machines>(threads::ThreadParams { thread_id: thread.id }).await.remove(0);
    ask::<settings::Set>(&far.core, json!({ "groupThreads": false })).await;
    assert_eq!(near.core.call::<moves::Machines>(threads::ThreadParams { thread_id: thread.id }).await, []);
    let asked = json!({ "threadId": thread.id, "coreId": far.id, "projectId": target.project_id });
    ask::<moves::ToMachine>(&near.core, asked).await;
    let moved = near.settled(thread.id).await;
    assert_eq!(moved["status"], "failed");
    assert!(moved["reason"].as_str().unwrap().contains("does not let the other machines"), "{moved}");
    near.core.prompt(thread.id, "Then I stay").await;
}

/// A machine with a conversation at work in a worktree of one project, and another project.
async fn shop() -> (Folder, Core, Thread, projects::Project) {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    crate::workspace::repository(&folder);
    let shop = folder.path().join("shop");
    fs::create_dir(&shop).unwrap();
    git(&shop, &["init", "-q", "-b", "main"]);
    git(&shop, &["commit", "-q", "--allow-empty", "-m", "First"]);
    let shop = ask::<projects::Add>(&core, json!({ "path": shop })).await;
    let first = core.thread(&folder).await;
    let asked = json!({ "projectId": first.project_id, "providerId": "echo", "accountId": first.account_id,
        "title": "The shed", "worktree": {}, "subscribe": true });
    let thread: Thread = core.call::<threads::Create>(serde_json::from_value(asked).unwrap()).await.read().unwrap();
    let turn = core.prompt(thread.id, "I paint the shed").await.id;
    core.finished(turn).await;
    (folder, core, thread, shop)
}

#[tokio::test]
async fn a_conversation_goes_on_in_another_project() {
    let (_folder, mut core, thread, shop) = shop().await;
    let row =
        async |core: &Core| ask::<threads::Get>(core, json!({ "threadId": thread.id })).await.read().unwrap().thread;
    let asked = json!({ "threadId": thread.id, "projectId": shop.id });
    let busy = core.prompt(thread.id, "/ask Which color?").await.id;
    ask::<moves::Move>(&core, asked.clone()).await;
    assert_eq!(row(&core).await.pending_move.unwrap().project, "shop");
    ask::<moves::MoveCancel>(&core, json!({ "threadId": thread.id })).await;
    assert_eq!(row(&core).await.pending_move, None);

    // What waits to be said is said there.
    ask::<moves::Move>(&core, asked).await;
    let next = core.prompt(thread.id, "And the door?").await.id;
    ask::<turns::Stop>(&core, json!({ "threadId": thread.id, "expectedTurnId": busy })).await;
    core.finished(next).await;
    let now = row(&core).await;
    assert_eq!((now.project_id, now.pending_move, now.move_note), (Some(shop.id), None, None));
    assert!(core.last_words(thread.id).await.contains("This thread moved from project project"));
    assert!(now.cwd.starts_with(&shop.path) && now.cwd != shop.path && Path::new(&now.cwd).is_dir(), "{}", now.cwd);
    assert_eq!(git(Path::new(&now.cwd), &["branch", "--show-current"]), now.branch.unwrap());
    let why = refused::<moves::Move>(&core, json!({ "threadId": thread.id, "projectId": shop.id })).await;
    assert!(why.message.contains("already"), "{}", why.message);
}

#[tokio::test]
async fn an_agent_goes_on_in_another_project() {
    let (_folder, mut core, thread, shop) = shop().await;
    let turn = core.prompt(thread.id, "/run boite thread move Shop").await.id;
    core.finished(turn).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains(&format!("Moves to shop ({}) when this turn ends", shop.path)), "{said}");
    let turn = core.prompt(thread.id, "/run pwd").await.id;
    core.finished(turn).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains(&shop.path), "{said}");
    let messages = core.messages(thread.id).await;
    let lines =
        messages.iter().filter_map(|message| json!(message.parts)[0]["moved"]["note"].as_str().map(String::from));
    let lines: Vec<_> = lines.collect();
    assert!(lines.len() == 1 && lines[0].starts_with("You moved this thread from project project"), "{lines:?}");
}
