//! Dictation: with the services that this test plays, and with programs that listen.

mod engine;
mod models;

use crate::core::{Core, Folder, script, soon};
use api::{
    Callers, Empty, Method, OWNER,
    speech::{
        Cancel, CancelParams, Config, Engine, Heard, KeyState, Read, ReadConfig, Service, Status, Transcribe,
        TranscribeParams,
    },
};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::sleep,
};

const KEY: &str = "fixture-key-of-groq";

/// Silence, at so many samples a second.
fn recording(rate: u32, samples: u32) -> Vec<u8> {
    let number = |number: u32| number.to_le_bytes();
    let (whole, half) = (number(samples * 2 + 36), number(samples * 2));
    let format = [&number(16)[..], &[1, 0, 1, 0], &number(rate), &number(rate * 2), &[2, 0, 16, 0]].concat();
    [b"RIFF", &whole[..], b"WAVEfmt ", &format, b"data", &half, &vec![0; samples as usize * 2]].concat()
}

/// A second of it, by the clock of who hears it.
fn silence(rate: u32) -> Vec<u8> {
    recording(rate, 16_000)
}

/// The same in base64, of so many milliseconds.
fn sound(milliseconds: u32) -> String {
    BASE64_STANDARD.encode(recording(16_000, milliseconds * 16))
}

async fn status(core: &Core) -> Status {
    core.call::<Read>(Empty {}).await
}

fn dictation(status: &Status, id: &str) -> TranscribeParams {
    TranscribeParams {
        request_id: id.into(),
        revision: status.revision.clone(),
        audio: BASE64_STANDARD.encode(silence(16_000)),
        preview: false,
        language: None,
        app_language: None,
    }
}

/// What a page sends with a key in it. The types of the core only read one: nothing of ours may write it.
struct Configure;

impl Method for Configure {
    const NAME: &'static str = "speech.configure";
    const CALLERS: Callers = OWNER;
    type Params = Value;
    type Answer = Status;
}

async fn configure(core: &Core, change: Value) -> Result<Status, String> {
    let mut whole = serde_json::to_value(core.call::<ReadConfig>(Empty {}).await).unwrap();
    whole.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    core.client.call::<Configure>(&whole).await.map_err(|problem| problem.message)
}

/// The next request that somebody makes, with its connection. One who only asks whether it is ready makes none.
async fn asked(service: &TcpListener) -> (String, Vec<u8>, TcpStream) {
    loop {
        let mut from = BufReader::new(service.accept().await.unwrap().0);
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") && from.read_line(&mut head).await.unwrap() > 0 {}
        let head = head.to_lowercase();
        if head.starts_with("get ") && head.contains("/health ") {
            answer(from.into_inner(), "200 OK", json!({ "status": "ok" })).await;
            continue;
        }
        let Some(length) = head.lines().find_map(|line| line.strip_prefix("content-length: ")) else { continue };
        let mut body = vec![0; length.parse().unwrap()];
        from.read_exact(&mut body).await.unwrap();
        return (head, body, from.into_inner());
    }
}

async fn answer(mut to: TcpStream, status: &str, body: Value) {
    let body = body.to_string();
    let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n", body.len());
    to.write_all((head + &body).as_bytes()).await.unwrap();
}

fn holds(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|bytes| bytes == part)
}

