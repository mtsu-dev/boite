//! A release that cannot take over gives the place back, wherever it stops.

use super::{Installed, JOURNAL, NEW, about, answer, install, stands, status};
use crate::core::{Core, Folder, soon};
use api::{questions, turns::TurnStatus};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

/// What happens before it is the core: one that hangs, and one that ends after it changed the journal.
#[tokio::test]
async fn a_program_that_does_not_run_here_gives_the_place_back() {
    let place = Installed::new().await;
    let (folder, note) = (&place.folder, |name: &str| place.folder.data().join(name));
    let mut core = place.start(&[], &[("BOITE_UPDATE_PATIENCE", "2000")]).await;
    let thread = core.thread(folder).await;
    let turn = core.prompt(thread.id, "/ask still there?").await;
    core.hear::<questions::Asked>(|_| true).await;

    let changes = "#!/bin/sh\ncd \"$2\"\ntouch here\nwhile [ ! -e go ]; do sleep 0.02; done\nexit 3\n";
    for (program, journal, why) in [
        ("#!/bin/sh\nexec sleep 1000\n", JOURNAL, "it did not answer within 2 s"),
        (changes, JOURNAL + 1, "exit status: 3"),
    ] {
        let about = about(NEW);
        let files = [("boite-core", program.as_bytes()), ("server-release.json", about.as_bytes())];
        place.pack("stable", NEW, journal, &files);
        status(&core, true).await;
        install(&core, NEW).await;
        if journal > JOURNAL {
            soon("it is started", async || note("here").exists()).await;
            let journal = folder.journal();
            journal.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
            journal.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
            let newer =
                format!("DELETE FROM messages; DROP TABLE timers; PRAGMA user_version = {}", JOURNAL + 1 - 1000);
            journal.execute_batch(&newer).unwrap();
            drop(journal);
            fs::write(note("go"), "").unwrap();
        }
        core.follow(folder).await;
        stands(&core, &format!("Boite {NEW} did not start, so this one goes on: ")).await;
        stands(&core, why).await;
    }

    core.subscribe(thread.id).await;
    answer(&mut core, &thread, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, "yes\n");
    core.stop().await;
}

/// What happens once it is the core, until it stays. The one before it is a script here, which says how it was called.
#[tokio::test]
async fn a_core_that_does_not_stay_gives_the_place_back() {
    let place = Installed::called(NEW).await;
    let (data, stage) = (place.folder.data(), place.root.with_file_name(".server-next").join("stage"));
    host::private_folder(&data).unwrap();
    fs::create_dir_all(&stage).unwrap();
    let old = stage.join("boite-core");
    fs::write(&old, "#!/bin/sh\necho \"back: $*\"\n").unwrap();
    fs::set_permissions(&old, fs::Permissions::from_mode(0o755)).unwrap();

    let release = json!({ "version": NEW, "publishedAt": "", "url": "", "signature": "", "journal": JOURNAL, "keepsChannel": true });
    let late = "it did not answer within 0 s";
    for (is_tried, failed, option, value, why) in [
        (true, None, "--host", "127.0.0.1", "it ended before it was ready"),
        (false, None, "--host", "nowhere.invalid", "nowhere.invalid"),
        (false, None, "--host", "127.0.0.1", late),
        (false, None, "--public-url", "ftp://nowhere", "publicUrl"),
        (true, Some("it was cut off on its way back"), "--host", "127.0.0.1", "it was cut off on its way back"),
        // The last, for no other core can write there after it.
        (false, None, "--host", "127.0.0.1", "directory"),
    ] {
        if why == "directory" {
            let _ = fs::remove_file(data.join("core.json"));
            fs::create_dir(data.join("core.json")).unwrap();
        }
        let note = json!({ "release": release, "folder": place.root, "is_tried": is_tried, "failed": failed });
        fs::write(data.join("update.json"), note.to_string()).unwrap();
        let mut core = Command::new(place.root.join("boite-core"));
        core.args(["--port", "0", option, value]).env("BOITE_DATA_DIR", &data);
        core.env("BOITE_UPDATE_PATIENCE", if why == late { "0" } else { "60000" });
        let said = String::from_utf8(core.output().unwrap().stdout).unwrap();
        assert!(said.ends_with(&format!("back: change --port 0 {option} {value}\n")), "{why}: {said}");
        let note: Value = serde_json::from_slice(&fs::read(data.join("update.json")).unwrap()).unwrap();
        assert!(note["failed"].as_str().unwrap().contains(why), "{note}");
    }
}

