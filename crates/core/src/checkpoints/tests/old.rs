//! What the Boite before this one kept, as it wrote it.

use super::{
    super::old::{Old, folder, forget},
    *,
};
use crate::{snapshot::LARGE, token};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

/// A folder, and what that Boite noted of the turns of one conversation there.
struct Kept {
    place: Place,
    thread: ThreadId,
}

impl Kept {
    fn new(name: &str) -> Self {
        let kept = Self { place: Place::new(name), thread: ThreadId::new() };
        fs::create_dir_all(kept.folder().join("objects")).unwrap();
        kept
    }

    fn folder(&self) -> PathBuf {
        folder(&self.place.all, self.thread)
    }

    /// The list of what stands there, whose contents it keeps.
    fn files(&self) -> Value {
        let found = self.place.run("find . -name .git -prune -o ! -type d -print");
        let entry = |name: &str| {
            let path = self.place.cwd.join(name);
            let about = fs::symlink_metadata(&path).unwrap();
            let mode = about.permissions().mode() & 0o777;
            if about.is_symlink() {
                let link = fs::read_link(path).unwrap().to_string_lossy().into_owned();
                return json!({ "hash": token::hash(&link), "mode": mode, "link": link });
            }
            if about.len() > LARGE {
                return json!({ "hash": token::hash(format!("unbacked:{}", about.len())), "mode": mode, "unbacked": true });
            }
            let content = fs::read(path).unwrap();
            let hash = token::hash(&content);
            // It packs what is worth it.
            let stored = if content.len() < 64 { content } else { zstd::encode_all(&*content, 3).unwrap() };
            fs::write(self.folder().join("objects").join(&hash), stored).unwrap();
            json!({ "hash": hash, "mode": mode })
        };
        found.lines().map(|name| (name[2..].to_owned(), entry(&name[2..]))).collect::<serde_json::Map<_, _>>().into()
    }

    /// A turn that does this, as it was noted, and what else it had to say of it.
    fn turn(&self, script: &str, more: Value) -> TurnId {
        let before = self.files();
        self.place.run(script);
        let mut list = json!({ "root": self.place.cwd, "messages": [], "before": before, "after": self.files() });
        list.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let turn = TurnId::new();
        self.note(turn, &zstd::encode_all(&*list.to_string().into_bytes(), 3).unwrap());
        turn
    }

    fn note(&self, turn: TurnId, list: &[u8]) {
        fs::write(self.folder().join(format!("{turn}.json")), list).unwrap();
    }

    /// Takes some of its turns back, and those that were made since.
    async fn back(&self, turns: &[TurnId], since: Vec<Checkpoint>) -> Result<Taken> {
        let (repository, _) = self.place.repository().await;
        let old = Old::read(self.folder(), &self.place.cwd, turns).await?.expect("each has its list");
        let mut noted = vec![old.checkpoint(&repository, self.thread, *turns.last().unwrap()).await?];
        noted.extend(since);
        taken_back(&repository, &noted).await
    }

    /// Why they stay.
    async fn why(&self, turns: &[TurnId]) -> String {
        self.back(turns, vec![]).await.unwrap_err().problem().message
    }
}

/// Those copies have every byte of a file, and git would end its lines another way.
#[tokio::test]
async fn turns_from_before_have_the_line_endings_they_had() {
    let kept = Kept::new("endings");
    let place = &kept.place;
    place
        .run("git init -q -b main; git config core.autocrlf true; printf 'one\\n' > a.txt; printf 'one\\r\\n' > b.txt");
    place.run("git add .; git commit -qm first");
    let turn = kept.turn("printf 'one\\n2\\n' > a.txt; printf '2\\n' > b.txt", json!({}));
    let (undo, _) = kept.back(&[turn], vec![]).await.unwrap();
    let both = || ["a.txt", "b.txt"].map(|name| place.read(name).unwrap());
    assert_eq!(both(), ["one\n", "one\r\n"]);
    place.repository().await.0.undo(&undo.unwrap()).await.unwrap();
    assert_eq!(both(), ["one\n2\n", "2\n"]);
}

const ALL: &str = "for name in $(find . -name .git -prune -o ! -type d -print | sort)
    do echo \"$name $(readlink $name || cat $name) $(test -x $name && echo runs)\"; done";

#[tokio::test]
async fn turns_from_before_are_taken_back_and_put_back() {
    // At the top of a repository, further down in one, and in none.
    for (name, first, inside) in [
        ("top", "git init -q -b main", "."),
        ("deep", "git init -q -b main; mkdir -p a/b", "a/b"),
        ("none", "true", "."),
    ] {
        let mut kept = Kept::new(name);
        kept.place.run(first);
        kept.place.cwd = host::real(kept.place.cwd.join(inside)).unwrap();
        let place = &kept.place;
        place.run(
            "printf one > edited.txt; printf kept > gone.txt; printf true > run.sh; chmod +x run.sh; ln -s run.sh link",
        );
        if name != "none" {
            place.run("git add .; git commit -qm first; printf 'not committed' > edited.txt; git add edited.txt");
        }
        let (was, status) = (place.run(ALL), place.run("git status --porcelain || true"));
        let one = kept.turn(
            "printf agent > edited.txt; rm gone.txt; mkdir -p new/deep; seq 100 > 'new/deep/a file.txt'",
            json!({}),
        );
        let two = kept.turn(
            "printf again > edited.txt; rm run.sh link; ln -s new link; printf true > tool; chmod +x tool",
            json!({}),
        );
        let is = place.run("cat edited.txt tool 'new/deep/a file.txt'; readlink link");
        place.run("printf person > elsewhere.txt");

        let (undo, _) = kept.back(&[one, two], vec![]).await.unwrap();
        assert_eq!(undo.as_ref().unwrap().count, 6, "{name}");
        assert_eq!(place.read("elsewhere.txt").as_deref(), Some("person"));
        place.run("test ! -e new; rm elsewhere.txt");
        assert_eq!(place.run(ALL), was, "{name}");
        assert_eq!(place.run("git status --porcelain || true"), status, "{name}: the index of the person is as it was");

        let (repository, _) = place.repository().await;
        repository.undo(&undo.unwrap()).await.unwrap();
        assert_eq!(place.run("cat edited.txt tool 'new/deep/a file.txt'; readlink link"), is, "{name}");
        assert!(!place.all.join("work/.git/boite/was").exists());
        // The second one alone, with one of this Boite after it.
        let (_, three) = place.turn("printf three > edited.txt; printf three > third.txt").await;
        let taken = kept.back(&[two], vec![three]).await.unwrap();
        assert_eq!(told(&taken), (5, 0, vec![]), "{name}");
        assert_eq!((place.read("edited.txt").as_deref(), place.read("third.txt")), (Some("agent"), None));
        assert_eq!(place.run("cat link; test -x run.sh; test ! -e tool; readlink link"), "truerun.sh\n");
    }
}

