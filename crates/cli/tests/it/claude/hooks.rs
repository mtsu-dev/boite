//! The hooks and the pages of a person, and what a mochi does without.

use super::scene;
use crate::{core::soon, mochis, stage::Say};
use api::{
    Empty,
    hooks::{self, Counts, Outcome},
    messages::Part,
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};

#[tokio::test]
async fn a_hook_refuses_a_prompt_and_a_stop_does_not_wait_for_another() {
    let Some(mut scene) = scene([vec![Say::Text("Fine.")]]).await else { return };
    let file = scene.folder.path().join("home/.claude/settings.json");
    let mut set = serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap();
    let mut hook = |event: &str, command: &str| {
        set["hooks"] = json!({ event: [{ "hooks": [{ "type": "command", "command": command }] }] });
        fs::write(&file, set.to_string()).unwrap();
    };
    hook("UserPromptSubmit", "if grep -q secret; then echo 'Not that word.' >&2; exit 2; fi");
    let turn = scene.said("tell me the secret").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let parts = scene.parts().await;
    let [Part::Hook { event, outcome: Outcome::Blocked, message }] = &parts[..] else { panic!("{parts:?}") };
    assert_eq!((&**event, &**message), ("UserPromptSubmit", "Not that word."));
    assert_eq!(scene.said("hello").await.status, TurnStatus::Done);
    let status = scene.core.call::<hooks::Read>(Empty {}).await;
    let claude = status.providers.iter().find(|provider| provider.provider_id == "claude").unwrap();
    // The administrator of a machine may have hooks of their own, which run too.
    let Counts { runs, blocked, failed, skipped } = claude.counts;
    assert!(claude.reports && runs >= 2, "{:?}", claude.counts);
    assert_eq!((blocked, failed, skipped), (1, 0, 0));
    let [run] = &status.recent[..] else { panic!("{:?}", status.recent) };
    assert_eq!((run.thread_id, run.ran.message.as_deref()), (scene.thread.id, Some("Not that word.")));

    // Until this one has run, the program answers nothing.
    let held = scene.folder.path().join("held");
    hook("SessionStart", &format!("touch '{}'; sleep 60", held.display()));
    let turn = scene.core.prompt(scene.thread.id, "and now?").await;
    soon("the hook runs", async || held.exists()).await;
    let asked = Instant::now();
    assert_eq!(scene.core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    assert!(asked.elapsed() < Duration::from_secs(3), "{:?}", asked.elapsed());
    scene.core.stop().await;
}

#[tokio::test]
async fn a_mochi_goes_without_what_its_person_set_up() {
    let script = ["Hello.", "I am Pixel."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    let home = scene.folder.path().join("home/.claude");
    let write = |path: &str, text: &str| {
        fs::create_dir_all(home.join(path).parent().unwrap()).unwrap();
        fs::write(home.join(path), text).unwrap();
    };
    let mut settings: Value = serde_json::from_slice(&fs::read(home.join("settings.json")).unwrap()).unwrap();
    let says = json!({ "type": "command", "command": "echo hook-word" });
    settings["hooks"] = json!({ "UserPromptSubmit": [{ "hooks": [says] }] });
    settings["outputStyle"] = "Odd".into();
    write("settings.json", &settings.to_string());
    write("CLAUDE.md", "page-word");
    write("skills/odd/SKILL.md", "---\nname: odd\ndescription: skill-word\n---\nBe odd.");
    write("output-styles/odd.md", "---\nname: Odd\ndescription: Odd\n---\nstyle-word");

    scene.said("Hello").await;
    mochis::born_beside(&mut scene.core, &scene.thread, "Pixel").await;
    let asked: Vec<_> = scene.stage.asked().iter().map(ToString::to_string).collect();
    let words = ["hook-word", "page-word", "skill-word", "style-word"];
    let heard = |request: &String| words.map(|word| request.contains(word));
    assert_eq!(heard(&asked[0]), [true; 4], "a conversation of the person's own hears them all");
    assert_eq!(heard(&asked[1]), [false; 4]);
    scene.core.stop().await;
}
