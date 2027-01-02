//! What a mochi does by itself: what holds it back, and what its person hears of.

use crate::{
    core::{Core, Folder, commands, soon, words},
    mochis::{back_later, born, born_beside, count, missed, routine, snapshot, until, woken},
    mochis_passes::apart,
    team::{alone, spawn},
};
use api::{
    MochiId, ThreadId, Time, TurnId,
    messages::Role,
    mochis::{
        Configure, Get, GetConfig, MochiParams, Open, PutOnDesk, Save, SetGrants, SetLimits, Snapshot, State, Tell,
    },
    notebooks::AddItem,
    providers::SetEnabled,
    routines::{self, Outcome, Routine},
    threads::ThreadStatus,
    turns::{Finished, Operation, Start, Turn, TurnStatus},
};
use serde_json::{Value, json};

impl Core {
    async fn pause_all(&self, paused: bool) {
        self.ask::<SetLimits>(json!({ "paused": paused })).await;
    }

    /// The settings of a mochi as they are, with one of them other.
    pub async fn settings(&self, id: MochiId, change: impl FnOnce(&mut Value)) -> Value {
        let mut config = json!(self.call::<GetConfig>(MochiParams { agent_id: id }).await);
        change(&mut config);
        let revision = snapshot(self).await.profiles.iter().find(|profile| profile.id == id).map(|own| own.revision);
        json!({ "agentId": id, "expectedRevision": revision, "config": config })
    }

    async fn budget(&self, id: MochiId, dollars: Value) {
        let asked = self.settings(id, |config| config["dailyBudgetUsd"] = dollars).await;
        self.ask::<Configure>(asked).await;
    }

    async fn event(&self, key: &str, text: &str) {
        self.ask::<Tell>(json!({ "agent": "pixel", "key": key, "text": text })).await;
    }

    /// The lines in a conversation that say what was held.
    async fn held(&self, thread: ThreadId) -> Vec<String> {
        let all = self.messages(thread).await.into_iter().filter(|message| message.head.role == Role::System);
        all.map(|message| words(&message.parts)).filter(|line| line.starts_with("Held ")).collect()
    }

    /// Runs a routine now.
    pub async fn runs(&self, routine: &Routine) -> TurnId {
        self.ask::<routines::Run>(json!({ "routineId": routine.id, "requestId": TurnId::new() })).await.turn_id
    }

    /// What a routine that was due said to its mochi, once that has answered.
    async fn told_of(&mut self, due: &Routine, thread: ThreadId) -> String {
        let is_done = |one: &Routine| one.id == due.id && one.last_outcome == Some(Outcome::Done);
        let shown = until(self, |snapshot| snapshot.routines.iter().any(is_done)).await;
        let turn = shown.routines.iter().find(|one| one.id == due.id).and_then(|one| one.last_turn_id).unwrap();
        let said = self.messages(thread).await.into_iter().find(|message| message.head.turn_id == turn);
        words(&said.unwrap().parts)
    }

    /// Sends a letter from one conversation to another.
    async fn writes_to(&mut self, from: ThreadId, to: ThreadId, text: &str) {
        self.turn(from, &commands([format!("send {to} {text}")])).await;
    }
}

const WAITING: &str = "SELECT count(*) FROM facts WHERE turn IS NULL";
/// Nothing more is waited for to come with an event.
const GATHERED: &str = "UPDATE facts SET at = 0;";

