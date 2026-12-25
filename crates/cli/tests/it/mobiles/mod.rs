//! Emulators and phones that an agent opens and a person watches. Their tools are scripts here, and the test plays what
//! runs on the device.

mod films;
mod real;
#[cfg(target_os = "macos")]
mod simulators;

use crate::{
    core::{Core, Folder, holds, script, sh, soon},
    devices::paired,
};
use api::{
    ThreadId, code,
    mobiles::{Changed, Close, Frame, Framed, Input, List, Open, Readiness, Screenshot, Sessions, Shown},
    threads::{Archive, ArchiveParams, ThreadParams},
};
use image::{Rgb, RgbImage};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const EMULATOR: &str = "Pixel_8";
const PHONE: &str = "R58M12345";

/// `on` has a file for each device that runs, with the name of an emulator or the model of a phone in it.
const ADB: &str = r#"
echo "adb $*" >> "$sdk/calls"
serial=
if [ "$1" = -s ]; then serial=$2; shift 2; [ -e "$sdk/on/$serial" ] || { echo "adb: device '$serial' not found" >&2; exit 1; }; fi
case "$*" in
  devices*)
    echo 'List of devices attached'
    for one in "$sdk"/on/*; do [ -e "$one" ] && printf '%s\tdevice product:x model:%s\n' "${one##*/}" "$(cat "$one")"; done
    echo ;;
  'emu avd name') printf '%s\r\nOK\r\n' "$(cat "$sdk/on/$serial")" ;;
  'emu kill') rm "$sdk/on/$serial" ;;
  'shell getprop sys.boot_completed') [ -e "$sdk/slow" ] || echo 1 ;;
  'exec-out screencap -p') cat "$sdk/screen.png" ;;
  'shell wm size') echo 'Physical size: 1080x2400' ;;
  'shell CLASSPATH='*)
    if [ -e "$sdk/broken" ]; then cat "$sdk/broken" >&2; exit 1; fi
    while [ -e "$sdk/on/$serial" ]; do sleep 0.1; done
    echo '[server] ERROR: device offline' >&2
    exit 1 ;;
esac"#;

/// It runs until `adb emu kill` takes it off the list, as the window of a real one, and saves itself then.
const EMULATORS: &str = r#"
echo "emulator $*" >> "$sdk/calls"
if [ "$1" = -list-avds ]; then echo 'INFO    | Storing crashdata in: /tmp/emu-crash.db'; cat "$sdk/emulators"; exit; fi
if [ -e "$sdk/broken" ]; then cat "$sdk/broken" >&2; exit 1; fi
echo "$2" > "$sdk/starts" && mv "$sdk/starts" "$sdk/on/emulator-5554"
while [ -e "$sdk/on/emulator-5554" ]; do sleep 0.1; done
sleep 0.5; echo 'emulator saved' >> "$sdk/calls""#;

/// The tools of Android, as Android Studio lays them out.
struct Sdk(PathBuf);

