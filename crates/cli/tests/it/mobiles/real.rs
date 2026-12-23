//! A real emulator and a real simulator, for what a script cannot say: that Android, scrcpy and Xcode take what they
//! are told.

use super::{act, on, shown};
use crate::core::{Core, Folder, soon};
use api::{
    ThreadId,
    mobiles::{
        Clipboard, Close, Frame, Input, List, MobileId, Open, Playing, Readiness, Running, Screenshot, Sessions,
        Stream, Via,
    },
    threads::ThreadParams,
};
use base64::prelude::{BASE64_STANDARD as BASE64, Engine};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

/// How long a first start takes, on a machine that does nothing else.
const FIRST: Duration = Duration::from_secs(280);

async fn opened(core: &Core, thread: ThreadId, device: &MobileId) {
    core.ask::<Open>(on(thread, device.as_str(), json!({}))).await;
    let starts = async {
        while shown(core, thread).await[0].state == Readiness::Booting {
            sleep(Duration::from_secs(1)).await;
        }
    };
    timeout(FIRST, starts).await.expect("it starts");
    let now = shown(core, thread).await.remove(0);
    assert_eq!(now.state, Readiness::Ready, "{now:?}");
}

/// Leaves what a device showed in the folder that `BOITE_SHOWS` names.
fn keep(name: &str, bytes: &[u8]) {
    if let Some(folder) = std::env::var_os("BOITE_SHOWS") {
        fs::write(Path::new(&folder).join(name), bytes).unwrap();
    }
}

async fn powers_off(core: &Core, thread: ThreadId, device: &MobileId) {
    core.ask::<Close>(on(thread, device.as_str(), json!({ "shutdown": true }))).await;
    let is_off = async || {
        let all = core.call::<List>(ThreadParams { thread_id: thread }).await.devices;
        all.iter().any(|one| one.id == *device && one.state == Running::Stopped)
    };
    soon("it is off", is_off).await;
}

/// Has it do something, until Android itself says that this is what a person would touch now: a phone that started
/// moments ago now and then lets a touch go by.
async fn in_front(core: &Core, thread: ThreadId, what: &str, mut does: impl AsyncFnMut()) {
    let control = core.call::<Sessions>(ThreadParams { thread_id: thread }).await.control.unwrap();
    let adb = control.values().next().expect("it is ready");
    let mut said = String::new();
    for _ in 0..4 {
        does().await;
        for _ in 0..20 {
            let all =
                Command::new(&adb[0]).args(&adb[1..]).args(["shell", "dumpsys", "window"]).output().await.unwrap();
            let all = String::from_utf8_lossy(&all.stdout).into_owned();
            said = all.lines().filter(|line| line.contains("mCurrentFocus=")).collect();
            if said.contains(what) {
                return;
            }
            sleep(Duration::from_millis(500)).await;
        }
        println!("still in front: {said}");
    }
    panic!("{what} is not in front, but{said}");
}

