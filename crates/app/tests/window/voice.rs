//! Dictation in the window, with a recording in the place of the microphone and a script in that of the program that
//! listens. No sound is played, and no microphone of the machine is opened.

use super::{Core, Window};
use api::speech::{Config, Engine};
#[cfg(unix)]
use api::{Empty, speech::ReadConfig};
use egui::accesskit::Role;
#[cfg(unix)]
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;
#[cfg(windows)]
use std::path::Path;
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Command, id},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

/// Where the window finds what it hears instead of a microphone, and how many times faster than it was said.
const HEARD: &str = "BOITE_MICROPHONE";
const PACE: &str = "BOITE_MICROPHONE_PACE";

/// The environment names what is heard, and it is that of the whole process: a test runs again in one of its own, where
/// there is this sound. Says whether this is the one.
pub fn hears(test: &str, sound: Option<Vec<u8>>) -> bool {
    hears_fast(test, sound, 1)
}

/// The same for what takes minutes to say.
pub fn hears_fast(test: &str, sound: Option<Vec<u8>>, pace: u32) -> bool {
    if env::var_os(HEARD).is_some() {
        return true;
    }
    let folder = env::temp_dir().join(format!("boite-app-sound-{}-{}", test.replace("::", "-"), id()));
    fs::create_dir(&folder).unwrap();
    let file = folder.join("Desk microphone.wav");
    if let Some(sound) = sound {
        fs::write(&file, sound).unwrap();
    }
    let mut again = Command::new(env::current_exe().unwrap());
    again.args([test, "--exact", "--nocapture"]).env(HEARD, file).env(PACE, pace.to_string());
    let ended = again.env("BOITE_SPEAKER", "none").output().unwrap();
    fs::remove_dir_all(folder).unwrap();
    let said = String::from_utf8_lossy(&ended.stdout);
    let why = String::from_utf8_lossy(&ended.stderr);
    // A name that no test has is a success of none.
    assert!(ended.status.success() && said.contains("1 passed"), "{}: {said}\n{why}", ended.status);
    false
}

/// Somebody who speaks for that long, as a device gives it: 44.1 kHz, two channels of 16 bits.
pub fn speech(seconds: u32) -> Vec<u8> {
    sound(seconds, 44_100, 2)
}

/// The same as the core listens to it, one channel of 16 kHz. To bring minutes of a device's sound to that takes longer
/// than they last, when a computer with much to do hears them many times faster.
#[cfg(unix)]
pub fn plain_speech(seconds: u32) -> Vec<u8> {
    sound(seconds, 16_000, 1)
}

