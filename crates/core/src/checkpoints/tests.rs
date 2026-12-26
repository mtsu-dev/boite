mod cases;
mod old;

use super::{
    back::{Taken, taken_back},
    *,
};
use crate::snapshot::CONFLICT;
use cases::GIT;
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
        let all = host::real(all).unwrap();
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
        self.turn_and(script, "").await
    }

    /// The same with what somebody did once it was over and before it was noted.
    async fn turn_and(&self, script: &str, later: &str) -> (Repository, Checkpoint) {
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
        // The clock of a disk is some milliseconds late.
        let pause = || std::thread::sleep(Duration::from_millis(30));
        pause();
        let began = Time::now();
        pause();
        self.run(script);
        let over = Time::now();
        pause();
        self.run(later);
        // Its end opens the repository again, and finds the filters that are there by then.
        let again = match &noted.head {
            Some(_) => Repository::open(&self.cwd).await,
            None => Repository::own(&self.cwd, &self.all.join("copies")).await,
        };
        let ended = match again {
            Ok(again) => end_in(&again, Head::read(&self.cwd).await, &noted, (began, over)).await,
            Err(error) => Err(error),
        };
        match ended {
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
    #[cfg(unix)]
    {
        place.run("rm edited.txt; mkfifo edited.txt");
        let Err(Error::Because(why, _)) = repository.undo(&redo).await else { panic!("it wrote into a pipe") };
        assert!(why.starts_with("edited.txt changed since the undo"), "{why}");
        place.run("rm edited.txt");
    }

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

/// Its copy comes later, and very late when the core was killed in between.
#[tokio::test]
async fn what_somebody_wrote_once_the_turn_was_over_is_not_its_work() {
    for start in ["", BASE] {
        let place = Place::new("since");
        place.run(start);
        place.run("mkdir -p src; printf initial > src/app.ts; printf v1 > shared.ts; printf old > gone.ts");
        let work = "printf turn > src/app.ts; printf turn > shared.ts; touch -t 202001010000 src/app.ts src shared.ts";
        let (repository, noted) = place.turn_and(work, "printf mine > shared.ts; rm gone.ts").await;
        let taken = taken_back(&repository, &[noted]).await.unwrap();
        assert_eq!(told(&taken), (1, 0, vec!["gone.ts", "shared.ts"]));
        let left = ["src/app.ts", "shared.ts", "gone.ts"].map(|name| place.read(name));
        assert_eq!(left, [Some("initial".into()), Some("mine".into()), None]);
    }
}

/// The files of a folder that is moved keep all their times.
#[tokio::test]
async fn a_folder_goes_back_only_where_the_turn_moved_it_in() {
    for start in ["", BASE] {
        let place = Place::new("moved");
        place.run(start);
        place.run(
            "mkdir -p src $U-1/in $U-2/in; for i in 1 2; do printf $i > $U-$i/a.ts; printf $i > $U-$i/in/b.ts; done",
        );
        // The person goes on beside what the agent moved.
        let mine = "mv $U-2 src/mine; printf mine > src/new.ts; printf mine > new.ts";
        let (repository, noted) = place.turn_and("mv $U-1 work; printf turn > work/c.ts", mine).await;
        let taken = taken_back(&repository, &[noted]).await.unwrap();
        assert_eq!(told(&taken), (3, 0, vec!["new.ts", "src/mine/a.ts", "src/mine/in/b.ts", "src/new.ts"]));
        let left = ["work/a.ts", "work/in/b.ts", "src/mine/a.ts", "src/mine/in/b.ts"].map(|name| place.read(name));
        assert_eq!(left, [None, None, Some("2".into()), Some("2".into())]);
    }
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

#[tokio::test]
async fn what_git_brought_stays_and_what_the_agent_committed_goes() {
    for (place, (name, (before, turn, expected, then))) in GIT.into_iter().enumerate() {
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
async fn a_folder_in_no_repository_has_the_files_of_those_in_it() {
    let place = Place::new("around");
    place.run(
        "mkdir node_modules front; printf one | tee .env node_modules/a front/a front/a.log front/own > app.ts
        cd front; git init -q . ; git init -q lib; printf one > lib/a; printf '*.log' > .gitignore; echo own > .git/info/exclude",
    );
    let edits = "printf two | tee .env node_modules/a front/a front/a.log front/lib/a front/new front/own > app.ts";
    let (repository, noted) = place.turn(edits).await;
    let taken = taken_back(&repository, &[noted]).await.unwrap();
    assert_eq!(told(&taken), (5, 0, vec![]));
    let read = |names: &[&str]| names.iter().map(|name| place.read(name).unwrap_or("-".into())).collect::<Vec<_>>();
    assert_eq!(read(&["app.ts", "front/a", "front/lib/a", "front/new"]), ["one", "one", "one", "-"]);
    // What nobody works on, or a `.gitignore` names, is as the turn left it. The list that a repository in there keeps to
    // itself is not asked.
    assert_eq!(read(&[".env", "node_modules/a", "front/a.log", "front/own"]), ["two", "two", "two", "one"]);
}

#[tokio::test]
async fn nothing_goes_back_where_git_cannot_say_what_it_did() {
    let many = "B=$(git rev-parse HEAD); PULL; git reset -q --mixed $B; for i in $(seq 63); do git commit -q --allow-empty -m $i; done";
    let broken = "rm -rf .git; printf 'gitdir: /nowhere' > .git; printf a > app.ts";
    // The person's own work comes back, and git cannot list what is put aside before that nor after.
    let popped = "cp stashed .git/refs/stash; rm stashed; git stash pop -q; echo 1111111111111111111111111111111111111111 > .git/refs/stash";
    let aside = "printf kept > app.ts; git stash push -q; cp .git/refs/stash stashed
        echo 1111111111111111111111111111111111111111 > .git/refs/stash";
    for (name, before, turn) in [("many", "", many), ("broken", "", broken), ("stash", aside, popped)] {
        let place = Place::new(name);
        place.run(BASE);
        place.run(before);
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

#[tokio::test]
async fn a_branch_that_gets_its_name_as_the_turn_ends_keeps_the_files() {
    let place = Place::new("named");
    place.run("git init -q -b wt-1; printf one > app.ts; git add .; git commit -qm first");
    let (repository, noted) = place.turn("printf agent > app.ts").await;
    let head = Head::read(&place.cwd).await;
    place.run("git branch -m wt-1 write-a-file");
    let (after, _) = end_in(&repository, head, &noted, (Time(0), Time::now())).await.unwrap();
    assert_eq!(after.tree, noted.after.unwrap().tree);
}
