//! What listens on this machine: the process that holds a model, with a library that this test builds, and Whistle.

use super::{configure, dictation, sound};
use crate::{
    core::{Core, Folder, runs, script, soon},
    devices::Phone,
};
use api::{
    Empty,
    core::Restart,
    devices::{Pair, PairParams},
    speech::{
        Cancel, CancelParams, Heard, Install, InstallCancel, InstallParams, ReadConfig, Status, StreamChunk,
        StreamFinish, StreamStart, Transcribe, TranscribeParams, Uninstall, UninstallParams, Warm,
    },
};
use client::Client;
use serde_json::{Value, json};
use std::{
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fs,
    path::PathBuf,
    process::Command,
};

/// A data folder with models of three kinds, each of one word, and what runs them.
struct Shelf {
    folder: Folder,
}

impl Shelf {
    fn new(word: &str) -> Self {
        let shelf = Self { folder: Folder::new() };
        for (model, files) in [
            ("parakeet", &["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx"][..]),
            ("nemotron", &["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx"]),
            ("cohere", &["encoder.int8.onnx.data", "encoder.int8.onnx", "decoder.int8.onnx"]),
            ("cohere-nano", &["encoder.onnx.data", "encoder.onnx", "decoder.onnx.data", "decoder.onnx"]),
        ] {
            fs::create_dir_all(shelf.place(model)).unwrap();
            for file in files {
                fs::write(shelf.place(model).join(file), "").unwrap();
            }
            fs::write(shelf.place(model).join("tokens.txt"), word).unwrap();
        }
        let runtime = shelf.place("runtime-sherpa");
        fs::create_dir_all(&runtime).unwrap();
        fs::write(runtime.join(format!("{DLL_PREFIX}onnxruntime{DLL_SUFFIX}")), "").unwrap();
        let built = Command::new("rustc")
            .args(["--edition=2024", "--crate-type=cdylib", "--crate-name=library", "-Awarnings", "-o"])
            .arg(runtime.join(format!("{DLL_PREFIX}sherpa-onnx-c-api{DLL_SUFFIX}")))
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../cli/tests/it/speech/library.rs"))
            .status();
        assert!(built.unwrap().success());
        shelf
    }

    fn place(&self, name: &str) -> PathBuf {
        self.folder.data().join("speech").join(name)
    }

    /// The processes that read a model, once for each time.
    fn loads(&self, model: &str) -> Vec<u32> {
        let loads = fs::read_to_string(self.place(model).join("loads")).unwrap_or_default();
        loads.lines().map(|line| line.parse().unwrap()).collect()
    }
}

async fn heard(core: &Core, params: TranscribeParams) -> String {
    core.call::<Transcribe>(params).await.text
}