fn sound(seconds: u32, rate: u32, channels: u16) -> Vec<u8> {
    let (count, frame) = (rate * seconds, channels * 2);
    let size = count * u32::from(frame);
    let mut file = [&b"RIFF"[..], &(size + 36).to_le_bytes(), b"WAVEfmt ", &16_u32.to_le_bytes()].concat();
    file.extend([1, channels].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([rate, rate * u32::from(frame)].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([frame, 16].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([&b"data"[..], &size.to_le_bytes()].concat());
    for at in 0..count {
        let sample = ((at as f32 / rate as f32 * 220.0 * std::f32::consts::TAU).sin() * 9000.0) as i16;
        (0..channels).for_each(|_| file.extend(sample.to_le_bytes()));
    }
    file
}

/// A program that listens: it says what a file beside it says, and fails without that file. Windows runs no script, and
/// has only a file there.
pub struct Listener(PathBuf);

impl Listener {
    fn of(core: &Core) -> Self {
        let place = core.folder.join("whisper");
        fs::create_dir(&place).unwrap();
        let program = place.join(format!("whisper-cli{}", env::consts::EXE_SUFFIX));
        fs::write(&program, "#!/bin/sh\ncat > \"$0.heard\"\nexec cat \"$0.says\"\n").unwrap();
        #[cfg(unix)]
        fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        fs::write(place.join("large-v3.bin"), "").unwrap();
        Self(program)
    }

    pub fn ready(core: &Core) -> Self {
        let listener = Self::of(core);
        listener.set(core, Engine::Local);
        listener
    }

    /// Has the core listen with it, or with a provider that nobody asks anything. What is being said goes on meanwhile.
    pub fn set(&self, core: &Core, engine: Engine) {
        let (executable, model_path) = (self.file(""), self.model());
        let config = Config { engine, executable, model_path, ..Config::default() };
        let mut params = json!(config);
        if engine == Engine::Api {
            params["groqKey"] = "nobody".into();
        }
        let status = core.runtime.block_on(core.client.raw("speech.configure", &params)).unwrap();
        assert_eq!(status["ready"], true, "{}", status["error"]);
    }

    fn file(&self, kind: &str) -> String {
        format!("{}{kind}", self.0.display())
    }

    fn model(&self) -> String {
        self.0.with_file_name("large-v3.bin").display().to_string()
    }

    #[cfg(unix)]
    pub fn says(&self, words: &str) {
        fs::write(self.file(".says"), words).unwrap();
    }

    /// It fails from here on, as one that ended does.
    #[cfg(unix)]
    pub fn fails(&self) {
        fs::remove_file(self.file(".says")).unwrap();
    }

    /// It says for how many milliseconds it was spoken to, each time.
    #[cfg(unix)]
    pub fn counts(&self) {
        let count = "#!/bin/sh\nsize=$(wc -c)\necho $(((size - 44) / 32))\n";
        fs::write(&self.0, count).unwrap();
    }

    /// It listens for as long as nobody writes in the pipe.
    #[cfg(unix)]
    pub fn says_nothing_yet(&self) {
        assert!(Command::new("mkfifo").arg(self.file(".says")).status().unwrap().success());
    }
}

impl Window<'_> {
    /// Opens the conversation, with its answer: the box is where it stays.
    pub fn ready(&mut self) {
        self.click("The bikes");
        self.see("Worked for");
    }

    /// Waits for the box to have this text.
    #[cfg(unix)]
    #[track_caller]
    pub fn has_written(&mut self, text: &str) {
        self.until(text, |window| {
            let field = window.query_by_role(Role::MultilineTextInput);
            field.is_some_and(|field| field.value().as_deref() == Some(text))
        });
    }

    pub fn text(&self) -> String {
        self.harness.get_by_role(Role::MultilineTextInput).accesskit_node().value().unwrap_or_default()
    }
}

#[cfg(unix)]
#[test]
fn a_person_dictates_in_the_middle_of_what_they_write() {
    if !hears("voice::a_person_dictates_in_the_middle_of_what_they_write", Some(speech(2))) {
        return;
    }
    let Some(core) = Core::start("dictates") else { return };
    core.conversation("The bikes", "Hello");
    let listener = Listener::ready(&core);
    let mut window = core.window();
    window.ready();
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Count now");
    window.harness.step();
    (0..4).for_each(|_| window.key(Modifiers::NONE, Key::ArrowLeft));

    // What was understood so far is written where the caret is, then the whole of it in its place.
    listener.says(" the bikes\n");
    window.click("Dictate");
    window.has_written("Count the bikes now");
    window.see("Finish dictation");
    // Enter sends nothing while a person speaks.
    window.key(Modifiers::NONE, Key::Enter);
    listener.says(" the red bikes\n");
    window.click("Finish dictation");
    window.see("Dictate");
    assert_eq!(window.text(), "Count the red bikes now");
    // All of it is one thing to undo, and it can be given up before its end.
    window.key(Modifiers::COMMAND, Key::Z);
    window.has_written("Count now");
    // So is what was typed meanwhile.
    window.click("Dictate");
    window.has_written("Count the red bikes now");
    window.key(Modifiers::NONE, Key::End);
    window.harness.get_by_role(Role::MultilineTextInput).type_text(" please");
    window.has_written("Count the red bikes now please");
    listener.says(" the blue bikes\n");
    window.click("Finish dictation");
    window.has_written("Count the blue bikes now please");
    window.see("Dictate");
    window.key(Modifiers::COMMAND, Key::Z);
    window.has_written("Count now");
    window.click("Dictate");
    window.has_written("Count the blue bikes now");
    window.key(Modifiers::NONE, Key::Escape);
    window.has_written("Count now");
    window.see("Dictate");

    // The core had it as one voice of 16 bits at 16 kHz.
    let sound = fs::read(listener.file(".heard")).unwrap();
    let number = |at: usize| u32::from_le_bytes(sound[at..at + 4].try_into().unwrap());
    assert_eq!((&sound[..4], number(22), number(24), number(32)), (&b"RIFF"[..], 0x3E80_0001, 16_000, 0x0010_0002));
    assert!(sound.len() > 12_800, "{} bytes", sound.len());
}

#[cfg(unix)]
#[test]
fn a_dictation_is_given_up_or_tried_again() {
    if !hears("voice::a_dictation_is_given_up_or_tried_again", Some(speech(2))) {
        return;
    }
    let Some(core) = Core::start("again") else { return };
    core.conversation("The bikes", "Hello");
    let listener = Listener::ready(&core);
    let mut window = core.window();
    window.ready();
    window.click("Dictate");
    window.see("Finish dictation");
    window.key(Modifiers::NONE, Key::Escape);
    window.click("Dictate");
    // A program that fails is started again while the person goes on.
    window.see("Boite starts it again and keeps listening");
    listener.says("What I said first");
    window.has_written("What I said first");
    window.until("the end of that", |window| window.query_all_by_label_contains("keeps listening").next().is_none());
    window.see("Finish dictation");
    // It takes nothing away at the end either: it can listen again to the same recording.
    listener.fails();
    window.click("Finish dictation");
    window.click("Retry transcription");
    window.see("Transcribing");
    window.see("Retry transcription");
    // Nor does one that hears nothing in it.
    listener.says("");
    window.click("Retry transcription");
    window.see("No speech was detected");
    listener.says("What I said");
    window.click("Retry transcription");
    window.gone("Discard recording");
    assert_eq!(window.text(), "What I said");
}

#[test]
fn a_microphone_that_is_away_is_said() {
    if !hears("voice::a_microphone_that_is_away_is_said", None) {
        return;
    }
    let Some(core) = Core::start("away") else { return };
    core.conversation("The bikes", "Hello");
    Listener::ready(&core);
    let mut window = core.window();
    window.ready();
    window.click("Dictate");
    window.see("No microphone was found");
    window.click("Cancel");
    window.gone("Cancel");
}

/// What runs the models of Whisper: on Windows it comes with the first of them, unless it is there.
#[cfg(windows)]
fn runtime(folder: &Path) {
    let runs =
        ["alderlake", "cannonlake", "cascadelake", "haswell", "icelake", "sandybridge", "skylakex", "sse42", "x64"];
    let runs = runs.map(|processor| format!("ggml-cpu-{processor}.dll"));
    let others = ["ggml.dll", "ggml-base.dll", "whisper.dll", "whisper-cli.exe", "whisper-server.exe"];
    let place = folder.join("data/speech/runtime");
    fs::create_dir_all(&place).unwrap();
    for file in runs.iter().map(String::as_str).chain(others) {
        fs::write(place.join(file), "").unwrap();
    }
}

/// An internet with one model in it, that comes whole once `all` is so: only its half comes before.
fn models(all: Arc<AtomicBool>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let answer = move |mut stream: TcpStream| {
        let mut asked = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while asked.read_line(&mut line).is_ok_and(|size| size > 2) {
            line.clear();
        }
        // How a model of whisper.cpp begins.
        let start = [0x6767_6d6c_u32, 51865, 1500, 384, 6, 4, 448, 384, 6, 4, 80, 1];
        let mut model: Vec<u8> = start.into_iter().flat_map(u32::to_le_bytes).collect();
        model.resize(4_000_000, 1);
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", model.len());
        let comes = if all.load(Relaxed) { model.len() } else { model.len() / 2 };
        let mut sent = stream.write_all(&[head.as_bytes(), &model[..comes]].concat());
        // The rest trickles until whoever gives it up hangs up.
        for byte in &model[comes..] {
            if sent.is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
            sent = stream.write_all(&[*byte]);
        }
    };
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let answer = answer.clone();
            thread::spawn(move || answer(stream));
        }
    });
    address
}

