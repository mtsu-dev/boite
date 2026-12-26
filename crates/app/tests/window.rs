//! What a person does in the window, against a real core whose agent only repeats what it is told.
//!
//! The core is the `boite` of the same build. `cargo test -p boite-app` alone does not build it: the test then says
//! so and stops there.

use api::{
    ThreadId, accounts, projects,
    threads::{self, CreateParams, Thread, ThreadStatus},
    turns::{self, StartParams},
};
use app::{App, Words};
use client::Client;
use egui::{Event, Key, Modifiers, PointerButton, Rect, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{self, Queryable},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
#[path = "window/asked.rs"]
mod asked;
#[path = "window/browser.rs"]
mod browser;
#[path = "window/categories.rs"]
mod categories;
#[path = "window/changes.rs"]
mod changes;
#[path = "window/cold.rs"]
mod cold;
#[path = "window/commands.rs"]
mod commands;
#[path = "window/composer.rs"]
mod composer;
#[path = "window/context.rs"]
mod context;
#[path = "window/conversations.rs"]
mod conversations;
#[path = "window/desk.rs"]
mod desk;
#[path = "window/givesup.rs"]
mod givesup;
#[path = "window/held.rs"]
mod held;
#[path = "window/incidents.rs"]
mod incidents;
#[cfg(unix)]
#[path = "window/early.rs"]
mod early;
#[path = "window/links.rs"]
mod links;
#[path = "window/list.rs"]
mod list;
#[path = "window/mention.rs"]
mod mention;
#[path = "window/mochis.rs"]
mod mochis;
#[path = "window/nearest.rs"]
mod nearest;
#[path = "window/open.rs"]
mod open;
#[path = "window/pages.rs"]
mod pages;
#[path = "window/panel.rs"]
mod panel;
#[cfg(unix)]
#[path = "window/programs.rs"]
mod programs;
#[path = "window/reach.rs"]
mod reach;
#[path = "window/read.rs"]
mod read;
#[path = "window/recall.rs"]
mod recall;
#[path = "window/regions.rs"]
mod regions;
#[path = "window/rows.rs"]
mod rows;
#[path = "window/settings.rs"]
mod settings;
#[path = "window/speed.rs"]
mod speed;
#[cfg(target_os = "linux")]
#[path = "window/spelling.rs"]
mod spelling;
#[cfg(unix)]
#[path = "window/spoken.rs"]
mod spoken;
#[path = "window/switches.rs"]
mod switches;
#[cfg(unix)]
#[path = "window/terminal.rs"]
mod terminal;
#[path = "window/told.rs"]
mod told;
#[path = "window/unsent.rs"]
mod unsent;
#[path = "window/voice.rs"]
mod voice;
#[path = "window/welcome.rs"]
mod welcome;
#[cfg(target_os = "linux")]
#[path = "window/windows.rs"]
mod windows;
#[path = "window/work.rs"]
mod work;
#[path = "window/written.rs"]
mod written;

/// Far more than any of this takes on a machine that does ten other things: it only ends a test that is stuck.
const STUCK: Duration = Duration::from_secs(60);

/// Somebody worked in this window before, unless a test says how it was left.
fn known(folder: &Path) {
    let kept = folder.join("data/window.json");
    let mut left: Value = fs::read(&kept).map_or(json!({}), |left| serde_json::from_slice(&left).unwrap());
    let parts = left.as_object_mut().unwrap();
    parts.entry("habits").or_insert(json!({ "settled": true }));
    parts.entry("toured").or_insert(json!(8));
    fs::create_dir_all(folder.join("data")).unwrap();
    fs::write(kept, left.to_string()).unwrap();
}

struct Core {
    child: Child,
    folder: PathBuf,
    runtime: tokio::runtime::Runtime,
    client: Client,
    token: String,
    address: String,
}

/// Where it is between one and two in the afternoon. What is due at eight or nine is hours away there.
fn afternoon() -> String {
    let hours = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 3600;
    // West of Greenwich has a plus in these names.
    match (hours % 24) as i64 - 13 {
        0 => "UTC".into(),
        behind => format!("Etc/GMT{behind:+}"),
    }
}

/// The program of the same build. Where Cargo puts a test, below the folder of the programs, is its own affair.
fn program() -> Option<PathBuf> {
    let name = format!("boite{}", env::consts::EXE_SUFFIX);
    let test = env::current_exe().unwrap();
    let built = test.ancestors().skip(1).map(|folder| folder.join(&name)).find(|program| program.is_file());
    if built.is_none() {
        // Nobody would read there that nothing was tried.
        assert!(env::var_os("CI").is_none(), "{name} is not built: cargo build --package boite-cli");
        eprintln!("skipped: {name} is not built");
    }
    built
}

/// The window, and the news that it wants a frame, with how long it can wait for it.
struct Window<'a> {
    harness: Harness<'a, App>,
    woken: Receiver<Duration>,
}

