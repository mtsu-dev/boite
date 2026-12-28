//! The tools of Android are scripts here.

use super::super::{Core, Window, speed::left_alone};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use std::{fs, path::Path, time::Duration};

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
  'shell getprop sys.boot_completed') echo 1 ;;
  'exec-out screencap -p') cat "$sdk/screen.png" ;;
esac"#;

const EMULATORS: &str = r#"
if [ "$1" = -list-avds ]; then echo Pixel_8; exit; fi
if [ -e "$sdk/broken" ]; then cat "$sdk/broken" >&2; exit 1; fi
echo "$2" > "$sdk/starts" && mv "$sdk/starts" "$sdk/on/emulator-5554"
while [ -e "$sdk/on/emulator-5554" ]; do sleep 0.1; done"#;

/// The tools of Android, with a phone that is plugged in. An emulator does not start before `broken` is gone.
fn tools(home: &Path) -> Vec<(&'static str, String)> {
    use std::os::unix::fs::PermissionsExt;
    let sdk = home.join("sdk");
    let script = |path: &Path, text: &str| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#!/bin/sh\nsdk='{}'{text}\n", sdk.display())).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    script(&sdk.join("platform-tools/adb"), ADB);
    script(&sdk.join("emulator/emulator"), EMULATORS);
    fs::create_dir(sdk.join("on")).unwrap();
    fs::write(sdk.join("on/R58M12345"), "Galaxy_S23").unwrap();
    fs::write(sdk.join("broken"), "PANIC: Missing emulator engine program").unwrap();
    paint(home, [40, 120, 200]);
    vec![("ANDROID_HOME", sdk.display().to_string())]
}

/// Every screen shows this colour from now on.
fn paint(home: &Path, color: [u8; 3]) {
    let (file, part) = (home.join("sdk/screen.png"), home.join("sdk/screen.part"));
    let screen = image::RgbImage::from_pixel(108, 240, image::Rgb(color));
    screen.save_with_format(&part, image::ImageFormat::Png).unwrap();
    fs::rename(part, file).unwrap();
}

/// How many times this was asked of a device.
fn calls(core: &Core, call: &str) -> usize {
    let calls = fs::read_to_string(core.folder.join("sdk/calls")).unwrap_or_default();
    calls.lines().filter(|line| line.ends_with(call)).count()
}

fn picture(window: &Harness<App>, name: &str) -> Option<Rect> {
    let name = format!("Live view of {name}");
    window.query_by_role_and_label(Role::Image, &name).map(|picture| picture.rect())
}

impl Window<'_> {
    fn slides(&mut self, from: Pos2, to: Pos2) {
        let touch = |pos, pressed| {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            Event::PointerButton { pos, button, pressed, modifiers }
        };
        for event in [Event::PointerMoved(from), touch(from, true), Event::PointerMoved(to), touch(to, false)] {
            self.harness.event(event);
            self.harness.step();
        }
    }
}

#[test]
fn a_person_touches_a_phone_and_writes_on_it() {
    const SHOT: &str = "exec-out screencap -p";
    let Some(core) = Core::among("phones", 0, tools) else { return };
    core.conversation("The bikes", "Here");
    let mut window = core.window();
    window.phones();
    window.see("Choose one below");
    window.press("Galaxy S23");
    let shows = |window: &Harness<App>| picture(window, "Galaxy S23").is_some_and(|screen| screen.height() > 200.0);
    window.until("its screen", shows);
    let asked = |window: &mut Window, call: &str| {
        window.until(call, |_| calls(&core, call) > 0);
    };
    let screen = picture(&window.harness, "Galaxy S23").unwrap();
    // A pixel of it is several of the window.
    let on = |x: f32, y: f32| screen.min + vec2((x + 0.5) / 108.0, (y + 0.5) / 240.0) * screen.size();
    window.slides(on(12.0, 34.0), on(12.0, 34.0));
    asked(&mut window, "-s R58M12345 shell input tap 12 34");
    window.harness.event(Event::Text("two bikes".into()));
    window.harness.step();
    asked(&mut window, "shell input text 'two%sbikes'");
    // Escape is the button of the phone, and the panel stays.
    window.key(Modifiers::NONE, Key::Escape);
    asked(&mut window, "shell input keyevent 4");
    window.click("Home screen");
    asked(&mut window, "shell input keyevent 3");
    window.slides(on(50.0, 200.0), on(50.0, 40.0));
    window.until("a slide", |_| {
        let calls = fs::read_to_string(core.folder.join("sdk/calls")).unwrap();
        calls.contains("shell input swipe 50 200 50 40 ")
    });
    // What it does not take is said, and it goes on.
    window.slides(on(12.0, 34.0), on(12.0, 34.0));
    window.harness.event(Event::Text("vélo".into()));
    window.harness.step();
    window.see("Copying, and signs beyond plain letters, need the live stream");

    // It is looked at as long as it is in view, and the window sleeps while it stays the same.
    let before = calls(&core, SHOT);
    // The limits are read once more a little after a turn.
    let rests = (0..3).any(|_| left_alone(&mut window, Duration::from_secs(4)) <= 1);
    assert!(rests, "a screen that is still asks for frames");
    assert!(calls(&core, SHOT) > before + 1, "nobody looks whether it changed");
    let rests = |window: &mut Window, why: &str| {
        window.wait();
        let before = calls(&core, SHOT);
        assert!(left_alone(window, Duration::from_secs(4)) <= 1, "{why} asks for frames");
        assert_eq!(calls(&core, SHOT), before, "{why} asks for pictures");
    };
    window.click("Pause");
    rests(&mut window, "a screen that is paused");
    window.click("Resume");
    window.gone("Resume");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    window.see("This conversation has not changed any file yet");
    rests(&mut window, "a screen behind another surface");
    window.click("Device");
    window.until("its screen", shows);
    window.click("Stop watching and cover the view again");
    window.see("Nothing streams to this device until you show it.");
    rests(&mut window, "a screen under its cover");
    window.click("Show");
    window.until("its screen", shows);

    window.click("Save a screenshot");
    window.see("Saved in");
    let saved = std::env::home_dir().unwrap().join("Downloads/Galaxy S23.png");
    assert_eq!(fs::read(saved).unwrap(), fs::read(core.folder.join("sdk/screen.png")).unwrap(), "all of the screen");
    // A phone is somebody's.
    window.click("Power off");
    window.see("does not power off a connected phone");

    window.click("Open a device");
    window.press("Pixel 8");
    window.see("Pixel 8 did not start");
    window.see("PANIC: Missing emulator engine program");
    window.click("Close Pixel 8");
    window.until("the phone again", shows);
    fs::remove_file(core.folder.join("sdk/broken")).unwrap();
    window.click("Open a device");
    window.press("Pixel 8");
    window.until("the emulator", |window| picture(window, "Pixel 8").is_some());
    window.click("Power off");
    window.until("the end of it", |_| calls(&core, "emu kill") == 1);
    window.until("the phone again", shows);
    window.click("Close Galaxy S23");
    window.see("Choose one below");
}