#[tokio::test]
async fn what_git_did_in_a_turn_from_before_stays() {
    let kept = Kept::new("gits");
    kept.place.run("git init -q; printf 1 > pulled; printf 1 > both; printf 1 > agents");
    let moved = json!({ "git": { "before": { "head": "", "branch": null, "log": 0 },
        "moved": { "incoming": ["pulled"], "mixed": ["both"] } } });
    let one = kept.turn("printf 2 > pulled; printf 2 > both; printf 2 > agents", moved);
    let two = kept.turn("printf 3 > pulled; printf 3 > agents", json!({}));
    let taken = kept.back(&[one, two], vec![]).await.unwrap();
    assert_eq!(told(&taken), (1, 0, vec!["both", "pulled"]));
    assert_eq!(kept.place.run("cat pulled both agents"), "321");
}

#[tokio::test]
async fn a_turn_from_before_stays_whole_when_something_of_it_is_lost() {
    let kept = Kept::new("lost");
    let place = &kept.place;
    place.run("printf 1 > one.txt; printf 1 > two.txt");
    let one = kept.turn("printf 2 > one.txt; printf 2 > two.txt", json!({}));
    place.run("printf person > one.txt");
    let two = kept.turn("printf 3 > one.txt", json!({}));
    let conflict = kept.back(&[one, two], vec![]).await.unwrap_err().problem();
    assert!(conflict.message.starts_with("one.txt changed between these turns"), "{}", conflict.message);
    assert_eq!(conflict.data.unwrap()["reason"], CONFLICT);
    place.run("printf person > two.txt");
    assert!(kept.why(&[one]).await.starts_with("one.txt changed since then"));
    place.run("printf 2 > one.txt; printf 2 > two.txt");

    let content = kept.folder().join("objects").join(token::hash("1"));
    let whole = fs::read(&content).unwrap();
    fs::write(&content, "0").unwrap();
    assert_eq!(kept.why(&[one]).await, "The copy of one.txt is missing or damaged.");
    fs::write(&content, whole).unwrap();
    let large = kept.turn("printf 3 > two.txt; head -c 16777217 /dev/zero > large.bin", json!({}));
    assert!(kept.why(&[large]).await.starts_with("large.bin had a version over the 16 MiB checkpoint limit"));
    place.run("rm large.bin");

    let apart = kept.turn("printf 4 > two.txt", json!({ "reason": "turns ran concurrently in the same workspace" }));
    assert_eq!(kept.why(&[apart]).await, "turns ran concurrently in the same workspace");
    let elsewhere = kept.turn("printf 5 > two.txt", json!({ "root": "/elsewhere" }));
    assert_eq!(kept.why(&[elsewhere]).await, "The conversation works in another folder since these turns.");
    let cut = kept.turn("printf 6 > two.txt", json!({ "after": null }));
    assert_eq!(kept.why(&[cut]).await, "Nobody noted the files the last turn ended with.");
    assert_eq!(place.run("cat one.txt two.txt"), "26");

    // An older one was not packed, and one that was let go of has no list any more.
    let plain = TurnId::new();
    let list = json!({ "root": place.cwd, "before": { "../out.txt": { "hash": token::hash("1"), "mode": 420 } }, "after": {} });
    kept.note(plain, list.to_string().as_bytes());
    assert_eq!(kept.why(&[plain]).await, "../out.txt is no name of a file in this folder.");
    assert!(Old::read(kept.folder(), &place.cwd, &[one, TurnId::new()]).await.unwrap().is_none());
}

#[test]
fn what_was_kept_goes_with_its_conversation() {
    let (kept, other) = (Kept::new("forget"), ThreadId::new());
    let all = kept.place.all.join("checkpoints");
    let shared = |hash: &str| all.join("objects").join(&hash[..2]).join(hash);
    let [own, both] = ["own", "both"].map(token::hash);
    fs::create_dir_all(folder(&kept.place.all, other).join("objects")).unwrap();
    for (hash, threads) in [(&own, &[kept.thread][..]), (&both, &[kept.thread, other])] {
        fs::create_dir_all(shared(hash).parent().unwrap()).unwrap();
        fs::write(shared(hash), hash).unwrap();
        for thread in threads {
            fs::hard_link(shared(hash), folder(&kept.place.all, *thread).join("objects").join(hash)).unwrap();
        }
    }
    forget(&kept.place.all, kept.thread).unwrap();
    assert!(!kept.folder().exists() && !shared(&own).exists() && shared(&both).exists());
    forget(&kept.place.all, other).unwrap();
    assert!(!shared(&both).exists() && forget(&kept.place.all, other).is_err());
}
