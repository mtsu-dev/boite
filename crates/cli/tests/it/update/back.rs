//! A release that cannot take over gives the place back, wherever it stops.

use super::{Installed, JOURNAL, NEW, about, answer, install, stands, status};
use crate::core::soon;
use api::{questions, turns::TurnStatus};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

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
    for (is_tried, host, patience, why) in [
        (true, "127.0.0.1", "60000", "it ended before it was ready"),
        (false, "nowhere.invalid", "60000", "nowhere.invalid"),
        (false, "127.0.0.1", "0", "it did not answer within 0 s"),
    ] {
        let note = json!({ "release": release, "folder": place.root, "is_tried": is_tried, "failed": null });
        fs::write(data.join("update.json"), note.to_string()).unwrap();
        let mut core = Command::new(place.root.join("boite-core"));
        core.args(["--port", "0", "--host", host]).env("BOITE_DATA_DIR", &data).env("BOITE_UPDATE_PATIENCE", patience);
        let said = String::from_utf8(core.output().unwrap().stdout).unwrap();
        assert!(said.ends_with(&format!("back: change --port 0 --host {host}\n")), "{why}: {said}");
        let note: Value = serde_json::from_slice(&fs::read(data.join("update.json")).unwrap()).unwrap();
        assert!(note["failed"].as_str().unwrap().contains(why), "{note}");
    }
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
