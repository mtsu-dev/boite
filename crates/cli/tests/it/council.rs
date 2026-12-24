//! Councils: several models answer one request, each alone and read-only, and the answers come back as one message.
//!
//! The agent of these tests repeats its prompt, so what a member writes is what it was asked, and its role is where a
//! test says what it does and which score it gives.

use crate::core::{Core, Folder, holds, words};
use api::{
    ThreadId, Time, accounts,
    council::{self, Again, Changed, CloseRound, Council, Member, Post, ReadOnly, Start, Status, Stop, Whole, Write},
    messages::Role,
    permissions::Requested,
    questions::Asked,
    talk, team,
    threads::{self, Thread},
    turns::{self, Turn},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// A core with an agent that has two models and a read-only mode, and one that has neither that nor permissions.
async fn start(folder: &Folder) -> Core {
    for (id, models, plan) in [("lister", "small large", true), ("loose", "one", false)] {
        let profile = json!({ std::env::consts::OS: {
            "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
            "env": { "BOITE_ECHO_MODELS": models },
        } });
        let can = json!({
            "approvals": plan, "hooks": false, "checkpoint": false, "images": true, "planMode": plan, "resume": true,
        });
        crate::providers::describe(folder, id, json!([]), json!({ "profiles": profile, "capabilities": can }));
    }
    Core::start_with(folder, [("BOITE_ECHO_PACE", "0".to_string())]).await
}

/// A council whose members do what is beside their names.
async fn convene(core: &Core, thread: ThreadId, members: &[(&str, &str)]) -> Council {
    let models: Vec<_> = members.iter().map(|(model, _)| model).collect();
    let roles: Value = members.iter().map(|(model, role)| (model.to_string(), json!(role))).collect();
    let asked = json!({ "threadId": thread, "request": "Is it good?", "models": models, "roles": roles });
    core.ask::<Start>(asked).await
}

async fn get(core: &Core, council: &Council) -> Whole {
    core.ask::<council::Get>(json!({ "councilId": council.id })).await
}

/// The council, once it is as `wanted`.
async fn when(core: &mut Core, council: &Council, wanted: impl Fn(&Council) -> bool) -> Council {
    loop {
        let now = get(core, council).await.council;
        if wanted(&now) {
            return now;
        }
        core.hear::<Changed>(|event| event.council_id == council.id).await;
    }
}

/// The end of a round, which the conversation that started it has read.
async fn told(core: &mut Core, council: &Council, round: u32) -> (Council, String) {
    let council = when(core, council, |council| council.rounds_done == round && council.delivered).await;
    let messages = core.messages(council.parent_thread_id).await;
    let letter = messages.iter().rfind(|message| message.head.role == Role::System).expect("its letter");
    let mark = &json!(letter.parts[0])["council"];
    assert_eq!((&mark["councilId"], &mark["round"]), (&json!(council.id), &json!(round)), "{mark}");
    let said = words(&letter.parts);
    assert!(said.starts_with(&format!("Council {}, round {round}: each member reviewed alone", council.id)), "{said}");
    (council, said)
}

/// What was said in the salon in a round, and by whom.
fn said(posts: &[Post], round: u32) -> Vec<(&str, &str)> {
    posts.iter().filter(|post| post.round == round).map(|post| (&*post.author, &*post.text)).collect()
}

/// What a member was asked in its last turn.
async fn prompt(core: &Core, member: &Member) -> String {
    let messages = core.messages(member.thread_id.unwrap()).await;
    words(&messages.iter().rfind(|message| message.head.role == Role::System).unwrap().parts)
}

/// Says one more thing to a member that listens for it.
async fn whisper(core: &Core, member: &Member, text: &str) {
    let thread = member.thread_id.unwrap();
    let turns: Vec<Turn> = serde_json::from_value(core.open(thread).await["turns"].clone()).unwrap();
    core.steer(turns.last().unwrap(), text).await;
}

#[tokio::test]
async fn an_agent_asks_several_models_and_reads_their_answers_and_scores_at_once() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let id = core.thread(&folder).await.id;
    let typed = "/run boite delegate council Is it good? --models lister/small,lister/large \
                 --role lister/small=Score:8/10 --role lister/large=Score:6,5/10";
    core.turn(id, typed).await;
    let council = core.ask::<council::List>(json!({ "threadId": id })).await.councils.remove(0);
    let own: String = core.messages(id).await.iter().map(|message| words(&message.parts) + "\n").collect();
    holds(
        &own,
        &[
            &format!("council: {}\nsalon: {}\nmembers: ", council.id, council.salon_thread_id),
            "SMALL (lister/small, \"Score:8/10\"), LARGE (lister/large, \"Score:6,5/10\")\nround: 1, 30 minutes at most",
        ],
    );

    let (council, letter) = told(&mut core, &council, 1).await;
    let table = "## Council review\n\nRounds: 1\n\n| Delegate | Round 1 |\n| --- | --- |\n\
                 | SMALL (Score:8/10) | 8/10 |\n| LARGE (Score:6,5/10) | 6.5/10 |";
    holds(
        &letter,
        &[
            "### SMALL (Score:8/10) · 8/10\n\nBoite council, round 1. You are one of 2 independent reviewers.",
            "### LARGE (Score:6,5/10) · 6.5/10\n\n",
            table,
        ],
    );
    assert!(!letter.contains("Warnings"), "{letter}");
    assert!(council.members.iter().all(|member| member.read_only == ReadOnly::Native));
    let whole = get(&core, &council).await;
    assert_eq!(said(&whole.posts, 1).iter().map(|(author, _)| *author).max(), Some("p2"));
    // Each knows its own part only.
    assert!(!prompt(&core, &council.members[0]).await.contains("6,5"));

    // The owner writes to one of them, and the author says what changed.
    let note = "@large mind the tests";
    let post = core.ask::<Write>(json!({ "councilId": council.id, "text": note, "id": "cpo_1" })).await;
    let twice = core.ask::<Write>(json!({ "councilId": council.id, "text": note, "id": "cpo_1" })).await;
    assert_eq!((post.to.as_deref(), post.round, post.seq), (Some("p2"), 2, twice.seq));
    let typed = format!("/run boite delegate council again {} Renamed all. --send-changes", council.id);
    core.rests(id).await;
    core.prompt(id, &typed).await;
    let (council, letter) = told(&mut core, &council, 2).await;
    holds(&letter, &["Rounds: 2", "| SMALL (Score:8/10) | 8/10 | 8/10 |"]);
    let (small, large) = (prompt(&core, &council.members[0]).await, prompt(&core, &council.members[1]).await);
    holds(&small, &["Boite council, round 2.", "\"Renamed all.\"", "Review again from zero"]);
    assert!(!small.contains("mind the tests"), "{small}");
    holds(&large, &["\"Renamed all.\"", "The user wrote this for you", "mind the tests"]);
    let answer = get(&core, &council).await.posts.into_iter().rfind(|post| post.author == "p2").unwrap();
    assert_eq!(answer.in_reply_to.as_deref(), Some("cpo_1"));

    // Neither the salon nor the members are among the conversations or the subagents of anybody.
    let mut threads = core.ask::<threads::List>(json!({})).await.read().unwrap();
    threads.retain(|thread: &Thread| thread.parent_thread_id.is_none());
    assert_eq!(threads.iter().map(|thread| thread.id).collect::<Vec<_>>(), [id]);
    assert_eq!(core.ask::<team::Get>(json!({ "threadId": id })).await.agents.len(), 0);
    let lines = ["council table", "list", "stop"].map(|line| match line {
        "list" => "/run boite delegate list".into(),
        line => format!("/run boite delegate {line} {}", council.id),
    });
    core.rests(id).await;
    core.turn(id, &lines.join("\n")).await;
    holds(
        &core.last_words(id).await,
        &[
            "| LARGE (Score:6,5/10) | 6.5/10 | 6.5/10 |",
            &format!("{} council waiting after round 2 ", council.id),
            &format!("council: {}\nstatus: done", council.id),
        ],
    );
    core.stop().await;
}