#[tokio::test]
async fn what_nobody_asked_for_waits_while_a_mochi_may_not_begin() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await.id;

    let far = json!({ "coordinationReach": "machine" });
    core.call::<api::settings::Set>(far.as_object().unwrap().clone()).await;
    core.pause_all(true).await;
    core.writes_to(other, own, "one").await;
    core.writes_to(other, own, "two").await;
    let line = "Held a message from another thread: mochis are paused. It runs once mochis resume.";
    assert_eq!(core.held(own).await, [line], "it is said once");
    assert_eq!(core.row(own).await.status, ThreadStatus::Idle);
    core.pause_all(false).await;
    let (_, told) = woken(&mut core, own, Operation::Coordination).await;
    assert!(told.contains("one") && told.contains("two"), "{told}");

    // The budget holds it too, and neither its person nor what that person starts.
    core.budget(id, json!(0.01)).await;
    let spent =
        format!("UPDATE turns SET data = json_set(data, '$.usage.costUsdEquivalent', 2.0) WHERE thread = '{own}'");
    folder.journal().execute_batch(&spent).unwrap();
    core.writes_to(other, own, "three").await;
    let held = core.held(own).await;
    assert!(held[1].contains("past the daily budget of $0.01. It runs tomorrow, or once"), "{held:?}");
    core.event("door", "it opened").await;
    assert_eq!(count(&folder, WAITING), 1);
    folder.journal().execute_batch(GATHERED).unwrap();
    core.budget(id, Value::Null).await;
    let (_, told) = woken(&mut core, own, Operation::Coordination).await;
    assert!(told.contains("three"), "{told}");
    let (_, told) = woken(&mut core, own, Operation::Event).await;
    assert!(told.contains("it opened"), "{told}");

    // What the budget holds in its turn begins by itself tomorrow.
    core.pause_all(true).await;
    core.writes_to(other, own, "four").await;
    core.budget(id, json!(0.01)).await;
    let looks_again = "SELECT count(*) FROM timers WHERE what LIKE '{\"Facts\"%'";
    assert_eq!(count(&folder, looks_again), 0);
    core.pause_all(false).await;
    assert_eq!(count(&folder, looks_again), 1);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_turned_off_keeps_what_its_mochis_have_to_hear() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let due = routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), "/say Hourly.").await;
    core.ask::<SetEnabled>(json!({ "providerId": "echo", "enabled": false })).await;
    let shown = snapshot(&core).await.status.remove(0);
    let problem = shown.problem.unwrap();
    assert!(shown.state == State::Error && problem.ends_with("choose another model for Pixel in its settings."));
    core.event("door", "it opened").await;

    let mut core = back_later(core, &folder, &format!("{GATHERED}{}", missed(&due))).await;
    let is_skipped = |one: &Routine| one.id == due.id && one.last_outcome == Some(Outcome::Skipped);
    until(&mut core, |snapshot| snapshot.routines.iter().any(is_skipped)).await;
    assert_eq!(count(&folder, WAITING), 1, "what is due then is skipped, and an event waits");
    core.subscribe(own).await;
    core.ask::<SetEnabled>(json!({ "providerId": "echo", "enabled": true })).await;
    let (_, told) = woken(&mut core, own, Operation::Event).await;
    assert!(told.contains("it opened"), "{told}");
    assert_eq!(snapshot(&core).await.status[0].problem, None);
    core.stop().await;
}

#[tokio::test]
async fn a_stop_holds_what_happens_until_its_person_writes() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let turn = core.prompt(own, "/ask Ready?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    core.event("door", "it opened").await;
    core.stop_turn(&turn).await;
    core.event("door", "it closed").await;
    assert_eq!(count(&folder, WAITING), 1);
    folder.journal().execute_batch(GATHERED).unwrap();
    core.turn(own, "/say Go on.").await;
    let (_, told) = woken(&mut core, own, Operation::Event).await;
    assert!(told.contains("it closed"), "{told}");

    // A routine is what its person planned, and brings what waits.
    let hourly = routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), "/say Hourly.").await;
    let turn = core.prompt(own, "/ask Ready?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    core.stop_turn(&turn).await;
    core.event("bell", "it rang").await;
    let mut core = back_later(core, &folder, &missed(&hourly)).await;
    assert!(core.told_of(&hourly, own).await.contains("it rang"));
    core.stop().await;
}

