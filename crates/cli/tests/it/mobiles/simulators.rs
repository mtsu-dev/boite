//! The simulators of Xcode, which a script stands for.

use super::{on, open, paint, settled, shown};
use crate::core::{Core, Folder, script, sh, soon};
use api::{
    ThreadId,
    mobiles::{Close, Frame, Input, List, Open, Platform, Readiness, Running},
    threads::ThreadParams,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

const SIMULATOR: &str = "A1B2-C3D4";

/// `state` has what `simctl list` says of it. A call that finds a file `hold-` of its name waits until it is gone.
const XCRUN: &str = r#"
echo "xcrun $*" >> "$sdk/calls"
hold() { while [ -e "$sdk/hold-$1" ]; do : > "$sdk/at-$1"; sleep 0.05; done; }
state=$(cat "$sdk/state")
case "$2" in
  list) printf '{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-18-2":[{"udid":"A1B2-C3D4","name":"iPhone 16","state":"%s","isAvailable":true}]}}' "$state" ;;
  boot) hold boot; echo Booted > "$sdk/state" ;;
  bootstatus) [ "$state" = Booted ] ;;
  shutdown)
    hold shutdown
    if [ -e "$sdk/stuck" ]; then echo 'Unable to shutdown device in current state: Creating' >&2; exit 149; fi
    if [ "$state" = Shutdown ]; then echo 'Unable to shutdown device in current state: Shutdown' >&2; exit 149; fi
    echo Shutdown > "$sdk/state" ;;
  io)
    for file; do :; done
    if [ -e "$sdk/blind" ]; then echo half > "$file"; echo 'Error creating the image' >&2; exit 1; fi
    cat "$sdk/screen.png" > "$file" ;;
esac"#;

async fn begun(folder: &Folder) -> (PathBuf, Core, ThreadId) {
    let sdk = folder.path().join("sdk");
    fs::create_dir(&sdk).unwrap();
    script(&folder.path().join("bin/xcrun"), &format!("sdk='{}'{XCRUN}", sh(&sdk)));
    fs::write(sdk.join("state"), "Shutdown\n").unwrap();
    paint(&sdk.join("screen.png"), [40, 120, 200]);
    let nowhere = sdk.join("android").to_string_lossy().into_owned();
    let core = Core::start_with(folder, [("ANDROID_HOME", nowhere)]).await;
    let thread = core.thread(folder).await.id;
    (sdk, core, thread)
}

/// The folder that the last picture was written to is gone.
fn left_nothing(sdk: &Path) -> bool {
    let calls = fs::read_to_string(sdk.join("calls")).unwrap();
    let file = calls.lines().rev().find_map(|call| call.split_once("--type=png ")).unwrap().1;
    Path::new(file).is_absolute() && !Path::new(file).parent().unwrap().exists()
}

#[tokio::test]
async fn a_simulator_is_looked_at_and_not_touched() {
    let folder = Folder::new();
    let (sdk, core, thread) = begun(&folder).await;
    let listed = core.call::<List>(ThreadParams { thread_id: thread }).await;
    let [phone] = &listed.devices[..] else { panic!("{listed:?}") };
    assert_eq!(
        (phone.platform, phone.state, phone.runtime.as_deref()),
        (Platform::Ios, Running::Stopped, Some("iOS 18.2"))
    );
    let shown = open(&core, thread, SIMULATOR).await;
    assert_eq!((shown.state, shown.input), (Readiness::Ready, false));
    assert_eq!(core.ask::<Frame>(on(thread, SIMULATOR, json!({}))).await.width, 108);
    assert!(left_nothing(&sdk));
    let tap = on(thread, SIMULATOR, json!({ "input": { "kind": "tap", "x": 1, "y": 1 } }));
    assert!(core.refused::<Input>(tap).await.message.starts_with("iOS Simulators are view-only"));
    // Xcode turned it off meanwhile: it is as off as was asked for.
    fs::write(sdk.join("state"), "Shutdown\n").unwrap();
    core.ask::<Close>(json!({ "threadId": thread, "shutdown": true })).await;
    assert!(super::shown(&core, thread).await.is_empty());
    core.stop().await;
}

#[tokio::test]
async fn a_simulator_that_starts_is_not_off_because_it_says_so() {
    let folder = Folder::new();
    let (sdk, core, thread) = begun(&folder).await;
    fs::write(sdk.join("hold-boot"), "").unwrap();
    core.ask::<Open>(json!({ "threadId": thread, "deviceId": SIMULATOR })).await;
    soon("it starts", async || sdk.join("at-boot").exists()).await;
    let off = json!({ "threadId": thread, "shutdown": true });
    let refused = core.refused::<Close>(off.clone()).await;
    assert!(refused.message.contains("current state: Shutdown"), "{refused:?}");
    fs::remove_file(sdk.join("hold-boot")).unwrap();
    assert_eq!(settled(&core, thread).await.state, Readiness::Ready);

    fs::write(sdk.join("blind"), "").unwrap();
    let blind = core.refused::<Frame>(on(thread, SIMULATOR, json!({}))).await;
    assert!(blind.message.contains("Error creating the image") && left_nothing(&sdk), "{blind:?}");
    fs::write(sdk.join("stuck"), "").unwrap();
    let stuck = core.refused::<Close>(off).await;
    assert!(stuck.message.contains("current state: Creating") && shown(&core, thread).await.len() == 1, "{stuck:?}");
    core.stop().await;
}
