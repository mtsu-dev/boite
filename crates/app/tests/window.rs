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
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{self, NodeT, Queryable},
};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

#[path = "window/categories.rs"]
mod categories;
#[path = "window/commands.rs"]
mod commands;
#[path = "window/composer.rs"]
mod composer;
#[path = "window/conversations.rs"]
mod conversations;
#[cfg(unix)]
#[path = "window/links.rs"]
mod links;
#[path = "window/mochis.rs"]
mod mochis;
#[path = "window/panel.rs"]
mod panel;
#[cfg(unix)]
#[path = "window/settings.rs"]
mod settings;
#[path = "window/speed.rs"]
mod speed;
#[cfg(unix)]
#[path = "window/terminal.rs"]
mod terminal;
#[cfg(target_os = "linux")]
#[path = "window/windows.rs"]
mod windows;
#[path = "window/work.rs"]
mod work;

/// Far more than any of this takes: it only ends a test that is stuck.
const STUCK: Duration = Duration::from_secs(20);

struct Core {
    child: Child,
    folder: PathBuf,
    runtime: tokio::runtime::Runtime,
    client: Client,
    token: String,
    address: String,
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

    /// One on a machine where something was put first, with what is said to the core of it.
    fn among(name: &str, pace: u32, put: impl FnOnce(&Path) -> Vec<(&'static str, String)>) -> Option<Self> {
        let program =
            std::env::current_exe().unwrap().ancestors().nth(2)?.join(format!("boite{}", std::env::consts::EXE_SUFFIX));
        if !program.exists() {
            eprintln!("skipped: {} is not built", program.display());
            return None;
        }
        let folder = std::env::temp_dir().join(format!("boite-app-{name}-{}", std::process::id()));
        // Two tests with one name would stop each other's core.
        fs::create_dir(&folder).unwrap();
        fs::create_dir(folder.join("site")).unwrap();
        let env = put(&folder);
        let mut child = Command::new(program)
            .args(["core", "--port", "0"])
            .envs(env)
            .env("HOME", &folder)
            .env("USERPROFILE", &folder)
            .env("BOITE_DATA_DIR", folder.join("data"))
            .env("BOITE_ECHO", "1")
            .env("BOITE_ECHO_PACE", pace.to_string())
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
        let joined = runtime.block_on(Client::connect(&format!("http://{address}"), &token, "test")).unwrap();
        let (client, ..) = joined;
        Some(Self { child, folder, runtime, client, token, address })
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

    /// Waits for the end of an answer.
    fn rests(&self, id: ThreadId) {
        let runs = |thread: &Thread| thread.id == id && thread.status != ThreadStatus::Idle;
        while self.threads().iter().any(runs) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn window(&self) -> Window<'_> {
        let folder = self.folder.join("data");
        let harness = Harness::builder()
            .with_size([1280.0, 800.0])
            .with_step_dt(0.1)
            .build_eframe(|cc| App::new(&cc.egui_ctx, folder, Words::of("en")).unwrap());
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
        fs::remove_dir_all(&self.folder).unwrap();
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
        self.until(name, |window| window.query_by_role_and_label(Role::Button, name).is_some());
        self.harness.get_by_role_and_label(Role::Button, name).click();
        self.harness.step();
    }

    /// Clicks the last button that says this among other things.
    fn press(&mut self, text: &str) {
        let says = || kittest::By::new().role(Role::Button).label_contains(text);
        self.until(text, |window| window.query_all(says()).next().is_some());
        self.harness.get_all(says()).last().unwrap().click();
        self.harness.step();
    }

    /// A key asks for no frame by itself here.
    fn key(&mut self, with: Modifiers, key: Key) {
        self.harness.key_press_modifiers(with, key);
        self.harness.step();
    }

    /// Switches an experiment on, or off.
    fn switch(&mut self, name: &str) {
        self.click("Settings");
        self.click("Experiments");
        self.flip(name);
        self.click("Back to conversations");
        self.gone("Back to conversations");
    }

    /// Presses the switch of a setting.
    fn flip(&mut self, name: &str) {
        self.until(name, |window| window.query_by_role_and_label(Role::Switch, name).is_some());
        let on = |window: &Harness<App>| {
            window.query_by_role_and_label(Role::Switch, name).map(|switch| switch.accesskit_node().toggled())
        };
        let was = on(&self.harness);
        self.harness.get_by_role_and_label(Role::Switch, name).click();
        self.harness.step();
        self.until("the switch turns", |window| on(window).is_some_and(|now| Some(now) != was));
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