/// Its moment came and went in the pause, so nothing but the end of that pause can wake it.
#[tokio::test]
async fn what_became_due_while_its_person_paused_it_wakes_it_after() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, own) = born(&mut core, &folder, "Pixel").await;
    let pause = |paused: bool| json!({ "threadId": own, "config": { "mode": "brief", "resources": "", "remote": true, "paused": paused } });
    core.ask::<api::talk::Configure>(pause(true)).await;
    core.event("door", "it opened").await;
    let mut core =
        back_later(core, &folder, &format!("{GATHERED}UPDATE timers SET at = 0 WHERE what LIKE '%Facts%'")).await;
    let armed = "SELECT count(*) FROM timers WHERE what LIKE '%Facts%'";
    soon("its moment goes by", async || count(&folder, armed) == 0).await;
    assert_eq!(count(&folder, WAITING), 1);
    core.ask::<api::talk::Configure>(pause(false)).await;
    let (_, told) = woken(&mut core, own, Operation::Event).await;
    assert!(told.contains("it opened"), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn what_its_person_takes_back_stops_at_once() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let child = spawn(&core, own, "/ask Which tray?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    let account = core.row(own).await.account_id;
    let grants = async |core: &Core, to: Value| {
        core.ask::<SetGrants>(json!({ "grants": [{ "accountId": account, "agentIds": to }] })).await;
    };
    grants(&core, json!([])).await;
    let ended = core.hear::<Finished>(|ended| ended.0.thread_id == child).await.0;
    assert_eq!(ended.status, TurnStatus::Stopped);
    let why = core.refused::<Start>(json!({ "threadId": own, "prompt": "/say Still there." })).await.message;
    assert!(why.contains("Pixel is not allowed to use echo/"), "{why}");
    let late = spawn(&core, own, "/say Here.").await;
    let ended = core.hear::<Finished>(|ended| ended.0.thread_id == late).await.0;
    assert_eq!(ended.status, TurnStatus::Error, "nor does it have a subagent run there");
    assert!(ended.error.is_some_and(|why| why.contains("Pixel is not allowed to use echo/")));
    grants(&core, json!([id])).await;
    let (_, told) = woken(&mut core, own, Operation::Delegation).await;
    assert!(told.contains(&child.to_string()), "it hears of what stopped once it may run: {told}");
    assert_eq!(core.answer(own, "/say Still there.").await, "Still there.");

    // It reads what it is, not what its person lets the others have.
    let read = core.ask::<Get>(json!({ "threadId": own })).await;
    assert_eq!((read.profiles.len(), read.account_grants.len()), (1, 0));
    let other = core.thread(&folder).await.id;
    assert!(core.refused::<Get>(json!({ "threadId": other })).await.message.contains("is no mochi's thread"));
    core.subscribe(other).await;
    let said = core.answer(other, &commands(["mochi notice x", "mochi unschedule x", "mochi mail plan {}"])).await;
    assert_eq!(said.matches("is no mochi's thread").count(), 3, "{said}");
    core.stop().await;
}

/// Its person may not think of its routines while they give an account to others.
#[tokio::test]
async fn a_routine_that_waits_for_access_is_not_silent() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let hourly = json!({ "kind": "interval", "everyMinutes": 60 });
    let look = routine(&core, id, hourly, "/say The paper is low.").await;
    core.runs(&look).await;
    core.told_of(&look, own).await;
    let account = core.row(own).await.account_id;
    let grants = async |core: &Core, to: Value| {
        core.ask::<SetGrants>(json!({ "grants": [{ "accountId": account, "agentIds": to }] })).await;
    };
    grants(&core, json!([])).await;
    let status = snapshot(&core).await.status.remove(0);
    assert_eq!(status.state, State::Error);
    assert!(status.problem.is_some_and(|why| why.starts_with("Pixel may no longer use its account")));

    let before = snapshot(&core).await;
    let mut core = back_later(core, &folder, &missed(&look)).await;
    let of = |shown: &Snapshot| shown.routines.iter().find(|one| one.id == look.id).cloned().unwrap();
    let due = until(&mut core, |shown| of(shown).next_at != Some(Time(1))).await;
    assert_eq!((of(&due).last_outcome, due.status[0].state), (None, State::Error), "it did not run");
    assert!(of(&due).last_scheduled_at > of(&before).last_scheduled_at, "its moment is now, not the one it missed");
    grants(&core, json!([id])).await;
    core.told_of(&look, own).await;
    let status = snapshot(&core).await.status.remove(0);
    assert_eq!((status.state, status.problem), (State::Idle, None));
    core.stop().await;
}

