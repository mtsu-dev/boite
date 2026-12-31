//! The models that Boite brings itself: chosen, given up, taken away.

use super::{configure, status};
use crate::{
    core::{Core, Folder, soon},
    internet::Internet,
};
use api::{
    Empty,
    speech::{Install, InstallCancel, Kind, ReadConfig, Status, Uninstall},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

const TINY: &str = "models.test/a/ggml-tiny.bin";

/// How a model begins that whisper.cpp takes, and some of its weights.
fn model(weight: u8) -> Vec<u8> {
    let start = [0x6767_6d6c_u32, 51865, 1500, 384, 6, 4, 448, 384, 6, 4, 80, 1];
    let mut model: Vec<u8> = start.into_iter().flat_map(u32::to_le_bytes).collect();
    model.resize(200_000, weight);
    model
}

/// Asks for a link, and gives the name its model gets.
async fn bring(core: &Core, address: &str) -> String {
    let status = core.ask::<Install>(json!({ "url": format!("https://{address}") })).await;
    assert!(status.models.installing);
    status.models.downloading.unwrap()
}

/// What there is once nothing is on its way any more.
async fn landed(core: &Core) -> Status {
    soon("a download ends", async || !status(core).await.models.installing).await;
    status(core).await
}

/// Until some of a model is there, and no more comes.
async fn some(core: &Core) {
    soon("some of it comes", async || status(core).await.models.downloaded_bytes > 0).await;
}

/// The name of the model in use, and the path that wins over it.
async fn used(core: &Core) -> (String, String) {
    let config = core.call::<ReadConfig>(Empty {}).await;
    (config.model, config.model_path)
}

/// The names of what is in the folder of the models, or in one of it.
fn there(folder: &Folder, inner: &str) -> Vec<String> {
    let entries = fs::read_dir(folder.data().join("speech").join(inner)).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn write(folder: &Folder, file: &str, bytes: &[u8]) -> PathBuf {
    let file = folder.data().join("speech").join(file);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, bytes).unwrap();
    file
}

/// A data folder with what runs the models of Whisper. On Windows alone it comes with the first of them.
fn with_whisper() -> Folder {
    let folder = Folder::new();
    let runs =
        ["alderlake", "cannonlake", "cascadelake", "haswell", "icelake", "sandybridge", "skylakex", "sse42", "x64"];
    let runs = runs.map(|processor| format!("ggml-cpu-{processor}.dll"));
    let others = ["ggml.dll", "ggml-base.dll", "whisper.dll", "whisper-cli.exe", "whisper-server.exe"];
    for file in runs.iter().map(String::as_str).chain(others).filter(|_| cfg!(windows)) {
        write(&folder, &format!("runtime/{file}"), b"");
    }
    folder
}

#[tokio::test]
async fn a_model_is_brought_from_a_link_and_used() {
    let (folder, internet) = (with_whisper(), Internet::new().await);
    let program = write(&folder, "mine/whisper-cli", b"");
    let core = internet.core(&folder).await;
    let offered = status(&core).await.models.models;
    let offered: Vec<_> = offered.iter().map(|model| (&*model.id, model.bytes, model.installed)).collect();
    let whisper = [
        ("base-q5_1", 59_707_625, false),
        ("small-q5_1", 190_085_487, false),
        ("large-v3-turbo-q5_0", 574_041_195, false),
    ];
    let first = [
        ("cohere-nano", 517_940_087, false),
        ("cohere-transcribe", 2_888_052_036, false),
        ("parakeet-v3", 670_576_784, false),
        ("nemotron-streaming", 682_215_356, false),
        ("tinyasr", 70_291_291, false),
        ("whistle", 16_919_407, false),
    ];
    assert_eq!(offered, [&first[..], &whisper].concat());
    for (wrong, why) in [
        (json!({ "model": "whistle", "url": "https://models.test/a.bin" }), "either model or url"),
        (json!({ "model": "huge" }), "speech.model must be one of cohere-nano, "),
        (json!({ "model": "custom-0123456789ab" }), "add it from a link first"),
        (json!({ "url": "http://models.test/a.bin" }), "must be an https:// link"),
        (json!({ "url": "https://me:key@models.test/a.bin" }), "without a user name"),
    ] {
        let refused = core.refused::<Install>(wrong).await.message;
        assert!(refused.contains(why), "{refused}");
    }

    // What is no model leaves nothing.
    internet.put("models.test/page", "<!doctype html><title>A page about a model</title><p>Take this one");
    for (address, why) in [("models.test/lost", "models.test answers HTTP 404"), ("models.test/page", "is a web page")]
    {
        let id = bring(&core, address).await;
        let error = landed(&core).await.error.unwrap();
        assert!(error.contains(why), "{error}");
        assert!(!status(&core).await.models.models.iter().any(|model| model.id == id));
    }
    assert_eq!(there(&folder, "custom"), Vec::<String>::new());

    // The file moved. Its model gets the place of the one that was chosen by its path.
    let by_hand = write(&folder, "by-hand.bin", b"");
    configure(&core, json!({ "executable": program, "modelPath": by_hand })).await.unwrap();
    internet.move_to(TINY, "far.test/1");
    internet.put("far.test/1", model(1));
    let id = bring(&core, &format!("{TINY}?download=true")).await;
    let missing = landed(&core).await;
    assert!(missing.error.is_some(), "another address is another file");
    assert!(!missing.models.models.iter().any(|model| model.id == id));
    let id = bring(&core, TINY).await;
    let now = landed(&core).await;
    assert_eq!((now.ready, now.error), (true, None));
    let last = now.models.models.last().unwrap();
    assert_eq!((&last.id, last.kind, last.bytes, last.installed), (&id, Kind::Custom, 200_000, true));
    assert_eq!((&*last.name, last.host.as_deref()), ("ggml-tiny.bin", Some("models.test")));
    assert_eq!(used(&core).await, (id.clone(), String::new()));
    assert_eq!(there(&folder, "custom"), [format!("{id}.bin"), format!("{id}.json")]);
    assert_eq!(fs::read(folder.data().join(format!("speech/custom/{id}.bin"))).unwrap(), model(1));

    // Whoever gives it up as it lands gets back what they had, once.
    let back = core.call::<InstallCancel>(Empty {}).await;
    assert_eq!(back.models.models.len(), 9);
    let before = used(&core).await;
    assert_eq!(before.1, by_hand.to_string_lossy());
    assert_eq!(there(&folder, "custom"), Vec::<String>::new());
    core.call::<InstallCancel>(Empty {}).await;
    assert_eq!(used(&core).await, before);
    core.stop().await;
}

#[tokio::test]
async fn a_model_on_its_way_is_given_up_or_gone_on_with() {
    let (folder, internet) = (with_whisper(), Internet::new().await);
    internet.stick(TINY, &model(1), 100_000);
    let core = internet.core(&folder).await;
    let before = used(&core).await;
    let id = bring(&core, TINY).await;
    some(&core).await;
    assert_eq!(status(&core).await.models.total_bytes, 200_000);
    let refused = core.refused::<Install>(json!({ "model": "whistle" })).await.message;
    assert!(refused.contains("already running"), "{refused}");
    let gone = core.call::<InstallCancel>(Empty {}).await;
    assert_eq!((gone.models.installing, gone.models.downloaded_bytes, gone.models.models.len()), (false, 0, 9));
    assert_eq!((used(&core).await, gone.error), (before, None));
    assert_eq!(there(&folder, "custom"), Vec::<String>::new());

    // Something else in its place stays there, and nothing of the model does.
    let kept = write(&folder, &format!("custom/{id}.bin/mine"), b"");
    internet.put(TINY, model(1));
    bring(&core, TINY).await;
    assert!(landed(&core).await.error.is_some());
    assert_eq!((there(&folder, "custom"), kept.exists()), (vec![format!("{id}.bin")], true), "its row is gone too");
    fs::remove_dir_all(kept.parent().unwrap()).unwrap();
    internet.stick(TINY, &model(1), 100_000);

    // After a crash there is half of it, that the same link goes on from.
    let id = bring(&core, TINY).await;
    some(&core).await;
    core.crash().await;
    let core = internet.core(&folder).await;
    let half = status(&core).await.models.models.pop().unwrap();
    assert_eq!((&half.id, half.installed), (&id, false));
    internet.busy(TINY, model(1));
    core.ask::<Install>(json!({ "model": id })).await;
    assert_eq!(landed(&core).await.error, None);
    let [.., told_to_wait, came] = internet.asked(TINY)[..] else { panic!("it asks once more") };
    assert!(told_to_wait > 0 && came == told_to_wait, "it goes on from where it was: {told_to_wait}, {came}");
    assert_eq!(fs::read(folder.data().join(format!("speech/custom/{id}.bin"))).unwrap(), model(1));
    core.stop().await;
}

/// A file of the catalogue is the one that Boite knows, or none.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn a_file_that_was_changed_is_not_installed() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let place = "huggingface.co/Cactus-Compute/needle3/resolve/c7c415a3d1b3d929014bc6e866d51ebb971f7089";
    internet.put(&format!("{place}/linux-x86_64/needle"), vec![0; 1_517_200]);
    let core = internet.core(&folder).await;
    let before = used(&core).await;
    let asked = core.ask::<Install>(json!({ "model": "whistle" })).await;
    assert_eq!((asked.ready, asked.models.total_bytes), (false, 1_517_200 + 16_919_407));
    let error = landed(&core).await.error.unwrap();
    assert!(error.contains("hashes to"), "{error}");
    assert_eq!((used(&core).await, there(&folder, "runtime-whistle")), (before, vec![]));
    let model_of_it =
        "huggingface.co/Cactus-Compute/whistle/resolve/b358ddadd89b7a713b5aa131f23032d3cca1b251/whistle.cact";
    assert_eq!(internet.asked(model_of_it), Vec::<u64>::new());
    write(&folder, "runtime-whistle/needle", b"");
    core.ask::<Install>(json!({ "model": "whistle" })).await;
    assert!(landed(&core).await.error.unwrap().contains("404"));
    assert_eq!(internet.asked(model_of_it), [0], "it is at another place than its program");

    // The model in use works on while another one comes with its own engine.
    write(&folder, "whistle.cact", b"");
    assert!(configure(&core, json!({ "model": "whistle" })).await.unwrap().ready);
    let engine = "registry.npmjs.org/sherpa-onnx-linux-x64/-/sherpa-onnx-linux-x64-1.13.8.tgz";
    internet.stick(engine, &vec![0; 11_089_653], 100_000);
    let asked = core.ask::<Install>(json!({ "model": "parakeet-v3" })).await;
    assert!(asked.models.installing && asked.ready);
    some(&core).await;
    core.call::<InstallCancel>(Empty {}).await;
    assert_eq!(used(&core).await.0, "whistle");

    // Only what is not there is asked for.
    for file in
        ["runtime-sherpa/libonnxruntime.so", "runtime-sherpa/libsherpa-onnx-c-api.so", "parakeet/encoder.int8.onnx"]
    {
        write(&folder, file, b"");
    }
    core.ask::<Install>(json!({ "model": "parakeet-v3" })).await;
    let error = landed(&core).await.error.unwrap();
    assert!(error.contains("404"), "{error}");
    let from = "huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/ed5d745623472f97cfc2e6c2916ee248798fc5a8";
    let asked = |file: &str| internet.asked(&format!("{from}/{file}")).len();
    assert_eq!((asked("encoder.int8.onnx"), asked("decoder.int8.onnx")), (0, 1));
    assert_eq!(there(&folder, "parakeet"), ["encoder.int8.onnx"]);
    core.stop().await;
}