#[tokio::test]
async fn a_service_hears_a_dictation_and_its_key_stays_in_one_file() {
    let folder = Folder::new();
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let policy = folder.path().join("policy.json");
    let web = || {
        let file = policy.to_string_lossy().into_owned();
        [("BOITE_WEB", service.local_addr().unwrap().to_string()), ("BOITE_POLICY_FILE", file)]
    };
    let core = Core::start_with(&folder, web()).await;
    let status = core.call::<Read>(Empty {}).await;
    assert_eq!((status.ready, status.engine), (false, Engine::Local));
    let refused = core.client.call::<Transcribe>(&dictation(&status, "one")).await.unwrap_err().message;
    assert!(refused.contains("not ready"), "{refused}");

    let keys = json!({ "engine": "api", "language": "fr", "fallback": true, "groqKey": KEY, "openrouterKey": "other" });
    let status = configure(&core, keys).await.unwrap();
    assert_eq!((status.ready, status.groq_key_set, status.groq_key_state), (true, true, KeyState::Unchecked));
    for (wrong, why) in [
        (json!({ "groqKey": "two words" }), "no spaces"),
        (json!({ "groqKey": "k".repeat(513) }), "512"),
        (json!({ "language": "French" }), "two-letter"),
        (json!({ "language": "zz" }), "zz is no language code"),
        (json!({ "executable": "whisper-cli" }), "absolute path"),
    ] {
        let refused = configure(&core, wrong).await.unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }

    // The first service does not take the key, the second one is asked.
    let services = async {
        let (head, body, to) = asked(&service).await;
        assert!(head.starts_with("post /openai/v1/audio/transcriptions ") && head.contains("host: api.groq.com\r\n"));
        assert!(head.contains(&format!("authorization: bearer {KEY}\r\n")) && holds(&body, &silence(16_000)));
        assert!(holds(&body, b"name=\"language\"\r\n\r\nfr\r\n"));
        answer(to, "401 Unauthorized", json!({ "error": "private words" })).await;
        let (head, body, to) = asked(&service).await;
        assert!(head.contains("host: openrouter.ai\r\n") && head.contains("authorization: bearer other\r\n"));
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!((&body["language"], &body["input_audio"]["format"]), (&json!("fr"), &json!("wav")));
        answer(to, "200 OK", json!({ "text": " Bonjour\n tout le monde. \n" })).await;
    };
    let (heard, ()) = tokio::join!(core.call::<Transcribe>(dictation(&status, "two")), services);
    assert_eq!(heard, Heard { text: "Bonjour tout le monde.".into(), language: None });
    let now = core.call::<Read>(Empty {}).await;
    assert_eq!((now.groq_key_state, now.openrouter_key_state), (KeyState::Rejected, KeyState::Working));
    assert_eq!((now.ready, now.revision == status.revision), (true, true));

    let mut wrong = dictation(&now, "three");
    wrong.audio = BASE64_STANDARD.encode(silence(48_000));
    let refused = core.client.call::<Transcribe>(&wrong).await.unwrap_err().message;
    assert!(refused.contains("16 kHz"), "{refused}");
    // Whoever gives up lets go of the service too.
    let gives_up = async {
        let (_, _, mut to) = asked(&service).await;
        core.call::<Cancel>(CancelParams { request_id: "four".into() }).await;
        assert_eq!(to.read(&mut [0]).await.unwrap(), 0);
    };
    let last = dictation(&now, "four");
    let (heard, ()) = tokio::join!(core.client.call::<Transcribe>(&last), gives_up);
    assert!(heard.unwrap_err().message.contains("cancelled"));
    // The administrator may keep recordings on this machine, and may want none at all.
    for (rule, engine) in [("local", "api"), ("off", "local")] {
        fs::write(&policy, json!({ "dictation": rule }).to_string()).unwrap();
        let refused = core.client.call::<Transcribe>(&dictation(&now, "five")).await.unwrap_err();
        assert_eq!(refused.data.unwrap()["policy"], "dictation", "{}", refused.message);
        let refused = configure(&core, json!({ "engine": engine })).await.unwrap_err();
        assert!(refused.contains("your organization's policy"), "{refused}");
    }
    fs::remove_file(&policy).unwrap();
    let alone = configure(&core, json!({ "fallback": false })).await.unwrap();
    assert!(!alone.ready, "its only key was refused");
    let refused = core.client.call::<Transcribe>(&last).await.unwrap_err().message;
    assert!(refused.contains("not ready"), "{refused}");
    core.stop().await;

    let files = fs::read_dir(folder.data()).unwrap().flatten().filter(|entry| entry.path().is_file());
    let with_key = files.filter(|entry| holds(&fs::read(entry.path()).unwrap(), KEY.as_bytes()));
    assert_eq!(with_key.map(|entry| entry.file_name()).collect::<Vec<_>>(), ["speech.json"]);
    let core = Core::start_with(&folder, web()).await;
    let status = core.call::<Read>(Empty {}).await;
    assert_eq!((status.ready, status.groq_key_state), (true, KeyState::Unchecked), "a verdict is not kept");
    let kept = core.call::<ReadConfig>(Empty {}).await;
    let chosen = Config { engine: Engine::Api, language: "fr".into(), model: kept.model.clone(), ..Config::default() };
    assert_eq!((kept.fallback, kept.api_provider), (false, Service::Groq));
    assert_eq!(kept, chosen);
    assert!(!configure(&core, json!({ "groqKey": "" })).await.unwrap().groq_key_set);
    core.stop().await;
}