#[tokio::test]
async fn an_answer_too_long_for_the_letter_is_read_whole_with_the_command_it_names() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let id = core.thread(&folder).await.id;
    // The parent works, so the letter waits, and what it says of another round is no longer true once it is read.
    core.prompt(id, "/alone\n/allow go").await;
    let asked = core.hear::<Requested>(|event| event.0.thread_id == id).await.0;
    // A member says back what it was asked.
    let request = "a long finding ".repeat(780);
    let models = ["lister/small", "lister/large"];
    let council = core.ask::<Start>(json!({ "threadId": id, "request": request, "models": models })).await;
    let council = when(&mut core, &council, |council| council.rounds_done == 1).await;
    core.ask::<Stop>(json!({ "councilId": council.id })).await;
    core.allow(asked.id).await;
    let (council, letter) = told(&mut core, &council, 1).await;
    holds(
        &letter,
        &["\n\nThis council is closed: no more rounds.\n\n", "\n[cut at 12000 characters]\nWhole answer: boite"],
    );
    assert!(!letter.contains("One more round"), "{letter}");
    assert_eq!(council.status, Status::Done);
    let whole = letter.lines().find_map(|line| line.strip_prefix("Whole answer: boite delegate result ")).unwrap();
    core.rests(id).await;
    let wrong = ["abc", "-5"].map(|offset| format!("/run boite delegate result {whole} {offset}"));
    core.turn(id, &wrong.join("\n")).await;
    let told = core.last_words(id).await;
    assert_eq!(told.matches("error: offset: expected a nonnegative integer\n").count(), 2, "{told}");
    core.turn(id, &format!("/run boite delegate result {whole} 12000")).await;
    holds(&core.last_words(id).await, &["End your answer with one line of its own", "\nnext offset: complete\n"]);
    core.stop().await;
}