#[tokio::test]
async fn a_model_is_removed_and_the_next_one_used() {
    let (folder, internet) = (with_whisper(), Internet::new().await);
    let by_hand = write(&folder, "mine.bin", b"");
    // As the Boite before this one left them.
    for file in ["tokens.txt", "encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx"] {
        write(&folder, &format!("parakeet/{file}"), b"");
    }
    write(&folder, "ggml-base-q5_1.bin", b"");
    write(&folder, "ggml-small-q5_1.bin.part", b"");
    write(&folder, "runtime-sherpa/ready.json", b"");
    internet.put(TINY, model(1));
    let core = internet.core(&folder).await;
    let id = bring(&core, TINY).await;
    landed(&core).await;
    assert_eq!(used(&core).await.0, id);
    let remove = async |model: Value| core.ask::<Uninstall>(json!({ "model": model })).await;
    let left = remove(json!(id)).await.models.models;
    let left: Vec<_> = left.iter().filter(|model| model.installed).map(|model| &*model.id).collect();
    assert_eq!(left, ["parakeet-v3", "base-q5_1"]);
    assert_eq!(used(&core).await.0, "parakeet-v3");
    remove(json!("parakeet-v3")).await;
    assert_eq!(used(&core).await.0, "base-q5_1");
    remove(json!("base-q5_1")).await;
    assert_eq!(used(&core).await.0, "cohere-nano", "there is no other, and nobody starts with an old one");
    let refused = core.refused::<Uninstall>(json!({ "model": "../mine" })).await.message;
    assert!(refused.contains("must be one of"), "{refused}");

    // All of them, with what runs them. What somebody put there by hand is theirs.
    configure(&core, json!({ "modelPath": by_hand })).await.unwrap();
    core.ask::<Uninstall>(json!({})).await;
    assert_eq!(there(&folder, ""), ["mine.bin"]);
    assert_eq!(used(&core).await.1, by_hand.to_string_lossy());
    core.stop().await;
}
