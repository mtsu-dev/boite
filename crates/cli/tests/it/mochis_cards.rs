//! What a mochi asks to change of itself, what it does in the projects, and what its person gives it.

use crate::{
    commands::boite,
    core::{Core, Folder, commands, sh, soon, words},
    devices::Phone,
    mochis::{born, count, missed, routine, settle, snapshot, until},
    pulls::{GitHub, link, pull},
    team::alone,
};
use api::{
    QuestionId, ThreadId, Time,
    devices::{Pair, PairParams, Role},
    messages::{Part, PartChanged},
    mochi_settings::{Apply, ApplyParams, Key, Read, Request},
    mochis::{
        Configure, Entrust, GetBrain, GetConfig, MochiParams, Notify, PutOnDesk, SetAvatar, SetGrants, SetLimits, Tell,
        Who,
    },
    panel::Requested,
    questions::{Answer, Asked, OpenPage, Question},
    residents::{Act, View},
    routines,
    threads::Snooze,
    turns::Finished,
};
use client::Client;
use serde_json::{Value, json};
use std::fs;

pub async fn choose(core: &Core, thread: ThreadId, question: QuestionId, option: &str) {
    let given = json!({ "threadId": thread, "questionId": question, "optionIds": [option], "text": null });
    core.ask::<Answer>(given).await;
}

/// The last words of the next turn of a conversation.
pub async fn next(core: &mut Core, thread: ThreadId) -> String {
    core.hear::<Finished>(|ended| ended.0.thread_id == thread).await;
    core.last_words(thread).await
}

/// The question that a command of an agent asks, once its turn is over.
pub async fn raised(core: &mut Core, thread: ThreadId, command: &str) -> Question {
    // The cards drawn before were heard too.
    core.heard();
    let turn = core.prompt(thread, &format!("/run boite {command}")).await;
    let question = core.hear::<Asked>(|asked| asked.0.thread_id == thread).await.0;
    core.finished(turn.id).await;
    question
}

