//! What a person does in the window, against a real core whose agent only repeats what it is told.
//!
//! The core is the `boite` of the same build. `cargo test -p boite-app` alone does not build it: the test then says
//! so and stops there.

use api::{
    ThreadId, accounts, projects,
    threads::{self, CreateParams},
    turns::{self, StartParams},
};
use app::{App, Words};
use client::{Client, Events};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

/// Far more than any of this takes: it only ends a test that is stuck.
const STUCK: Duration = Duration::from_secs(30);

struct Core {
    child: Child,
    folder: PathBuf,
    runtime: tokio::runtime::Runtime,
    client: Client,
    _events: Events,
    token: String,
    address: String,
}

/// The window, and the news that it wants a frame.
struct Window<'a> {
    harness: Harness<'a, App>,
    woken: Receiver<()>,
}

impl Core {
    fn start(name: &str) -> Option<Self> {
        let program =
            std::env::current_exe().unwrap().ancestors().nth(2)?.join(format!("boite{}", std::env::consts::EXE_SUFFIX));
        if !program.exists() {
            eprintln!("skipped: {} is not built", program.display());
            return None;
        }
        let folder = std::env::temp_dir().join(format!("boite-app-{name}-{}", std::process::id()));
        fs::create_dir_all(folder.join("site")).unwrap();
        let mut child = Command::new(program)
            .args(["core", "--port", "0"])
            .env("HOME", &folder)
            .env("USERPROFILE", &folder)
            .env("BOITE_DATA_DIR", folder.join("data"))
            .env("BOITE_ECHO", "1")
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
        let (client, _, events) = joined;
        Some(Self { child, folder, runtime, client, _events: events, token, address })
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
                "projectId": project_id, "providerId": "echo", "accountId": account.id, "title": title,
            }))
            .unwrap();
            let thread = self.client.call::<threads::Create>(&params).await.unwrap().read().unwrap().id;
            let params: StartParams =
                serde_json::from_value(serde_json::json!({ "threadId": thread, "prompt": prompt })).unwrap();
            self.client.call::<turns::Start>(&params).await.unwrap();
            thread
        })
    }

    fn window(&self) -> Window<'_> {
        let folder = self.folder.join("data");
        let harness = Harness::builder()
            .with_size([1280.0, 800.0])
            .build_eframe(|cc| App::new(&cc.egui_ctx, folder, Words::of("en")).unwrap());
        let (wake, woken) = channel();
        // The news that came before this line woke nobody.
        wake.send(()).unwrap();
        harness.ctx.set_request_repaint_callback(move |_| wake.send(()).unwrap_or_default());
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
            assert!(self.woken.recv_timeout(left).is_ok(), "never seen: {what}");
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
        self.see(name);
        self.harness.get_by_role_and_label(Role::Button, name).click();
        self.harness.step();
    }

    fn write(&mut self, text: &str) {
        self.harness.get_by_role(Role::MultilineTextInput).type_text(text);
        self.harness.step();
        self.harness.key_press(Key::Enter);
        self.harness.step();
    }
}

#[test]
fn a_person_opens_a_conversation_and_talks_in_it() {
    let Some(core) = Core::start("talk") else { return };
    core.conversation("Rewrite the parser", "The first words");
    core.conversation("Another one", "Something else");
    let mut window = core.window();
    window.click("Rewrite the parser");
    window.see("The first words");
    window.write("How long does it take?");
    window.until("the question and its answer", |window| {
        window.query_all_by_label_contains("How long does it take?").count() == 2
    });
    window.gone("Stop");
    // The one below in the list, by its key, then back.
    window.harness.key_press_modifiers(Modifiers::ALT, Key::ArrowDown);
    window.see("Something else");
    window.harness.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    window.see("The first words");
}

#[test]
fn a_person_answers_what_the_agent_asks() {
    let Some(core) = Core::start("asks") else { return };
    core.conversation("Which database?", "/ask Which one should it use?");
    core.conversation("Clean the cache", "/allow rm -rf target/tmp");
    let mut window = core.window();
    window.click("Which database?");
    window.see("Skip question");
    window.write("SQLite");
    window.gone("Skip question");
    window.see("SQLite");
    window.click("Clean the cache");
    window.click("Allow once");
    window.gone("Allow once");
}

#[test]
fn a_person_stops_an_answer_and_begins_a_conversation() {
    let Some(core) = Core::start("stop") else { return };
    core.conversation("A slow one", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.click("A slow one");
    window.click("Stop");
    window.gone("Stop");
    window.click("New conversation");
    window.see("Start a conversation in");
    window.write("A new subject");
    window.until("the answer", |window| window.query_all_by_label_contains("A new subject").count() > 2);
}
