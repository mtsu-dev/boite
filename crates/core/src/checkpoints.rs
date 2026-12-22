//! What each turn changed: a copy of the files before it and after it, for the person who takes it back.

use crate::{
    App,
    error::{Error, Result, log, refuse},
    git::{Git, OUTSIDE},
    snapshot::{Change, PATIENCE, Repository, Snapshot, Undo, held},
    store::{Row, Tx},
};
use api::{
    Problem, ThreadId, TurnId,
    branches::{Files, FilesStatus},
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use tokio::{fs, time::timeout};

/// How many turns of a conversation keep theirs.
const KEPT: usize = 50;
/// How a client knows that files stayed as they are because somebody else changes them.
const BUSY: &str = "busy";

#[derive(Debug, Serialize, Deserialize)]
struct Checkpoint {
    turn: TurnId,
    thread: ThreadId,
    /// The top of the repository.
    root: PathBuf,
    before: Snapshot,
    after: Option<Snapshot>,
}

impl Row for Checkpoint {
    const TABLE: &'static str = "checkpoints";
    const NAME: &'static str = "checkpoint";
    type Id = TurnId;

    fn id(&self) -> TurnId {
        self.turn
    }
}

/// Notes the files a turn starts from. Outside a repository there is nothing to do.
pub async fn before(app: &'static App, thread: &Thread, turn: TurnId) {
    let noted = async {
        let repository = Repository::open(Path::new(&thread.cwd)).await?;
        let _alone = app.repositories.lock(repository.root.clone()).await;
        let before = repository.snapshot().await?;
        let (thread, root) = (thread.id, repository.root);
        app.write(|tx| {
            // One that ended a moment ago ended with these files.
            for mut last in tx.rows::<Checkpoint>("WHERE thread = ?1 AND data ->> 'after' IS NULL", [thread])? {
                if last.root == root {
                    last.after = Some(before.clone());
                    tx.put(&last)?;
                }
            }
            tx.put(&Checkpoint { turn, thread, root, before, after: None })
        })
    };
    report(timeout(PATIENCE, noted).await.unwrap_or_else(|late| Err(late.into())));
}

/// Notes the files a turn ends with.
pub async fn after(app: &'static App, turn: TurnId) {
    let noted = async {
        let Some(checkpoint) = app.read(|view| view.find::<Checkpoint>(turn))? else { return Ok(()) };
        if !fs::try_exists(&checkpoint.root).await? {
            return Ok(());
        }
        let repository = Repository::open(&checkpoint.root).await?;
        let _alone = app.repositories.lock(repository.root.clone()).await;
        let after = repository.snapshot().await?;
        let kept = app.write(|tx| {
            // The next turn may have noted it already, or the conversation may be gone.
            if let Some(last) = tx.find::<Checkpoint>(turn)?.filter(|last| last.after.is_none()) {
                tx.put(&Checkpoint { after: Some(after), ..last })?;
            }
            let old = "DELETE FROM checkpoints WHERE thread = ?1 AND rowid NOT IN
                         (SELECT rowid FROM checkpoints WHERE thread = ?1 ORDER BY rowid DESC LIMIT ?2)";
            tx.execute(old, (checkpoint.thread, KEPT as i64))?;
            tx.rows::<Checkpoint>("WHERE thread = ?1 ORDER BY rowid", [checkpoint.thread])
        })?;
        let mut trees = vec![];
        for Checkpoint { before, after, .. } in kept.into_iter().filter(|kept| kept.root == repository.root) {
            trees.extend([Some(before), after].into_iter().flatten().map(|snapshot| snapshot.tree));
        }
        repository.hold(checkpoint.thread, &trees).await
    };
    report(noted.await);
}

/// A turn goes on without its checkpoint. A folder in no repository is no news.
fn report(noted: Result<()>) {
    if let Err(error) = noted
        && !matches!(error, Error::Because(..))
    {
        log!("checkpoint: {error:?}");
    }
}

/// The conversation goes from the trash, and its trees with it.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    // The project has the refs of all its worktrees, and is there when they are not.
    let sql = "SELECT data ->> 'root' FROM checkpoints WHERE thread = ?1
               UNION SELECT projects.data ->> 'path' FROM trash JOIN projects ON projects.id = trash.data ->> 'projectId'
                      WHERE trash.id = ?1";
    let roots = tx.all(sql, [thread], |row| row.get::<_, String>(0))?;
    tx.execute("DELETE FROM checkpoints WHERE thread = ?1", [thread])?;
    tx.then(move |_| {
        tokio::spawn(async move {
            for root in roots {
                let _ = Git::at(root).run(["update-ref", "-d", &held(thread)]).await;
            }
        });
    });
    Ok(())
}

