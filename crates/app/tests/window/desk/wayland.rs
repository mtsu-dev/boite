//! The program itself under Wayland, which has no request that hides a window: what a compositor with no screen sees of it.

use super::{
    Folder, STUCK, program,
    tray::{Bus, Host},
    until,
};
use serde_json::Value;
use std::{
    fs::{self, File, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::channel,
    thread,
    time::{Duration, Instant},
};

/// A program that ends with the test.
struct Ends(Child);

impl Drop for Ends {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}

struct Sway {
    /// What its sockets are in.
    place: PathBuf,
    _runs: Ends,
    /// Writes down what becomes of its windows.
    _tells: Ends,
}

impl Sway {
    fn open(folder: &Folder) -> Option<Self> {
        let (place, config) = (folder.0.join("run"), folder.0.join("sway"));
        fs::create_dir(&place).unwrap();
        fs::set_permissions(&place, Permissions::from_mode(0o700)).unwrap();
        // A window that floats has the size that it draws.
        let floats = "for_window [app_id=\".*\"] floating enable";
        fs::write(&config, format!("output HEADLESS-1 resolution 1600x1000\ndefault_border none\n{floats}\n")).unwrap();
        let mut runs = Command::new("sway");
        runs.arg("-c").arg(config).env("XDG_RUNTIME_DIR", &place).env("SWAYSOCK", place.join("sway.sock"));
        runs.envs([("WLR_BACKENDS", "headless"), ("WLR_RENDERER", "pixman"), ("WLR_LIBINPUT_NO_DEVICES", "1")]);
        runs.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").stdout(Stdio::null()).stderr(Stdio::null());
        let Ok(sway) = runs.spawn() else {
            eprintln!("skipped: sway is not installed here");
            return None;
        };
        let runs = Ends(sway);
        until("the compositor is there", || ask(&place, &["-t", "get_version"]).is_some());
        // It answers with a first "tick" once it listens.
        let mut tells = message(&place, &["-t", "subscribe", "-m", r#"["window","tick"]"#]);
        let tells = Ends(tells.stdout(File::create(place.join("told")).unwrap()).spawn().unwrap());
        let sway = Self { place, _runs: runs, _tells: tells };
        until("it listens", || !sway.told().is_empty());
        Some(sway)
    }

    fn says(&self, words: &[&str]) -> Option<Value> {
        ask(&self.place, words)
    }

    fn told(&self) -> Vec<Value> {
        let told = fs::read(self.place.join("told")).unwrap();
        // The last may be half written.
        serde_json::Deserializer::from_slice(&told).into_iter().map_while(Result::ok).collect()
    }

    /// How many windows it ever showed, be it for one frame.
    fn shown(&self) -> usize {
        self.told().iter().filter(|told| told["change"] == "new").count()
    }

    /// The first window that it shows: what it is, its title and its size.
    fn window(&self) -> Option<([String; 2], [i64; 2])> {
        fn find(node: &Value) -> Option<([String; 2], [i64; 2])> {
            if node["app_id"].is_string() {
                let names = ["app_id", "name"].map(|name| node[name].as_str().unwrap_or_default().into());
                return Some((names, ["width", "height"].map(|side| node["rect"][side].as_i64().unwrap())));
            }
            let inner = ["nodes", "floating_nodes"].iter().filter_map(|name| node[name].as_array());
            inner.flatten().find_map(find)
        }
        find(&self.says(&["-t", "get_tree"]).expect("the compositor answers"))
    }
}

fn message(place: &Path, words: &[&str]) -> Command {
    let mut message = Command::new("swaymsg");
    message.arg("-s").arg(place.join("sway.sock")).arg("-r").args(words);
    message
}

fn ask(place: &Path, words: &[&str]) -> Option<Value> {
    serde_json::from_slice(&message(place, words).output().ok()?.stdout).ok()
}

#[test]
fn it_hides_and_shows_under_wayland() {
    let folder = Folder::new("wayland");
    let Some((sway, bus)) = program().and_then(|_| Sway::open(&folder)).zip(Bus::open()) else { return };
    let (tell, registered) = channel();
    let _host = Host(tell).on(&bus);
    fs::create_dir(folder.data()).unwrap();
    fs::write(folder.data().join("window.json"), r#"{"stays":true}"#).unwrap();
    let socket = fs::read_dir(&sway.place).unwrap().find_map(|file| {
        let name = file.unwrap().file_name().into_string().unwrap();
        (name.starts_with("wayland-") && !name.ends_with(".lock")).then_some(name)
    });
    let runs = |said: &[&str]| {
        let mut runs = folder.runs(env!("CARGO_BIN_EXE_boite-app"));
        runs.args(said).env("DBUS_SESSION_BUS_ADDRESS", &bus.1).env("XDG_RUNTIME_DIR", &sway.place);
        runs.env("WAYLAND_DISPLAY", socket.as_ref().unwrap()).env_remove("DISPLAY").env_remove("WAYLAND_SOCKET");
        Ends(runs.spawn().unwrap())
    };
    let mut app = runs(&["--autostart"]);
    // Nobody sees it come and go either.
    let (start, mut icon) = (Instant::now(), None);
    while icon.is_none_or(|since: Instant| since.elapsed() < Duration::from_secs(1)) {
        assert_eq!(sway.shown(), 0, "nobody asked for it");
        icon = icon.or_else(|| registered.try_recv().ok().map(|_| Instant::now()));
        assert!(start.elapsed() < STUCK, "no icon came");
        thread::sleep(Duration::from_millis(20));
    }
    let mut before = None;
    for turn in 0..3 {
        // A second start has the one that is there show itself, and ends.
        let mut second = runs(&[]);
        let start = Instant::now();
        while second.0.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < STUCK, "a second start goes on");
            thread::sleep(Duration::from_millis(10));
        }
        until("it shows", || sway.window().is_some());
        if turn == 1 {
            // Its first pictures are there by then.
            thread::sleep(Duration::from_millis(500));
        }
        if let Some(before) = &before {
            until("it is as it was", || sway.window().as_ref() == Some(before));
        } else {
            sway.says(&["[app_id=\".*\"] resize set 1100 700"]).unwrap();
            until("it has its size", || sway.window().is_some_and(|(_, size)| size == [1100, 700]));
            before = sway.window();
            assert!(before.iter().flat_map(|(names, _)| names).all(|name| !name.is_empty()), "{before:?}");
        }
        until("it is told", || sway.shown() > turn);
        assert!(app.0.try_wait().unwrap().is_none(), "it ended when it showed, {turn}");
        sway.says(&["[app_id=\".*\"] kill"]).unwrap();
        until("it hides", || sway.window().is_none());
    }
    // Nor did the compositor find fault with it.
    thread::sleep(Duration::from_millis(200));
    assert!(app.0.try_wait().unwrap().is_none(), "it ended when it hid");
    assert_eq!(sway.shown(), 3, "it came once each time");
}
