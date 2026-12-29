//! The hooks and the pages of a person, what a mochi does without, and the hooks of ours.

use super::scene;
use crate::{
    core::{soon, words},
    mochis,
    stage::Say,
};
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
    // The title of the conversation has the word, too.
    hook("UserPromptSubmit", r#"if grep -q '"prompt":"tell'; then echo 'Not that word.' >&2; exit 2; fi"#);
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
    assert_eq!((blocked, failed, skipped), (1, 0, 0), "{:?}", status.recent);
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

#[tokio::test]
async fn a_summary_keeps_what_its_person_wants_of_it() {
    let script = ["Port 4400.", "<summary>They asked for a port.</summary>"].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.core.set(json!({ "compactionSummary": "Keep every port." })).await;
    scene.said("Which port?").await;
    assert_eq!(scene.said("/compact").await.status, TurnStatus::Done);
    let [asked, summed] = &scene.stage.asked()[..] else { panic!("{:?}", scene.stage.asked()) };
    assert!(!asked.to_string().contains("Keep every port."));
    assert!(summed.to_string().contains("Keep every port."), "{summed}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_job_that_goes_away_with_its_program_is_told() {
    let job = json!({ "cron": "0 9 * * *", "prompt": "Look at the mail", "recurring": true });
    let script =
        [vec![Say::Call("CronCreate", job)], vec![Say::Text("Every morning.")], vec![Say::Text("It is gone.")]];
    let Some(mut scene) = scene(script).await else { return };
    scene.choose(json!({ "model": "claude-fable-5-2" })).await;
    assert_eq!(scene.said("Read my mail every morning").await.status, TurnStatus::Done);
    // Only a program that was started so is fast.
    scene.choose(json!({ "speed": "fast" })).await;
    scene.said("And now?").await;
    let heard = super::told(scene.stage.asked().last().unwrap());
    assert!(heard.contains("scheduled job: Look at the mail"), "{heard}");
    scene.core.stop().await;
}

/// Its program dies before the end of the answer, where it lists its jobs.
#[cfg(unix)]
#[tokio::test]
async fn a_job_of_the_answer_that_its_program_dies_in_is_told() {
    let job = json!({ "cron": "0 9 * * *", "prompt": "Look at the mail", "recurring": true });
    let script = [vec![Say::Call("CronCreate", job)], vec![Say::Hold], vec![Say::Text("It is gone.")]];
    let Some(mut scene) = scene(script).await else { return };
    let turn = scene.core.prompt(scene.thread.id, "Read my mail every morning").await;
    soon("the job is there", async || scene.stage.asked().len() == 2).await;
    let agent = scene.core.call::<api::resources::List>(Empty {}).await[0].live[0].pid;
    assert!(std::process::Command::new("kill").args(["-9", &agent.to_string()]).status().unwrap().success());
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Error);
    let lost = "Background work did not finish before the agent process exited: \"scheduled job: Look at the mail\".";
    let said = scene.core.messages(scene.thread.id).await;
    assert!(said.iter().any(|message| words(&message.parts) == lost), "{said:?}");
    scene.core.stop().await;
}
