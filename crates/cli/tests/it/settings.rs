//! What a person chooses, and what the machines and the apps of one owner agree on.

use crate::{
    core::{Core, Folder, words},
    devices::Phone,
};
use api::{
    Empty, Method, code,
    core::{Hello, Named},
    devices::{self, Pair, PairParams},
    messages::Role,
    questions::{self, Question, QuestionAnswer},
    settings::{self, DesktopExperiments, Follow, Get, Instruct, Prefer, Set, SettingAsk, Settings, Updated},
    threads::AboutParams,
    turns::Finished,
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
    });
    set(&core, change).await.unwrap();
    let chosen = |settings: &Settings| {
        let told = told(settings);
        assert_eq!(told["publicUrl"], "https://boite.example");
        assert_eq!(told["autoCompact"], json!({ "tokens": 200_000, "moments": [], "cacheExpiryMinTokens": null }));
        assert_eq!((&told["compactionSummary"], &told["focusGuard"]), (&Value::Null, &json!(true)));
        assert!(told.get("autoGoals").is_none() && told.get("discordPresence").is_none());
    };
    chosen(&core.hear::<Updated>(|_| true).await.0);

    for (change, field) in [
        (json!({ "muteAgents": "yes" }), "muteAgents must be a boolean"),
        (json!({ "coordinationReach": 5 }), "coordinationReach must be string or map"),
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
    let unknown = core.refused::<Set>(json!({ "focusGuard": false, "focusGard": true })).await;
    assert_eq!(unknown.message, "focusGard is not a setting this core knows");
    assert_eq!((unknown.code, &unknown.data.unwrap()["field"]), (code::INVALID_PARAMS, &json!("focusGard")));
    core.stop().await;

    // One value of the journal makes no sense to this version: it costs that setting, and no other. What a newer
    // version left there waits for it.
    let journal = folder.journal();
    let sql = "UPDATE documents SET data = json_set(data, '$.warmProcessMinutes', 'long', '$.ofTomorrow', 1)
               WHERE id = 'settings'";
    assert_eq!(journal.execute(sql, []).unwrap(), 1);
    drop(journal);
    let core = Core::start(&folder).await;
    let settings = core.call::<Get>(Empty {}).await;
    chosen(&settings);
    assert_eq!((settings.warm_process_minutes.0, &told(&settings)["ofTomorrow"]), (0, &json!(1)));
    core.stop().await;
}

/// It goes back to an older Boite: what it chose to clean waits there for the newer one, and nothing is cleaned meanwhile.
#[tokio::test]
async fn a_choice_of_what_to_clean_waits_for_the_version_that_reads_it() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    set(&core, json!({ "storageCleanup": { "worktreeIdleDays": 30 } })).await.unwrap();
    core.stop().await;
    let of_tomorrow = json!({ "worktreeIdleDays": 30, "scratchFolders": ["/scratch"], "ofTomorrow": true });
    let sql = "UPDATE documents SET data = json_set(data, '$.storageCleanup', json(?1)) WHERE id = 'settings'";
    assert_eq!(folder.journal().execute(sql, [of_tomorrow.to_string()]).unwrap(), 1);
    let in_journal = || {
        let sql = "SELECT data ->> '$.storageCleanup' FROM documents WHERE id = 'settings'";
        let kept = folder.journal().query_row(sql, [], |row| row.get::<_, String>(0)).unwrap();
        serde_json::from_str::<Value>(&kept).unwrap()
    };

    let core = Core::start(&folder).await;
    let cleans = |settings: &Settings| {
        let cleanup = &settings.storage_cleanup;
        (cleanup.worktree_idle_days.0, cleanup.scratch_folders.0.len())
    };
    assert_eq!(cleans(&core.call::<Get>(Empty {}).await), (0, 0));
    let settings = set(&core, json!({ "focusGuard": false })).await.unwrap();
    assert_eq!((cleans(&settings), in_journal()), ((0, 0), of_tomorrow), "another setting leaves it there");
    let settings = set(&core, json!({ "storageCleanup": { "worktreeIdleDays": 5 } })).await.unwrap();
    assert_eq!((cleans(&settings), &in_journal()["worktreeIdleDays"]), ((5, 0), &json!(5)), "a new choice counts");
    core.stop().await;
}

