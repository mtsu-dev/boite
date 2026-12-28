//! The next Boite, from a server of this test and signed with keys it makes. What takes the place of the program is a
//! file beside it.

use super::{Core, Window, program};
use api::{
    Empty,
    asides::{AskAside, AskAsideParams},
    threads::ThreadStatus,
    update::{AppPhase, AppStatus, Everything, EverythingParams, GetApp},
};
use app::{
    App, Desk,
    desk::update::{Package, Source},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use blake2::{Blake2b512, Digest};
use client::Client;
use egui::{MissingGlyphPolicy, ViewportCommand, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

const LOOK: &str = "Check for updates";
const BRING: &str = "Update the app";
const PACKAGE: &str = "boite.AppImage";

/// What signs a release, with the name it goes by.
struct Signer(Ed25519KeyPair, [u8; 8]);

impl Signer {
    fn new(seed: u8) -> Self {
        Self(Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap(), [seed; 8])
    }

    fn key(&self) -> String {
        let bytes = [b"Ed", &self.1[..], self.0.public_key().as_ref()].concat();
        BASE64_STANDARD.encode(format!("untrusted comment: a key\n{}\n", BASE64_STANDARD.encode(bytes)))
    }

    fn sign(&self, bytes: &[u8], version: &str) -> String {
        let signed = self.0.sign(&Blake2b512::digest(bytes));
        let comment = format!("timestamp:1\tfile:{PACKAGE}\tversion:{version}");
        let seal = BASE64_STANDARD.encode(self.0.sign(&[signed.as_ref(), comment.as_bytes()].concat()));
        let packet = BASE64_STANDARD.encode([b"ED", &self.1[..], signed.as_ref()].concat());
        BASE64_STANDARD.encode(format!("untrusted comment: one\n{packet}\ntrusted comment: {comment}\n{seal}\n"))
    }
}

/// What the server has, by path. `cut` is after how many bytes it hangs up on whoever takes a package.
#[derive(Default)]
struct Shelves {
    files: HashMap<String, Vec<u8>>,
    cut: Option<usize>,
    /// Where each package was asked from.
    from: Vec<usize>,
}

pub struct Site {
    port: u16,
    shelves: Arc<Mutex<Shelves>>,
}

impl Site {
    pub fn open() -> Self {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let (port, shelves) = (door.local_addr().unwrap().port(), Arc::<Mutex<Shelves>>::default());
        let all = shelves.clone();
        thread::spawn(move || door.incoming().flatten().for_each(|stream| drop(serve(stream, &all))));
        Self { port, shelves }
    }

    pub fn address(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn put(&self, path: &str, bytes: impl Into<Vec<u8>>) {
        self.shelves.lock().unwrap().files.insert(path.into(), bytes.into());
    }

    /// A release that says it is this version, with this package and this signature.
    fn publish(&self, version: &str, package: &[u8], signature: &str) {
        let base = format!("/releases/v{version}");
        let system = Package::Image(PathBuf::new()).platform();
        self.put("/feed-stable/latest.json", json!({ "tag": format!("v{version}") }).to_string());
        self.put(&format!("{base}/{PACKAGE}"), package);
        let payload = json!({ "signature": signature, "url": self.address(&format!("{base}/{PACKAGE}")) });
        let about = json!({ "version": version, "journal_schema": 9999, "platforms": { system: payload } });
        self.put(&format!("{base}/latest.json"), about.to_string());
    }

    fn source(&self, image: PathBuf, version: &str, key: String) -> Source {
        let (feed, releases) = (self.address("/feed-"), vec![self.address("/releases/")]);
        let (version, package, again) = (version.into(), Package::Image(image), Duration::from_millis(500));
        Source { version, package, feed, releases, key, soon: None, again }
    }
}

fn serve(mut stream: TcpStream, shelves: &Mutex<Shelves>) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines().map_while(Result::ok);
    let path = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or_default().to_string();
    let head: Vec<_> = lines.take_while(|line| !line.is_empty()).map(|line| line.to_lowercase()).collect();
    let from = head.iter().find_map(|line| line.strip_prefix("range: bytes=")?.strip_suffix('-')?.parse().ok());
    let (file, cut) = {
        let mut shelves = shelves.lock().unwrap();
        let is_package = path.ends_with(PACKAGE);
        if is_package {
            shelves.from.push(from.unwrap_or(0));
        }
        (shelves.files.get(&path).cloned(), shelves.cut.filter(|_| is_package))
    };
    let Some(file) = file else {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let status = match from {
        Some(from) => format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{}", file.len() - 1, file.len()),
        None => "200 OK".into(),
    };
    let rest = &file[from.unwrap_or(0)..];
    write!(
        stream,
        "HTTP/1.1 {status}\r\nETag: \"one\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        rest.len()
    )?;
    stream.write_all(&rest[..cut.unwrap_or(rest.len()).min(rest.len())])
}

/// The page of the updates, in a window that is this version.
fn updates(core: &Core, source: Source) -> (Window<'static>, Desk) {
    let desk = Desk { source: Some(source), ..Desk::plain(core.folder.join("data")) };
    let mut window = super::desk::window(desk.clone(), "en");
    // The arrow between two versions is in the fonts of the system, which a test has none of.
    window.harness.ctx.set_missing_glyph_policy(MissingGlyphPolicy::Tofu);
    window.page("Machines and updates");
    window.part("Updates");
    (window, desk)
}

/// Whether the window was told to close.
fn leaves(window: &Harness<App>) -> bool {
    let mut commands = window.output().viewport_output.values().flat_map(|output| &output.commands);
    commands.any(|command| *command == ViewportCommand::Close)
}

impl Core {
    /// Another one on the same folder, once this one ended.
    fn again(&mut self) {
        assert!(self.child.wait().unwrap().success());
        let mut command = Command::new(program().unwrap());
        command.args(["core", "--port", "0"]).env("BOITE_HOST_AGENTS", "0").env("BOITE_ECHO", "1");
        command.env("HOME", &self.folder).env("USERPROFILE", &self.folder).env("BOITE_WEB", "127.0.0.1:9");
        command.env("BOITE_DATA_DIR", self.folder.join("data")).stdout(Stdio::piped()).stderr(Stdio::null());
        self.child = command.spawn().unwrap();
        BufReader::new(self.child.stdout.take().unwrap()).read_line(&mut String::new()).unwrap();
        let record = fs::read(self.folder.join("data/core.json")).unwrap();
        let record: Value = serde_json::from_slice(&record).unwrap();
        self.address = format!("{}:{}", record["host"].as_str().unwrap(), record["port"]);
        self.token = record["token"].as_str().unwrap().into();
        let address = format!("http://{}", self.address);
        let joined = Client::connect(&address, &self.token, "test");
        (self.client, ..) = self.runtime.block_on(joined).unwrap();
    }
}

#[test]
fn what_is_cut_unsigned_foreign_altered_or_older_is_refused_and_changes_nothing() {
    let Some(core) = Core::paced("refused", 0) else { return };
    let (site, ours, theirs) = (Site::open(), Signer::new(7), Signer::new(8));
    let image = core.folder.join("Boite.AppImage");
    fs::write(&image, "the one that runs").unwrap();
    let (mut window, desk) = updates(&core, site.source(image.clone(), "2.0.0", ours.key()));
    let package = vec![42; 300_000];
    // The server has nothing yet.
    window.click(LOOK);
    window.see("The releases of Boite cannot be reached: 404 Not Found");
    let mut refused = |version: &str, bytes: &[u8], signature: &str, why: &str| {
        site.publish(version, bytes, signature);
        window.click(LOOK);
        if !signature.is_empty() {
            window.see(&format!("Version {version} is available."));
            window.click(BRING);
        }
        window.see(why);
        window.see("The update failed.");
        assert_eq!(fs::read(&image).unwrap(), b"the one that runs", "{why}");
    };
    refused("2.0.1", &package, "", "This update is not signed.");
    refused("2.0.2", &package, &theirs.sign(&package, "2.0.2"), "signed by a key that is not Boite's.");
    refused("2.0.3", &package, &ours.sign(b"another", "2.0.3"), "is not the file that Boite signed.");
    refused("2.0.4", &package, &ours.sign(&package, "1.9.0"), "This update holds 1.9.0, which is older");
    refused("2.0.5", &package, &ours.sign(&package, "2.0.9"), "This update holds 2.0.9, not the version");
    site.shelves.lock().unwrap().cut = Some(100_000);
    refused("2.0.6", &package, &ours.sign(&package, "2.0.6"), "The download was cut before its end.");
    // The rest of it is enough, and nobody hears of what went wrong before.
    site.shelves.lock().unwrap().cut = None;
    window.click(BRING);
    window.see("Version 2.0.6 is ready to install.");
    window.gone("The download was cut before its end. Nothing was replaced.");
    assert_eq!(site.shelves.lock().unwrap().from.last(), Some(&100_000));
    assert_eq!(fs::read(&image).unwrap(), b"the one that runs");
    assert_eq!(core.threads().len(), 0, "its core never ended");
    // Its journal says why, each time, and also when what is here can still be installed.
    let failed = failures(&desk);
    assert_eq!(failed.len(), 7, "{failed:#?}");
    assert!(failed.iter().all(|line| line["level"] == "error"));
    let first = "the app update failed while checking: The releases of Boite cannot be reached: 404 Not Found";
    assert_eq!(failed[0]["message"], first);
    assert_eq!((&failed[6]["data"]["phase"], &failed[6]["data"]["version"]), (&json!("downloading"), &json!("2.0.6")));
    site.shelves.lock().unwrap().files.clear();
    for count in [8, 9] {
        window.click(LOOK);
        window.until("one more failure", |_| failures(&desk).len() == count);
    }
    window.see("Version 2.0.6 is ready to install.");
    assert_eq!(failures(&desk)[8]["message"], first);
}

/// What the journal of the window has of updates that did not come.
fn failures(desk: &Desk) -> Vec<Value> {
    let journal = fs::read_to_string(desk.folder.join("logs/shell.0.ndjson")).unwrap_or_default();
    let lines = journal.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
    lines.filter(|line| line["event"] == "shell.update.failed").collect()
}

#[test]
fn an_installer_that_did_not_do_its_work_is_in_the_journal() {
    let Some(core) = Core::paced("unfinished", 0) else { return };
    let (site, ours) = (Site::open(), Signer::new(7));
    fs::create_dir_all(core.folder.join("data/app-update")).unwrap();
    fs::write(core.folder.join("data/app-update/started.json"), r#""2.1.0""#).unwrap();
    let (window, desk) = updates(&core, site.source(core.folder.join("Boite.AppImage"), "2.0.0", ours.key()));
    let failed = failures(&desk);
    assert_eq!(failed.len(), 1, "{failed:#?}");
    assert_eq!(failed[0]["data"]["phase"], "installing");
    assert!(failed[0]["message"].as_str().unwrap().contains("2.1.0"), "{failed:#?}");
    drop(window);
    // It is said once.
    let (_window, desk) = updates(&core, site.source(core.folder.join("Boite.AppImage"), "2.0.0", ours.key()));
    assert_eq!(failures(&desk).len(), 1);
}

#[test]
fn a_signed_one_takes_the_place_of_the_program_and_hands_over_what_runs() {
    let Some(mut core) = Core::paced("updated", 60) else { return };
    let (site, ours) = (Site::open(), Signer::new(7));
    let (image, package) = (core.folder.join("Boite.AppImage"), vec![7; 300_000]);
    fs::write(&image, "the one that runs").unwrap();
    let thread = core.conversation("Long", &"one word and another ".repeat(40));
    let (mut window, desk) = updates(&core, site.source(image.clone(), "2.0.0", ours.key()));
    site.shelves.lock().unwrap().cut = Some(10);
    site.publish("2.1.0", &package, &ours.sign(&package, "2.1.0"));
    window.click(LOOK);
    window.click(BRING);
    window.see("The update failed.");
    site.shelves.lock().unwrap().cut = None;
    window.click(BRING);
    window.click("Restart");
    window.until("the end of the window", leaves);
    assert_eq!(fs::read(&image).unwrap(), package);
    assert_eq!(desk.next.lock().unwrap().as_ref().unwrap().program, image);
    drop(window);
    core.again();
    let (mut window, _) = updates(&core, site.source(image, "2.1.0", ours.key()));
    window.see("No update check has run yet.");
    window.click(LOOK);
    window.see("Boite is up to date.");
    assert!(window.harness.query_by_label_contains("cut").is_none(), "an old failure is over");
    assert!(!core.folder.join("data/app-update").exists());
    // What the agent was at goes on by itself.
    core.rests(thread);
    assert!(core.threads().iter().any(|one| one.id == thread && one.status == ThreadStatus::Idle));
}

#[test]
fn another_machine_sees_it_and_has_it_installed() {
    let Some(core) = Core::paced("remote", 0) else { return };
    let (site, ours) = (Site::open(), Signer::new(7));
    let (image, package) = (core.folder.join("Boite.AppImage"), vec![7; 300_000]);
    fs::write(&image, "the one that runs").unwrap();
    let told = || core.runtime.block_on(core.client.call::<GetApp>(&Empty {})).unwrap();
    assert!(told().is_none(), "its window is not there yet");
    let (mut window, _) = updates(&core, site.source(image.clone(), "2.0.0", ours.key()));
    let is = |status: AppStatus, phase, version: Option<&str>| {
        status.phase == phase && status.version.as_deref() == version && status.current_version == "2.0.0"
    };
    window.until("the window to say what it is", |_| told().is_some_and(|told| is(told, AppPhase::Idle, None)));
    site.publish("2.1.0", &package, &ours.sign(&package, "2.1.0"));
    window.click(LOOK);
    window.until("the release", |_| told().is_some_and(|told| is(told, AppPhase::Available, Some("2.1.0"))));
    // The owner's click over there is enough: nobody may be here.
    let asks = |app: &str| {
        let params = EverythingParams { agents: Vec::new(), server: None, app: Some(app.into()) };
        core.runtime.block_on(core.client.call::<Everything>(&params)).unwrap().app_error
    };
    assert!(asks("2.2.0").unwrap().contains("offers 2.1.0, not 2.2.0"));
    assert_eq!(asks("2.1.0"), None);
    window.see("Another machine is installing Boite 2.1.0 here.");
    window.until("the end of the window", leaves);
    assert_eq!(fs::read(&image).unwrap(), package);
}

#[test]
fn a_release_says_so_by_itself_once_and_can_be_put_off() {
    let Some(core) = Core::paced("later", 0) else { return };
    let (site, ours) = (Site::open(), Signer::new(7));
    let image = core.folder.join("Boite.AppImage");
    fs::write(&image, "the one that runs").unwrap();
    let looks = |window: &mut Window, version: &str| {
        site.publish(version, b"next", &ours.sign(b"next", version));
        window.click(LOOK);
        window.see(&format!("Version {version} is available."));
        window.click("Back to conversations");
    };
    let (mut window, _) = updates(&core, site.source(image.clone(), "2.0.0", ours.key()));
    looks(&mut window, "2.1.0");
    window.see("Boite downloads its release, then asks to restart.");
    window.click("Remind me later");
    window.gone(BRING);
    core.keeps(|kept| kept["put_off"].as_array().is_some_and(|all| all.len() == 1));
    drop(window);
    // It stays at hand, and only a newer one speaks up again.
    let (mut window, _) = updates(&core, site.source(image, "2.0.0", ours.key()));
    looks(&mut window, "2.1.0");
    window.see("Updates available");
    window.harness.run_steps(3);
    assert!(window.harness.query_by_label(BRING).is_none());
    window.page("Machines and updates");
    window.part("Updates  1");
    looks(&mut window, "2.2.0");
    window.see(BRING);
}

#[test]
fn where_that_is_wanted_one_comes_by_itself_once_nothing_runs_and_nobody_looks() {
    let Some(mut core) = Core::paced("alone", 60) else { return };
    let (site, ours) = (Site::open(), Signer::new(7));
    let (image, package) = (core.folder.join("Boite.AppImage"), vec![7; 300_000]);
    fs::write(&image, "the one that runs").unwrap();
    core.set(json!({ "autoInstallUpdates": true }));
    let thread = core.conversation("Long", &"one word and another ".repeat(40));
    let (mut window, desk) = updates(&core, site.source(image.clone(), "2.0.0", ours.key()));
    site.publish("2.1.0", &package, &ours.sign(&package, "2.1.0"));
    window.click(LOOK);
    window.see("Version 2.1.0 is ready to install.");
    // The window hides while the agent is still at work.
    window.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().minimized = Some(true);
    window.harness.run_steps(3);
    assert!(!leaves(&window.harness) && core.threads()[0].status == ThreadStatus::Running);
    window.until("the end of the window", |window| {
        let leaves = leaves(window);
        assert!(!leaves || fs::read(&image).unwrap() == package);
        leaves
    });
    assert!(desk.next.lock().unwrap().as_ref().unwrap().alone, "it comes back hidden");
    drop(window);
    core.again();
    core.rests(thread);
    assert_eq!(core.threads()[0].status, ThreadStatus::Idle);
}

#[test]
fn one_that_the_core_had_no_room_for_comes_a_moment_later() {
    let Some(mut core) = Core::paced("aside", 60) else { return };
    let (site, ours) = (Site::open(), Signer::new(7));
    let (image, package) = (core.folder.join("Boite.AppImage"), vec![7; 300_000]);
    fs::write(&image, "the one that runs").unwrap();
    core.set(json!({ "autoInstallUpdates": true }));
    let thread_id = core.conversation("Short", "one word");
    core.rests(thread_id);
    // No conversation works, and the core still does: it answers beside one.
    let question = "one word and another ".repeat(40);
    let asked = AskAsideParams { thread_id, question, request_id: "a-side-question".into() };
    core.runtime.block_on(core.client.call::<AskAside>(&asked)).unwrap();
    let (mut window, _) = updates(&core, site.source(image.clone(), "2.0.0", ours.key()));
    site.publish("2.1.0", &package, &ours.sign(&package, "2.1.0"));
    window.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().minimized = Some(true);
    window.click(LOOK);
    window.see("Version 2.1.0 is ready to install.");
    window.until("the end of the window", leaves);
    assert_eq!(fs::read(&image).unwrap(), package);
    drop(window);
    core.again();
}
