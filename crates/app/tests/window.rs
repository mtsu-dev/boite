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
use egui_kittest::Harness;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[path = "window/afar.rs"]
mod afar;
#[path = "window/alike.rs"]
mod alike;
#[path = "window/answers.rs"]
mod answers;
#[path = "window/apps.rs"]
mod apps;
#[cfg(unix)]
#[path = "window/asked.rs"]
mod asked;
#[cfg(unix)]
#[path = "window/at_once.rs"]
mod at_once;
#[path = "window/back.rs"]
mod back;
#[path = "window/brain.rs"]
mod brain;
#[path = "window/browser.rs"]
mod browser;
#[path = "window/cards.rs"]
mod cards;
#[path = "window/carried.rs"]
mod carried;
#[path = "window/categories.rs"]
mod categories;
#[path = "window/category.rs"]
mod category;
#[path = "window/changes.rs"]
mod changes;
#[path = "window/clicks.rs"]
mod clicks;
#[path = "window/cold.rs"]
mod cold;
#[path = "window/comes.rs"]
mod comes;
#[path = "window/commands.rs"]
mod commands;
#[path = "window/compaction.rs"]
mod compaction;
#[path = "window/composer.rs"]
mod composer;
#[path = "window/context.rs"]
mod context;
#[path = "window/conversations.rs"]
mod conversations;
#[path = "window/counts.rs"]
mod counts;
#[path = "window/crew.rs"]
mod crew;
#[path = "window/designs.rs"]
mod designs;
#[path = "window/desk.rs"]
mod desk;
#[path = "window/devices.rs"]
mod devices;
#[cfg(unix)]
#[path = "window/early.rs"]
mod early;
#[path = "window/everywhere.rs"]
mod everywhere;
#[path = "window/extensions.rs"]
mod extensions;
#[path = "window/eyes.rs"]
mod eyes;
#[path = "window/films.rs"]
mod films;
#[path = "window/folds.rs"]
mod folds;
#[path = "window/follow.rs"]
mod follow;
#[path = "window/forms.rs"]
mod forms;
#[path = "window/givesup.rs"]
mod givesup;
#[path = "window/glass.rs"]
mod glass;
#[path = "window/hands.rs"]
mod hands;
#[path = "window/heavy.rs"]
mod heavy;
#[path = "window/held.rs"]
mod held;
#[path = "window/incidents.rs"]
mod incidents;
#[path = "window/kept.rs"]
mod kept;
#[path = "window/keys.rs"]
mod keys;
#[path = "window/links.rs"]
mod links;
#[path = "window/list.rs"]
mod list;
#[path = "window/lit.rs"]
mod lit;
#[path = "window/looks.rs"]
mod looks;
#[path = "window/machine.rs"]
mod machine;
#[path = "window/machines.rs"]
mod machines;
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
#[path = "window/people.rs"]
mod people;
#[path = "window/pictured.rs"]
mod pictured;
#[path = "window/plain.rs"]
mod plain;
#[path = "window/points.rs"]
mod points;
#[cfg(unix)]
#[path = "window/programs.rs"]
mod programs;
#[path = "window/raised.rs"]
mod raised;
#[path = "window/reach.rs"]
mod reach;
#[path = "window/read.rs"]
mod read;
#[path = "window/reads.rs"]
mod reads;
#[path = "window/recall.rs"]
mod recall;
#[path = "window/regions.rs"]
mod regions;
#[path = "window/rows.rs"]
mod rows;
#[cfg(target_os = "linux")]
#[path = "window/screens.rs"]
mod screens;
#[path = "window/settings.rs"]
mod settings;
#[path = "window/several.rs"]
mod several;
#[path = "window/shapes.rs"]
mod shapes;
#[path = "window/speed.rs"]
mod speed;
#[cfg(target_os = "linux")]
#[path = "window/spelling.rs"]
mod spelling;
#[cfg(unix)]
#[path = "window/spoken.rs"]
mod spoken;
#[path = "window/stable.rs"]
mod stable;
#[path = "window/stands.rs"]
mod stands;
#[path = "window/start.rs"]
mod start;
#[path = "window/starts.rs"]
mod starts;
#[path = "window/steady.rs"]
mod steady;
#[path = "window/steps.rs"]
mod steps;
#[path = "window/still.rs"]
mod still;
#[path = "window/suggested.rs"]
mod suggested;
#[path = "window/surfs.rs"]
mod surfs;
#[path = "window/switches.rs"]
mod switches;
#[path = "window/tabs.rs"]
mod tabs;
#[path = "window/tasks.rs"]
mod tasks;
#[cfg(unix)]
#[path = "window/terminal.rs"]
mod terminal;
#[path = "window/told.rs"]
mod told;
#[path = "window/unlost.rs"]
mod unlost;
#[path = "window/unsent.rs"]
mod unsent;
#[path = "window/update.rs"]
mod update;
#[path = "window/voice.rs"]
mod voice;
#[path = "window/walk.rs"]
mod walk;
#[cfg(unix)]
#[path = "window/watched.rs"]
mod watched;
#[path = "window/web.rs"]
mod web;
#[path = "window/welcome.rs"]
mod welcome;
#[path = "window/whip.rs"]
mod whip;
#[cfg(target_os = "linux")]
#[path = "window/windows.rs"]
mod windows;
#[path = "window/work.rs"]
mod work;
#[path = "window/written.rs"]
mod written;
#[path = "window/zoom.rs"]
mod zoom;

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

/// What a core had to say, in its folder.
const SAID: &str = "said.log";