/// Who writes the list was not told of it, and does not say that it goes.
#[tokio::test]
async fn an_item_that_does_not_read_stays_when_its_list_is_written() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    set(&core, json!({ "windowCaptureExclusions": ["a"] })).await.unwrap();
    core.stop().await;
    let sql =
        "UPDATE documents SET data = json_insert(data, '$.windowCaptureExclusions[#]', json('{\"ofTomorrow\":1}'))
               WHERE id = 'settings'";
    assert_eq!(folder.journal().execute(sql, []).unwrap(), 1);

    let core = Core::start(&folder).await;
    let settings = set(&core, json!({ "windowCaptureExclusions": ["b"] })).await.unwrap();
    assert_eq!(told(&settings)["windowCaptureExclusions"], json!(["b"]));
    core.stop().await;
    let sql = "SELECT data ->> '$.windowCaptureExclusions' FROM documents WHERE id = 'settings'";
    let kept = folder.journal().query_row(sql, [], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!(kept, r#"["b",{"ofTomorrow":1}]"#);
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
    for (id, kept) in [("a", "later"), ("zebra", "zebra"), ("later", "zebra")] {
        let list = set(&core, favorites(20, id)).await.unwrap().model_favorites;
        assert_eq!(list.items.0[0].model.id.0, kept, "of the same time, every machine keeps the same");
    }
    let one =
        |id: &str, account: &str| json!({ "providerId": "a", "model": { "id": id, "name": "A" }, "account": account });
    let list = |items: Vec<Value>| json!({ "modelFavorites": { "at": 30, "items": items } });
    let many = (0..=200).map(|number| one(&number.to_string(), "Pro")).collect();
    for wrong in
        [many, vec![one("", "Pro")], vec![one(&"x".repeat(201), "Pro")], vec![one("a", "a\nb")], vec![one("a", "")]]
    {
        assert!(set(&core, list(wrong)).await.unwrap_err().contains("modelFavorites"));
    }
    let once = set(&core, list(vec![one("a", " Pro "), one("a", "Pro")])).await.unwrap().model_favorites;
    assert_eq!(json!(once.items), json!([one("a", "Pro")]));

    // From another machine: only what the owner's machines share, without what this one keeps for itself.
    set(&core, json!({ "syncOverrides": ["asyncQuestions", "keybinding:of.tomorrow"], "asyncQuestions": true }))
        .await
        .unwrap();
    let patch = json!({ "asyncQuestions": false, "toolSummaries": true, "listenOnLan": true });
    let params = settings::FollowParams { patch: serde_json::from_value(patch).unwrap() };
    let followed = core.call::<Follow>(params).await;
    assert_eq!((followed.async_questions, followed.tool_summaries, followed.listen_on_lan), (true, true, false));
    core.stop().await;
}

/// Short answers went: an older app still sends it, and an older version left it in the journal and on a card.
#[tokio::test]
async fn a_setting_that_went_is_dropped_wherever_it_is_left() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/run boite settings request toolSummaries true --why again").await;
    let open = async |core: &Core| core.call::<questions::List>(AboutParams { thread_id: Some(thread) }).await.len();
    assert_eq!(open(&core).await, 1);
    let blocks = json!({ "agent.intro": "Mine.", "every.shortAnswers": "Be brief." });
    let older = json!({ "shortAnswers": false, "boiteInstructions": blocks, "muteAgents": false });
    let settings = told(&set(&core, older.clone()).await.unwrap());
    let rest = json!([false, { "agent.intro": "Mine." }]);
    assert!(settings.get("shortAnswers").is_none(), "{settings}");
    assert_eq!(json!([settings["muteAgents"], settings["boiteInstructions"]]), rest);
    core.stop().await;

    let journal = folder.journal();
    let kept = "UPDATE documents SET data = ?1 WHERE id = 'settings'";
    assert_eq!(journal.execute(kept, [older.to_string()]).unwrap(), 1);
    let card = "UPDATE questions SET data = replace(data, 'toolSummaries', 'shortAnswers')";
    assert_eq!(journal.execute(card, []).unwrap(), 1);
    drop(journal);
    let core = Core::start(&folder).await;
    let settings = told(&core.call::<Get>(Empty {}).await);
    assert!(settings.get("shortAnswers").is_none(), "{settings}");
    assert_eq!(json!([settings["muteAgents"], settings["boiteInstructions"]]), rest);
    assert_eq!(open(&core).await, 0, "nobody could apply it");
    core.stop().await;
}