#[tokio::test]
async fn a_card_changes_a_setting_of_a_mochi_once_its_person_agrees() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let about = |key: &str, value: Value| json!({ "threadId": thread, "key": key, "value": value, "reason": "Why." });
    for (key, value, why) in [
        ("watch", json!(2), "watch: expected minutes from 5 to 1440"),
        ("notify", json!("when-needed"), "already"),
        ("dailyBudget", json!(0), "dailyBudget: expected dollars a day"),
        ("morningBrief", json!("soon"), "HH:mm"),
        ("projects", json!(["project"]), "reaches every active project"),
        ("eventWakes", json!(true), "no longer a mochi setting"),
        ("alone", json!("push"), "only after the user answered Go"),
        ("avatar", json!("a robot"), "one or two characters"),
    ] {
        let told = core.refused::<Request>(about(key, value)).await.message;
        assert!(told.contains(why), "{key}: {told}");
    }
    assert_eq!(count(&folder, "SELECT count(*) FROM questions"), 0, "nobody is asked for what cannot be");

    // The page of a mochi shows its cards, and opens no conversation for that.
    core.unsubscribe(thread).await;
    // The card changes nothing. Its person does, there or in the settings, and the agent hears how it went.
    let card = raised(&mut core, thread, "settings mochi request notify morning-only --why Quieter").await;
    let said = core.last_words(thread).await;
    assert!(said.contains("change: Pixel's notify \"when-needed\" -> \"morning-only\""), "{said}");
    assert!(core.refused::<Request>(about("notify", json!("each-step"))).await.message.contains("already open"));
    let alone = json!({ "threadId": thread, "questionId": card.id, "optionIds": ["applied"], "text": null });
    core.refused::<Answer>(alone).await;
    let changed = core.ask::<Apply>(json!({ "threadId": thread, "questionId": card.id })).await;
    assert_eq!(changed.own.notify, Some(Notify::MorningOnly));
    let told = next(&mut core, thread).await;
    assert!(told.contains("applied: Pixel's notify is now \"morning-only\""), "{told}");

    let card = core.ask::<Request>(about("morningBrief", json!("7:30"))).await;
    assert_eq!((&card.setting.previous, &card.setting.value), (&json!("09:00"), &json!("07:30")));
    let brief = snapshot(&core).await.routines.into_iter().find(|one| one.builtin.is_some()).unwrap();
    let mut schedule = json!(brief.schedule);
    schedule["time"] = json!("08:00");
    core.ask::<routines::Save>(json!({ "id": brief.id, "value": { "schedule": schedule } })).await;
    let told = next(&mut core, thread).await;
    assert!(told.contains("changed: the user set Pixel's morningBrief to \"08:00\", not \"07:30\""), "{told}");

    let card = core.ask::<Request>(about("dailyBudget", json!(2))).await;
    choose(&core, thread, card.question_id, "refuse").await;
    let told = next(&mut core, thread).await;
    assert!(told.contains("refused: Pixel's dailyBudget stays null"), "{told}");
    let card = core.ask::<Request>(about("dailyBudget", json!(2))).await;
    core.ask::<Apply>(json!({ "threadId": thread, "questionId": card.question_id })).await;
    let told = next(&mut core, thread).await;
    assert!(told.contains("applied: Pixel's dailyBudget is now 2") && !told.contains("2.0"), "{told}");
    let read = core.ask::<Read>(json!({ "threadId": thread, "agent": "pixel" })).await;
    let of = |key: Key| read.settings.iter().find(|one| one.key == key).unwrap().value.clone();
    assert_eq!((of(Key::Notify), of(Key::MorningBrief)), (json!("morning-only"), json!("08:00")));
    assert_eq!(read.agent_id, id);

    // A phone agrees with what is proposed, and with nothing else.
    let card = core.ask::<Request>(about("watch", json!(30))).await;
    let link = core.call::<Pair>(PairParams { role: Role::Device }).await;
    let (phone, ..) = Client::open(&core.url, &Phone::new().offer(&link.grant)).await.unwrap();
    let mut apply: ApplyParams =
        serde_json::from_value(json!({ "threadId": thread, "questionId": card.question_id, "value": 60 })).unwrap();
    assert!(format!("{:?}", phone.call::<Apply>(&apply).await.unwrap_err()).contains("value must be absent"));
    apply.value = None;
    assert_eq!(phone.call::<Apply>(&apply).await.unwrap().own.watch_minutes, Some(30));
    next(&mut core, thread).await;

    // A card about a setting that is gone is read, and closes when it is applied.
    let card = core.ask::<Request>(about("subagents", json!(false))).await;
    let old = "UPDATE questions SET data = json_set(data, '$.agentSetting.key', 'eventWakes')";
    folder.journal().execute_batch(old).unwrap();
    let old = json!({ "threadId": thread, "questionId": card.question_id });
    assert!(core.refused::<Apply>(old).await.message.contains("no longer a mochi setting"));
    assert_eq!(count(&folder, "SELECT count(*) FROM questions"), 0);

    // A Go lets it propose once to do that alone, and what is refused is refused for ever.
    for (option, outcome) in [("applied", "is now"), ("refuse", "refused: Pixel's alone stays")] {
        let asked = raised(&mut core, thread, "ask Push? Go No").await;
        choose(&core, thread, asked.id, "1").await;
        next(&mut core, thread).await;
        let line = json!(format!("push when {option}"));
        let card = core.ask::<Request>(about("alone", line.clone())).await;
        if option == "refuse" {
            choose(&core, thread, card.question_id, option).await;
        } else {
            let changed = core.ask::<Apply>(json!({ "threadId": thread, "questionId": card.question_id })).await;
            assert_eq!(json!(changed.own.rights.unwrap().alone.last()), line);
        }
        let told = next(&mut core, thread).await;
        assert!(told.contains(outcome), "{told}");
        let again = core.refused::<Request>(about("alone", line)).await;
        let (field, why) = if option == "refuse" { ("value", "never proposed again") } else { ("key", "once per Go") };
        assert!(again.message.contains(why) && again.data.as_ref().unwrap()["field"] == field, "{again:?}");
    }
    core.stop().await;
}