/// A subagent runs on what is listed for those, and a routine apart on what its mochi may use as well.
#[tokio::test]
async fn what_works_for_it_stops_on_what_it_may_not_use() {
    let folder = Folder::new();
    folder.offers("lister", &["small", "large"]);
    let mut core = Core::start(&folder).await;
    let other = core.thread_with(&folder, "lister").await.id;
    core.change(other, json!({ "model": "small" })).await;
    let other = core.row(other).await;
    let (id, own) = born_beside(&mut core, &other, "Pixel").await;
    let child = spawn(&core, own, "/ask Which tray?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    let look = apart(&core, id, "/pause 60000").await;
    core.runs(&look).await;

    // One that names no model is on that of its mochi.
    let unnamed = "UPDATE turns SET data = json_remove(data, '$.execution.model') WHERE thread = ?1";
    assert_eq!(folder.journal().execute(unnamed, [child.to_string()]).unwrap(), 1);
    let only_large = |config: &mut Value| {
        let mut large = config["allowedRoutes"][0].clone();
        large["model"] = json!("large");
        config["subagents"]["profiles"] = json!([large]);
    };
    let asked = core.settings(id, only_large).await;
    core.ask::<Configure>(asked).await;
    let ended = core.hear::<Finished>(|ended| ended.0.thread_id == child).await.0;
    assert_eq!(ended.status, TurnStatus::Stopped);
    assert_eq!(snapshot(&core).await.status[0].passes.len(), 1);

    let nobody = json!({ "grants": [{ "accountId": other.account_id, "agentIds": [] }] });
    core.ask::<SetGrants>(nobody).await;
    let shown = until(&mut core, |shown| shown.status[0].passes.is_empty()).await;
    let stopped = shown.routines.iter().find(|routine| routine.id == look.id).unwrap();
    assert_eq!(stopped.last_outcome, Some(Outcome::Stopped));
    core.stop().await;
}

#[tokio::test]
async fn its_last_words_say_whether_a_turn_of_its_own_is_quiet() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let hourly = json!({ "kind": "interval", "everyMinutes": 60 });
    let ends = async |core: &mut Core, prompt: &str, add: bool| -> Turn {
        let due = routine(core, id, hourly.clone(), prompt).await;
        let turn = core.runs(&due).await;
        if add {
            let item = json!({ "agentId": id, "text": "Which paper", "waits": "user" });
            core.ask::<AddItem>(item).await;
        }
        core.hear::<Finished>(|ended| ended.0.id == turn).await.0
    };
    for (prompt, quiet) in [
        ("/tool look\n/say [quiet] The tray.", Some(true)),
        ("/shell echo I look at the tray.\n/tool look\n/say [quiet] The tray.", Some(true)),
        ("/say [quiet]", Some(true)),
        ("/shell echo - The blue tray is empty.\n/tool look\n/say [quiet] The tray.", Some(false)),
        ("/shell echo [quiet] The tray.\n/tool look\n/say The tray is full.", None),
        ("/say [quiet] [spotted] An empty tray.", None),
        ("/ask Which tray?\n/tool look\n/say [quiet] The tray.", Some(false)),
    ] {
        let due = routine(&core, id, hourly.clone(), prompt).await;
        let turn = core.runs(&due).await;
        if prompt.starts_with("/ask") {
            let asked = core.hear::<api::questions::Asked>(|_| true).await.0;
            core.reply(&asked, "the first").await;
        }
        let ended = core.hear::<Finished>(|ended| ended.0.id == turn).await.0;
        assert_eq!(ended.quiet, quiet, "{prompt}");
    }
    let more = ends(&mut core, "/pause 700\n/say [quiet] The tray.", true).await.quiet;
    assert_eq!(more, Some(false), "it waits for more");
    assert_eq!(ends(&mut core, "/say [quiet] The tray.", false).await.quiet, Some(true), "it waited for that before");

    // Whatever began it, nobody hears of a turn with no word for them: here, the end of what it left running.
    core.turn(own, "/leave 300 [quiet] The build.\n/say Started.").await;
    core.ask::<api::threads::MarkRead>(json!({ "threadId": own })).await;
    assert_eq!(woken(&mut core, own, Operation::Background).await.0.quiet, Some(true));
    assert!(!core.row(own).await.unread);

    // A person who writes in a turn of its own waits for an answer.
    let due = routine(&core, id, hourly.clone(), "/hear\n/tool look\n/say [quiet] The tray.").await;
    let turn = core.runs(&due).await;
    let asked = json!({ "threadId": own, "turnId": turn, "prompt": "And the toner?", "clientRequestId": "toner" });
    assert!(core.ask::<api::turns::Steer>(asked).await.accepted);
    assert_eq!(core.hear::<Finished>(|ended| ended.0.id == turn).await.0.quiet, Some(false));

    // What it found is told once a day, until its person says something.
    let find = routine(&core, id, hourly.clone(), "/say [spotted] An empty tray.").await;
    let turn = core.runs(&find).await;
    core.finished(turn).await;
    let look = routine(&core, id, hourly, "/say Again.").await;
    let mut core = back_later(core, &folder, &missed(&look)).await;
    assert!(core.told_of(&look, own).await.contains("send no other today"));
    core.subscribe(own).await;
    core.turn(own, "/say Seen.").await;
    let mut core = back_later(core, &folder, &missed(&look)).await;
    assert!(!core.told_of(&look, own).await.contains("send no other today"));
    core.stop().await;
}