/// Puts the files that some turns of a conversation changed, the oldest first, back as they were before them. Says what
/// became of them, nothing outside a repository, and how to undo it.
pub async fn rewind(app: &'static App, cwd: &str, turns: &[TurnId]) -> (Option<Files>, Option<Undo>) {
    match take_back(app, Path::new(cwd), turns).await {
        Ok(None) => (Some(Files::default()), None),
        Ok(Some(undo)) => (Some(restored(&undo)), Some(undo)),
        Err(error) => {
            let Problem { message, data, .. } = error.problem();
            let why = data.as_ref().and_then(|data| data["reason"].as_str());
            let busy = (why == Some(BUSY)).then_some(true);
            let left = Files { status: FilesStatus::Unavailable, count: 0, reason: Some(message), busy };
            (Some(left).filter(|_| why != Some(OUTSIDE)), None)
        }
    }
}

pub fn restored(undo: &Undo) -> Files {
    Files { status: FilesStatus::Restored, count: undo.count, ..Files::default() }
}

async fn take_back(app: &'static App, cwd: &Path, turns: &[TurnId]) -> Result<Option<Undo>> {
    let repository = Repository::open(cwd).await?;
    // Whatever begins to work here from now on waits for its own copy, so for this.
    let _alone = app.repositories.lock(repository.root.clone()).await;
    let (busy, noted) = app.read(|view| {
        let busy = "SELECT count(*) > 0 FROM threads
                     WHERE (data ->> 'status' IN ('running', 'waiting') OR data ->> 'backgroundWork' IS NOT NULL)
                       AND (data ->> 'cwd' = ?1 OR substr(data ->> 'cwd', 1, length(?1) + 1) IN (?1 || '/', ?1 || '\\'))";
        let noted = turns.iter().map(|turn| view.find::<Checkpoint>(*turn)).collect::<Result<Vec<_>>>()?;
        Ok((view.one::<bool>(busy, [repository.root.to_string_lossy()])?, noted))
    })?;
    if busy == Some(true) {
        return Err(Error::Because("An agent is working in this folder.".into(), json!({ "reason": BUSY })));
    }
    let Some(noted) = noted.into_iter().collect::<Option<Vec<_>>>() else {
        refuse!("These turns have no copy of the files they started from.");
    };
    taken_back(&repository, &noted).await
}

async fn taken_back(repository: &Repository, noted: &[Checkpoint]) -> Result<Option<Undo>> {
    // By file: what it was before the first turn that changed it, and after the last.
    let mut files = BTreeMap::new();
    let mut last = None;
    for Checkpoint { root, before, after, .. } in noted {
        let Some(after) = after else { refuse!("The files of the last turn are still being noted.") };
        if *root != repository.root {
            refuse!("The conversation has moved to another folder since.");
        }
        let mut large = before.large.keys().chain(after.large.keys());
        if let Some(large) = large.find(|name| before.large.get(*name) != after.large.get(*name)) {
            refuse!("{large} is too large to have a copy.");
        }
        if repository.moved(before, after).await? {
            refuse!("Git itself changed files during these turns: a pull, a checkout or a rebase.");
        }
        for change in repository.changes(&before.tree, &after.tree).await? {
            let known = files.entry(change.path.clone()).or_insert_with(|| change.clone());
            known.to = change.to;
        }
        last = Some(after);
    }
    let changed = files.into_values().filter(|change| change.from != change.to);
    let back: Vec<_> = changed.map(|change| Change { from: change.to, to: change.from, ..change }).collect();
    match last {
        Some(last) if !back.is_empty() => repository.make(&last.tree, &back).await.map(Some),
        _ => Ok(None),
    }
}