#[tokio::test]
async fn it_does_in_the_projects_what_its_person_would() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let (one, two) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    for other in [one, two] {
        core.subscribe(other).await;
    }
    let question = raised(&mut core, one, "ask Which? Red Blue").await;
    let shown = core.ask::<View>(json!({ "threadId": thread })).await;
    assert_eq!(shown.projects.iter().map(|project| &*project.name).collect::<Vec<_>>(), ["project"]);
    let said = core.answer(thread, &commands([format!("thread show {thread}")])).await;
    assert!(said.contains("is not an accessible project conversation"), "{said}");

    let lines = ["threads".into(), format!("thread show {one}"), format!("thread rename {one} The ink")];
    let said = core.answer(thread, &commands(lines)).await;
    for expected in ["questions=1", "last answer: ", " idle \"The ink\" project=\"project\""] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
    assert!(said.contains(&two.to_string()) && !said.contains(&format!("\n{thread}")), "{said}");
    let said = core.answer(thread, &commands([format!("answer {one} {} blue", question.id)])).await;
    assert!(said.contains("answered: "), "{said}");
    // It may have read the answer before the turn that gave it was over.
    core.rests(one).await;
    let lines = [format!("thread done {one}"), "threads --archived".into(), format!("thread unarchive {one}")];
    let said = core.answer(thread, &commands(lines)).await;
    assert!(said.contains(&format!("{one} idle,done \"The ink\"")), "{said}");
    assert!(said.contains(&format!("{one} idle \"The ink\"")), "{said}");
    let read = core.messages(one).await.iter().map(|message| words(&message.parts)).collect::<Vec<_>>().join("\n");
    for expected in [
        "> Which?\n\nBlue",
        "Question answered by Pixel, a mochi, not by the user.",
        "Renamed \"The ink\" by Pixel",
        "Marked done by Pixel",
    ] {
        assert!(read.contains(expected), "{expected}: {read}");
    }

    // One that works is stopped, and what this version cannot do is said.
    core.prompt(two, "/ask Ready?").await;
    core.hear::<Asked>(|asked| asked.0.thread_id == two).await;
    let act = |action: &str| json!({ "threadId": thread, "target": two, "action": action, "project": "project" });
    core.ask::<Act>(act("stop")).await;
    core.hear::<Finished>(|ended| ended.0.thread_id == two).await;
    assert!(core.refused::<Act>(act("move")).await.message.contains("is already in project project"));
    core.stop().await;
}

#[tokio::test]
async fn a_desk_offers_the_words_of_a_question_of_one_choice() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    for (how, offered) in [("", &["Red", "Blue"][..]), (" --multiple", &[]), (" --open https://ink.dev", &[])] {
        let other = core.thread(&folder).await.id;
        core.subscribe(other).await;
        raised(&mut core, other, &format!("ask Which? Red Blue{how}")).await;
        let watch = json!({ "agentId": id, "watchThreadId": other, "watched": true });
        let asked = core.ask::<PutOnDesk>(watch).await.unwrap().question.unwrap();
        assert_eq!((&*asked.text, asked.options), ("Which?", offered.iter().map(ToString::to_string).collect()));
    }
    core.stop().await;
}

