//! What becomes of the files that agents keep of old conversations.

use crate::{
    claude::{scene, start, told},
    core::{Core, Folder},
    outside::{ask, claude, write},
    stage::Say,
};
use api::{
    accounts,
    imports::Run,
    projects, settings, threads,
    transcripts::{CompactUnlinked, Preview, Progress},
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::{collections::HashMap, fs, path::Path};

const MONTH: i64 = 31 * 24 * 60 * 60 * 1000;

/// Has the person choose, and waits until what is due is done.
async fn choose(core: &mut Core, storage: Value) -> Progress {
    ask::<settings::Set>(core, json!({ "transcriptStorage": storage })).await;
    over(core).await
}

async fn over(core: &mut Core) -> Progress {
    let done = core.hear::<Progress>(|progress| !progress.running).await;
    assert_eq!(done.last_error, None);
    done
}

fn unpacked(pack: &Path) -> String {
    String::from_utf8(zstd::decode_all(fs::File::open(pack).unwrap()).unwrap()).unwrap()
}

#[tokio::test]
async fn old_ones_are_packed_and_erased_as_the_person_chose() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let path = folder.path().join("project");
    let project = ask::<projects::Add>(&core, json!({ "path": path })).await.id;
    let account = ask::<accounts::Add>(&core, json!({ "providerId": "claude", "label": "mine" })).await;
    let cwd = path.to_string_lossy().into_owned();
    let name = cwd.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    let home = Path::new(account.isolation_dir.as_ref().unwrap()).join("projects").join(name);
    let file = |session: &str| home.join(format!("{session}.jsonl"));
    let mut of = HashMap::new();
    for session in ["idle", "gone", "shared", "copy", "linked", "loose"] {
        write(&file(session), &claude(&cwd));
        if session != "loose" {
            let asked = json!({ "projectId": project, "accountId": account.id, "sessionId": session });
            of.insert(session, ask::<Run>(&core, asked).await.read().unwrap().id);
        }
    }
    write(&home.join("idle/subagents/agent-1.jsonl"), &[json!({ "beside": true })]);
    let whole = fs::read_to_string(file("idle")).unwrap();
    // Two conversations go on from the same file, and another file is one of the person's own.
    let journal = folder.journal();
    let rename = "UPDATE threads SET data = json_set(data, '$.sessionId', 'shared') WHERE id = ?1";
    journal.execute(rename, [of["copy"].to_string()]).unwrap();
    let own = folder.path().join("own.jsonl");
    fs::rename(file("linked"), &own).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&own, file("linked")).unwrap();
    ask::<threads::Remove>(&core, json!({ "threadId": of["gone"] })).await;
    journal.execute("UPDATE trash SET at = at - ?1", [MONTH]).unwrap();

    let storage =
        json!({ "idleCompactDays": 30, "deletedCompactDays": 30, "deletedEraseDays": null, "imagesEraseDays": null });
    let forecast = ask::<Preview>(&core, json!({ "policy": storage })).await;
    assert_eq!((forecast.compact.threads, forecast.erase.threads, forecast.unlinked.sessions), (2, 0, 2));
    assert!(forecast.kept_ratio.unwrap() < 0.1 && forecast.freed_bytes > whole.len() as u64);
    assert!(file("idle").exists() && file("gone").exists(), "a look changes nothing");

    let done = choose(&mut core, json!({ "mode": "storage" })).await;
    assert_eq!((done.compacted, done.erased), (2, 0));
    let packed = folder.data().join("packed");
    let (idle, gone) = (packed.join(of["idle"].to_string()), packed.join(of["gone"].to_string()));
    assert_eq!(unpacked(&idle.join("idle/idle.jsonl.zst")), whole);
    assert!(idle.join("idle/idle/subagents/agent-1.jsonl.zst").exists() && !home.join("idle").exists());
    assert!(!file("idle").exists() && !file("gone").exists());
    assert!(["shared", "copy", "loose"].iter().all(|kept| file(kept).exists()) && own.exists());
    assert!(unpacked(&gone.join("journal.jsonl.zst")).contains("List the files"));
    let left = journal.query_row("SELECT count(*) FROM trash", [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!((left, core.messages(of["idle"]).await.len()), (0, 3), "one leaves the app, the other stays whole");
    let thread = ask::<threads::Get>(&core, json!({ "threadId": of["idle"] })).await;
    assert_eq!(serde_json::to_value(thread).unwrap()["thread"].get("sessionId"), None);

    let custom =
        json!({ "idleCompactDays": null, "deletedCompactDays": null, "deletedEraseDays": 30, "imagesEraseDays": null });
    let done = choose(&mut core, json!({ "mode": "custom", "custom": custom })).await;
    assert_eq!((done.compacted, done.erased, gone.exists(), idle.exists()), (0, 1, false, true));

    ask::<CompactUnlinked>(&core, json!({ "days": 0 })).await;
    assert_eq!(over(&mut core).await.compacted, 2);
    assert!(packed.join("session-loose/loose/loose.jsonl.zst").exists() && !file("loose").exists());
    assert!(file("shared").exists() && own.exists());
    core.stop().await;
}

/// With Claude Code itself: it begins anew, and is told what was said.
#[tokio::test]
async fn one_whose_files_are_packed_goes_on() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    let account = ask::<accounts::Add>(&scene.core, json!({ "providerId": "claude", "label": "mine" })).await;
    let home = account.isolation_dir.unwrap();
    fs::copy(scene.folder.path().join("home/.claude/settings.json"), Path::new(&home).join("settings.json")).unwrap();
    let new = json!({ "projectId": scene.thread.project_id, "providerId": "claude", "accountId": account.id, "subscribe": true });
    let thread = ask::<threads::Create>(&scene.core, new).await.read().unwrap().id;
    let first = scene.core.prompt(thread, "My name is Ada").await;
    assert_eq!(scene.core.finished(first.id).await.status, TurnStatus::Done);
    let kept = || {
        fs::read_dir(Path::new(&home).join("projects"))
            .unwrap()
            .flatten()
            .flat_map(|folder| fs::read_dir(folder.path()).unwrap())
            .count()
    };
    assert_eq!(kept(), 1);

    // Its process is gone with the core: a conversation that has one is not at rest.
    scene.core.stop().await;
    let backdate = "UPDATE threads SET data = json_set(data, '$.updatedAt', data ->> 'updatedAt' - ?1)";
    scene.folder.journal().execute(backdate, [MONTH]).unwrap();
    scene.core = start(&scene.folder, &scene.stage).await;
    ask::<threads::Subscribe>(&scene.core, json!({ "threadId": thread })).await;
    assert_eq!(choose(&mut scene.core, json!({ "mode": "storage" })).await.compacted, 1);
    assert_eq!(kept(), 0);

    let next = scene.core.prompt(thread, "Who am I?").await;
    assert_eq!(scene.core.finished(next.id).await.status, TurnStatus::Done);
    let told = told(&scene.stage.asked()[1]);
    assert!(told.contains("My name is Ada") && told.contains("Nice to meet you."), "{told}");
    scene.core.stop().await;
}