/// Puts back what a rewind changed, or the other way round, unless the files changed since.
pub async fn undo(app: &'static App, undo: &Undo) -> Result<Undo> {
    let repository = Repository::open(&undo.root).await?;
    let _alone = app.repositories.lock(repository.root.clone()).await;
    repository.undo(undo).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    fn git(folder: &Path, args: &[&str]) -> String {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let output = Command::new("git").current_dir(folder).args(identity).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    }

    #[tokio::test]
    async fn turns_are_taken_back_and_put_back() {
        let folder = std::env::temp_dir().join(format!("boite-checkpoints-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let write = |name: &str, text: &str| {
            fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
            fs::write(folder.join(name), text).unwrap();
        };
        let read = |name: &str| fs::read_to_string(folder.join(name)).ok();
        git(&folder, &["init", "-q", "-b", "main"]);
        write("kept.txt", "kept");
        write("edited.txt", "one");
        git(&folder, &["add", "."]);
        git(&folder, &["commit", "-q", "-m", "first"]);
        write("edited.txt", "the person's, not committed");
        write("staged.txt", "staged");
        git(&folder, &["add", "staged.txt"]);
        let status = git(&folder, &["status", "--porcelain"]);

        let repository = Repository::open(&folder).await.unwrap();
        let (thread, mut noted) = (ThreadId::new(), vec![]);
        let mut note = |before: &Snapshot, after: &Snapshot| {
            let (before, after) = (before.clone(), Some(after.clone()));
            noted.push(Checkpoint { turn: TurnId::new(), thread, root: folder.clone(), before, after });
        };
        let zero = repository.snapshot().await.unwrap();
        write("edited.txt", "the agent's");
        write("new/deep/file.txt", "new");
        git(&folder, &["add", "new"]);
        git(&folder, &["commit", "-q", "-m", "the agent commits"]);
        let one = repository.snapshot().await.unwrap();
        fs::remove_file(folder.join("kept.txt")).unwrap();
        write("edited.txt", "the agent's again");
        let two = repository.snapshot().await.unwrap();
        note(&zero, &one);
        note(&one, &two);
        write("elsewhere.txt", "the person goes on");

        let undo = taken_back(&repository, &noted).await.unwrap().unwrap();
        assert_eq!(undo.count, 3);
        assert_eq!(read("edited.txt").as_deref(), Some("the person's, not committed"));
        assert_eq!(read("kept.txt").as_deref(), Some("kept"));
        assert_eq!(read("elsewhere.txt").as_deref(), Some("the person goes on"));
        assert!(!folder.join("new").exists());

        let redo = repository.undo(&undo).await.unwrap();
        assert_eq!((read("edited.txt").as_deref(), read("kept.txt")), (Some("the agent's again"), None));
        assert_eq!(read("new/deep/file.txt").as_deref(), Some("new"));
        repository.undo(&redo).await.unwrap();
        assert_eq!((read("kept.txt").as_deref(), read("new/deep/file.txt")), (Some("kept"), None));
        repository.undo(&undo).await.unwrap();

        write("edited.txt", "changed after the turns");
        let refused = taken_back(&repository, &noted).await.unwrap_err();
        assert!(matches!(&refused, Error::Refused(why) if why.starts_with("edited.txt changed")), "{refused:?}");
        assert_eq!(read("edited.txt").as_deref(), Some("changed after the turns"));

        git(&folder, &["checkout", "-q", "-f", "HEAD~1"]);
        let away = repository.snapshot().await.unwrap();
        noted.last_mut().unwrap().after = Some(away);
        let refused = taken_back(&repository, &noted).await.unwrap_err();
        assert!(matches!(&refused, Error::Refused(why) if why.starts_with("Git")), "{refused:?}");

        // The person's own index never moved.
        assert!(status.contains("A  staged.txt") && git(&folder, &["stash", "list"]).is_empty());
        assert_eq!(git(&folder, &["for-each-ref", "--format=%(refname)"]), "refs/heads/main\n");
        repository.hold(thread, &[zero.tree.clone(), two.tree.clone()]).await.unwrap();
        git(&folder, &["gc", "-q", "--prune=now"]);
        assert_eq!(
            git(&folder, &["cat-file", "-p", &format!("{}:edited.txt", zero.tree)]),
            "the person's, not committed"
        );
        assert!(!git(&folder, &["log", "--all", "--format=%s"]).contains("boite"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
