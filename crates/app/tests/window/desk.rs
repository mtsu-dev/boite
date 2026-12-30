//! The window as a program of its computer. What starts a core does it in a process of its own, as a person's click does:
//! this very test, asked for [`a_start`].

#[path = "desk/bar.rs"]
mod bar;
#[path = "desk/release.rs"]
mod release;
#[cfg(target_os = "linux")]
#[path = "desk/shade.rs"]
mod shade;
#[cfg(target_os = "linux")]
#[path = "desk/tray.rs"]
mod tray;
#[cfg(target_os = "linux")]
#[path = "desk/wayland.rs"]
mod wayland;

use super::{Core, STUCK, Window, program};
use app::{
    App, Desk, Words,
    desk::{Wish, login},
};
use egui::{ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::Value;
use std::{
    env,
    ffi::OsStr,
    fs,
    fs::File,
    io::{BufRead, BufReader, Read, Write, stdin},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

impl Window<'_> {
    /// Waits for what it says once its core is there and has no project, with an agent, then without any.
    fn has_begun(&mut self) {
        let says = ["Work in a folder of mine", "Connect another computer or a phone"];
        self.until("the first page", |window| says.iter().any(|text| window.query_by_label(text).is_some()));
    }
}

/// A data folder of its own, whose core ends with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = env::temp_dir().join(format!("boite-desk-{name}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn data(&self) -> PathBuf {
        self.0.join("data")
    }

    fn record(&self) -> Option<Value> {
        serde_json::from_slice(&fs::read(self.data().join("core.json")).ok()?).ok()
    }

    /// Asks the core something that its owner may, and gives the first line of the answer.
    fn ask(&self, line: &str) -> Option<String> {
        let core = self.record()?;
        let mut stream = TcpStream::connect(format!("127.0.0.1:{}", core["port"])).ok()?;
        let token = core["token"].as_str()?;
        write!(
            stream,
            "{line} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"
        )
        .ok()?;
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).ok()?;
        Some(answer)
    }

    fn is_served(&self) -> bool {
        self.ask("GET /health").is_some_and(|answer| answer.contains("200"))
    }

    fn end_core(&self) {
        if self.ask("POST /shutdown").is_some() {
            until("the core ends", || !self.data().join("core.lock").exists());
        }
    }

    /// A window in a process of its own, which does this once it is connected.
    fn start(&self, does: &str) -> Start {
        self.start_with(does, &[])
    }

    /// A program that finds this folder for its home and its data.
    fn runs(&self, name: impl AsRef<OsStr>) -> Command {
        let mut runs = Command::new(name);
        runs.env("BOITE_CORE", program().unwrap())
            .env("BOITE_DATA_DIR", self.data())
            .env("BOITE_HOST_AGENTS", "0")
            .env("BOITE_ECHO", "1")
            .env("HOME", &self.0)
            .env("USERPROFILE", &self.0)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("DBUS_SESSION_BUS_ADDRESS");
        runs
    }

    fn start_with(&self, does: &str, env: &[(&str, &str)]) -> Start {
        let mut child = self
            .runs(env::current_exe().unwrap())
            .args(["--exact", "desk::a_start", "--ignored", "--nocapture"])
            .env("BOITE_TEST_START", does)
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (tell, said) = channel();
        let printed = child.stdout.take().unwrap();
        thread::spawn(move || {
            let lines = BufReader::new(printed).lines().map_while(Result::ok);
            lines
                .filter_map(|line| Some(line.split_once("start: ")?.1.to_string()))
                .try_for_each(|said| tell.send(said))
        });
        Start { stdin: child.stdin.take(), child, said }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.end_core();
        // Windows keeps the folder of a program that ended a moment ago.
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Start {
    child: Child,
    stdin: Option<ChildStdin>,
    said: Receiver<String>,
}

impl Start {
    fn next(&self) -> String {
        self.said.recv_timeout(STUCK).expect("the other process says nothing")
    }

    /// Lets it go on from where it waits.
    #[cfg(unix)]
    fn go(&self) {
        writeln!(self.stdin.as_ref().unwrap()).unwrap();
    }
}

impl Drop for Start {
    fn drop(&mut self) {
        // It ends once nobody can write to it any more.
        self.stdin.take();
        self.child.wait().unwrap();
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < STUCK, "never: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// A window on what its computer gives it.
pub fn window(desk: Desk, language: &'static str) -> Window<'static> {
    let harness = Harness::builder()
        .with_size([1280.0, 800.0])
        .with_step_dt(0.1)
        .build_eframe(|cc| App::on(&cc.egui_ctx, desk, Words::of(language)).unwrap());
    let (wake, woken) = channel();
    wake.send(Duration::ZERO).unwrap();
    harness.ctx.set_request_repaint_callback(move |wish| wake.send(wish.delay).unwrap_or_default());
    Window { harness, woken }
}

#[test]
#[ignore = "the other tests start it"]
fn a_start() {
    let Ok(does) = env::var("BOITE_TEST_START") else { return };
    let say = |what: &str| println!("start: {what}");
    let Some(mut desk) = Desk::open(PathBuf::from(env::var_os("BOITE_DATA_DIR").unwrap()), false) else {
        return say("another");
    };
    desk.replaces = matches!(&*does, "replace" | "joins");
    // It leaves the computer as it is.
    desk.tray = does == "tray";
    let mut window = window(desk, "en");
    match &*does {
        "fail" => {
            window.see("The core on this computer did not start");
            say(&said(&window, "did not start"));
        }
        "early" => {
            // Its core is only starting: what the page asks waits for it.
            window.page("Usage");
            window.see("Tokens, last 30 days");
            return say("answered");
        }
        "joins" => {
            window.see("At work");
            return say("joined");
        }
        "broken" => {
            window.see("Boite closed by itself last time");
            say(&said(&window, "closed by itself"));
        }
        _ => {}
    }
    window.has_begun();
    say("window");
    match &*does {
        "panic" => panic!("on purpose"),
        "login" => {
            let is = |on| assert_eq!(login::is_on(), on);
            is(false);
            login::set(true).unwrap();
            is(true);
            #[cfg(target_os = "linux")]
            {
                let units = PathBuf::from(env::var_os("HOME").unwrap()).join(".config/systemd/user");
                let folder = units.join("app-com.boite.two@autostart.service.d");
                let unit = folder.join("00-boite.conf");
                let has = |it| {
                    let policy = fs::read_to_string(&unit).is_ok_and(|text| text.contains("OOMPolicy=continue"));
                    assert_eq!(policy, it);
                };
                has(true);
                // One that was told to start by an earlier Boite has it too.
                fs::remove_dir_all(&folder).unwrap();
                login::keep();
                has(true);
                // Not again where a person took it out, and what they wrote there is theirs.
                fs::remove_file(&unit).unwrap();
                login::keep();
                has(false);
                fs::write(&unit, "[Service]\n").unwrap();
                login::set(false).unwrap();
                assert!(unit.exists());
                fs::remove_file(&unit).unwrap();
                login::set(true).unwrap();
                has(true);
                login::set(false).unwrap();
                login::keep();
                assert!(!folder.exists());
                // Where it cannot be written, the switch does what it says all the same.
                fs::remove_dir(&units).unwrap();
                fs::write(&units, "").unwrap();
                login::set(true).unwrap();
                is(true);
            }
            login::set(false).unwrap();
            is(false);
            login::set(false).unwrap();
            say("signed");
        }
        "tray" => tray_of(&mut window),
        #[cfg(unix)]
        "silent" => {
            stdin().read_line(&mut String::new()).unwrap();
            // It is asked for something, which it does not answer.
            window.page("Usage");
            window.see("Boite on this computer stopped responding.");
            say("silent");
            window.click("Force restart");
            window.see("Agents and terminals keep working meanwhile.");
            // The notice has one too, above.
            window.hit("the one of the question", |window| {
                let all = window
                    .query_all_by_role_and_label(egui::accesskit::Role::Button, "Force restart")
                    .map(|button| button.rect());
                all.max_by(|one, other| one.top().total_cmp(&other.top())).filter(|last| last.top() > 200.0)
            });
            window.gone("Boite on this computer stopped responding.");
            say("restarted");
        }
        _ => {}
    }
    stdin().read_to_end(&mut Vec::new()).unwrap();
}

/// Closes until the window hides, waits to be shown again, then closes once more when it is told to.
fn tray_of(window: &mut Window) {
    let say = |what: &str| println!("start: {what}");
    let close = |window: &mut Window| {
        let viewports = &mut window.harness.input_mut().viewports;
        viewports.entry(ViewportId::ROOT).or_default().events.push(ViewportEvent::Close);
        window.harness.step();
        window.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().events.clear();
    };
    let asked = |harness: &Harness<App>, command| {
        harness.output().viewport_output[&ViewportId::ROOT].commands.contains(&command)
    };
    // The icon comes a moment after the window.
    window.until("the icon", |_| true);
    let start = Instant::now();
    loop {
        window.wait();
        close(window);
        if asked(&window.harness, ViewportCommand::Visible(false)) {
            break;
        }
        assert!(start.elapsed() < STUCK, "it never hides");
    }
    assert!(asked(&window.harness, ViewportCommand::CancelClose));
    say("hides");
    window.until("the click on the icon", |window| asked(window, ViewportCommand::Visible(true)));
    say("shows");
    stdin().read_line(&mut String::new()).unwrap();
    close(window);
    assert!(!asked(&window.harness, ViewportCommand::CancelClose), "nothing would bring it back");
    say("leaves");
}

fn said(window: &Window, part: &str) -> String {
    let node = window.harness.query_all_by_label_contains(part).next().unwrap();
    let node = egui_kittest::kittest::NodeT::accesskit_node(&node);
    node.value().or_else(|| node.label()).unwrap()
}

/// Under Wayland nothing is drawn of one that waits, so that its first frame is the one it was asked for.
#[test]
fn one_that_starts_by_itself_hides_with_its_first_frame_unless_it_was_asked_for_by_then() {
    for asked in [false, true] {
        let folder = Folder::new(if asked { "asked" } else { "alone" });
        let (desk, hid) = (Desk { alone: true, ..Desk::plain(folder.data()) }, Arc::new(AtomicBool::new(false)));
        let hides = hid.clone();
        let harness = Harness::<App>::builder().build_eframe(|cc| {
            let hides = move |ui: &mut egui::Ui| {
                let does = ui.ctx().viewport(|window| window.commands.contains(&ViewportCommand::Visible(false)));
                hides.fetch_or(does, Relaxed);
            };
            cc.egui_ctx.on_end_pass("hides", Arc::new(hides));
            let app = App::on(&cc.egui_ctx, desk, Words::of("en")).unwrap();
            if asked {
                app.wished(Wish::Show);
            }
            app
        });
        assert_eq!(hid.load(Relaxed), !asked, "asked for: {asked}");
        drop(harness);
    }
}

#[test]
fn two_starts_at_once_make_one_window_and_one_core() {
    if program().is_none() {
        return;
    }
    for round in 0..20 {
        let folder = Folder::new(&format!("two-{round}"));
        let starts = [folder.start("stay"), folder.start("stay")];
        let mut said = starts.each_ref().map(Start::next);
        said.sort();
        assert_eq!(said, ["another", "window"], "round {round}");
        let printed = fs::read_to_string(folder.data().join("core-output.log")).unwrap();
        assert_eq!(printed.matches("boite-core ready").count(), 1, "round {round}: {printed}");
        // It goes on when its window closes, and the next window finds it.
        let pid = folder.record().unwrap()["pid"].clone();
        drop(starts);
        assert!(folder.is_served(), "round {round}");
        if round == 0 {
            assert_eq!(folder.start("stay").next(), "window");
            assert_eq!(folder.record().unwrap()["pid"], pid);
        }
    }
}

#[test]
fn a_core_that_cannot_start_says_why_and_is_tried_again() {
    if program().is_none() {
        return;
    }
    let folder = Folder::new("fails");
    // No core opens a journal that is a folder.
    let journal = folder.data().join("boite.db");
    fs::create_dir_all(&journal).unwrap();
    let start = folder.start("fail");
    let said = start.next();
    assert!(
        said.starts_with("The core on this computer did not start: ") && said.ends_with("Boite tries again by itself."),
        "{said}"
    );
    fs::remove_dir(journal).unwrap();
    assert_eq!(start.next(), "window");
}

#[test]
fn a_core_that_died_is_not_asked_anything() {
    if program().is_none() {
        return;
    }
    let folder = Folder::new("died");
    fs::create_dir(folder.data()).unwrap();
    // The computer went off: what it left stays, and its port is that of something else.
    let other = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    other.set_nonblocking(true).unwrap();
    let port = other.local_addr().unwrap().port();
    File::create(folder.data().join("core.lock")).unwrap();
    fs::write(folder.data().join("core.json"), format!(r#"{{"pid":1,"port":{port},"token":"old"}}"#)).unwrap();
    assert_eq!(folder.start("stay").next(), "window");
    assert!(other.accept().is_err(), "it was asked whether it is a core");
}

#[test]
fn what_is_asked_before_the_core_is_there_is_answered() {
    if program().is_none() {
        return;
    }
    let folder = Folder::new("early");
    assert_eq!(folder.start("early").next(), "answered");
}

#[test]
fn a_core_that_takes_its_time_says_at_what() {
    let folder = Folder::new("slow");
    fs::create_dir(folder.data()).unwrap();
    let lock = File::create(folder.data().join("core.lock")).unwrap();
    lock.lock().unwrap();
    let mut window = window(Desk::plain(folder.data()), "fr");
    window.see("Recherche de Boite");
    let at = folder.data().join("core.starting.json");
    fs::write(&at, r#"{"pid":1,"phase":"importing","startedAt":1,"bytes":1}"#).unwrap();
    window.see("Reprise de vos conversations par la nouvelle version.");
    fs::write(&at, r#"{"pid":1,"phase":"compacting","startedAt":1,"bytes":1}"#).unwrap();
    window.see("Libération d'espace disque dans l'historique.");
    drop(lock);
    window.see("Réinstallez Boite.");
}

#[test]
fn a_panic_leaves_a_file_that_the_next_window_tells_of() {
    if program().is_none() {
        return;
    }
    let folder = Folder::new("panic");
    assert_eq!(folder.start("panic").next(), "window");
    let log = folder.data().join("shell-error.log");
    let written = fs::read_to_string(&log).unwrap();
    assert!(written.contains("on purpose") && written.contains("desk.rs"), "{written}");
    let next = folder.start("broken");
    assert!(next.next().contains(&*log.display().to_string()));
    drop(next);
    assert_eq!(folder.start("stay").next(), "window", "once is enough");
}

#[test]
fn the_system_starts_it_when_the_person_signs_in_if_they_want() {
    // On Windows the registry is that of the account, so only a machine of a try is changed.
    if program().is_none() || cfg!(windows) && env::var_os("CI").is_none() {
        return;
    }
    let start = Folder::new("login");
    let start = start.start("login");
    assert_eq!([start.next(), start.next()], ["window", "signed"]);
}

#[cfg(unix)]
#[test]
fn a_core_that_says_nothing_gives_its_place_when_a_person_wants_it() {
    if program().is_none() {
        return;
    }
    let folder = Folder::new("silent");
    let start = folder.start("silent");
    assert_eq!(start.next(), "window");
    let pid = folder.record().unwrap()["pid"].clone();
    // It is there, and does nothing.
    assert!(Command::new("kill").args(["-STOP", &pid.to_string()]).status().unwrap().success());
    start.go();
    assert_eq!(start.next(), "silent");
    assert_eq!(start.next(), "restarted");
    until("another core", || folder.record().is_some_and(|core| core["pid"] != pid) && folder.is_served());
}