/// The one before it reads the journal again before it is back in its place, so a cut in between leaves one that starts.
#[tokio::test]
async fn a_way_back_that_was_cut_off_goes_on() {
    let place = Installed::new().await;
    let data = place.folder.data();
    let mut core = place.start(&[], &[]).await;
    let thread = core.thread(&place.folder).await;
    assert_eq!(core.turn(thread.id, "hello").await.status, TurnStatus::Done);
    core.stop().await;
    // The new one is there, changed the journal, and did not stay.
    let bench = place.root.with_file_name(".server-next");
    fs::create_dir(&bench).unwrap();
    fs::rename(&place.root, bench.join("stage")).unwrap();
    place.lay(NEW);
    let version = || -> u32 { place.folder.journal().query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap() };
    let was = version();
    let journal = place.folder.journal();
    journal.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
    journal.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    journal.execute_batch(&format!("DROP TABLE timers; PRAGMA user_version = {}", was + 1)).unwrap();
    drop(journal);
    let release = json!({ "version": NEW, "publishedAt": "", "url": "", "signature": "", "journal": JOURNAL, "keepsChannel": true });
    let note = json!({ "release": release, "folder": place.root, "is_tried": true, "failed": "it was tired" });
    fs::write(data.join("update.json"), note.to_string()).unwrap();

    // Nobody can change the places of the folders, as when the power goes just before.
    let beside = place.root.parent().unwrap();
    let allow = |mode| fs::set_permissions(beside, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    let mut change = Command::new(bench.join("stage/boite-core"));
    let ended = change.args(["change", "--port", "0"]).env("BOITE_DATA_DIR", &data).output().unwrap();
    allow(0o700);
    assert!(!ended.status.success() && version() == was, "{ended:?}");
    let core = place.start(&[], &[]).await;
    stands(&core, &format!("Boite {NEW} did not start, so this one goes on: it was tired")).await;
    assert_eq!(core.last_words(thread.id).await, "hello");
    core.stop().await;
}

/// A power cut, or a person, came in between: the one that is there goes on.
#[tokio::test]
async fn an_update_that_was_cut_off_is_forgotten() {
    let place = Installed::new().await;
    let data = place.folder.data();
    host::private_folder(&data).unwrap();
    let release = json!({ "version": NEW, "publishedAt": "", "url": "", "signature": "", "journal": JOURNAL, "keepsChannel": true });
    let note = json!({ "release": release, "folder": place.root, "failed": null });
    fs::write(data.join("update.json"), note.to_string()).unwrap();
    let core = place.start(&[], &[]).await;
    assert_eq!(status(&core, false).await.error, None);
    assert!(!data.join("update.json").exists());
    core.stop().await;
}

/// Whoever goes back to a Boite of before this one updates it by a copy of the data folder, without `LEFT_OUT`. That copy
/// ends at a socket, a pipe or a folder it cannot open.
#[tokio::test]
async fn a_boite_of_before_can_copy_the_folder() {
    const LEFT_OUT: &str = "checkpoints browser attachments attachment-uploads artifacts logs speech agent-workspaces";
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/ask still there?").await;
    core.hear::<questions::Asked>(|_| true).await;

    let mut folders = vec![folder.data()];
    while let Some(inside) = folders.pop() {
        let listed = fs::read_dir(&inside).unwrap().map(|entry| entry.unwrap().path());
        let is_copied = |path: &PathBuf| {
            path.parent() != Some(&folder.data()) || !LEFT_OUT.split(' ').any(|name| path.ends_with(name))
        };
        for path in listed.filter(is_copied) {
            let kind = fs::symlink_metadata(&path).unwrap().file_type();
            assert!(kind.is_dir() || kind.is_file() || kind.is_symlink(), "{} stops an update", path.display());
            folders.extend(kind.is_dir().then_some(path));
        }
    }
    core.stop().await;
}
