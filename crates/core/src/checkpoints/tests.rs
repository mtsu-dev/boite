use super::{
    back::{Taken, taken_back},
    *,
};
use crate::snapshot::CONFLICT;
use std::{fs, process::Command};

/// A folder with three files, all committed, and another that is one commit further: `shared.ts` changed there,
/// `added.ts` is new and `gone.ts` is not there any more.
struct Place {
    all: PathBuf,
    cwd: PathBuf,
}

const BASE: &str = "git init -q -b main; printf initial > app.ts; printf v1 > shared.ts; printf old > gone.ts
    git add .; git commit -qm base; git clone -q . $U
    cd $U; printf v2 > shared.ts; printf new > added.ts; git rm -q gone.ts; git add .; git commit -qm upstream";
const PULL: &str = "git pull -q --ff-only $U HEAD";

impl Place {
    fn new(name: &str) -> Self {
        let all = std::env::temp_dir().join(format!("boite-checkpoints-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&all);
        fs::create_dir_all(all.join("work")).unwrap();
        let all = all.canonicalize().unwrap();
        Self { cwd: all.join("work"), all }
    }

    fn run(&self, script: &str) -> String {
        let mut shell = Command::new("sh");
        shell.args(["-ec", script]).current_dir(&self.cwd).env("HOME", &self.all).env("U", self.all.join("upstream"));
        for who in ["AUTHOR", "COMMITTER"] {
            shell.env(format!("GIT_{who}_NAME"), "t").env(format!("GIT_{who}_EMAIL"), "t@t");
        }
        let output = shell.output().unwrap();
        assert!(output.status.success(), "{script}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    }

    fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.cwd.join(name)).ok()
    }

    async fn repository(&self) -> (Repository, Result<Option<Head>>) {
        let head = Head::read(&self.cwd).await;
        let repository = match &head {
            Ok(Some(_)) => Repository::open(&self.cwd).await,
            _ => Repository::own(&self.cwd, &self.all.join("copies")).await,
        };
        (repository.unwrap(), head)
    }

    /// A turn that does this, as it is noted.
    async fn turn(&self, script: &str) -> (Repository, Checkpoint) {
        let (repository, head) = self.repository().await;
        let mut noted = Checkpoint {
            turn: TurnId::new(),
            thread: ThreadId::new(),
            root: self.cwd.clone(),
            store: repository.store.clone(),
            before: repository.snapshot().await.unwrap(),
            after: None,
            is_blind: head.is_err(),
            head: head.unwrap_or_default(),
            brought: Brought::default(),
            reason: None,
        };
        self.run(script);
        match end_in(&repository, &noted).await {
            Ok((after, brought)) => (noted.after, noted.brought) = (Some(after), brought),
            Err(error) => noted.reason = Some(error.problem().message),
        }
        (repository, noted)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.all);
    }
}

/// How many files went back, how many git keeps, and which it shares with somebody else.
fn told((undo, git): &Taken) -> (usize, usize, Vec<&str>) {
    let git = git.as_ref();
    let shared = git.map_or(vec![], |git| git.refused_paths.iter().map(String::as_str).collect());
    (undo.as_ref().map_or(0, |undo| undo.count), git.map_or(0, |git| git.kept), shared)
}

#[tokio::test]
async fn turns_are_taken_back_and_put_back() {
    let place = Place::new("back");
    let write = |name: &str, text: &str| {
        fs::create_dir_all(place.cwd.join(name).parent().unwrap()).unwrap();
        fs::write(place.cwd.join(name), text).unwrap();
    };
    place.run(
        "git init -q -b main; printf kept > kept.txt; printf one > edited.txt; git add .; git commit -qm first
         printf 'not committed' > edited.txt; printf staged > staged.txt; git add staged.txt",
    );
    let status = place.run("git status --porcelain");
    let first = "printf 'the agent' > edited.txt; mkdir -p new/deep; printf new > new/deep/file.txt
        git add new; git commit -qm 'the agent commits'";
    let (repository, one) = place.turn(first).await;
    let (_, two) = place.turn("rm kept.txt; printf again > edited.txt").await;
    let (thread, trees) = (one.thread, [one.before.tree.clone(), two.after.clone().unwrap().tree]);
    let noted = [one, two];
    write("elsewhere.txt", "the person goes on");

    let undo = taken_back(&repository, &noted).await.unwrap().0.unwrap();
    assert_eq!(undo.count, 3);
    assert_eq!(place.read("edited.txt").as_deref(), Some("not committed"));
    assert_eq!(place.read("kept.txt").as_deref(), Some("kept"));
    assert_eq!(place.read("elsewhere.txt").as_deref(), Some("the person goes on"));
    assert!(!place.cwd.join("new").exists());

    let redo = repository.undo(&undo).await.unwrap();
    assert_eq!((place.read("edited.txt").as_deref(), place.read("kept.txt")), (Some("again"), None));
    assert_eq!(place.read("new/deep/file.txt").as_deref(), Some("new"));
    repository.undo(&redo).await.unwrap();
    assert_eq!((place.read("kept.txt").as_deref(), place.read("new/deep/file.txt")), (Some("kept"), None));
    repository.undo(&undo).await.unwrap();

    write("edited.txt", "changed after the turns");
    let Err(Error::Because(why, data)) = taken_back(&repository, &noted).await else { panic!("it took them back") };
    assert!(why.starts_with("edited.txt changed since") && data["reason"] == CONFLICT, "{why} {data}");
    assert_eq!(place.read("edited.txt").as_deref(), Some("changed after the turns"));

    // The person's own index never moved.
    assert!(status.contains("A  staged.txt") && place.run("git stash list").is_empty());
    assert_eq!(place.run("git for-each-ref '--format=%(refname)'"), "refs/heads/main\n");
    repository.hold(thread, &trees).await.unwrap();
    place.run("git gc -q --prune=now");
    assert_eq!(place.run(&format!("git cat-file -p {}:edited.txt", trees[0])), "not committed");
    assert!(!place.run("git log --all --format=%s").contains("boite"));
}

#[tokio::test]
async fn what_somebody_changed_between_two_turns_is_not_lost() {
    let place = Place::new("between");
    place.run("printf initial > app.ts");
    let (repository, one) = place.turn("printf agent > app.ts").await;
    place.run("printf outside > app.ts");
    let (_, two) = place.turn("printf agent > app.ts; printf new > new.ts").await;
    let why = taken_back(&repository, &[one, two]).await.unwrap_err().problem().message;
    assert!(why.starts_with("app.ts changed between"), "{why}");
    assert_eq!((place.read("app.ts").as_deref(), place.read("new.ts").as_deref()), (Some("agent"), Some("new")));
}

#[tokio::test]
async fn a_file_takes_the_place_of_a_folder_and_back() {
    let place = Place::new("folder");
    place.run("printf before > src; mkdir lib; printf before > lib/app.ts");
    let turn = "rm src; mkdir -p src/nested; printf agent > src/nested/app.ts; rm -r lib; printf agent > lib";
    let (repository, noted) = place.turn(turn).await;
    let taken = taken_back(&repository, &[noted]).await.unwrap();
    assert_eq!(told(&taken), (4, 0, vec![]));
    assert_eq!((place.read("src").as_deref(), place.read("lib/app.ts").as_deref()), (Some("before"), Some("before")));
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_keeps_who_may_read_it() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new("rights");
    place.run("printf one > secret; chmod 600 secret; printf one > run.sh; chmod 755 run.sh");
    let (repository, noted) = place.turn("printf two > secret; printf two > run.sh; chmod 644 run.sh").await;
    taken_back(&repository, &[noted]).await.unwrap();
    let mode = |name: &str| fs::metadata(place.cwd.join(name)).unwrap().permissions().mode() & 0o777;
    assert_eq!((place.read("secret").as_deref(), mode("secret"), mode("run.sh")), (Some("one"), 0o600, 0o755));
}

#[tokio::test]
async fn a_file_without_a_copy_stays_and_so_do_those_beside_it() {
    let place = Place::new("large");
    place.run("printf initial > app.ts; head -c 16777217 /dev/zero > large.bin");
    let (repository, beside) = place.turn("printf agent > app.ts").await;
    assert_eq!(told(&taken_back(&repository, &[beside]).await.unwrap()), (1, 0, vec![]));
    let edits =
        ["printf more >> large.bin", "rm large.bin", "head -c 16777218 /dev/zero > large.bin", "printf s > large.bin"];
    for edit in edits {
        let (_, noted) = place.turn(&format!("{edit}; printf '{edit}' > app.ts")).await;
        let why = taken_back(&repository, &[noted]).await.unwrap_err().problem().message;
        assert!(why.starts_with("large.bin had a version over the 16 MiB checkpoint limit"), "{why}");
        assert_eq!(place.read("app.ts").as_deref(), Some(edit));
    }

    // One that somebody made too large since is not written over.
    let (_, noted) = place.turn("printf small > other.bin").await;
    place.run("head -c 16777217 /dev/zero > other.bin");
    let why = taken_back(&repository, &[noted]).await.unwrap_err().problem().message;
    assert!(why.starts_with("other.bin changed since"), "{why}");
}

/// What was there before the turn, what the turn does, what goes back, and what is then in some files.
type Case = (&'static str, &'static str, (usize, usize, &'static [&'static str]), &'static str);

#[tokio::test]
async fn what_git_brought_stays_and_what_the_agent_committed_goes() {
    let cases: [(&str, Case); 21] = [
        ("a pull", ("", "printf a > app.ts; printf a > notes.md; PULL", (2, 3, &[]), "initial v2 new")),
        (
            "a pull and an edit of what it brought",
            ("", "PULL; printf a >> shared.ts; printf a > app.ts", (1, 2, &["shared.ts"]), "initial v2a new"),
        ),
        (
            "a commit, then a merge",
            (
                "",
                "printf a > app.ts; git commit -qam a; git pull -q --no-rebase --no-edit $U HEAD",
                (1, 3, &[]),
                "initial v2 new",
            ),
        ),
        (
            "a commit, then a pull that rebases",
            ("", "printf a > app.ts; git commit -qam a; git pull -q --rebase $U HEAD", (1, 3, &[]), "initial v2 new"),
        ),
        (
            "an orphan branch",
            (
                "",
                "git checkout -q --orphan fresh; printf a > app.ts; git commit -qam fresh",
                (1, 0, &[]),
                "initial v1 -",
            ),
        ),
        (
            "a pull that a soft reset hides",
            (
                "",
                "B=$(git rev-parse HEAD); PULL; git reset -q --soft $B; printf a > app.ts",
                (1, 0, &["added.ts", "gone.ts", "shared.ts"]),
                "initial v2 new",
            ),
        ),
        (
            "two rebases that cancel out",
            (
                "",
                "B=$(git rev-parse HEAD); git fetch -q $U HEAD; git rebase -q FETCH_HEAD; git rebase -q --onto $B FETCH_HEAD; printf a > shared.ts",
                (0, 0, &["shared.ts"]),
                "initial a -",
            ),
        ),
        ("a branch where it was", ("", "git switch -qc topic; printf a > app.ts", (1, 0, &[]), "initial v1 -")),
        (
            "other rules of what is ignored",
            (
                "printf '*.env' > .gitignore; git add .; git commit -qm rules; printf secret > a.env; cd $U; git pull -q --rebase ../work HEAD; printf '*.log' > .gitignore; git commit -qam rules",
                "PULL; printf a > app.ts",
                (1, 4, &["a.env"]),
                "initial v2 new",
            ),
        ),
        (
            "a stash",
            (
                "printf stashed > app.ts; printf draft > added.ts; git stash push -qu",
                "git stash pop -q; printf a > notes.md",
                (1, 0, &["added.ts", "app.ts"]),
                "stashed v1 draft",
            ),
        ),
        (
            "a stash that is stored again",
            (
                "printf stashed > app.ts; git stash push -q; printf other > shared.ts; git stash push -q",
                "S=$(git rev-parse stash@{1}); git stash pop -q stash@{1}; git stash store -q -m later $S; printf a > notes.md",
                (1, 0, &["app.ts"]),
                "stashed v1 -",
            ),
        ),
        (
            "subjects that read like a rebase",
            (
                "",
                "printf a > app.ts; git commit -qam 'Service (start): a'; printf a > shared.ts; git commit -qam 'Service (finish): b'",
                (2, 0, &[]),
                "initial v1 -",
            ),
        ),
        (
            "a conflict that is settled",
            (
                "",
                "printf a > app.ts; printf a > shared.ts; git commit -qam a; git pull -q --rebase $U HEAD 2>/dev/null >&2 || true; printf settled > shared.ts; git add .; git commit -q --no-edit; git -c core.editor=true rebase --continue 2>/dev/null >&2",
                (1, 2, &["shared.ts"]),
                "initial settled new",
            ),
        ),
        (
            "a hard reset over an edit",
            (
                "printf local > app.ts",
                "git fetch -q $U HEAD; git reset -q --hard FETCH_HEAD",
                (1, 3, &[]),
                "local v2 new",
            ),
        ),
        (
            "no log",
            (
                "git config core.logAllRefUpdates false; rm -r .git/logs",
                "printf a > app.ts; git commit -qam a; printf b > app.ts",
                (0, 0, &["app.ts"]),
                "b v1 -",
            ),
        ),
        (
            "a rebase of no branch",
            (
                "git checkout -q --detach",
                "git fetch -q $U HEAD; git rebase -q FETCH_HEAD; printf a > app.ts; git commit -qam a",
                (1, 3, &[]),
                "initial v2 new",
            ),
        ),
        (
            "a pick",
            (
                "cd $U; git commit -q --amend -m 'Service (start): a'",
                "git fetch -q $U HEAD; git cherry-pick FETCH_HEAD >/dev/null; printf a > app.ts; git commit -qam a",
                (1, 3, &[]),
                "initial v2 new",
            ),
        ),
        (
            "refs in a table",
            (
                "rm -rf .git; git init -q --ref-format=reftable; git add .; git commit -qm base; cd $U; git fetch -q ../work HEAD; git rebase -q --onto FETCH_HEAD HEAD~1",
                "printf a > app.ts; git commit -qam a; git pull -q --no-rebase --no-edit $U HEAD",
                (1, 3, &[]),
                "initial v2 new",
            ),
        ),
        (
            "a repository without a commit",
            ("rm -rf .git *.ts; git init -q", "PULL; printf a > notes.md", (1, 3, &[]), "initial v2 new"),
        ),
        (
            "a repository made meanwhile",
            ("rm -rf .git *.ts", "git init -q; PULL; printf a > notes.md", (1, 3, &[]), "initial v2 new"),
        ),
        (
            "a first commit",
            (
                "rm -rf .git; git init -q",
                "printf a > app.ts; git add .; git commit -qm first",
                (1, 0, &[]),
                "initial v1 -",
            ),
        ),
    ];
    for (place, (name, (before, turn, expected, then))) in cases.into_iter().enumerate() {
        let place = Place::new(&format!("git-{place}"));
        place.run(BASE);
        place.run(before);
        let (repository, noted) = place.turn(&turn.replace("PULL", PULL)).await;
        assert_eq!(noted.reason, None, "{name}");
        let head = place.run("git rev-parse HEAD; git stash list");
        let taken = taken_back(&repository, &[noted]).await.unwrap();
        assert_eq!(told(&taken), (expected.0, expected.1, expected.2.to_vec()), "{name}");
        let found = ["app.ts", "shared.ts", "added.ts"].map(|name| place.read(name).unwrap_or("-".into()));
        assert_eq!(found.join(" "), then, "{name}");
        assert_eq!(place.read("notes.md"), None, "{name}");
        assert_eq!(place.run("git rev-parse HEAD; git stash list"), head, "{name}");
    }
}

#[tokio::test]
async fn a_project_inside_a_repository_has_its_own_files_only() {
    let place = Place::new("inside");
    place.run(BASE);
    place.run("mkdir ' sub'; printf one > ' sub/app.ts'; printf '*.env' > .gitignore; git add .; git commit -qm sub");
    place.run("cd $U; git pull -q --rebase ../work HEAD; printf '*.log' > .gitignore; printf two > ' sub/app.ts'; git commit -qam up");
    place.run("printf secret > ' sub/a.env'");
    let sub = Place { cwd: place.cwd.join(" sub"), all: place.all.clone() };
    let (repository, noted) =
        sub.turn("cd ..; git pull -q --ff-only $U HEAD; printf a > app.ts; printf a > ' sub/notes.md'").await;
    let taken = taken_back(&repository, &[noted]).await.unwrap();
    // Nobody can tell what the new rules show from what the agent made.
    assert_eq!(told(&taken), (0, 1, vec!["a.env", "notes.md"]));
    assert_eq!((sub.read("app.ts").as_deref(), sub.read("a.env").as_deref()), (Some("two"), Some("secret")));
    assert_eq!(place.read("app.ts").as_deref(), Some("a"));
}

#[tokio::test]
async fn nothing_goes_back_where_git_cannot_say_what_it_did() {
    let many = "B=$(git rev-parse HEAD); PULL; git reset -q --mixed $B; for i in $(seq 63); do git commit -q --allow-empty -m $i; done";
    let broken = "rm -rf .git; printf 'gitdir: /nowhere' > .git; printf a > app.ts";
    for (name, turn) in [("many", many), ("broken", broken)] {
        let place = Place::new(name);
        place.run(BASE);
        let (repository, noted) = place.turn(&turn.replace("PULL", PULL)).await;
        assert!(noted.reason.is_some(), "{name}");
        taken_back(&repository, &[noted]).await.unwrap_err();
        assert_ne!(place.read("added.ts").or(place.read("app.ts")).as_deref(), Some("initial"), "{name}");
    }
}

#[tokio::test]
async fn no_program_of_the_repository_runs() {
    let place = Place::new("filter");
    place.run(BASE);
    place.run("printf '* filter=mark' > .gitattributes; printf stashed > gone.ts; git stash push -q");
    let turn = "PULL; printf a >> shared.ts; printf a > app.ts
        git config filter.mark.clean \"touch $HOME/ran; cat\"; git config filter.mark.smudge \"touch $HOME/ran; cat\"
        git config core.fsmonitor \"touch $HOME/ran\"";
    let (repository, noted) = place.turn(&turn.replace("PULL", PULL)).await;
    let why = taken_back(&repository, &[noted]).await.unwrap_err().problem().message;
    assert!(why.starts_with("app.ts is converted by a filter"), "{why}");
    assert!(!place.all.join("ran").exists());
    assert_eq!(place.read("app.ts").as_deref(), Some("a"));
}