#[tokio::test]
async fn a_process_of_its_own_holds_the_model() {
    let shelf = Shelf::new("plain");
    let core = Core::start(&shelf.folder).await;
    let now = configure(&core, json!({ "model": "parakeet-v3" })).await.unwrap();
    assert!(now.ready && now.local_ready && !now.models.streaming);
    assert!(shelf.loads("parakeet").is_empty(), "nobody has dictated yet");
    // It finds the language itself, and is told none.
    assert_eq!(heard(&core, dictation(&now, "one")).await, "any 1000");
    // Past half a minute it hears a recording in pieces, cut where it is quiet.
    let long = TranscribeParams { audio: sound(60_000), ..dictation(&now, "two") };
    assert_eq!(heard(&core, long).await, "any 18050 any 18050 any 23900");
    let parakeet = shelf.loads("parakeet");
    assert_eq!(parakeet.len(), 1, "it is read once");

    // Another model has another process, once this one is gone. Cohere hears half as much silence after the sound.
    let now = configure(&core, json!({ "model": "cohere-transcribe" })).await.unwrap();
    assert!(!runs(parakeet[0]));
    assert_eq!((heard(&core, dictation(&now, "three")).await, now.preview_interval_ms), ("en 1500".into(), 5000));
    let french = TranscribeParams { app_language: Some("fr".into()), ..dictation(&now, "four") };
    assert_eq!(heard(&core, french.clone()).await, "fr 1500");
    let refused = configure(&core, json!({ "language": "ru" })).await.unwrap_err();
    assert!(refused.contains("does not transcribe \"ru\""), "{refused}");
    let now = configure(&core, json!({ "language": "de" })).await.unwrap();
    let german = TranscribeParams { revision: now.revision, ..french };
    assert_eq!(heard(&core, german).await, "de 1500");
    let cohere = shelf.loads("cohere");
    assert_eq!(cohere.len(), 1, "a language is no other model");

    // A removal can leave it with a language it does not write. The status says so.
    configure(&core, json!({ "model": "parakeet-v3", "language": "ru" })).await.unwrap();
    let refused = core.refused::<Install>(json!({ "model": "cohere-transcribe" })).await.message;
    assert!(refused.contains("does not transcribe \"ru\""), "{refused}");
    let left = core.ask::<Uninstall>(json!({ "model": "parakeet-v3" })).await;
    assert!(!left.ready && left.error.unwrap().contains("does not transcribe \"ru\""));
    let now = configure(&core, json!({ "language": "" })).await.unwrap();
    // The first one that is there took its place.
    assert!(now.ready && now.error.is_none() && now.preview_interval_ms == 1500);
    assert_eq!(heard(&core, dictation(&now, "five")).await, "en 1500");
    let nano = shelf.loads("cohere-nano");
    assert_eq!(nano.len(), 1);
    // Even with one that leaves its agents to the next.
    core.call::<Restart>(Empty {}).await;
    core.ended().await;
    soon("its process ends with the core", async || !runs(nano[0])).await;
    Core::start(&shelf.folder).await.stop().await;
}

#[tokio::test]
async fn a_model_that_does_not_load_says_so() {
    let bad = "its engine does not take the files; install it again.";
    // Whoever is told to install this one again would bring three gigabytes for nothing.
    let large = "the machine ended it, often for want of memory; close other programs or take a smaller model.";
    for (word, why) in [("broken", bad), ("large", large)] {
        let shelf = Shelf::new(word);
        let core = Core::start(&shelf.folder).await;
        let now = configure(&core, json!({ "model": "parakeet-v3" })).await.unwrap();
        let refused = core.client.call::<Transcribe>(&dictation(&now, "one")).await.unwrap_err().message;
        assert_eq!(refused, format!("Dictation could not load parakeet: {why}"));
        core.stop().await;
    }
}

#[tokio::test]
async fn a_model_that_fails_is_read_again_for_the_next_one() {
    let shelf = Shelf::new("weary");
    let core = Core::start(&shelf.folder).await;
    let now = configure(&core, json!({ "model": "parakeet-v3" })).await.unwrap();
    for loads in 1..=2 {
        assert_eq!(heard(&core, dictation(&now, "one")).await, "any 1000");
        let refused = core.client.call::<Transcribe>(&dictation(&now, "two")).await.unwrap_err().message;
        assert!(refused.contains("The model failed on this recording"), "{refused}");
        assert_eq!(shelf.loads("parakeet").len(), loads);
    }
    core.stop().await;
}