impl Core {
    fn start(name: &str) -> Option<Self> {
        Self::paced(name, 15)
    }

    /// One whose agent takes that long for each word, in milliseconds.
    fn paced(name: &str, pace: u32) -> Option<Self> {
        Self::among(name, pace, |_| Vec::new())
    }

    /// The same on a machine where something was put first, with what is said to the core of it.
    fn among(name: &str, pace: u32, put: impl FnOnce(&Path) -> Vec<(&'static str, String)>) -> Option<Self> {
        Some(Self::of(&program()?, name, pace, put))
    }

    fn of(program: &Path, name: &str, pace: u32, put: impl FnOnce(&Path) -> Vec<(&'static str, String)>) -> Self {
        let folder = env::temp_dir().join(format!("boite-app-{name}-{}", std::process::id()));
        // Two tests with one name would stop each other's core.
        fs::create_dir(&folder).unwrap();
        fs::create_dir(folder.join("site")).unwrap();
        let env = put(&folder);
        known(&folder);
        let mut child = Command::new(program)
            .args(["core", "--port", "0"])
            // The agents of this machine are real, and the core waits for the version of each before it names any.
            .env("BOITE_HOST_AGENTS", "0")
            .env("TZ", afternoon())
            .env("HOME", &folder)
            .env("USERPROFILE", &folder)
            .env("BOITE_DATA_DIR", folder.join("data"))
            // What the team has to say is asked for at once, and no test goes to the internet for it.
            .env("BOITE_ANNOUNCEMENTS_URL", "http://127.0.0.1:9")
            .env("BOITE_ECHO", "1")
            .env("BOITE_ECHO_PACE", pace.to_string())
            .envs(env)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        // It says where it listens, once it does.
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut String::new()).unwrap();
        let core: Value = serde_json::from_slice(&fs::read(folder.join("data/core.json")).unwrap()).unwrap();
        let address = format!("{}:{}", core["host"].as_str().unwrap(), core["port"]);
        let token = core["token"].as_str().unwrap().to_string();
        let (client, ..) = runtime.block_on(Client::connect(&format!("http://{address}"), &token, "test")).unwrap();
        Self { child, folder, runtime, client, token, address }
    }

    /// A conversation with this title, in which this was said.
    fn conversation(&self, title: &str, prompt: &str) -> ThreadId {
        self.runtime.block_on(async {
            let path = self.folder.join("site").display().to_string();
            let known = self.client.call::<projects::List>(&api::Empty {}).await.unwrap();
            let project_id = match known.first() {
                Some(project) => project.id,
                None => {
                    let params = projects::AddParams { path, name: None };
                    self.client.call::<projects::Add>(&params).await.unwrap().id
                }
            };
            let accounts = self.client.call::<accounts::List>(&api::Empty {}).await.unwrap();
            let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap();
            let params: CreateParams = serde_json::from_value(serde_json::json!({
                "projectId": project_id, "providerId": "echo", "accountId": account.id,
            }))
            .unwrap();
            let thread = self.client.call::<threads::Create>(&params).await.unwrap().read().unwrap().id;
            // One that a person chose, that the core leaves.
            let named = serde_json::from_value(serde_json::json!({ "threadId": thread, "title": title })).unwrap();
            self.client.call::<threads::Update>(&named).await.unwrap();
            let params: StartParams =
                serde_json::from_value(serde_json::json!({ "threadId": thread, "prompt": prompt })).unwrap();
            self.client.call::<turns::Start>(&params).await.unwrap();
            thread
        })
    }

    /// Every conversation, as the core has them.
    fn threads(&self) -> Vec<Thread> {
        let all = self.runtime.block_on(self.client.call::<threads::List>(&threads::ListParams::default())).unwrap();
        all.read().unwrap()
    }

    /// Removes the account that a conversation runs on.
    fn forget_account(&self, id: ThreadId) {
        let account = self.threads().iter().find(|thread| thread.id == id).unwrap().account_id;
        let named = serde_json::from_value(serde_json::json!({ "accountId": account })).unwrap();
        self.runtime.block_on(self.client.call::<accounts::Remove>(&named)).unwrap();
    }

    /// Waits for the end of an answer.
    fn rests(&self, id: ThreadId) {
        let runs = |thread: &Thread| thread.id == id && thread.status != ThreadStatus::Idle;
        while self.threads().iter().any(runs) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn window(&self) -> Window<'_> {
        self.window_of(|app| app)
    }

    /// One that this was done to before it opened.
    fn window_of(&self, dress: impl FnOnce(App) -> App) -> Window<'_> {
        let folder = self.folder.join("data");
        let harness = Harness::builder()
            .with_size([1280.0, 800.0])
            .with_step_dt(0.1)
            .build_eframe(|cc| dress(App::new(&cc.egui_ctx, folder, Words::of("en")).unwrap()));
        let (wake, woken) = channel();
        // The news that came before this line woke nobody.
        wake.send(Duration::ZERO).unwrap();
        harness.ctx.set_request_repaint_callback(move |wish| wake.send(wish.delay).unwrap_or_default());
        Window { harness, woken }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // The core takes its host and its agents with it.
        let Self { token, address, .. } = self;
        let request = format!(
            "POST /shutdown HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"
        );
        // One that hangs up before the answer is not heard.
        let mut stream = TcpStream::connect(&*address).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).unwrap();
        if !answer.contains("202") {
            self.child.kill().unwrap();
            eprintln!("the core did not take the order: {answer}");
        }
        self.child.wait().unwrap();
        // Windows keeps the folder of a program that ended a moment ago.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Window<'_> {
    /// Lets the window live until `done`, a frame each time it asks for one.
    fn until(&mut self, what: &str, done: impl Fn(&Harness<App>) -> bool) {
        let start = Instant::now();
        while !done(&self.harness) {
            // Something may move without end, and keep asking for frames.
            let left = STUCK.saturating_sub(start.elapsed());
            if left.is_zero() || self.woken.recv_timeout(left).is_err() {
                panic!("never seen: {what}, in {:#?}", self.harness.root());
            }
            self.harness.step();
        }
    }