#[tokio::test]
async fn a_dictation_ends_with_its_own_connection_only() {
    let folder = Folder::new();
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let core = Core::start_with(&folder, [("BOITE_WEB", service.local_addr().unwrap().to_string())]).await;
    let status = configure(&core, json!({ "engine": "api", "groqKey": KEY })).await.unwrap();
    let (other, events) = core.another().await;
    let speaks = dictation(&status, "one");
    let asks = host::task::spawn(async move { other.call::<Transcribe>(&speaks).await.map(|heard| heard.text) });
    let (_, _, mut to) = asked(&service).await;
    // The same name on another connection is another dictation.
    core.call::<Cancel>(CancelParams { request_id: "one".into() }).await;
    let waits = tokio::time::timeout(Duration::from_millis(200), to.read(&mut [0])).await;
    assert!(waits.is_err(), "it is still wanted");
    asks.abort();
    drop(events);
    assert_eq!(to.read(&mut [0]).await.unwrap(), 0, "nobody waits for it any more");
    core.stop().await;
}

#[tokio::test]
async fn a_choice_that_makes_no_sense_waits_for_another_one() {
    let folder = Folder::new();
    let file = folder.data().join("speech.json");
    fs::create_dir_all(folder.data()).unwrap();
    let broken = json!({ "engine": "neither", "groqKey": "fixture-key" }).to_string();
    fs::write(&file, &broken).unwrap();
    let core = Core::start(&folder).await;
    let now = status(&core).await;
    assert!(!now.ready && now.error.unwrap().contains("speech.json"));
    assert_eq!(fs::read_to_string(&file).unwrap(), broken);
    let now = configure(&core, json!({ "engine": "api", "groqKey": KEY })).await.unwrap();
    assert!(now.ready && now.error.is_none());
    core.stop().await;

    // One from before there was a choice of models.
    let old = json!({
        "engine": "local", "language": "", "apiProvider": "groq", "fallback": false, "executable": "", "modelPath": "",
    });
    fs::write(&file, old.to_string()).unwrap();
    let core = Core::start(&folder).await;
    assert_eq!(core.call::<ReadConfig>(Empty {}).await.model, "small-q5_1");
    assert_eq!(status(&core).await.error, None);
    core.stop().await;
}