impl Sdk {
    fn new(folder: &Folder) -> Self {
        let sdk = folder.path().join("sdk");
        fs::create_dir_all(sdk.join("on")).unwrap();
        let with = |text: &str| format!("sdk='{}'{text}", sh(&sdk));
        script(&sdk.join("platform-tools/adb"), &with(ADB));
        script(&sdk.join("emulator/emulator"), &with(EMULATORS));
        // A Mac has simulators of its own.
        script(&folder.path().join("bin/xcrun"), "echo '{\"devices\":{}}'");
        let sdk = Self(sdk);
        sdk.write("emulators", &format!("{EMULATOR}\n"));
        sdk.paint([40, 120, 200]);
        sdk
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn remove(&self, name: &str) {
        fs::remove_file(self.0.join(name)).unwrap();
    }

    fn plug_in(&self) {
        self.write(&format!("on/{PHONE}"), "Galaxy_S23");
    }

    /// Every screen shows this color from now on.
    fn paint(&self, color: [u8; 3]) {
        paint(&self.0.join("screen.png"), color);
    }

    fn env(&self) -> [(&'static str, String); 1] {
        [("ANDROID_HOME", self.0.to_string_lossy().into())]
    }

    fn calls(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.0.join("calls")).unwrap_or_default();
        calls.lines().map(String::from).collect()
    }

    fn was_called(&self, call: &str) -> bool {
        self.calls().iter().any(|one| one == call)
    }

    fn starts(&self) -> usize {
        self.calls().iter().filter(|call| *call == "emulator -avd Pixel_8 -no-boot-anim").count()
    }
}

/// A small phone of one color.
fn paint(file: &Path, color: [u8; 3]) {
    let part = file.with_extension("part");
    RgbImage::from_pixel(108, 240, Rgb(color)).save_with_format(&part, image::ImageFormat::Png).unwrap();
    fs::rename(part, file).unwrap();
}

async fn shown(core: &Core, thread_id: ThreadId) -> Vec<Shown> {
    core.call::<Sessions>(ThreadParams { thread_id }).await.sessions
}

/// Opens a device, and waits for it to answer.
async fn open(core: &Core, thread_id: ThreadId, device_id: &str) -> Shown {
    core.ask::<Open>(json!({ "threadId": thread_id, "deviceId": device_id })).await;
    settled(core, thread_id).await
}

async fn settled(core: &Core, thread_id: ThreadId) -> Shown {
    let is_so = async || shown(core, thread_id).await.iter().all(|shown| shown.state != Readiness::Booting);
    soon("the device starts", is_so).await;
    shown(core, thread_id).await.remove(0)
}

fn on(thread: ThreadId, device: &str, more: Value) -> Value {
    let mut params = json!({ "threadId": thread, "deviceId": device });
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    params
}

fn act(thread: ThreadId, device: &str, input: Value) -> Value {
    on(thread, device, json!({ "input": input }))
}

/// What a command of the agent printed.
async fn ran(core: &mut Core, thread: ThreadId, command: &str) -> String {
    core.turn(thread, &format!("/run boite device {command}")).await;
    core.last_words(thread).await
}

#[tokio::test]
async fn what_is_missing_is_said_and_nothing_opens_without_it() {
    let folder = Folder::new();
    let nowhere = folder.path().join("nowhere").to_string_lossy().into_owned();
    let mut core = Core::start_with(&folder, [("ANDROID_HOME", nowhere.clone())]).await;
    let thread = core.thread(&folder).await.id;
    let why = "Android SDK was not found. Install it with Android Studio or set ANDROID_HOME to your SDK directory.";

    let said = ran(&mut core, thread, "list").await;
    holds(&said, &["host local (", &format!("  android: unavailable - {why} {nowhere} does not exist.")]);
    #[cfg(not(target_os = "macos"))]
    holds(&said, &["  ios: unavailable - iOS Simulators need macOS with Xcode.", "devices: none.", "open here: none"]);
    let refused = core.refused::<Open>(json!({ "threadId": thread, "platform": "android" })).await;
    assert!(refused.code == code::REFUSED && refused.message.contains(why), "{refused:?}");
    let elsewhere = core.refused::<Open>(json!({ "threadId": thread, "hostId": "mac-mini" })).await;
    assert!(elsewhere.message.starts_with("unknown device host mac-mini"), "{elsewhere:?}");
    // The help of a command says how to ask for the live stream, which this build has.
    holds(&ran(&mut core, thread, "help").await, &["view-only", "boite settings request deviceStream true"]);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_starts_an_emulator_and_a_person_watches_it() {
    let folder = Folder::new();
    let sdk = Sdk::new(&folder);
    let mut core = Core::start_with(&folder, sdk.env()).await;
    let thread = core.thread(&folder).await.id;
    holds(
        &ran(&mut core, thread, "list").await,
        &["  android: available", "Pixel_8 android emulator stopped (Pixel 8)"],
    );
    holds(&ran(&mut core, thread, "open Pixel_9").await, &["no device Pixel_9 on this machine"]);

    let turn = core.prompt(thread, "/run boite device open").await;
    let starts = core.hear::<Changed>(|now| now.sessions.iter().any(|one| one.state == Readiness::Booting)).await;
    assert!(starts.thread_id == thread && starts.sessions[0].name == "Pixel 8" && starts.sessions[0].input);
    core.hear::<Changed>(|now| now.sessions.iter().any(|one| one.state == Readiness::Ready)).await;
    core.finished(turn.id).await;
    let opened = core.last_words(thread).await;
    holds(
        &opened,
        &["Pixel_8 android ready (Pixel 8)", "shown: in the Device panel", " -s emulator-5554 install <app.apk>"],
    );
    assert!(sdk.was_called("emulator -avd Pixel_8 -no-boot-anim"));

    let framed = core.ask::<Frame>(on(thread, EMULATOR, json!({ "maxWidth": 160, "quality": 50 }))).await;
    assert_eq!((framed.width, framed.height, framed.unchanged), (108, 240, None));
    assert!(framed.base64.unwrap().starts_with("/9j/"), "it is a JPEG");
    let shot = ran(&mut core, thread, "screenshot --output screen.png").await;
    let file = host::real(folder.path()).unwrap().join("project").join("screen.png");
    holds(&shot, &[&format!("path: {}", file.display()), "size: 108x240 pixels"]);
    assert_eq!(fs::read(&file).unwrap(), fs::read(sdk.0.join("screen.png")).unwrap(), "it is the whole picture");
    fs::write(&file, "mine").unwrap();
    ran(&mut core, thread, "screenshot --output screen.png").await;
    assert_eq!(fs::read(&file).unwrap(), b"mine", "a file of somebody stays");

    holds(&ran(&mut core, thread, "tap 12 34").await, &["ok: tap on Pixel_8\n"]);
    ran(&mut core, thread, "swipe 50 200 50 40 Pixel_8").await;
    ran(&mut core, thread, "key left").await;
    ran(&mut core, thread, "type ok").await;
    core.ask::<Input>(act(thread, EMULATOR, json!({ "kind": "text", "text": "it's me" }))).await;
    holds(&ran(&mut core, thread, "key menu").await, &["device key must be one of back, home, recents, enter,"]);
    for call in ["tap 12 34", "swipe 50 200 50 40 300", "keyevent 21", "text 'ok'", r"text 'it'\''s%sme'"] {
        let call = format!("adb -s emulator-5554 shell input {call}");
        assert!(sdk.was_called(&call), "{call} is not in {:#?}", sdk.calls());
    }
    let beyond = core.refused::<Input>(act(thread, EMULATOR, json!({ "kind": "text", "text": "é" }))).await;
    assert!(beyond.message.starts_with("text beyond printable ASCII needs the device's live stream"), "{beyond:?}");
    let far = core.refused::<Input>(act(thread, EMULATOR, json!({ "kind": "tap", "x": 20_000, "y": 1 }))).await;
    assert_eq!(far.message, "tap needs x and y in screen pixels, integers from 0 to 16384");

    // Out of the panel it runs on, and comes back without a start.
    holds(&ran(&mut core, thread, "close").await, &["closed: Pixel_8\n"]);
    assert!(shown(&core, thread).await.is_empty());
    let hidden = core.refused::<Frame>(on(thread, EMULATOR, json!({}))).await;
    assert_eq!(hidden.message, "Pixel_8 is not open in this conversation; open it first");
    assert_eq!(open(&core, thread, EMULATOR).await.state, Readiness::Ready);
    assert_eq!(sdk.starts(), 1);
    holds(&ran(&mut core, thread, "close --shutdown").await, &["closed: Pixel_8 (powered off)"]);
    assert!(sdk.was_called("adb -s emulator-5554 emu kill"));
    holds(&ran(&mut core, thread, "list").await, &["Pixel_8 android emulator stopped", "open here: none"]);
    soon("it has the time to save itself", async || sdk.was_called("emulator saved")).await;
    core.stop().await;
}

#[tokio::test]
async fn a_screen_that_did_not_change_is_sent_once() {
    let folder = Folder::new();
    let sdk = Sdk::new(&folder);
    sdk.plug_in();
    let core = Core::start_with(&folder, sdk.env()).await;
    let thread = core.thread(&folder).await.id;
    open(&core, thread, PHONE).await;
    let frame = async |previous: &str, quality: u8| -> Framed {
        core.ask::<Frame>(on(thread, PHONE, json!({ "quality": quality, "previous": previous }))).await
    };
    let first = frame("another", 60).await;
    let same = frame(&first.id, 60).await;
    assert_eq!((same.id == first.id, same.unchanged, same.base64), (true, Some(true), None));
    assert!(frame(&first.id, 90).await.base64.is_some(), "a better one is another");
    sdk.paint([200, 40, 40]);
    core.ask::<Input>(act(thread, PHONE, json!({ "kind": "tap", "x": 1, "y": 1 }))).await;
    let other = frame(&first.id, 60).await;
    assert!(other.id != first.id && other.base64.is_some() && other.base64 != first.base64);
    // A phone is somebody's: Boite does not turn it off.
    let off = core.refused::<Close>(on(thread, PHONE, json!({ "shutdown": true }))).await;
    assert!(off.message.starts_with("a connected phone is not powered off"), "{off:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_device_that_is_powered_off_while_it_starts_can_start_again() {
    let folder = Folder::new();
    let sdk = Sdk::new(&folder);
    sdk.write("slow", "");
    let core = Core::start_with(&folder, sdk.env()).await;
    let thread = core.thread(&folder).await.id;
    core.ask::<Open>(json!({ "threadId": thread })).await;
    let asks = "adb -s emulator-5554 shell getprop sys.boot_completed";
    soon("it is asked whether it runs", async || sdk.was_called(asks)).await;
    let early = core.refused::<Screenshot>(json!({ "threadId": thread })).await;
    assert_eq!(early.message, "Pixel 8 is still starting");
    core.ask::<Close>(json!({ "threadId": thread, "shutdown": true })).await;
    assert!(sdk.was_called("adb -s emulator-5554 emu kill") && shown(&core, thread).await.is_empty());
    sdk.remove("slow");
    assert_eq!(open(&core, thread, EMULATOR).await.state, Readiness::Ready);
    assert_eq!(sdk.starts(), 2);
    core.stop().await;
}

#[tokio::test]
async fn an_emulator_that_does_not_start_says_why() {
    let folder = Folder::new();
    let sdk = Sdk::new(&folder);
    let why = "PANIC: Missing emulator engine program for 'x86' CPU.";
    sdk.write("broken", why);
    let mut core = Core::start_with(&folder, sdk.env()).await;
    let thread = core.thread(&folder).await.id;
    holds(&ran(&mut core, thread, "open").await, &["Pixel 8 failed to start: the emulator exited with code 1: ", why]);
    let frame = core.refused::<Frame>(on(thread, EMULATOR, json!({}))).await;
    assert!(frame.message.contains(why), "{frame:?}");
    // Once it is repaired, it is asked for again.
    sdk.remove("broken");
    assert_eq!(open(&core, thread, EMULATOR).await.state, Readiness::Ready);
    core.stop().await;
}

#[tokio::test]
async fn a_paired_device_follows_a_conversation_to_see_its_phones() {
    let folder = Folder::new();
    let sdk = Sdk::new(&folder);
    sdk.plug_in();
    let mut core = Core::start_with(&folder, sdk.env()).await;
    let thread_id = core.thread(&folder).await.id;
    let guest = paired(&core).await;
    let of = ThreadParams { thread_id };
    let stranger = guest.call::<List>(&of).await.unwrap_err();
    assert_eq!(stranger.message, "subscribe to the conversation before using its Device panel");
    let follow = serde_json::from_value(json!({ "threadId": thread_id })).unwrap();
    guest.call::<api::threads::Subscribe>(&follow).await.unwrap();
    let asked = serde_json::from_value(json!({ "threadId": thread_id, "deviceId": PHONE })).unwrap();
    guest.call::<Open>(&asked).await.unwrap();
    settled(&core, thread_id).await;
    let shows = guest.call::<Sessions>(&of).await.unwrap();
    assert!(shows.sessions[0].name == "Galaxy S23" && shows.control.is_none(), "it hears nothing of the paths here");
    assert!(core.call::<Sessions>(of).await.control.is_some());
    let frame = serde_json::from_value(on(thread_id, PHONE, json!({}))).unwrap();
    assert_eq!(guest.call::<Frame>(&frame).await.unwrap().width, 108);

    core.call::<Archive>(ArchiveParams { thread_id, archived: Some(true), only_if_idle: false }).await;
    core.hear::<Changed>(|now| now.thread_id == thread_id && now.sessions.is_empty()).await;
    let away = guest.call::<Frame>(&frame).await.unwrap_err();
    assert_eq!(away.message, "the Device panel needs an active conversation");
    core.stop().await;
}