#[tokio::test]
async fn a_default_member_that_is_no_longer_listed_leaves_its_seat() {
    let folder = Folder::new();
    let at = |inside: &str| folder.path().join(inside);
    // Agents that are there and signed in. What they list is written for them, and none of them answers.
    let antigravity = if cfg!(windows) { "agy_acp_server" } else { "agy_acp_server.par" };
    let server = at("data/agents/antigravity/releases/1.0.0").join(antigravity);
    for program in [at("bin/claude"), at("bin/codex"), server] {
        crate::core::script(&program, "");
    }
    let server = format!("{antigravity}{}", std::env::consts::EXE_SUFFIX);
    crate::core::install(&folder.data(), "antigravity", &[&server]);
    let sign_in = |login: &Path| {
        fs::create_dir_all(login.parent().unwrap()).unwrap();
        fs::write(login, "{}").unwrap();
    };
    sign_in(&at("home/.claude/.credentials.json"));
    sign_in(&at("home/.codex/auth.json"));
    let core = crate::providers::alone(&folder).await;
    let accounts = core.ask::<accounts::List>(json!({})).await;
    for (provider, models) in [
        ("claude", "claude-opus-5-5 claude-sonnet-9 claude-opus-9-1"),
        ("codex", "gpt-6.3-astra gpt-9-astra"),
        ("antigravity", "gemini-9-argon"),
    ] {
        let account = accounts.iter().find(|account| account.provider_id == provider).expect("it is there");
        // This one keeps its login in a folder that Boite makes for it.
        if let Some(own) = &account.isolation_dir {
            sign_in(&Path::new(own).join("antigravity-acp/acp_token.json"));
            core.ask::<accounts::Check>(json!({ "accountId": account.id, "refresh": true })).await;
        }
        let row = |id: &str| {
            let effort = json!({ "levels": [{ "id": "low", "label": "Low" }, { "id": "high", "label": "High" }] });
            json!({ "id": id, "name": id.to_uppercase(), "effort": effort })
        };
        let models: Vec<_> = models.split(' ').map(row).collect();
        let list = json!({ "catalog": { "models": models, "probedAt": Time::now() } }).to_string();
        let sql = "INSERT INTO documents (id, data) VALUES ('models/' || ?1, ?2)";
        folder.journal().execute(sql, [account.id.to_string(), list]).unwrap();
    }
    let id = core.thread(&folder).await.id;
    let council = core.ask::<Start>(json!({ "threadId": id, "request": "Is it good?" })).await;
    let seats: Vec<_> = council.members.iter().map(|it| (&*it.model, it.effort.as_deref().unwrap())).collect();
    assert_eq!(seats, [("claude-opus-9-1", "high"), ("gpt-6.3-astra", "low"), ("gemini-9-argon", "high")]);
    let moved: Vec<_> = council.warnings.iter().filter(|warning| warning.contains("seat")).collect();
    assert_eq!(
        moved,
        [
            "claude/claude-opus-5-6 is not offered here, so CLAUDE-OPUS-9-1 takes its seat.",
            "antigravity/gemini-4-neon is not offered here, so GEMINI-9-ARGON takes its seat.",
        ]
    );

    let named = json!({ "threadId": id, "request": "?", "models": ["claude/claude-opus-5-6", "codex/gpt-9-astra"] });
    let refusal = core.refused::<Start>(named).await.message;
    assert!(refusal.starts_with("models[0]: claude does not offer claude/claude-opus-5-6"), "{refusal}");
    assert!(refusal.ends_with("A council member is never replaced."), "{refusal}");
    core.stop().await;
}