#[tokio::test]
async fn it_hears_of_a_turn_that_says_nothing_and_not_of_everything() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.ask::<SetLimits>(json!({ "paused": true })).await;
    let other = core.thread(&folder).await.id;
    let script = folder.path().join("wait.sh");
    let wait = format!("cd '{}'\nwhile [ ! -e go ]; do sleep 0.02; done\n", sh(folder.path()));
    fs::write(&script, wait).unwrap();
    // A card that does not hold the turn does not excuse its silence.
    let turn = core.prompt(other, &format!("Wait.\n/wonder Which?\n/run sh {}", script.display())).await;
    core.hear::<Asked>(|_| true).await;
    // What it says once it is told to go on is the last that is heard of it.
    core.hear::<PartChanged>(|part| matches!(part.part.read(), Ok(Part::Text(_)))).await;
    let watch = json!({ "agentId": id, "watchThreadId": other, "watched": true });
    assert!(core.ask::<PutOnDesk>(watch).await.unwrap().stalled_since.is_none());
    let long_ago = Time::now().0 - 21 * 60_000;
    let silent = format!(
        "UPDATE runs SET data = json_set(data, '$.seen', {long_ago}) WHERE id = '{other}'; UPDATE timers SET at = 0 WHERE what LIKE '%Silence%'"
    );
    folder.journal().execute_batch(&silent).unwrap();
    // A new timer has the core look at them again.
    let later = json!({ "threadId": core.thread(&folder).await.id, "until": Time::now().0 + 60_000 });
    core.ask::<Snooze>(later).await;
    let tell = |key: usize| json!({ "agent": "pixel", "key": key.to_string(), "text": "Ring." });
    core.ask::<Tell>(tell(0)).await;
    let shown = until(&mut core, |shown| shown.watches.iter().any(|watch| watch.stalled_since.is_some())).await;
    assert_eq!(shown.watches[0].stalled_since, Some(Time(long_ago)));
    let told = "SELECT count(*) FROM facts WHERE key LIKE 'stall:%' AND text LIKE '%produced nothing for 21 minutes%'";
    // The page says it as soon as it is so, and its mochi hears of it when the core looks.
    soon("its mochi hears of it", async || count(&folder, told) == 1).await;
    fs::write(folder.path().join("go"), "").unwrap();
    core.finished(turn.id).await;
    assert!(snapshot(&core).await.watches[0].stalled_since.is_none());

    // One that comes again takes the place of the first. The others are counted.
    for key in (0..75).chain(0..5) {
        drop(core.attempt::<Tell>(tell(key)).await);
    }
    let external = count(&folder, "SELECT count(*) FROM facts WHERE key LIKE 'external:%'");
    assert!((57..=60).contains(&external), "{external}");
    let read = core.messages(thread).await.iter().map(|message| words(&message.parts)).collect::<Vec<_>>().join("\n");
    assert_eq!(read.matches("Event dropped: more than 60 arrived this hour. Outside event").count(), 10, "{read}");
    assert_eq!(read.matches("they are not listed").count(), 1, "{read}");
    core.stop().await;
}

#[tokio::test]
async fn its_person_gives_it_work_accounts_a_folder_and_a_face() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await;
    let given = json!({ "threadId": other.id, "agentId": id, "objective": "Print it." });
    assert_eq!(core.ask::<Entrust>(given).await.unwrap().objective, "Print it.");
    let read = core.messages(thread).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(read.contains("The user entrusted ") && read.contains(") to you: Print it."), "{read}");
    assert_eq!(snapshot(&core).await.watches[0].origin, api::mochis::Origin::Entrusted);
    assert!(core.ask::<Entrust>(json!({ "threadId": other.id, "agentId": null })).await.is_none());

    // Who may use an account is said for each of them, and what it runs is proposed to no other.
    let is_offered = async || {
        let read = core.ask::<Read>(json!({ "threadId": thread })).await;
        let choices = read.settings.into_iter().find(|one| one.key == Key::Model).unwrap().choices.unwrap();
        choices.iter().any(|choice| choice.id == "echo/echo")
    };
    assert!(is_offered().await);
    let grants = json!({ "grants": [{ "accountId": other.account_id, "agentIds": [] }] });
    core.ask::<SetGrants>(grants).await;
    assert!(!is_offered().await);
    let config = core.call::<GetConfig>(MochiParams { agent_id: id }).await;
    let revision = snapshot(&core).await.profiles[0].revision;
    let asked = json!({ "agentId": id, "expectedRevision": revision, "config": config });
    assert!(core.refused::<Configure>(asked.clone()).await.message.contains("not granted"));
    let mut blank = asked.clone();
    blank["config"]["allowedRoutes"][0]["name"] = json!("  ");
    assert_eq!(core.refused::<Configure>(blank).await.data.unwrap()["field"], "route.name");
    core.ask::<SetGrants>(json!({ "grants": [{ "accountId": other.account_id, "agentIds": [id] }] })).await;
    core.ask::<Configure>(asked).await;

    let who = Who { agent_id: Some(id), thread_id: None };
    let before = core.call::<GetBrain>(who).await.path;
    let brains = host::real(folder.path()).unwrap().join("brains");
    let root = settle(&mut core, &brains).await;
    let after = core.call::<GetBrain>(who).await.path;
    assert!(root.custom && after.starts_with(brains.to_str().unwrap()), "{after}");
    assert!(fs::exists(format!("{after}/MEMORY.md")).unwrap() && !fs::exists(before).unwrap());

    let (face, text) = (folder.path().join("face.png"), folder.path().join("text.png"));
    fs::write(&face, b"\x89PNG\r\n\x1a\nface").unwrap();
    fs::write(&text, "text").unwrap();
    let wear = |file: &std::path::Path| format!("settings mochi picture {}", file.display());
    let said = core.answer(thread, &commands([wear(&text), wear(&face)])).await;
    assert!(said.contains("is not a PNG, JPEG, WebP or GIF image") && said.contains("now wears img:"), "{said}");
    assert!(snapshot(&core).await.profiles[0].own.avatar.starts_with("img:"));
    for (avatar, is_worn) in [("abc", false), ("bot:e.1.2.3.4", false), ("bot:d.1.2.3.4.1.1.0", true), ("AB", true)] {
        let asked = json!({ "threadId": thread, "avatar": avatar });
        if is_worn {
            assert_eq!(core.ask::<SetAvatar>(asked).await.own.avatar, avatar);
        } else {
            let why = core.refused::<SetAvatar>(asked).await.message;
            assert!(
                why.starts_with("avatar: expected one or two characters (an emoji, letters), a robot code"),
                "{why}"
            );
        }
    }
    let other = json!({ "threadId": core.thread(&folder).await.id });
    let why = core.refused::<Read>(other).await.message;
    assert_eq!(why, "agent: this thread is no mochi's conversation; name one: Pixel");
    core.stop().await;
}