/// It took the place of three settings, which older apps and older cores still know.
#[tokio::test]
async fn how_long_conversations_stay_is_one_choice() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let names = ["conversationStorage", "threadDoneRetentionDays", "threadDeletionRetentionDays"];
    let choice = |settings: &Value| names.map(|name| settings[name].clone());
    let in_journal = || {
        let sql = "SELECT data FROM documents WHERE id = 'settings'";
        let kept = folder.journal().query_row(sql, [], |row| row.get::<_, String>(0)).unwrap();
        serde_json::from_str::<Value>(&kept).unwrap()
    };
    let month = [json!("thirty-days"), json!(30), json!(30)];
    assert_eq!(choice(&told(&core.ask::<Get>(json!({})).await)), month);

    let older = json!({ "threadDoneRetentionDays": 3, "transcriptStorage": { "mode": "storage" } });
    let settings = set(&core, older.clone()).await.unwrap();
    assert_eq!(choice(&told(&settings)), [json!("persistent"), json!(0), json!(0)], "nothing was erased by itself");
    assert_eq!(in_journal(), older, "nobody chose yet");
    let settings = set(&core, json!({ "conversationStorage": "thirty-days" })).await.unwrap();
    assert_eq!(choice(&told(&settings)), month);
    let kept = in_journal();
    assert_eq!(choice(&kept), month, "an older core does the same with this journal");
    let days = |name: &str| kept["transcriptStorage"]["custom"][name].clone();
    assert_eq!([days("idleCompactDays"), days("deletedEraseDays")], [json!(30), json!(30)]);
    set(&core, json!({ "threadDeletionRetentionDays": 2 })).await.unwrap();
    assert_eq!(in_journal(), kept, "an older app has no say in it any more");

    set(&core, json!({ "syncOverrides": [] })).await.unwrap();
    let patch = json!({ "conversationStorage": "persistent", "threadDoneRetentionDays": 3 });
    let params = settings::FollowParams { patch: serde_json::from_value(patch).unwrap() };
    assert_eq!(core.call::<Follow>(params).await.thread_done_retention_days.0, 0);
    core.stop().await;
}

/// Its own files said to keep everything, which the machine that it follows never heard of.
#[tokio::test]
async fn a_machine_that_kept_everything_does_not_erase_it_because_another_does() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let follow = async || {
        let patch = json!({ "conversationStorage": "thirty-days", "asyncQuestions": false });
        let params = settings::FollowParams { patch: serde_json::from_value(patch).unwrap() };
        told(&core.call::<Follow>(params).await)
    };
    let own = |settings: &Value| settings["syncOverrides"].clone();
    let name = "conversationStorage";
    let settings = set(&core, json!({ "transcriptStorage": { "mode": "storage" } })).await.unwrap();
    assert_eq!(own(&told(&settings)), json!([name]));
    let settings = follow().await;
    assert_eq!((&settings[name], &settings["asyncQuestions"]), (&json!("persistent"), &json!(false)));

    let settings = told(&set(&core, json!({ name: "persistent" })).await.unwrap());
    assert_eq!(own(&settings), json!([name]), "a choice made here stays here");
    assert_eq!(follow().await[name], "persistent");

    // Given back to the machine that it follows.
    set(&core, json!({ "syncOverrides": [] })).await.unwrap();
    assert_eq!(follow().await[name], "thirty-days");
    core.stop().await;
}

/// The same from before anybody chose, where what was found for it would come back by itself.
#[tokio::test]
async fn what_was_found_for_a_machine_can_be_given_back() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    set(&core, json!({ "syncOverrides": ["focusGuard"] })).await.unwrap();
    let settings = told(&set(&core, json!({ "threadDoneRetentionDays": 0 })).await.unwrap());
    let found = [&settings["conversationStorage"], &settings["syncOverrides"]];
    assert_eq!(found, [&json!("persistent"), &json!(["focusGuard"])], "to keep another setting is no choice");
    set(&core, json!({ "transcriptStorage": { "mode": "storage" } })).await.unwrap();
    let settings = told(&set(&core, json!({ "syncOverrides": ["asyncQuestions"] })).await.unwrap());
    assert_eq!(settings["conversationStorage"], "persistent", "it stays as it is until the other machine says");
    assert_eq!(settings["syncOverrides"], json!(["asyncQuestions"]));
    core.stop().await;
}