#[test]
fn a_person_sets_their_voice_up() {
    if !hears("voice::a_person_sets_their_voice_up", Some(speech(20))) {
        return;
    }
    let Some(core) = Core::start("voice") else { return };
    core.conversation("The bikes", "Hello");
    let listener = Listener::of(&core);
    let mut window = core.window();
    window.ready();
    // Nothing listens yet: the way to the page is where the person is.
    window.click("Dictate");
    window.see("Dictation is not set up on this machine yet");
    window.click("Voice");
    window.click("Microphone: System default");
    window.take(Role::CheckBox, "Desk microphone");
    window.see("Microphone: Desk microphone");
    window.click("Test microphone");
    window.see("Speak to check the level");
    window.click("Stop test");
    window.gone("Stop test");

    window.see("Dictation is not set up");
    window.reach("Advanced");
    window.fill("Whisper executable", &listener.file(""));
    window.wait();
    window.fill("Model file", &listener.model());
    window.see("Ready, large-v3.bin on this machine");
    // A key is pasted and seen no more.
    window.take(Role::RadioButton, "API");
    window.see("Add a Groq key");
    let shows = |window: &Window| format!("{:?}", window.harness.root()).contains("fixture-key");
    window.fill("Groq key", "fixture-key-of-groq");
    window.wait();
    window.see("Add a Groq key");
    assert!(!shows(&window), "it is hidden as it is typed");
    window.click("Save");
    window.see("Key saved for Groq: it is checked at the first dictation");
    assert!(!shows(&window));
    window.click("Remove");
    window.press("Remove");
    window.see("Add a Groq key");

    window.flip("Voice notes and dictation");
    window.gone("Test microphone");
    window.click("Back to conversations");
    window.gone("Back to conversations");
    assert!(window.harness.query_by_label("Dictate").is_none());
}