#[tokio::test]
async fn its_desk_tells_it_what_fails_and_what_waits_for_a_person() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let hourly = json!({ "kind": "interval", "everyMinutes": 60 });
    let ink = routine(&core, id, hourly, "/say [quiet] The ink.").await;
    let check =
        json!({ "id": ink.id, "expectedRevision": ink.revision, "value": { "check": "echo 'no ink'; exit 3" } });
    core.ask::<routines::Save>(check).await;
    core.stop().await;
    folder.journal().execute_batch(&missed(&ink)).unwrap();
    let mut core = github.core(&folder).await;
    core.subscribe(thread).await;
    until(&mut core, |shown| shown.routines.iter().any(|one| one.last_outcome.is_some())).await;
    let read = core.messages(thread).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(read.contains("check failed") && read.contains("The check exited with code 3.\\nno ink"), "{read}");
    let quiet =
        "SELECT count(*) FROM turns WHERE data ->> '$.execution.operation' = 'routine' AND data ->> '$.quiet' = 0";
    assert_eq!(count(&folder, quiet), 1, "the same failure does not wake it again, so its person hears of it now");

    let other = core.thread(&folder).await.id;
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": other, "watched": true })).await;
    let facts = |key: &str| count(&folder, &format!("SELECT count(*) FROM facts WHERE key LIKE '{key}:%' AND needs"));
    let turn = core.prompt(other, "/ask Which?\n/allow rm").await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    assert_eq!(facts("ask"), 1);
    core.reply(&asked, "Red").await;
    let wants = core.hear::<api::permissions::Requested>(|_| true).await.0;
    assert_eq!((facts("ask"), facts("permission")), (0, 1), "what was answered is no news");
    let allow = json!({ "threadId": other, "requestId": wants.id, "decision": "allow" });
    core.ask::<api::permissions::Answer>(allow).await;
    core.finished(turn.id).await;

    github.show(&pull(1, json!({})));
    link(&core, other, 1).await;
    let refresh = json!({ "threadId": other, "refresh": true });
    core.ask::<api::pulls::Linked>(refresh.clone()).await;
    assert_eq!(count(&folder, "SELECT count(*) FROM facts WHERE key LIKE 'pull:%'"), 0);
    github.show(&pull(1, json!({ "state": "MERGED" })));
    core.ask::<api::pulls::Linked>(refresh).await;
    let merged = "SELECT count(*) FROM facts WHERE key LIKE 'pull:%' AND text LIKE 'Pull request #1%was merged%'";
    assert_eq!(count(&folder, merged), 1);
    core.stop().await;
}

/// A card that was asked wrong is taken back, which is no answer: the same may be asked again at once.
#[tokio::test]
async fn a_mochi_takes_the_card_of_a_decision_back() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let publish = "ask Publish? site:ink.dev --decide --not-done mail";
    let card = raised(&mut core, thread, publish).await;
    let said = core.answer(thread, &commands([format!("ask withdraw {}", card.id)])).await;
    assert!(said.contains(&format!("withdrawn: {}", card.id)), "{said}");
    let words = json!({ "threadId": thread, "questionId": card.id, "optionIds": ["go"] });
    core.refused::<Answer>(words).await;
    assert_ne!(raised(&mut core, thread, publish).await.id, card.id);
    core.stop().await;
}