#[tokio::test]
async fn a_round_waits_for_answers_and_the_owner_ends_it_without_the_last_one() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let id = core.thread(&folder).await.id;
    let first = core.turn(id, "First").await;
    let council = convene(
        &core,
        id,
        &[
            // Its first turn only says that something still runs, and the second one is its answer.
            ("lister/small", "/leave 100 Score: 7/10"),
            ("lister/large", "/hear"),
            // Nobody reads what these ask, and what the first one left running does not keep the round.
            ("echo/echo:low", "/allow touch it\n/ask Which one?\n/leave 600000 too late\nScore: 5/10"),
            ("loose/one", "/fail no more room"),
        ],
    )
    .await;
    assert_eq!(
        council.warnings,
        [
            "Echo has no read-only mode: Boite refuses every permission it asks.",
            "ONE has no read-only mode and asks no permission: it could change files.",
        ]
    );
    let card = core.messages(id).await.pop().expect("its card");
    assert_eq!((card.head.turn_id, &json!(card.parts[0])["councilId"]), (first.id, &json!(council.id)));
    let is_last = |council: &Council| council.members.iter().filter(|member| member.pending).count() == 1;
    let late = when(&mut core, &council, is_last).await;
    assert!(late.members[1].pending);
    let waited = core.ask::<team::Wait>(json!({ "threadId": id, "timeoutMs": 1 })).await;
    assert!(waited.timed_out, "a round under way is waited for");
    let busy = core.refused::<Again>(json!({ "councilId": council.id })).await.message;
    assert_eq!(busy, format!("round 1 of council {} is still running; its answers come back as a message", council.id));

    core.ask::<CloseRound>(json!({ "councilId": council.id })).await;
    let (council, letter) = told(&mut core, &council, 1).await;
    let scores: Vec<_> = council.members.iter().map(|member| (member.score(0), member.absent.len())).collect();
    let expected = [("7/10", 0), ("no score", 1), ("5/10", 0), ("no score", 1)];
    assert_eq!(scores, expected.map(|(score, absent)| (score.to_string(), absent)));
    holds(
        &letter,
        &[
            "LARGE did not answer round 1: closed early.",
            "ONE did not answer round 1: its turn failed (no more room).",
            "Warnings: Echo has no read-only mode",
            "· no score\n\nNo answer this round.",
            "\ndenied\n",
            "\nskipped\n",
        ],
    );
    let heard = core.heard();
    assert!(!heard.iter().any(|told| told.is::<Requested>() || told.is::<Asked>()), "nobody is asked anything");
    let read: Turn = serde_json::from_value(core.open(id).await["turns"][1].clone()).unwrap();
    assert_eq!(read.execution.opens_request, Some(true), "the time at rest before the council is nobody's work");
    assert_eq!(core.refused::<CloseRound>(json!({ "councilId": council.id })).await.message, "no round is under way");

    // The one that was late is asked again, and what stops the subagents stops the round.
    core.ask::<Again>(json!({ "councilId": council.id, "request": "/hear" })).await;
    core.ask::<team::StopTeam>(json!({ "threadId": id })).await;
    let whole = get(&core, &council).await;
    let why = "Stopped with the subagents of the thread that started it.";
    assert_eq!((whole.council.status, whole.council.note.as_deref()), (Status::Stopped, Some(why)));
    assert_eq!(said(&whole.posts, 2), [("system", why)]);
    core.stop().await;
}