#[tokio::test]
async fn what_it_runs_on_stays_once_its_agent_lists_it_no_more() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let asked = core.settings(id, |config| config["subagents"]["profiles"] = config["allowedRoutes"].clone()).await;
    core.ask::<Configure>(asked).await;
    let gone = ["mochis", "documents", "threads"]
        .map(|table| format!("UPDATE {table} SET data = replace(data, '\"model\":\"echo\"', '\"model\":\"old\"');"));
    let core = back_later(core, &folder, &gone.concat()).await;

    let shown = snapshot(&core).await;
    let problem = shown.status[0].problem.clone().unwrap();
    assert_eq!(problem, "Echo no longer lists old; choose another model for Pixel in its settings.");
    let renamed = json!({ "id": id, "expectedRevision": shown.profiles[0].revision, "value": { "name": "Ada" } });
    assert_eq!(core.ask::<Save>(renamed).await.own.selection.model.as_deref(), Some("old"));
    let asked = core.settings(id, |config| config["defaultRoute"]["permissionMode"] = json!("yolo")).await;
    core.ask::<Configure>(asked).await;

    // What is new has to be there today.
    let other: [fn(&mut Value); 4] = [
        |config| config["defaultRoute"]["model"] = json!("older"),
        |config| config["allowedRoutes"][0]["id"] = json!("added"),
        |config| config["allowedRoutes"][0]["model"] = json!("older"),
        |config| config["subagents"]["profiles"][0]["model"] = json!("older"),
    ];
    for change in other {
        let asked = core.settings(id, change).await;
        core.refused::<Configure>(asked).await;
    }
    let asked = core.settings(id, |config| config["defaultRoute"]["model"] = json!("echo")).await;
    assert!(core.refused::<Configure>(asked).await.message.contains("must be in allowedRoutes"));
    let listed = |config: &mut Value| {
        config["defaultRoute"]["model"] = json!("echo");
        config["allowedRoutes"][0]["model"] = json!("echo");
        config["defaultRoute"]["effort"] = json!("max");
    };
    let asked = core.settings(id, listed).await;
    assert!(core.refused::<Configure>(asked).await.message.contains("does not offer this reasoning effort"));
    core.stop().await;
}

#[tokio::test]
async fn what_says_nothing_again_and_again_is_told_less_often() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await.id;
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": other, "watched": true })).await;
    let hourly = json!({ "kind": "interval", "everyMinutes": 60 });
    let quiet = routine(&core, id, hourly.clone(), "/say [quiet] Nothing new.").await;
    let news = routine(&core, id, hourly, "/say The tray is full.").await;
    for (seconds, look) in
        [(30, &quiet), (5 * 60, &quiet), (15 * 60, &quiet), (30 * 60, &quiet), (30 * 60, &news), (30, &quiet)]
    {
        core.turn(other, "/say I looked at the tray.").await;
        let left =
            "SELECT (at - (SELECT max(finished) FROM turns WHERE thread = facts.thread) + 500) / 1000 FROM facts";
        assert_eq!(count(&folder, left), seconds);
        let turn = core.runs(look).await;
        core.finished(turn).await;
    }
    let mut core = back_later(core, &folder, &missed(&quiet)).await;
    until(&mut core, |shown| shown.status[0].today.wakes == 1).await;
    let told = core.messages(own).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(told.contains("its last 5 times. If it only watches for something, give it a check"), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn a_routine_that_a_limit_cut_goes_on_once_the_plan_is_back() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let look = routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), "half\n/limit 3600000").await;
    let is_back = "UPDATE timers SET at = 0 WHERE what LIKE '%Retry%'";
    let cut = core.runs(&look).await;
    assert_eq!(core.finished(cut).await.status, TurnStatus::Error);
    assert!(core.row(thread).await.retry.is_some());
    let mut core = back_later(core, &folder, is_back).await;
    let goes_on = async || {
        let read = core.messages(thread).await;
        read.iter().any(|message| words(&message.parts).contains("Continue the current task from where it stopped."))
    };
    soon("it goes on", goes_on).await;
    soon("and is done", async || core.row(thread).await.status == ThreadStatus::Idle).await;

    // While its mochis are paused it goes on no more, and that is said.
    core.subscribe(thread).await;
    let cut = core.runs(&look).await;
    core.finished(cut).await;
    core.pause_all(true).await;
    let core = back_later(core, &folder, is_back).await;
    let line = "Held the automatic resume: mochis are paused. It was dropped.";
    soon("it is dropped", async || core.held(thread).await == [line]).await;
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_was_lost_is_made_again() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, lost) = born(&mut core, &folder, "Pixel").await;
    let mut core = back_later(core, &folder, &format!("DELETE FROM threads WHERE id = '{lost}'")).await;
    let thread = core.ask::<Open>(json!({ "agentId": id })).await.thread_id;
    assert_ne!(thread, lost);
    core.turn(thread, "One.").await;
    let told = core.last_words(thread).await;
    assert!(told.contains("Watch the printer.") && told.trim_end().ends_with("One."), "{told}");
    core.stop().await;
}