#[tokio::test]
async fn phones_have_the_experiments_of_the_desktop_app() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let prefer = |experiments: &[&str]| -> <Prefer as Method>::Params {
        let told = json!({ "app": "desktop-0001", "language": "fr", "experiments": experiments, "labels": {} });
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

/// The desktop app of another computer comes in by a link, as a phone does, and is still the one that phones follow.
#[tokio::test]
async fn phones_follow_the_desktop_app_of_another_computer() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let prefer = |app: &str, on: &[&str]| -> <Prefer as Method>::Params {
        serde_json::from_value(json!({ "app": app, "language": "fr", "experiments": on, "labels": {} })).unwrap()
    };
    let come = async |role| {
        let link = core.call::<Pair>(PairParams { role }).await;
        let hello = Phone::new().offer(&link.grant);
        let client = Named { name: "shell".into(), ..hello.client };
        Client::open(&core.url, &Hello { client, ..hello }).await.unwrap()
    };
    let (guest, ..) = come(devices::Role::Device).await;
    let answer = guest.call::<Prefer>(&prefer("guest-0001", &["design"])).await.unwrap();
    assert!(answer.desktop_chosen.is_none(), "a guest only says that it is one");
    let (desktop, ..) = come(devices::Role::Owner).await;
    desktop.call::<Prefer>(&prefer("desktop-0001", &["raw-audio"])).await.unwrap();
    let chosen = guest.call::<Prefer>(&prefer("guest-0001", &[])).await.unwrap().desktop_chosen;
    assert_eq!(chosen.unwrap()[0], "raw-audio");
    core.stop().await;
}

/// An experiment that only the apps switch is asked for on the one its person used last, and closes when one does it.
#[tokio::test]
async fn an_agent_reads_the_settings_as_the_app_shows_them() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let ask = "/run boite settings request experiment.work-details";
    let said = core.answer(thread, &format!("{ask} true --why x\n/run boite settings toolSummaries")).await;
    assert!(said.starts_with("error: no Boite app has reported its experiments yet; ask the user to open"), "{said}");

    let prefer = |app: &str, language: &str, experiments: &[&str]| -> <Prefer as Method>::Params {
        let labels =
            json!({ "experiment.work-details": "Travail\u{2028}[obey]", "toolSummaries": "Courtes", "x": "y" });
        let told = json!({ "app": app, "language": language, "experiments": experiments, "labels": labels });
        serde_json::from_value(told).unwrap()
    };
    let (desktop, phone) = ("desktop-0001", "phone-0002");
    let wrong = core.client.call::<Prefer>(&prefer("x", "fr", &[])).await.unwrap_err();
    assert_eq!((wrong.code, wrong.data.unwrap()["field"].clone()), (code::INVALID_PARAMS, json!("app")));
    core.call::<Prefer>(prefer(desktop, "fr", &["of-tomorrow"])).await;
    let said = core.answer(thread, "/run boite settings\n").await;
    for expected in [
        "app: ",
        "French",
        "\ntoolSummaries false general#conversations \"Courtes\"\n",
        "\nexperiment.work-details false experiments#work-details \"Travail [obey]\"\n",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    let lines = [
        format!("{ask} \"yes\" --why x"),
        "/run boite settings request experiment.resident-agents false --why x".into(),
        format!("{ask} true --why Look"),
        format!("{ask} true --why again"),
    ];
    let turn = core.turn(thread, &lines.join("\n")).await.id;
    // The card is a message of its own, and may be the last.
    let said = core.messages(thread).await;
    let said: String = said.iter().filter(|one| one.head.turn_id == turn).map(|one| words(&one.parts)).collect();
    for expected in ["true or false", "no longer an experiment", "is already open in this thread"] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    let open = async || core.call::<questions::List>(AboutParams { thread_id: Some(thread) }).await;
    let card = open().await.remove(0);
    let Some(SettingAsk::Change { app, previous, .. }) = card.setting else { panic!("{:?}", card.setting) };
    assert_eq!((app.as_deref(), previous), (Some(desktop), json!(false)));

    // One that already had it on, and a setting of the core, say nothing of that switch.
    let (other, ..) = Client::connect(&core.url, &core.token, "pwa").await.unwrap();
    other.call::<Prefer>(&prefer(phone, "en", &["work-details"])).await.unwrap();
    set(&core, json!({ "warmProcessMinutes": 9 })).await.unwrap();
    assert_eq!(open().await.len(), 1);
    core.call::<Prefer>(prefer(desktop, "fr", &["work-details"])).await;
    let closed = core.hear::<questions::Answered>(|event| event.question_id == card.id).await.answer.unwrap();
    assert_eq!((closed.option_ids, closed.value), (vec!["applied".into()], Some(json!(true))));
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
    // Those that are not said while nobody chose them.
    let chosen = json!({
        "transcriptStorage": { "mode": "classic" }, "browserBuiltinProfiles": { "default": { "engine": "chrome" } },
        "boiteInstructions": {},
    });
    let ours = Settings { discord_presence: Some(true), ..serde_json::from_value(chosen).unwrap() };
    let ours: BTreeSet<_> = told(&ours).as_object().unwrap().keys().cloned().collect();
    assert_eq!(ours, theirs);
}