#[tokio::test]
async fn a_round_goes_on_after_a_crash_and_ends_in_time() {
    let folder = Folder::new();
    let core = start(&folder).await;
    let id = core.thread(&folder).await.id;
    let council =
        convene(&core, id, &[("lister/small", "Score: 3/10"), ("lister/large", "/hear"), ("loose/one", "/hear")]).await;
    // Whatever the first one has done by now.
    core.crash().await;
    let mut core = start(&folder).await;
    let council = when(&mut core, &council, |council| !council.members[0].pending).await;
    whisper(&core, &council.members[1], "Score: 9/10").await;
    let council = when(&mut core, &council, |council| !council.members[1].pending).await;
    assert_eq!((council.status, council.members[2].pending), (Status::Running, true));
    core.crash().await;
    // Its time ended while no core was there.
    let past = "UPDATE councils SET data = json_set(data, '$.roundDeadline', data ->> 'createdAt')";
    folder.journal().execute_batch(&format!("{past}; UPDATE timers SET at = 0 WHERE what LIKE '%round%'")).unwrap();
    let mut core = start(&folder).await;
    let (council, letter) = told(&mut core, &council, 1).await;
    let scores: Vec<_> = council.members.iter().map(|member| member.score(0)).collect();
    assert_eq!(scores, ["3/10", "9/10", "no score"]);
    holds(&letter, &["ONE did not answer round 1: no answer within 30 minutes."]);
    let answers = |posts: &[Post]| posts.iter().filter(|post| post.author.starts_with('p')).count();
    assert_eq!(answers(&get(&core, &council).await.posts), 2, "nobody answers twice");
    core.stop().await;
}

/// A mochi starts with its subagents off, and the guide names the council to it all the same.
#[tokio::test]
async fn a_council_meets_where_subagents_are_off() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let id = core.thread(&folder).await.id;
    let off = json!({ "enabled": false, "paused": false, "profiles": [] });
    core.ask::<team::Configure>(json!({ "threadId": id, "config": off })).await;
    let council = convene(&core, id, &[("lister/small", "Score: 8/10"), ("lister/large", "Score: 6/10")]).await;
    let (council, _) = told(&mut core, &council, 1).await;
    core.ask::<Again>(json!({ "councilId": council.id })).await;
    told(&mut core, &council, 2).await;
    core.stop().await;
}