/// The core does nothing at all until it is let go.
#[cfg(unix)]
pub fn holds(core: &Core, signal: &str) {
    assert!(Command::new("kill").args([signal, &core.child.id().to_string()]).status().unwrap().success());
}

#[cfg(unix)]
#[test]
fn two_settings_changed_before_an_answer_both_stay() {
    if !hears("voice::two_settings_changed_before_an_answer_both_stay", None) {
        return;
    }
    let Some(core) = Core::start("both") else { return };
    let listener = Listener::of(&core);
    let mut window = core.window();
    window.page("Voice");
    window.see("Dictation is not set up");
    window.reach("Advanced");
    window.see("Whisper executable");
    holds(&core, "-STOP");
    window.fill("Whisper executable", &listener.file(""));
    window.fill("Model file", &listener.model());
    holds(&core, "-CONT");
    window.see("Ready, large-v3.bin on this machine");
    let config = core.runtime.block_on(core.client.call::<ReadConfig>(&Empty {})).unwrap();
    assert_eq!((config.executable, config.model_path), (listener.file(""), listener.model()));
}

#[test]
fn a_person_brings_a_model_and_takes_it_away() {
    if !hears("voice::a_person_brings_a_model_and_takes_it_away", None) {
        return;
    }
    let all = Arc::new(AtomicBool::new(false));
    let started = Core::among("model", 15, |_folder| {
        #[cfg(windows)]
        runtime(_folder);
        vec![("BOITE_WEB", models(all.clone()))]
    });
    let Some(core) = started else { return };
    Listener::ready(&core);
    let mut window = core.window();
    window.page("Voice");
    window.see("Ready, large-v3.bin on this machine");
    let link = "Add from a link";
    window.fill(link, "http://models.test/ggml-tiny.bin");
    window.click("Add");
    window.see("Enter an https link to a ggml Whisper model file");
    window.fill(link, "https://models.test/ggml-tiny.bin");
    window.click("Add");
    window.see("Downloading ggml-tiny.bin 2 / 4 MB");
    window.click("Cancel");
    // What was in use is in use again.
    window.see("Ready, large-v3.bin on this machine");

    all.store(true, Relaxed);
    window.fill(link, "https://models.test/ggml-tiny.bin");
    window.click("Add");
    window.see("Ready, ggml-tiny.bin on this machine");
    window.reach("Remove ggml-tiny.bin");
    window.until("what it frees", |window| {
        let model = window.query_by_role_and_label(Role::RadioButton, "ggml-tiny.bin");
        model.and_then(|model| model.value()).is_some_and(|about| about.starts_with("This frees 4 MB"))
    });
    window.click("Remove");
    window.gone("Remove ggml-tiny.bin");
    window.see("Dictation is not set up");
}