    /// Lets what was written reach the core, which takes a pause in the writing.
    fn wait(&mut self) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) {
            let _ = self.woken.recv_timeout(Duration::from_millis(50));
            self.harness.step();
        }
    }

    fn see(&mut self, text: &str) {
        self.until(text, |window| window.query_all_by_label_contains(text).next().is_some());
    }

    fn gone(&mut self, name: &str) {
        self.until(&format!("the end of {name}"), |window| window.query_by_label(name).is_none());
    }

    fn click(&mut self, name: &str) {
        self.hit(name, |window| window.query_by_role_and_label(Role::Button, name).map(|button| button.rect()));
    }

    /// Clicks the last button that says this among other things.
    fn press(&mut self, text: &str) {
        let says = || kittest::By::new().role(Role::Button).label_contains(text);
        self.hit(text, |window| window.query_all(says()).last().map(|button| button.rect()));
    }

    /// Clicks what is at this place once it stays there: the news of the core can move it away from the pointer, and
    /// something else would take the click.
    fn hit(&mut self, what: &str, place: impl Fn(&Harness<App>) -> Option<Rect>) {
        let start = Instant::now();
        let pos = loop {
            self.until(what, |window| place(window).is_some());
            let at = place(&self.harness).unwrap();
            self.harness.event(Event::PointerMoved(at.center()));
            self.harness.step();
            if place(&self.harness) == Some(at) {
                break at.center();
            }
            assert!(start.elapsed() < STUCK, "{what} never stays at its place");
        };
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        }
        self.harness.step();
    }

    /// A key asks for no frame by itself here.
    fn key(&mut self, with: Modifiers, key: Key) {
        self.harness.key_press_modifiers(with, key);
        self.harness.step();
    }

    fn hover(&mut self, name: &str) {
        self.see(name);
        self.harness.get_by_role_and_label(Role::Button, name).hover();
        self.harness.step();
        self.harness.step();
    }

    /// Asks something, and lets the agent say it again.
    fn ask(&mut self, text: &str) {
        self.write(text);
        // The rail of the prompts says it too, on a button.
        let said = || kittest::By::new().role(Role::Label).label_contains(text);
        self.until("the question and its answer", |window| window.query_all(said()).count() == 2);
        self.gone("Stop");
    }

    fn write(&mut self, text: &str) {
        self.harness.get_by_role(Role::MultilineTextInput).type_text(text);
        self.harness.step();
        self.key(Modifiers::NONE, Key::Enter);
    }
}