#[tokio::test]
async fn a_council_is_what_was_asked_for_or_there_is_none() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let id = core.thread(&folder).await.id;
    let asked = |models: &[&str]| json!({ "threadId": id, "request": "Is it good?", "models": models });
    for (models, expected) in [
        (&["lister/small"][..], "models: expected 2 to 6 members, got 1"),
        (
            &["lister/small", "lister/huge"],
            "models[1]: lister does not offer lister/huge; it has lister/default, lister/small, lister/large. A council \
             member is never replaced.",
        ),
        (
            &["lister/small", "nope/nope"],
            "models[1]: nope/nope: nope is not installed; run boite delegate models. A council member is never replaced.",
        ),
        (
            &["lister/small", "Lister/SMALL"],
            "models[1]: lister/small is already models[0]; the same model sits twice only at two efforts",
        ),
        (
            &["echo/echo:low", "echo/echo:huge"],
            "models[1]: echo/echo has no huge effort; its levels are low, high. Nothing was started.",
        ),
    ] {
        let refusal = core.refused::<Start>(asked(models)).await;
        assert_eq!(refusal.message, expected);
        assert_eq!(refusal.data.unwrap()["field"], "models");
    }
    assert_eq!(core.ask::<council::List>(json!({})).await.councils.len(), 0);

    let mut twice = asked(&["echo/echo:low", "echo/echo:high"]);
    twice["requestId"] = "1".into();
    let council = core.ask::<Start>(twice.clone()).await;
    assert_eq!(core.ask::<Start>(twice.clone()).await.id, council.id);
    twice["request"] = "Another?".into();
    let other = core.refused::<Start>(twice).await;
    assert_eq!(other.message, "requestId already used for different content");
    assert_eq!(other.data.unwrap()["field"], "requestId");
    let names: Vec<_> = council.members.iter().map(|member| &*member.name).collect();
    assert_eq!(names, ["Echo", "Echo 2"]);
    told(&mut core, &council, 1).await;

    let child = crate::team::spawn(&core, id, "/run boite delegate council Is it good?").await;
    core.hear::<turns::Finished>(|event| event.0.thread_id == child).await;
    holds(&core.last_words(child).await, &["a subagent cannot start a council; ask its parent"]);
    let salon = json!({ "threadId": council.salon_thread_id, "prompt": "hello" });
    let refusal = core.refused::<turns::Start>(salon).await;
    assert!(refusal.message.contains("salon"), "{refusal:?}");
    assert_eq!(refusal.data, Some(json!({ "threadId": council.salon_thread_id })));
    let to = json!({ "coreId": "local", "threadId": council.salon_thread_id });
    let other = core.thread(&folder).await.id;
    let letter = json!({ "threadId": other, "to": to, "text": "hello", "requestId": "salon" });
    let refusal = core.refused::<talk::Send>(letter).await;
    assert_eq!(refusal.message, "recipient is unavailable or coordination is disabled");
    let found = core.ask::<talk::ListContacts>(json!({ "threadId": other })).await;
    assert!(found.agents.iter().all(|one| one.thread_id != council.salon_thread_id), "{found:?}");
    let unknown = core.refused::<Stop>(json!({ "councilId": "cnl_none" })).await;
    assert_eq!(unknown.message, "council cnl_none not found; boite delegate list shows those of a thread");
    assert_eq!(unknown.data, Some(json!({ "councilId": "cnl_none" })));
    let late = core.refused::<CloseRound>(json!({ "councilId": council.id })).await;
    assert_eq!(late.data, Some(json!({ "councilId": council.id, "status": "waiting" })), "{}", late.message);

    // It leaves with the conversation that started it.
    core.ask::<Again>(json!({ "councilId": council.id, "request": "/hear" })).await;
    core.ask::<threads::Archive>(json!({ "threadId": id, "archived": true, "stopRunning": true })).await;
    let over = get(&core, &council).await.council;
    assert_eq!(
        (over.status, over.note.as_deref()),
        (Status::Stopped, Some("The thread that started it was archived."),)
    );
    core.ask::<threads::Remove>(json!({ "threadId": id })).await;
    assert_eq!(core.ask::<council::List>(json!({})).await.councils.len(), 0);
    core.stop().await;
}
