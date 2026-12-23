//! What a mochi may not go past: how much it is told, where its files are, what may wake it.

use crate::{
    core::Folder,
    mochis::{born, born_beside, count},
    team::alone,
};
use api::{
    code,
    mochis::{Ensure, GetBrain, Profile, SetLimits, Tell},
    notebooks::{Read, Write},
    projects, triggers,
};
use serde_json::{Value, json};

#[tokio::test]
async fn a_long_event_from_outside_is_cut_and_one_too_many_is_refused() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.ask::<SetLimits>(json!({ "paused": true })).await;
    let event = |key: usize, text: &str| json!({ "agent": "pixel", "key": key.to_string(), "text": text });
    let kept = || folder.journal().query_row("SELECT text FROM facts", [], |row| row.get::<_, String>(0)).unwrap();

    let log = "x".repeat(15_000);
    core.ask::<Tell>(event(0, &log)).await;
    assert!(kept().ends_with(&format!("speaking to you: \"{log}\"")), "one that fits is whole");
    // As data, each of its lines takes one letter more.
    core.ask::<Tell>(event(0, &"y\n".repeat(7_999))).await;
    let cut = kept();
    assert!(cut.ends_with(" of 15997 characters)") && cut.contains("(cut by Boite at 1"), "{cut}");
    assert!((15_000..=16_000).contains(&cut.len()), "{}", cut.len());
    let why = core.refused::<Tell>(event(0, &"x".repeat(16_001))).await;
    assert!(why.message.contains("text: expected 1 to 16000 characters"), "{}", why.message);

    // An hour of the clock may begin meanwhile, and then more of them are heard.
    let mut refused = vec![];
    for key in 1..125 {
        refused.extend(core.attempt::<Tell>(event(key, "Ring.")).await.err());
    }
    assert!((4..=65).contains(&refused.len()), "{}", refused.len());
    let told = count(&folder, "SELECT count(*) FROM facts");
    assert_eq!(told as usize + refused.len(), 125, "who sent one that is dropped hears that it is");
    let why = &refused[0];
    assert_eq!((why.code, &why.data.as_ref().unwrap()["field"]), (code::REFUSED, &json!("agent")));
    assert_eq!(why.message, "agents.event: Pixel received too many events this hour; this one was dropped");
    let said = core.messages(thread).await.iter().map(|message| json!(message.parts).to_string()).collect::<String>();
    assert!(said.contains("Event dropped: more than 60 arrived this hour."), "{said}");
    core.ask::<Tell>(event(0, "Ring again.")).await;
    assert_eq!(count(&folder, "SELECT count(*) FROM facts"), told, "it takes the place of another of {id}");
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_leads_nowhere_out_of_the_folder_of_a_mochi() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let write = |text: &str| json!({ "threadId": thread, "name": "printer", "text": text });
    core.ask::<Write>(write("It is blue.")).await;
    let brain = std::path::PathBuf::from(core.ask::<GetBrain>(json!({ "agentId": id })).await.path);
    let away = folder.path().join("away");
    std::fs::rename(&brain, &away).unwrap();
    std::os::unix::fs::symlink(&away, &brain).unwrap();
    let link = format!("its folder {} is a symbolic link", brain.display());
    let read = core.refused::<Read>(json!({ "threadId": thread, "name": "printer" })).await;
    let written = core.refused::<Write>(write("It is red.")).await;
    assert!(read.message.contains(&link) && written.message.contains(&link), "{read:?} {written:?}");
    assert!(!std::fs::read_to_string(away.join("notebooks/printer.md")).unwrap().contains("red"));

    std::fs::remove_file(&brain).unwrap();
    std::fs::rename(&away, &brain).unwrap();
    let memory = brain.join("MEMORY.md");
    std::fs::remove_file(&memory).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&memory).status().unwrap().success());
    let pipe = core.refused::<GetBrain>(json!({ "agentId": id })).await;
    assert!(pipe.message.contains("it is not a regular file"), "nobody waits for it: {}", pipe.message);
    core.stop().await;
}

#[tokio::test]
async fn the_mochi_that_comes_with_boite_watches_no_project() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let other = core.thread(&folder).await;
    let (id, _) = born_beside(&mut core, &other, "Pixel").await;
    core.set(json!({ "contacts": true })).await;
    let own: Profile = core.ask::<Ensure>(json!({ "kind": "contacts" })).await;
    let project = core.ask::<projects::Add>(json!({ "path": folder.path().join("project") })).await.id;
    let sources = [
        json!({ "kind": "file", "projectId": project, "patterns": ["*.md"], "debounceMs": 500 }),
        json!({ "kind": "pr", "projectId": project, "events": ["opened"] }),
        json!({ "kind": "incidents", "projectId": project }),
    ];
    let save = |agent: Value, source: &Value| {
        json!({ "value": { "agentId": agent, "name": "News", "prompt": "Look.", "enabled": true, "cooldownSeconds": 60,
            "source": source } })
    };
    for source in &sources {
        let why = core.refused::<triggers::Save>(save(json!(own.id), source)).await.message;
        assert!(why.contains("source.projectId: expected an active local project outside drafts"), "{why}");
        core.ask::<triggers::Save>(save(json!(id), source)).await;
    }
    core.ask::<triggers::Save>(save(json!(own.id), &json!({ "kind": "webhook" }))).await;
    core.stop().await;
}