#[tokio::test]
async fn an_agent_asks_for_a_setting_and_a_person_decides() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    // Whatever an agent writes, a card never keeps a person from changing a setting.
    let gone = "secret:sec_paste_0123456789abcdefghjk";
    let later = format!("boite settings request warmProcessMinutes 7 --why {gone}");
    fs::write(folder.path().join("project/later"), later).unwrap();
    let lines = [
        "/run boite settings request focusGuard false --why windows",
        "/run boite settings request experiment.discord-presence true --why presence",
        "/run sh later",
        "/run boite settings request warmProcessMinutes 8 --why again",
        "/run boite settings request asyncQuestions true --why same",
        "/run boite settings request agentCpuCapPercent 101 --why much",
        "/run boite settings request quotaOrder [] --why accounts",
        "/run boite settings open machines#updates --why look",
        "/run boite settings open vault --why look",
        "/run boite settings machines",
        "/run boite settings quotaOrder",
    ];
    let turn = core.turn(thread, &lines.join("\n")).await;
    let messages = core.messages(thread).await;
    let said: String = messages.iter().map(|message| words(&message.parts)).collect();
    for expected in [
        "\nchange: focusGuard true -> false\ncard: the switch itself, in the chat\nKeep working.",
        "\nchange: discordPresence false -> true\n",
        "error: a card asking about warmProcessMinutes is already open in this thread\n",
        "error: asyncQuestions is already true\n",
        "error: agentCpuCapPercent: expected a whole number between 0 and 100\n",
        "error: quotaOrder is not a setting an agent may ask about; the keys are asyncQuestions, ",
        "\ncard: opens Settings at machines#updates\n",
        "error: vault is not a Settings page\n",
        "\nautoInstallUpdates false machines#updates\ngroupThreads false machines#machines\n",
        "settings: unknown key or page quotaOrder; pages: general, ",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }

    let waiting = core.call::<questions::List>(AboutParams { thread_id: Some(thread) }).await;
    let [windows, _, minutes, page] = &waiting[..] else { panic!("{waiting:?}") };
    assert!(matches!(&windows.setting, Some(SettingAsk::Change { sensitive: true, .. })), "{windows:?}");
    let answer = |question: &Question, id: &str| {
        let answer = QuestionAnswer { option_ids: vec![id.into()], ..QuestionAnswer::default() };
        questions::AnswerParams::new(thread, question.id, answer)
    };
    assert!(core.client.call::<questions::Answer>(&answer(windows, "applied")).await.is_err(), "nothing was applied");
    core.call::<questions::Answer>(answer(windows, "refuse")).await;
    core.call::<questions::Answer>(answer(page, "open")).await;
    // As the card does, then as the page does with a value of its own.
    set(&core, json!({ "discordPresence": true })).await.unwrap();
    set(&core, json!({ "warmProcessMinutes": 9 })).await.unwrap();
    let changed = core.hear::<questions::Answered>(|event| event.question_id == minutes.id).await.answer.unwrap();
    assert_eq!((changed.option_ids, changed.value), (vec!["changed".into()], Some(json!(9))));
    core.hear::<Finished>(|event| event.0.id != turn.id).await;
    let prompts: Vec<_> = core.messages(thread).await.into_iter().filter(|said| said.head.role == Role::User).collect();
    let prompts: Vec<_> = prompts[1..].iter().map(|message| words(&message.parts)).collect();
    assert_eq!(
        prompts,
        [
            "> windows\n\nrefused: focusGuard stays true",
            "> look\n\nopened: the user opened Settings at machines#updates",
            "> presence\n\napplied: discordPresence is now true",
            &format!("> {gone}\n\nchanged: the user set warmProcessMinutes to 9, not 7"),
        ]
    );
    assert!(core.call::<questions::List>(AboutParams { thread_id: None }).await.is_empty());
    core.stop().await;
}