/// A port for one core of these tests, outside those that a system hands out by itself: a core that comes back finds its
/// own again, for neither a test beside this one nor what leaves this machine got it meanwhile. Something else may have
/// it, which the core says: a look at it here would take it, and a program that starts at that moment would keep it.
fn port() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // Another run on the same machine starts somewhere else.
    let first = std::process::id().wrapping_mul(997) % 10_000;
    (20_000 + (first + NEXT.fetch_add(1, Ordering::Relaxed)) % 10_000).to_string()
}

/// Starts the program on this folder, and waits until it says where it listens. Gives all that it said if it ended.
fn run(
    program: &Path,
    folder: &Path,
    port: &str,
    pace: u32,
    env: Vec<(&'static str, String)>,
) -> Result<Child, String> {
    let said = fs::File::options().create(true).append(true).open(folder.join(SAID)).unwrap();
    let mut child = Command::new(program)
        .args(["core", "--port", port])
        // The agents of this machine are real, and the core waits for the version of each before it names any.
        .env("BOITE_HOST_AGENTS", "0")
        .env("TZ", afternoon())
        .env("HOME", folder)
        .env("USERPROFILE", folder)
        .env("BOITE_DATA_DIR", folder.join("data"))
        // What the team has to say is asked for at once, and no test goes to the internet for it.
        .env("BOITE_ANNOUNCEMENTS_URL", "http://127.0.0.1:9")
        .env("BOITE_GIT", folder.join("git"))
        .env("BOITE_ECHO", "1")
        .env("BOITE_ECHO_PACE", pace.to_string())
        .envs(env)
        .stdout(Stdio::piped())
        .stderr(said)
        .spawn()
        .unwrap();
    let mut ready = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut ready).unwrap();
    if ready.is_empty() {
        child.wait().unwrap();
        return Err(fs::read_to_string(folder.join(SAID)).unwrap());
    }
    Ok(child)
}

/// Where the core of this folder listens, and what opens it.
fn opens_at(folder: &Path) -> (String, String) {
    let core: Value = serde_json::from_slice(&fs::read(folder.join("data/core.json")).unwrap()).unwrap();
    let address = format!("{}:{}", core["host"].as_str().unwrap(), core["port"]);
    (address, core["token"].as_str().unwrap().into())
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
        // Two tests may give one name to their cores.
        static CORES: AtomicU32 = AtomicU32::new(0);
        let number = CORES.fetch_add(1, Ordering::Relaxed);
        let folder = env::temp_dir().join(format!("boite-app-{name}-{}-{number}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        fs::create_dir(folder.join("site")).unwrap();
        let env = put(&folder);
        known(&folder);
        let is_taken = |said: &str| said.lines().last().is_some_and(|last| last.contains("could not listen on port"));
        let mut others = 0..9;
        let child = loop {
            match run(program, &folder, &port(), pace, env.clone()) {
                Ok(child) => break child,
                Err(said) if is_taken(&said) && others.next().is_some() => {}
                Err(said) => panic!("the core of {name} did not start:\n{said}"),
            }
        };
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (address, token) = opens_at(&folder);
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

    /// Waits for the end of an answer, also of one that failed.
    #[track_caller]
    fn rests(&self, id: ThreadId) {
        let ended = |thread: &Thread| matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error);
        let start = Instant::now();
        while self.threads().iter().any(|thread| thread.id == id && !ended(thread)) {
            assert!(start.elapsed() < STUCK, "the answer never ends");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn window(&self) -> Window<'_> {
        self.window_of(|app| app)
    }

    /// One that this was done to before it opened.
    fn window_of(&self, dress: impl FnOnce(App) -> App) -> Window<'_> {
        self.window_in("en", dress)
    }

    fn window_in(&self, language: &str, dress: impl FnOnce(App) -> App) -> Window<'_> {
        let folder = self.folder.join("data");
        let harness = Harness::builder()
            .with_size([1280.0, 800.0])
            .with_step_dt(0.1)
            .build_eframe(|cc| dress(App::new(&cc.egui_ctx, folder, Words::of(language)).unwrap()));
        let (wake, woken) = channel();
        // The news that came before this line woke nobody.
        wake.send(Duration::ZERO).unwrap();
        harness.ctx.set_request_repaint_callback(move |wish| wake.send(wish.delay).unwrap_or_default());
        Window { harness, woken }
    }
}

impl Core {
    /// Ends it, and leaves its folder.
    fn stop(&mut self) {
        if self.child.try_wait().unwrap().is_some() {
            return;
        }
        // The core takes its host and its agents with it.
        let Self { token, address, .. } = self;
        let request = format!(
            "POST /shutdown HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"
        );
        // One that hangs up before the answer is not heard.
        let Ok(mut stream) = TcpStream::connect(&*address) else {
            // An update of the window ends it on Windows: its door closes first.
            let start = Instant::now();
            while self.child.try_wait().unwrap().is_none() {
                assert!(start.elapsed() < STUCK, "it hears nobody, and stays");
                std::thread::sleep(Duration::from_millis(20));
            }
            return;
        };
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).unwrap();
        if !answer.contains("202") {
            self.child.kill().unwrap();
            eprintln!("the core did not take the order: {answer}");
        }
        self.child.wait().unwrap();
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.stop();
        if std::thread::panicking() {
            // One that only fails on a busy machine is not to be asked a second time why.
            let said = fs::read_to_string(self.folder.join(SAID)).unwrap_or_default();
            eprintln!("the core of {}:\n{said}", self.folder.display());
        }
        // Windows keeps the folder of a program that ended a moment ago.
        let _ = fs::remove_dir_all(&self.folder);
    }
}