#[tokio::test]
async fn a_go_is_good_once_for_the_lines_of_its_card() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await.id;
    let publish = "ask Publish? site:ink.dev --decide --not-done mail";
    let card = raised(&mut core, thread, &format!("{publish} --review diff")).await;
    let decision = json!({ "lines": ["site:ink.dev"], "notDone": "mail",
        "review": { "kind": "diff" } });
    assert_eq!((&*card.text, json!(card.decision)), ("Publish?", decision));
    let read = json!(core.messages(thread).await);
    assert!(read.to_string().contains("\"notDone\":\"mail\""), "{read}");
    for thread_id in [thread, other] {
        core.subscribe(thread_id).await;
    }
    let about = json!({ "threadId": thread, "questionId": card.id });
    core.ask::<OpenPage>(about).await;
    let shown = core.hear::<Requested>(|_| true).await;
    assert_eq!(json!(shown.surface), json!({ "kind": "diff" }));

    // It is a mochi's, for its owner, and not asked twice at a time.
    let said = core.answer(thread, &commands([publish, "ask list"])).await;
    for expected in ["this same card is still open", "goes: site:ink.dev", "only the owner answers it"] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
    let said = core.answer(other, &commands([publish])).await;
    assert!(said.contains("a decision card is a mochi's"), "{said}");
    for (options, text) in [(json!([]), "Go"), (json!(["go"]), "and merge")] {
        let words = json!({ "threadId": thread, "questionId": card.id, "optionIds": options, "text": text });
        assert!(core.refused::<Answer>(words).await.message.contains("takes no free text"));
    }

    let refused = boite(&folder, &["answer", &thread.to_string(), &card.id.to_string(), "go"]).unwrap_err();
    assert!(refused.contains("a script does not approve this card"), "{refused}");

    // The same waits for a day after a Not yet. What changed may be asked, and a Go lets it propose to do it alone.
    choose(&core, thread, card.id, "later").await;
    let told = next(&mut core, thread).await;
    assert!(told.contains("nothing goes"), "{told}");
    let said = core.answer(thread, &commands([publish])).await;
    assert!(said.contains("the user answered Not yet to this same card"), "{said}");
    let alone = json!({ "threadId": thread, "key": "alone", "value": "publish the site", "reason": "Why." });
    core.refused::<Request>(alone.clone()).await;
    let card = raised(&mut core, thread, &publish.replace("ink.dev", "ink.test")).await;
    choose(&core, thread, card.id, "go").await;
    let told = next(&mut core, thread).await;
    assert!(told.contains("once, for exactly the lines of this card"), "{told}");
    let mut never = alone.clone();
    never["value"] = json!("force-push");
    assert_eq!(
        core.refused::<Request>(never).await.data.unwrap()["field"],
        "value",
        "no card changes what it never does"
    );
    core.ask::<Request>(alone).await;
    core.stop().await;
}

#[tokio::test]
async fn its_person_and_itself_put_days_in_its_calendar() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let schedules = [
        json!({ "kind": "monthly", "day": 14, "time": "09:00", "timezone": "Europe/Paris" }),
        json!({ "kind": "yearly", "month": 11, "day": 14, "time": "09:00", "timezone": "Europe/Paris" }),
        json!({ "kind": "once", "at": 4_102_444_800_000_i64 }),
    ];
    let before = snapshot(&core).await.routines.len();
    let mut lines = vec![];
    for schedule in &schedules {
        let made = routine(&core, id, schedule.clone(), "Review.").await;
        assert_eq!(json!(made.schedule), *schedule);
        assert!(made.next_at.unwrap() > Time::now());
        lines.push(format!("mochi schedule {}", json!({ "name": "Mine", "prompt": "Review.", "schedule": schedule })));
    }
    let said = core.answer(thread, &commands(lines)).await;
    let shown = snapshot(&core).await.routines;
    let mine: Vec<_> = shown.iter().filter(|it| it.name == "Mine").map(|it| json!(it.schedule)).collect();
    assert_eq!((shown.len() - before, &*mine), (6, &schedules[..]), "{said}");
    core.stop().await;
}
