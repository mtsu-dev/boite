//! What a person chooses, and what the machines and the apps of one owner agree on.

use crate::core::{Core, Folder};
use api::{
    Empty, Method,
    settings::{self, DesktopExperiments, Follow, Get, Instruct, Prefer, Set, Settings, Updated},
};
use client::Client;
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, fs, path::Path};

async fn set(core: &Core, change: Value) -> Result<Settings, String> {
    let change: Map<String, Value> = serde_json::from_value(change).unwrap();
    core.client.call::<Set>(&change).await.map_err(|problem| problem.message)
}

fn told(settings: &Settings) -> Value {
    serde_json::to_value(settings).unwrap()
}

#[tokio::test]
async fn a_choice_is_checked_kept_and_told() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let change = json!({
        "publicUrl": " https://Boite.Example/ ",
        "autoCompact": { "tokens": 200_000, "moments": [], "cacheExpiryMinTokens": null },
        "compactionSummary": "  ",
        "autoGoals": true,
        "ofTomorrow": { "a": 1 },
    });
    set(&core, change).await.unwrap();
    let chosen = |settings: &Settings| {
        let told = told(settings);
        assert_eq!(told["publicUrl"], "https://boite.example");
        assert_eq!(told["autoCompact"], json!({ "tokens": 200_000, "moments": [], "cacheExpiryMinTokens": null }));
        assert_eq!((&told["compactionSummary"], &told["focusGuard"]), (&Value::Null, &json!(true)));
        assert_eq!(told["ofTomorrow"], json!({ "a": 1 }), "a newer client finds what it left");
        assert!(told.get("autoGoals").is_none() && told.get("discordPresence").is_none());
    };
    chosen(&core.hear::<Updated>(|_| true).await.0);

    for (change, field) in [
        (json!({ "muteAgents": "yes" }), "muteAgents: "),
        (
            json!({ "agentMemoryBudgetPercent": 95 }),
            "agentMemoryBudgetPercent: expected a whole number between 10 and 90",
        ),
        (json!({ "memoryReserveMb": 12 }), "memoryReserveMb must be "),
        (json!({ "autoCompact": { "tokens": 5, "moments": [] } }), "autoCompact.tokens: "),
        (
            json!({ "compactionByType": { "bot": { "autoCompact": { "tokens": null, "moments": [] }, "backgroundCompaction": true } } }),
            "compactionByType.bot.autoCompact.moments must",
        ),
        (
            json!({ "browserProfiles": [{ "id": "a", "name": "One" }, { "id": "b", "name": "one" }] }),
            "browserProfiles must",
        ),
        (json!({ "browserProfiles": [], "browserDefaultProfile": "gone" }), "browserDefaultProfile must"),
        (json!({ "titleModel": { "providerId": "nobody", "model": "a" } }), "nobody"),
        (
            json!({ "focusGuard": false, "worktreeStorage": { "mode": "shared", "directory": "here" } }),
            "worktreeStorage",
        ),
    ] {
        let refused = set(&core, change.clone()).await.expect_err(&change.to_string());
        assert!(refused.contains(field), "{refused}");
    }
    core.stop().await;

    // One value of the journal makes no sense to this version: it costs that setting, and no other.
    let journal = folder.journal();
    let sql = "UPDATE documents SET data = json_set(data, '$.warmProcessMinutes', 'long') WHERE id = 'settings'";
    assert_eq!(journal.execute(sql, []).unwrap(), 1);
    drop(journal);
    let core = Core::start(&folder).await;
    let settings = core.call::<Get>(Empty {}).await;
    chosen(&settings);
    assert_eq!(settings.warm_process_minutes.0, 0);
    core.stop().await;
}

#[tokio::test]
async fn two_writers_keep_what_each_of_them_wrote() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let instruct =
        |id: &str, text: Option<&str>| settings::InstructParams { id: id.into(), text: text.map(Into::into) };
    core.call::<Instruct>(instruct("agent.intro", Some("Hello\r\nyou"))).await;
    core.call::<Instruct>(instruct("mochi.who", Some(""))).await;
    let blocks = core.call::<Instruct>(instruct("mochi.who", None)).await.boite_instructions;
    assert_eq!(json!(blocks), json!({ "agent.intro": "Hello\nyou" }));
    assert!(core.client.call::<Instruct>(&instruct("agent.unheard", Some("a"))).await.is_err());

    let favorites = |at: u64, id: &str| json!({ "modelFavorites": { "at": at, "items": [{ "providerId": "a", "model": { "id": id, "name": id } }] } });
    set(&core, favorites(20, "later")).await.unwrap();
    let kept = set(&core, favorites(10, "earlier")).await.unwrap().model_favorites;
    assert_eq!((kept.at, &*kept.items.0[0].model.id.0), (20, "later"));

    // From another machine: only what the owner's machines share, without what this one keeps for itself.
    set(&core, json!({ "syncOverrides": ["shortAnswers", "keybinding:of.tomorrow"] })).await.unwrap();
    let patch = json!({ "shortAnswers": false, "toolSummaries": true, "listenOnLan": true });
    let params = settings::FollowParams { patch: serde_json::from_value(patch).unwrap() };
    let followed = core.call::<Follow>(params).await;
    assert_eq!((followed.short_answers, followed.tool_summaries, followed.listen_on_lan), (true, true, false));
    core.stop().await;
}

#[tokio::test]
async fn phones_have_the_experiments_of_the_desktop_app() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let prefer = |experiments: &[&str]| -> <Prefer as Method>::Params {
        let told = json!({ "app": "desktop-1", "language": "fr", "experiments": experiments, "labels": {} });
        serde_json::from_value(told).unwrap()
    };
    assert!(core.call::<Prefer>(prefer(&["design"])).await.desktop.is_none(), "this one is no desktop app");
    let (desktop, ..) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    let answer = desktop.call::<Prefer>(&prefer(&["raw-audio", "design", "of-tomorrow"])).await.unwrap();
    let chosen = answer.desktop_chosen.unwrap();
    assert_eq!((&chosen[..2], chosen.len()), (&["design".to_string(), "raw-audio".to_string()][..], 2 + 6));
    let heard = core.hear::<DesktopExperiments>(|_| true).await;
    assert_eq!((&heard.experiments[0], &heard.chosen), (&"resident-agents".to_string(), &chosen));
    assert_eq!(core.call::<Prefer>(prefer(&[])).await.desktop_chosen, Some(chosen));
    core.stop().await;
}

/// The table has every setting of the contract, and no other.
#[test]
fn the_settings_are_those_of_the_typescript_contract() {
    let contract = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/contracts/src/settings.ts");
    let text = fs::read_to_string(contract).unwrap();
    let (_, declared) = text.split_once("export interface Settings {").unwrap();
    let lines = declared.split("\n}").next().unwrap().lines();
    let name =
        |line: &str| line.strip_prefix("  ")?.split_once(':').map(|(name, _)| name.trim_end_matches('?').to_string());
    let theirs: BTreeSet<_> = lines.filter_map(name).filter(|name| name.chars().all(char::is_alphanumeric)).collect();
    let ours = Settings {
        discord_presence: Some(true),
        ..serde_json::from_value(json!({ "transcriptStorage": { "mode": "classic" } })).unwrap()
    };
    let ours: BTreeSet<_> = told(&ours).as_object().unwrap().keys().cloned().collect();
    assert_eq!(ours, theirs);
}
