//! What an agent does with a key that a person lends it, and where that key never shows.

use crate::{
    core::{Core, Folder, git},
    devices::{Phone, from_the_network},
};
use api::{
    Callers, DEVICE, Done, Method, Problem, ThreadId,
    activity::SuggestionChanged,
    core::Overheard,
    messages::{Completed, Part},
    questions::Asked,
    secrets::{
        CardStatus, Held, HeldChanged, List, Listed, Pending, Protected, Requested, Resolved, SecretRef, SecretRequest,
    },
    terminals::{self, OpenParams, Printed, RunParams},
    threads::{AboutParams, Archive, ArchiveParams, Subscribe, SubscribeParams},
    turns,
};
use client::Client;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tokio::net::TcpStream;

/// With something in it for everyone who quotes, and longer than a piece of anything.
const KEY: &str = "sk-live \"51H%\\ü/ 4eC39HqLyjW";
const COVERED: &str = "•••• (API_KEY)";

/// What a page sends with a value in it. The types of the core only read one: nothing of ours may write it.
struct Answer;
struct Protect;

impl Method for Answer {
    const NAME: &'static str = "secrets.answer";
    const CALLERS: Callers = DEVICE;
    type Params = Value;
    type Answer = Done;
}

impl Method for Protect {
    const NAME: &'static str = "secrets.protect";
    const CALLERS: Callers = DEVICE;
    type Params = Value;
    type Answer = Protected;
}

async fn answer(client: &Client, card: &SecretRequest, with: Value) -> Result<(), Problem> {
    let mut params = json!({ "threadId": card.thread_id, "requestId": card.id });
    params.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
    client.call::<Answer>(&params).await.map(drop)
}

/// The next card gets this value, for so long.
async fn give(core: &mut Core, value: &str, lifetime: &str) -> SecretRequest {
    let card = core.hear::<Requested>(|_| true).await.0;
    answer(&core.client, &card, json!({ "value": value, "lifetime": lifetime })).await.unwrap();
    card
}

/// Has the agent find this as `script`. What went wrong is part of what it says, in its place.
fn script(folder: &Folder, text: &str) {
    fs::write(folder.path().join("project/script"), format!("exec 2>&1\n{text}")).unwrap();
}

/// A project whose git ignores `.env`.
fn repository(folder: &Folder) -> PathBuf {
    let project = host::real(folder.path()).unwrap().join("project");
    fs::write(project.join(".gitignore"), ".env\nbeside\n").unwrap();
    fs::write(project.join("kept.env"), "A=1\n").unwrap();
    git(&project, &["init", "-q"]);
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "first"]);
    project
}

/// Every file of a folder in which one of these is.
fn having(folder: &Path, wanted: &[String]) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    entries
        .flat_map(|path| match path.symlink_metadata() {
            Ok(about) if about.is_dir() => having(&path, wanted),
            Ok(about) if about.is_file() => {
                let bytes = fs::read(&path).unwrap();
                let has = |text: &String| bytes.windows(text.len()).any(|part| part == text.as_bytes());
                if wanted.iter().any(has) { vec![path] } else { vec![] }
            }
            _ => vec![],
        })
        .collect()
}

/// The parts that the journal has compressed.
fn packed(folder: &Folder) -> Vec<String> {
    let journal = folder.journal();
    let mut bodies = journal.prepare("SELECT body FROM parts WHERE body IS NOT NULL").unwrap();
    let bodies = bodies.query_map([], |row| row.get::<_, Vec<u8>>(0)).unwrap();
    bodies.map(|body| String::from_utf8(zstd::decode_all(&*body.unwrap()).unwrap()).unwrap()).collect()
}

const USE: &str = r#"
ref=$(boite secret ask API_KEY --why "to call it" | sed -n 's/^saved //p')
boite secret run $ref --as API_KEY -- sh -c 'printf %s "$API_KEY" | wc -c; echo "got $API_KEY"; exit 3'
echo "ended $?"
boite secret pipe $ref -- cat
echo " was piped"
boite secret pipe $ref --check no-such-file -- cat
boite secret write $ref --env-file .env --key API_KEY
boite secret write $ref --env-file .env --key API_KEY
boite secret write $ref --env-file kept.env --key A
boite secret write $ref --env-file seen.env --key A
boite secret write $ref --env-file ../.env --key A
boite secret write $ref --env-file beside/.env --key A
boite secret run $ref --as API_KEY -- no-such-program
boite secret ask "$(cat .env)" --why "it repeats what it saw"
boite secret list
"#;