/// `ANDROID_HOME` and `ANDROID_AVD_HOME` say where it is.
#[tokio::test]
#[ignore = "it needs an emulator, a screen for its window and a few minutes"]
async fn a_real_emulator_is_filmed_and_touched() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.set(json!({ "deviceStream": true })).await;
    let listed = core.call::<List>(ThreadParams { thread_id: thread }).await;
    let phone = listed.devices.first().unwrap_or_else(|| panic!("no emulator: {listed:?}")).id.clone();
    let asks = |more: Value| on(thread, phone.as_str(), more);
    let does = |input: Value| act(thread, phone.as_str(), input);

    opened(&core, thread, &phone).await;

    let plays = async || core.ask::<Stream>(asks(json!({}))).await.state == Playing::Live;
    soon("the film plays", plays).await;
    let live = core.ask::<Stream>(asks(json!({}))).await;
    let picture = live.picture.unwrap();
    let whole = BASE64.decode(&live.chunks[0].base64).unwrap();
    assert!(live.chunks[0].key && picture.codec.starts_with("avc1.") && whole.starts_with(&[0, 0, 0, 1]));

    // As the panel does: a film that nobody asks for ends.
    let mut film = vec![];
    let watches = async {
        let mut seq = 0;
        loop {
            let more = core.ask::<Stream>(asks(json!({ "after": { "id": picture.id, "seq": seq } }))).await;
            assert_eq!((more.state, &more.picture.unwrap().id), (Playing::Live, &picture.id));
            for chunk in more.chunks {
                seq = chunk.seq;
                film.extend(BASE64.decode(&chunk.base64).unwrap());
            }
        }
    };
    // What it is told goes through the film, and what it holds comes back.
    let sent = async |input: Value| core.ask::<Input>(does(input)).await.via;
    let (x, half) = (picture.screen.width / 2, picture.screen.height / 2);
    let down = json!({ "kind": "swipe", "from": { "x": x, "y": 2 }, "to": { "x": x, "y": half } });
    let touches = async {
        in_front(&core, thread, "auncher", async || {}).await;
        let shot = core.ask::<Screenshot>(asks(json!({}))).await;
        assert_eq!((shot.width, shot.height), (picture.screen.width, picture.screen.height));
        let frame = core.ask::<Frame>(asks(json!({ "maxWidth": 300 }))).await;
        assert!((frame.width, frame.height) == (shot.width, shot.height) && frame.base64.is_some(), "{frame:?}");
        let text = "héllo 👋";
        assert_eq!(sent(json!({ "kind": "clipboard", "text": text })).await, Via::Stream);
        assert_eq!(core.ask::<Clipboard>(asks(json!({}))).await.text, text);
        let swipes = async || assert_eq!(sent(down.clone()).await, Via::Stream);
        in_front(&core, thread, "NotificationShade", swipes).await;
        let goes_back = async || assert_eq!(sent(json!({ "kind": "key", "key": "back" })).await, Via::Stream);
        in_front(&core, thread, "auncher", goes_back).await;
        shot
    };
    let shot = tokio::select! {
        shot = touches => shot,
        () = watches => unreachable!(),
    };
    keep("film.h264", &film);
    keep("shot.png", &BASE64.decode(&shot.base64).unwrap());

    // Without a film, `adb` does it.
    core.set(json!({ "deviceStream": false })).await;
    let swipes = async || assert_eq!(sent(down.clone()).await, Via::Adb);
    in_front(&core, thread, "NotificationShade", swipes).await;
    let goes_home = async || assert_eq!(sent(json!({ "kind": "key", "key": "home" })).await, Via::Adb);
    in_front(&core, thread, "auncher", goes_home).await;

    powers_off(&core, thread, &phone).await;
    core.stop().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "it needs a simulator of Xcode and a few minutes"]
async fn a_real_simulator_is_looked_at() {
    use api::mobiles::Kind;

    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    // A Mac that never started one before is too busy to answer in time at first.
    let finds = async {
        loop {
            let mut all = core.call::<List>(ThreadParams { thread_id: thread }).await.devices.into_iter();
            if let Some(one) = all.find(|one| one.kind == Kind::Simulator && one.name.contains("iPhone")) {
                break one.id;
            }
            sleep(Duration::from_secs(1)).await;
        }
    };
    let phone = timeout(FIRST, finds).await.expect("there is a simulator");
    let asks = |more: Value| on(thread, phone.as_str(), more);
    opened(&core, thread, &phone).await;
    let looks = async {
        loop {
            if let Ok(shot) = core.attempt::<Screenshot>(asks(json!({}))).await {
                break shot;
            }
            sleep(Duration::from_secs(1)).await;
        }
    };
    let shot = timeout(FIRST, looks).await.expect("it is seen");
    let frame = core.ask::<Frame>(asks(json!({ "maxWidth": 300 }))).await;
    assert!(shot.width > 600 && (frame.width, frame.height) == (shot.width, shot.height), "{frame:?}");
    keep("simulator.png", &BASE64.decode(&shot.base64).unwrap());
    keep("simulator.jpg", &BASE64.decode(frame.base64.unwrap()).unwrap());
    core.refused::<Input>(act(thread, phone.as_str(), json!({ "kind": "tap", "x": 1, "y": 1 }))).await;
    powers_off(&core, thread, &phone).await;
    core.stop().await;
}