#[tokio::test]
async fn whoever_gives_up_keeps_the_model_for_the_next_one() {
    let shelf = Shelf::new("slow");
    let core = Core::start(&shelf.folder).await;
    let now = configure(&core, json!({ "model": "parakeet-v3" })).await.unwrap();
    heard(&core, dictation(&now, "one")).await;
    let long = TranscribeParams { audio: sound(60_000), ..dictation(&now, "two") };
    let (given_up, ()) = tokio::join!(core.client.call::<Transcribe>(&long), async {
        let refusal = async || core.refused::<Install>(json!({ "model": "" })).await.message;
        soon("it is listened to", async || refusal().await.contains("Wait for the current")).await;
        let refused = core.another().await.0.call::<Transcribe>(&dictation(&now, "other")).await.unwrap_err().message;
        assert!(refused.contains("another transcription"), "{refused}");
        core.call::<Cancel>(CancelParams { request_id: "two".into() }).await;
    });
    assert!(given_up.unwrap_err().message.contains("cancelled"));
    assert_eq!(heard(&core, dictation(&now, "three")).await, "any 1000");
    assert_eq!(shelf.loads("parakeet").len(), 1);

    // So does whoever gives up before the model was read.
    let now = configure(&core, json!({ "model": "nemotron-streaming" })).await.unwrap();
    let early = core.refused::<StreamStart>(json!({ "requestId": "four", "revision": now.revision }));
    let (refused, ()) = tokio::join!(early, async {
        soon("it is being read", async || !shelf.loads("nemotron").is_empty()).await;
        core.call::<Cancel>(CancelParams { request_id: "four".into() }).await;
    });
    assert!(refused.message.contains("cancelled"), "{}", refused.message);
    let refused = core.refused::<StreamChunk>(piece(&now, "four", 0, 1000)).await.message;
    assert!(refused.contains("no active stream"), "{refused}");
    begin(&core, &now, "five").await;
    assert_eq!(shelf.loads("nemotron").len(), 1);
    core.stop().await;
}

/// A phone of the owner, which dictates as well as anybody and chooses nothing.
async fn phone(core: &Core) -> (Client, impl Sized) {
    let link = core.call::<Pair>(PairParams::default()).await;
    let (phone, _, events) = Client::open(&core.url, &Phone::new().offer(&link.grant)).await.unwrap();
    for refused in [
        phone.call::<ReadConfig>(&Empty {}).await.err(),
        phone.call::<InstallCancel>(&Empty {}).await.err(),
        phone.call::<Install>(&InstallParams { model: None, url: None }).await.err(),
        phone.call::<Uninstall>(&UninstallParams { model: None }).await.err(),
    ] {
        assert!(refused.unwrap().message.contains("for the owner only"));
    }
    phone.call::<Warm>(&Empty {}).await.unwrap();
    (phone, events)
}

/// The next piece of a stream, or its last.
fn piece(now: &Status, id: &str, sequence: u32, milliseconds: u32) -> Value {
    json!({ "requestId": id, "revision": now.revision, "sequence": sequence, "audio": sound(milliseconds) })
}

async fn begin(core: &Core, now: &Status, id: &str) {
    core.ask::<StreamStart>(json!({ "requestId": id, "revision": now.revision })).await;
}

async fn begins(client: &Client, now: &Status, id: &str) -> bool {
    let asked = serde_json::from_value(json!({ "requestId": id, "revision": now.revision })).unwrap();
    client.call::<StreamStart>(&asked).await.is_ok()
}

