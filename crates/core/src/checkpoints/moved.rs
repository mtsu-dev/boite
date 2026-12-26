//! Folders that somebody moves once a turn is over and before its files are noted. Their times say who did what, and each
//! system has its own.

use super::{back::taken_back, *};
use std::{fs, thread::sleep};

type Does = fn(&Path);

fn write(name: PathBuf, text: &str) {
    fs::create_dir_all(name.parent().unwrap()).unwrap();
    fs::write(name, text).unwrap();
}

fn rename(from: PathBuf, to: PathBuf) {
    fs::rename(from, to).unwrap();
}

/// Each file of a folder, with what it says.
fn files(folder: &Path, within: &str) -> Vec<String> {
    let mut all = vec![];
    for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let name = format!("{within}{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            all.extend(files(&entry.path(), &format!("{name}/")));
        } else {
            all.push(format!("{name} {}", fs::read_to_string(entry.path()).unwrap()));
        }
    }
    all.sort();
    all
}

/// The files that are left once a turn is taken back, of one that did this in `work`, and somebody that after it.
async fn left(case: usize, turn: Does, later: Does) -> Vec<String> {
    let all = std::env::temp_dir().join(format!("boite-moved-{case}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&all);
    fs::create_dir_all(&all).unwrap();
    let all = host::real(all).unwrap();
    let root = all.join("work");
    for name in ["work/src/a", "work/src/b", "work/src/in/c", "work/other/a", "away/a", "away/b"] {
        write(all.join(name), "old");
    }
    let repository = Repository::own(&root, &all.join("copies")).await.unwrap();
    let mut noted = Checkpoint {
        turn: TurnId::new(),
        thread: ThreadId::new(),
        root: root.clone(),
        store: repository.store.clone(),
        before: repository.snapshot().await.unwrap(),
        after: None,
        head: None,
        is_blind: false,
        brought: Brought::default(),
        reason: None,
    };
    // The clock of a disk is some milliseconds late.
    let pause = || sleep(Duration::from_millis(50));
    pause();
    let began = Time::now();
    pause();
    turn(&root);
    pause();
    let over = Time::now();
    pause();
    later(&root);
    let (after, brought) = end_in(&repository, Ok(None), &noted, (began, over)).await.unwrap();
    (noted.after, noted.brought) = (Some(after), brought);
    taken_back(&repository, &[noted]).await.unwrap();
    let left = files(&root, "");
    fs::remove_dir_all(all).unwrap();
    left
}

#[tokio::test]
async fn no_file_is_lost_with_a_folder_that_is_moved() {
    let edits: Does = |root| ["src/a", "src/in/c"].into_iter().for_each(|name| write(root.join(name), "turn"));
    // Somebody else works there, not the agent.
    let away: Does = |root| write(root.with_file_name("away").join("a"), "mine");
    let cases: [(&str, Does, Does, &[&str]); 6] = [
        (
            "what the turn edited goes with its folder",
            edits,
            |root| rename(root.join("src"), root.join("lib")),
            &["lib/a turn", "lib/b old", "lib/in/c turn", "other/a old"],
        ),
        (
            "and the person goes on in it",
            edits,
            |root| {
                rename(root.join("src"), root.join("lib"));
                write(root.join("lib/new"), "mine");
            },
            &["lib/a turn", "lib/b old", "lib/in/c turn", "lib/new mine", "other/a old"],
        ),
        (
            "another folder takes its place",
            |root| write(root.join("other/a"), "turn"),
            |root| {
                rename(root.join("src"), root.join("aside"));
                rename(root.join("other"), root.join("src"));
            },
            &["aside/a old", "aside/b old", "aside/in/c old", "src/a turn"],
        ),
        (
            "a folder comes from elsewhere, where somebody worked during the turn",
            away,
            |root| rename(root.with_file_name("away"), root.join("mine")),
            &["mine/a mine", "mine/b old", "other/a old", "src/a old", "src/b old", "src/in/c old"],
        ),
        (
            "and the person goes on in that one",
            away,
            |root| {
                rename(root.with_file_name("away"), root.join("mine"));
                write(root.join("mine/new"), "mine");
            },
            &["mine/a mine", "mine/b old", "mine/new mine", "other/a old", "src/a old", "src/b old", "src/in/c old"],
        ),
        (
            "what the turn made and edited goes back, beside what the person writes",
            |root| ["src/a", "src/more", "made/in/d"].into_iter().for_each(|name| write(root.join(name), "turn")),
            |root| ["src/new", "new"].into_iter().for_each(|name| write(root.join(name), "mine")),
            &["new mine", "other/a old", "src/a old", "src/b old", "src/in/c old", "src/new mine"],
        ),
    ];
    let mut wrong = vec![];
    for (case, (name, turn, later, expected)) in cases.into_iter().enumerate() {
        let left = left(case, turn, later).await;
        if left != expected {
            wrong.push(format!("{name}: {left:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