#[tokio::test]
async fn an_agent_uses_a_key_that_shows_nowhere() {
    let folder = Folder::new();
    script(&folder, USE);
    let project = repository(&folder);
    fs::create_dir(folder.path().join("beside")).unwrap();
    host::link_folder(&folder.path().join("beside"), &project.join("beside")).unwrap();
    // The one of whoever runs this may greet a new home with questions.
    let mut core = Core::start_with(&folder, [("SHELL", "/bin/sh".into())]).await;
    let thread = core.thread(&folder).await.id;
    let (witness, mut heard) = core.another().await;
    witness.call::<Subscribe>(&SubscribeParams { thread_id: thread, channels: None }).await.unwrap();

    let turn = core.prompt(thread, "/run sh script").await;
    let card = give(&mut core, KEY, "turn").await;
    assert_eq!((card.turn_id, card.name.as_str(), card.reason.as_str()), (turn.id, "API_KEY", "to call it"));
    core.finished(turn.id).await;
    let messages = core.messages(thread).await;
    let Part::SecretRequest { status, r#ref: Some(own), .. } = messages[1].parts[0].read().unwrap() else {
        panic!("{:?}", messages[1])
    };
    assert_eq!(status, CardStatus::Saved);
    let said = core.last_words(thread).await.replace('\\', "/");
    let file = project.join(".env").display().to_string().replace('\\', "/");
    for expected in [
        &format!("{}\ngot {COVERED}\nended 3\n{COVERED} was piped\n", KEY.len()),
        "error: recipient check exited with code 1; fix its configuration and retry with the same ref\n",
        &format!("added in {file}\nreplaced in {file}\n"),
        "error: path: kept.env is tracked by git, so the value would be committed\n",
        "error: path: git does not ignore seen.env; add it to .gitignore or pass --allow-unignored\n",
        "/.env is outside the conversation's folder\n",
        "; the ref was not used\n",
        "error: name: expected capitals, digits and _, starting with a letter, at most 64 characters\n",
        &format!("{own} API_KEY: any number of uses until this turn ends; used 4 times\n"),
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    assert_eq!(said.matches("/.env is outside the conversation's folder\n").count(), 2, "{said}");
    let quoted = KEY.replace('\\', "\\\\").replace('"', "\\\"");
    assert_eq!(fs::read_to_string(project.join(".env")).unwrap(), format!("API_KEY=\"{quoted}\"\n"));
    assert!(core.call::<Held>(AboutParams::default()).await.held.is_empty(), "the turn is over");

    // The file is there for the agent to read. Boite knows a key it held, whoever prints it and in how many pieces.
    let pieces = core.answer(thread, "/run head -c 14 .env\n/run tail -c +15 .env\n/run cat .env").await;
    assert_eq!(pieces, format!("API_KEY=\"{COVERED}\"\n").repeat(2));
    let params = OpenParams { thread_id: thread, cols: 200, rows: 24, terminal_id: None };
    let shell = core.call::<terminals::Open>(params.clone()).await.id;
    witness.call::<terminals::Open>(&params).await.unwrap();
    let (typed, long) = match cfg!(windows) {
        // Without a terminal, PowerShell writes in an old code page, where a letter of the key is another byte.
        true => ("cat .env; echo en$('')d\r", "[Console]::OutputEncoding = [Text.Encoding]::UTF8; cat .env; 1..99"),
        false => ("cat .env; echo en''d\r", "cat .env; seq 99"),
    };
    core.call::<terminals::Write>(terminals::WriteParams { id: shell, data: typed.into() }).await;
    let mut screen = String::new();
    core.hear::<Printed>(|event| {
        screen += &event.data;
        screen.contains("end\r\n")
    })
    .await;
    assert!(screen.contains(&format!("API_KEY=\"{COVERED}\"\r\n")), "{screen:?}");
    // So long that the journal compresses it.
    let ran = core.call::<terminals::Run>(RunParams { thread_id: thread, command: long.into() }).await;
    core.hear::<Completed>(|event| event.message_id == ran.message_id).await;

    core.open(thread).await;
    core.stop().await;
    let json = |text: &str| serde_json::to_string(text).unwrap().trim_matches('"').to_string();
    let wanted = [KEY.into(), quoted.clone(), json(&quoted), json(&json(&quoted)), "4eC39HqLyjW".into()];
    assert_eq!(having(&folder.data(), &wanted), Vec::<PathBuf>::new());
    let [output] = &packed(&folder)[..] else { panic!("only what the person ran is that long") };
    assert!(output.contains(COVERED) && !wanted.iter().any(|text| output.contains(text)), "{output}");
    assert_eq!(having(&project, &wanted), [project.join(".env")], "it can be found where it is");
    let mut count = 0;
    while let Some(told) = heard.next().await {
        count += 1;
        assert!(!wanted.iter().any(|text| told.text().contains(text)), "{}", told.text());
    }
    assert!(count > 20, "it heard {count} frames");
}

const LEND: &str = r#"
once=$(boite secret ask ONCE --why "for one use" | sed -n 's/^saved //p')
boite secret run $once --as KEY -- true && echo used
boite secret run $once --as KEY -- true
boite secret ask UNUSED --why "for later"
boite secret ask KEPT --why "for the whole conversation"
"#;

#[tokio::test]
async fn a_key_is_lent_for_as_long_as_the_person_says() {
    let folder = Folder::new();
    script(&folder, LEND);
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/run sh script").await;
    for lifetime in ["once", "once", "conversation"] {
        give(&mut core, "a-key-of-a-person", lifetime).await;
    }
    core.finished(turn.id).await;
    let said = core.last_words(thread).await;
    assert!(said.contains("\nnote: one use, within 10 minutes and this turn, or until Boite stops;"), "{said}");
    assert!(
        said.starts_with("used\nerror: ref: this secret was erased or never existed; ask for it again\n"),
        "{said}"
    );

    let held = core.call::<Held>(AboutParams { thread_id: Some(thread) }).await.held;
    let [kept] = &held[..] else { panic!("the turn took the others: {held:?}") };
    assert_eq!((kept.name.as_str(), kept.uses, kept.expires_at), ("KEPT", 0, None));
    let line = format!("/run boite secret run {} --as KEY -- echo ran", kept.r#ref);
    assert_eq!(core.answer(thread, &line).await, "ran\n");
    let other = core.thread(&folder).await.id;
    assert_eq!(core.answer(other, &line).await, "error: ref: this secret belongs to another conversation\n");
    assert_eq!(core.answer(other, "/run boite secret list").await.lines().count(), 1);

    core.call::<Archive>(ArchiveParams { thread_id: thread, archived: None, only_if_idle: false }).await;
    assert!(core.hear::<HeldChanged>(|event| event.held.is_empty()).await.thread_id == thread);

    // The next core knows nothing of it, and says so.
    let turn = core.prompt(other, "/run boite secret ask LAST --why x").await;
    give(&mut core, "a-key-of-a-person", "conversation").await;
    core.finished(turn.id).await;
    assert_eq!(core.call::<Held>(AboutParams::default()).await.held.len(), 1);
    core.crash().await;
    let core = Core::start(&folder).await;
    assert!(core.call::<Held>(AboutParams::default()).await.held.is_empty());
    core.stop().await;
}

#[tokio::test]
async fn a_card_closes_without_a_key() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let Some((there, grant)) = from_the_network(&mut core).await else { return };
    // It comes by a name of the internet, so anybody could have read it on the way.
    let line = TcpStream::connect(there.strip_prefix("http://").unwrap()).await.unwrap();
    let offer = Phone::new().offer(&grant);
    let (phone, welcome, _events) = Client::over(line, "http://boite.example", &offer).await.unwrap();
    assert_eq!(welcome.link, Some(Overheard::Anywhere));
    let scope = || serde_json::from_value(json!({ "threadId": thread })).unwrap();
    let Listed { encrypted, .. } = phone.call::<List>(&scope()).await.unwrap();
    assert!(!encrypted && core.call::<List>(scope()).await.encrypted);

    let turn = core.prompt(thread, "/run boite secret ask A_KEY --why x").await;
    let card = core.hear::<Requested>(|_| true).await.0;
    let open = answer(&phone, &card, json!({ "value": "a-key-of-a-person" })).await.unwrap_err();
    assert!(open.message.contains("over HTTPS"), "{open:?}");
    let kept = json!({ "value": "a-key-of-a-person", "keep": true });
    for (with, why) in [
        (json!({ "value": "" }), "value: expected 1 to 16384 bytes"),
        (json!({}), "value: expected text"),
        (json!({ "value": 7 }), "secrets.answer.value: expected text"),
        (kept, "keep: Secret Drop is temporary and cannot keep project secrets"),
    ] {
        assert_eq!(answer(&core.client, &card, with).await.unwrap_err().message, why);
    }
    assert_eq!(phone.call::<Pending>(&AboutParams::default()).await.unwrap().len(), 1, "it still waits");
    answer(&phone, &card, json!({ "declined": true })).await.unwrap();
    assert!(answer(&core.client, &card, json!({ "value": "too-late" })).await.is_err());
    core.finished(turn.id).await;
    assert_eq!(core.last_words(thread).await, "declined\n");

    // Who lost its answer asks again under the same name, and gets it without a second card.
    let again = "/run boite secret ask A_KEY --why x --request-id sreq_a-card-of-mine";
    let turn = core.prompt(thread, again).await;
    let card = give(&mut core, "a-key-of-a-person", "conversation").await;
    assert_eq!(card.id.to_string(), "sreq_a-card-of-mine");
    core.finished(turn.id).await;
    let first = core.last_words(thread).await;
    assert!(first.starts_with("saved secret:"), "{first}");
    assert_eq!(core.answer(thread, again).await, first);
    let other = core.thread(&folder).await.id;
    assert_eq!(core.answer(other, again).await, "error: requestId: already used by another conversation\n");

    // Its hour comes while another one is asked for: the same clock rings for both.
    let turn = core.prompt(thread, "/run boite secret ask A_KEY --why x").await;
    let late = core.hear::<Requested>(|_| true).await.0;
    let past = "UPDATE secret_requests SET data = json_set(data, '$.expiresAt', 0) WHERE id = ?1";
    assert_eq!(folder.journal().execute(past, [late.id.to_string()]), Ok(1));
    let other = core.thread(&folder).await.id;
    core.prompt(other, "/run boite secret ask B_KEY --why x").await;
    let closed = core.hear::<Resolved>(|_| true).await;
    assert_eq!((closed.request_id, closed.status), (late.id, CardStatus::TimedOut));
    core.finished(turn.id).await;
    assert_eq!(core.last_words(thread).await, "timed_out\n");

    // The one that is left does not outlive the core.
    core.crash().await;
    let core = Core::start(&folder).await;
    assert!(core.call::<Pending>(AboutParams::default()).await.is_empty());
    let messages = core.messages(other).await;
    let shown = messages.iter().find_map(|message| match message.parts[0].read().unwrap() {
        Part::SecretRequest { status, .. } => Some(status),
        _ => None,
    });
    assert_eq!(shown, Some(CardStatus::Cancelled));
    core.stop().await;
}

#[tokio::test]
async fn a_pasted_key_goes_with_the_prompt_that_names_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let paste = async |core: &Core, scope: Value, lifetime: &str| {
        let mut params = json!({ "values": ["a-key-of-a-person"], "lifetime": lifetime });
        params.as_object_mut().unwrap().extend(scope.as_object().unwrap().clone());
        core.call::<Protect>(params).await.refs.remove(0)
    };
    let start = async |core: &Core, thread: ThreadId, prompt: &str| {
        let params = serde_json::from_value(json!({ "threadId": thread, "prompt": prompt })).unwrap();
        core.client.call::<turns::Start>(&params).await
    };
    let using = |own: &SecretRef| format!("/run boite secret run {own} --as KEY -- echo ran");

    let first = paste(&core, json!({ "threadId": thread.id }), "once").await;
    let new = paste(&core, json!({ "projectId": thread.project_id }), "hour").await;
    assert!(core.call::<Held>(AboutParams::default()).await.held.is_empty(), "nobody sent them");
    let other = core.thread(&folder).await.id;
    for (to, own) in [(other, &first), (thread.id, &new)] {
        let refused = start(&core, to, &using(own)).await.unwrap_err();
        assert!(refused.message.ends_with("Paste it again here."), "{refused:?}");
    }
    assert_eq!(core.answer(other, &using(&new)).await, "ran\n", "it was made after the paste");
    assert_eq!(core.answer(thread.id, &using(&first)).await, "ran\n");
    assert!(start(&core, thread.id, &using(&first)).await.is_err(), "it was for one use");

    // One that waits in line is not for the turn before it, whose end leaves it alone.
    let running = start(&core, thread.id, "/ask ready?").await.unwrap();
    let asked = core.hear::<Asked>(|_| true).await.0;
    let next = paste(&core, json!({ "threadId": thread.id }), "turn").await;
    core.queue_up(thread.id, &using(&next)).await;
    assert!(core.call::<Held>(AboutParams { thread_id: Some(thread.id) }).await.held.is_empty());
    core.reply(&asked, "yes").await;
    core.finished(running.id).await;
    core.next_end(thread.id).await;
    assert_eq!(core.last_words(thread.id).await, "ran\n");
    assert!(core.call::<Held>(AboutParams { thread_id: Some(thread.id) }).await.held.is_empty());
    core.stop().await;
}

#[tokio::test]
async fn what_an_agent_suggests_and_notes_beside_its_answer_is_covered_too() {
    let folder = Folder::new();
    script(&folder, "boite secret ask API_KEY --why 'to call it'");
    let mut core = Core::start_with(&folder, [("SHELL", "/bin/sh".into())]).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/run sh script").await;
    give(&mut core, KEY, "turn").await;
    core.finished(turn.id).await;

    let turn = core.prompt(thread, &format!("/suggest Call it with {KEY}\n/notice {KEY} timed out")).await;
    let told = core.hear::<SuggestionChanged>(|event| event.suggestion.is_some()).await.suggestion.unwrap();
    assert_eq!(told.text, format!("Call it with {COVERED}"));
    core.finished(turn.id).await;
    assert_eq!(core.open(thread).await["suggestion"]["text"], told.text);
    let answer = json!(core.messages(thread).await.last()).to_string();
    assert!(answer.contains(&format!("{COVERED} timed out")) && !answer.contains("4eC39HqLyjW"), "{answer}");
    core.stop().await;
}