#[tokio::test]
async fn a_recording_is_written_down_while_it_is_made() {
    let shelf = Shelf::new("plain");
    let core = Core::start(&shelf.folder).await;
    let now = configure(&core, json!({ "model": "parakeet-v3" })).await.unwrap();
    let start = json!({ "requestId": "live", "revision": now.revision });
    let refused = core.refused::<StreamStart>(start).await.message;
    assert!(refused.contains("Nemotron Streaming"), "{refused}");
    let now = configure(&core, json!({ "model": "nemotron-streaming", "language": "fr" })).await.unwrap();
    assert!(now.ready && now.models.streaming);
    // A whole recording works with it too. It hears a second of silence after each.
    assert_eq!(heard(&core, dictation(&now, "whole")).await, "fr 2000");

    begin(&core, &now, "live").await;
    assert_eq!(core.ask::<StreamChunk>(piece(&now, "live", 0, 1000)).await.text, "fr 1000");
    let mut silent = piece(&now, "live", 1, 1000);
    silent.as_object_mut().unwrap().remove("audio");
    let mut early = piece(&now, "live", 0, 1000);
    early["sequence"] = (-1).into();
    for (wrong, why) in [
        (early, "speech.sequence must be 1 "),
        (piece(&now, "live", 0, 1000), "speech.sequence must be 1 "),
        (piece(&now, "live", 2, 1000), "speech.sequence must be 1 "),
        (piece(&now, "live", 1, 2001), "at most two seconds"),
        (piece(&now, "other", 1, 1000), "no active stream"),
        (silent.clone(), "speech.audio is required"),
    ] {
        let refused = core.refused::<StreamChunk>(wrong).await.message;
        assert!(refused.contains(why), "{refused}");
    }
    let (other, _events) = phone(&core).await;
    let asked = serde_json::from_value(piece(&now, "live", 1, 1000)).unwrap();
    let refused = other.call::<StreamChunk>(&asked).await.unwrap_err().message;
    assert!(refused.contains("on this connection"), "{refused}");
    let refused = other.call::<Transcribe>(&dictation(&now, "other")).await.unwrap_err().message;
    assert!(refused.contains("another transcription"), "{refused}");
    assert_eq!(core.ask::<StreamChunk>(piece(&now, "live", 1, 2000)).await.text, "fr 3000");
    silent["sequence"] = 2.into();
    assert_eq!(core.ask::<StreamFinish>(silent).await.text, "fr 4000");

    // Two minutes are the most. What is given up, or lost with its connection, makes room for the next one.
    begin(&core, &now, "long").await;
    for sequence in 0..60 {
        core.ask::<StreamChunk>(piece(&now, "long", sequence, 2000)).await;
    }
    let refused = core.refused::<StreamChunk>(piece(&now, "long", 60, 10)).await.message;
    assert!(refused.contains("at most 120 seconds"), "{refused}");
    assert!(!begins(&other, &now, "theirs").await);
    core.call::<Cancel>(CancelParams { request_id: "long".into() }).await;
    soon("the place is free", async || begins(&other, &now, "theirs").await).await;
    drop((other, _events));
    soon("the place is free again", async || begins(&core.client, &now, "last").await).await;
    assert_eq!(shelf.loads("nemotron").len(), 1);

    // Another choice ends it.
    let after = configure(&core, json!({ "language": "de" })).await.unwrap();
    let refused = core.refused::<StreamChunk>(piece(&now, "last", 0, 1000)).await.message;
    assert!(refused.contains("settings changed"), "{refused}");
    soon("the place is free once more", async || begins(&core.client, &after, "new").await).await;
    assert_eq!(core.ask::<StreamChunk>(piece(&after, "new", 0, 500)).await.text, "de 500");
    core.stop().await;
}

/// Whistle hears half a minute at most, so its program gets a recording in pieces that share a second.
#[tokio::test]
async fn whistle_hears_a_long_recording_in_pieces() {
    let shelf = Shelf { folder: Folder::new() };
    fs::create_dir_all(shelf.place("runtime-whistle")).unwrap();
    fs::write(shelf.place("whistle.cact"), "").unwrap();
    let program = shelf.place("runtime-whistle/needle");
    let needle = "
        echo \"$*\" >> \"$0.asked\"
        case $(wc -l < \"$0.asked\") in
            *1) echo '{ \"text\": \"Un deux trois\", \"language\": \"fr\" }' ;;
            *2) echo '{ \"text\": \"deux, trois quatre.\", \"language\": \"fr\" }' ;;
            *) echo '{ \"text\": \"Cinq.\", \"language\": \"fr\" }' ;;
        esac";
    script(&program, needle);
    // What a core that was killed left of a recording goes when the next one starts.
    fs::create_dir_all(shelf.place("speech-left")).unwrap();
    let core = Core::start(&shelf.folder).await;
    assert!(!shelf.place("speech-left").exists());
    let now = configure(&core, json!({ "model": "whistle" })).await.unwrap();
    let long = TranscribeParams { audio: sound(60_000), ..dictation(&now, "one") };
    let text = core.call::<Transcribe>(long).await;
    assert_eq!(text, Heard { text: "Un deux, trois quatre. Cinq.".into(), language: Some("fr".into()) });
    let asked = fs::read_to_string(shelf.place("runtime-whistle/needle.asked")).unwrap();
    let asked: Vec<_> = asked.lines().map(|line| line.contains("--audio-language fr")).collect();
    assert_eq!(asked, [false, true, true], "what it found once holds for the rest");
    let left = fs::read_dir(shelf.place("")).unwrap().flatten().count();
    assert_eq!(left, 2, "the recording is gone");
    core.stop().await;
}