#[tokio::test]
async fn a_program_of_this_machine_hears_a_dictation() {
    use api::speech::Warm;

    let folder = Folder::new();
    let place = folder.path().join("whisper");
    let write = |name: &str, text: &str| script(&place.join(name), text);
    fs::create_dir(&place).unwrap();
    let model = place.join("model.bin");
    fs::write(&model, "").unwrap();
    let one = "cat > \"$0.heard\"; echo 'auto-detected language: fr (p = 0.9)' >&2; echo \" Bonjour\"; echo \" $*\"";
    let program = write("whisper-cli", one);
    let core = Core::start(&folder).await;
    let named = json!({ "executable": program, "modelPath": model });
    let status = configure(&core, named.clone()).await.unwrap();
    assert!(status.ready && status.local_ready);
    let preview = TranscribeParams { preview: true, ..dictation(&status, "one") };
    let heard = core.call::<Transcribe>(preview).await;
    assert_eq!(heard.language.as_deref(), Some("fr"));
    assert!(heard.text.starts_with("Bonjour -m ") && heard.text.contains("-f - "), "{}", heard.text);
    assert!(heard.text.contains("-l auto") && heard.text.ends_with("-ac 114"), "{}", heard.text);
    assert_eq!(fs::read(place.join("whisper-cli.heard")).unwrap(), silence(16_000));

    // The server beside it is better: it keeps its model. It says what it was told, and that it lives.
    write("whisper-server", "echo \"$@\" > \"$0.said\"; while echo >> \"$0.lives\"; do sleep 0.05; done");
    core.call::<Warm>(Empty {}).await;
    let args = told(&place).await;
    let listener = TcpListener::bind(format!("127.0.0.1:{}", after(&args, "--port"))).await.unwrap();
    for id in ["two", "three"] {
        let hears = async {
            let (head, body, to) = asked(&listener).await;
            assert!(head.starts_with(&format!("post {}/inference ", after(&args, "--request-path"))), "{head}");
            assert!(holds(&body, &silence(16_000)) && holds(&body, b"name=\"language\"\r\n\r\nfrench\r\n"));
            answer(to, "200 OK", json!({ "text": " Bonjour\n", "language": "french" })).await;
        };
        let asks = TranscribeParams { language: Some("french".into()), ..dictation(&status, id) };
        let (heard, ()) = tokio::join!(core.call::<Transcribe>(asks), hears);
        assert_eq!(heard, Heard { text: "Bonjour".into(), language: Some("french".into()) });
    }
    configure(&core, json!({ "engine": "api" })).await.unwrap();
    let lives = || fs::metadata(place.join("whisper-server.lives")).map_or(0, |file| file.len());
    soon("the server ends", async || {
        let before = lives();
        sleep(Duration::from_millis(500)).await;
        lives() == before
    })
    .await;

    // One that cannot start says why.
    write("whisper-server", "echo 'error: failed to load the model' >&2; exit 1");
    let status = configure(&core, json!({ "engine": "local" })).await.unwrap();
    let refused = core.client.call::<Transcribe>(&dictation(&status, "four")).await.unwrap_err().message;
    assert_eq!(refused, "whisper-server could not load model.bin: error: failed to load the model.");
    core.stop().await;
}

/// What the server in this folder was told as it started.
async fn told(place: &Path) -> String {
    let mut args = String::new();
    soon("the server starts", async || {
        args = fs::read_to_string(place.join("whisper-server.said")).unwrap_or_default();
        args.ends_with('\n')
    })
    .await;
    args
}

fn after<'a>(args: &'a str, name: &str) -> &'a str {
    args.split(' ').skip_while(|arg| *arg != name).nth(1).unwrap().trim()
}

#[tokio::test]
async fn a_server_whose_port_somebody_took_gets_another_one() {
    let folder = Folder::new();
    let place = folder.path().join("whisper");
    let write = |does: &str| script(&place.join("whisper-server"), &format!("echo >> \"$0.starts\"; {does}; exit 1"));
    let starts = || fs::read_to_string(place.join("whisper-server.starts")).unwrap().lines().count();
    let taken = "couldn't bind to server socket: hostname=127.0.0.1 port=1";
    let program = write(&format!(
        "if [ $(wc -l < \"$0.starts\") -lt 2 ]; then echo \"{taken}\" >&2; else echo 'error: a second start' >&2; fi"
    ));
    let model = place.join("model.bin");
    fs::write(&model, "").unwrap();
    let core = Core::start(&folder).await;
    let status = configure(&core, json!({ "executable": program, "modelPath": model })).await.unwrap();
    let refused = async |id: &str| core.client.call::<Transcribe>(&dictation(&status, id)).await.unwrap_err().message;
    assert_eq!(refused("one").await, "whisper-server could not load model.bin: error: a second start.");
    assert_eq!(starts(), 2);

    // Whoever listens there meanwhile is not taken for the server, and it does not start for ever.
    let waits = "echo \"$@\" > \"$0.said\"; while [ ! -e \"$0.go\" ]; do sleep 0.05; done";
    write(&format!("{waits}; echo \"{taken}\" >&2"));
    let stranger = async {
        let listener = TcpListener::bind(format!("127.0.0.1:{}", after(&told(&place).await, "--port"))).await.unwrap();
        let mut from = BufReader::new(listener.accept().await.unwrap().0);
        let mut line = String::new();
        from.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("GET /") && line.contains("/health "), "{line}");
        answer(from.into_inner(), "404 Not Found", json!({})).await;
        fs::write(place.join("whisper-server.go"), "").unwrap();
    };
    let (refused, ()) = tokio::join!(refused("two"), stranger);
    assert_eq!(refused, format!("whisper-server could not load model.bin: {taken}."));
    assert_eq!(starts(), 5);
    core.stop().await;
}
