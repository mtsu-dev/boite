//! A core for one test: how it starts, how a client speaks to it, how it ends.

mod folder;
mod script;
mod story;
mod talk;
mod zip;

pub use folder::{Folder, git, install, repository, slow_checkout, slow_look, write};
pub use script::{program, replace, script, sh};
pub use talk::{PIXEL, commands, holds, shown, tools, words};
pub use zip::zip;

use api::{Event, Method, Problem, code, settings};
use client::{Client, Events, Told};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    marker::PhantomData,
    net::TcpStream,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    time::{sleep, timeout},
};

/// Longer than anything here takes, even on a machine that does ten other things.
pub const PATIENCE: Duration = Duration::from_secs(90);

/// What would lead a core to the real folders of whoever runs the tests, where it writes links, or to the agents there.
const PROFILES: [&str; 12] = [
    "BUN_INSTALL",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GEMINI_HOME",
    "GROK_HOME",
    "NPM_CONFIG_PREFIX",
    "PI_CODING_AGENT_DIR",
    "PNPM_HOME",
    "VIBE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "npm_config_prefix",
];

/// A core that runs, and a client of it.
pub struct Core {
    /// `None` for one that took the place of another by itself.
    process: Option<Child>,
    said: Lines<BufReader<ChildStdout>>,
    pub url: String,
    pub token: String,
    pub client: Client,
    pub events: Events,
    /// Not the Boite before this one: what that says is not ours to check.
    is_ours: bool,
}

impl Core {
    pub async fn start(folder: &Folder) -> Self {
        Self::start_with(folder, []).await
    }

    /// With variables of its own, which its agents have too.
    pub async fn start_with(folder: &Folder, env: impl IntoIterator<Item = (&str, String)>) -> Self {
        Self::start_as(folder, &[], env).await
    }

    /// It finds no login of whoever runs the tests, and nobody to show one to.
    pub async fn start_as(folder: &Folder, args: &[&str], env: impl IntoIterator<Item = (&str, String)>) -> Self {
        Self::start_from(Path::new(env!("CARGO_BIN_EXE_boite")), folder, args, env).await
    }

    /// From a program that is installed somewhere.
    pub async fn start_from(
        program: &Path,
        folder: &Folder,
        args: &[&str],
        env: impl IntoIterator<Item = (&str, String)>,
    ) -> Self {
        Self::called(program, folder, &[&["core", "--port", "0"], args].concat(), env).await
    }

    /// With all of its words.
    pub async fn called(
        program: &Path,
        folder: &Folder,
        words: &[&str],
        env: impl IntoIterator<Item = (&str, String)>,
    ) -> Self {
        let mut command = Command::new(program);
        command.args(words);
        Self::run(command, folder, env).await
    }

    /// The Boite that this one takes over from, where it is installed, or where `BOITE_SHIPPED_CORE` says: it has to
    /// get on with it.
    pub async fn shipped(folder: &Folder) -> Option<Self> {
        Self::shipped_with(folder, []).await
    }

    pub async fn shipped_with(folder: &Folder, own: impl IntoIterator<Item = (&str, String)>) -> Option<Self> {
        let installed = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/lib/boite/boite-core"));
        let named = std::env::var_os("BOITE_SHIPPED_CORE").map(PathBuf::from);
        assert!(named.as_ref().is_none_or(|program| program.exists()), "BOITE_SHIPPED_CORE names no file: {named:?}");
        let program = named.or_else(installed)?;
        let nowhere = ["BOITE_ANNOUNCEMENTS_URL", "BOITE_MODEL_PRICES_URL", "BOITE_TELEMETRY_URL"];
        let mut command = Command::new(&program);
        command.args(["--port", "0"]).env("BOITE_KEEPER", "0");
        let env = nowhere.map(|name| (name, "http://127.0.0.1:9".to_string()));
        if !program.exists() {
            return None;
        }
        // Its agents have the commands of this one. On Windows it looks for a script.
        let commands = Path::new(env!("CARGO_BIN_EXE_boite")).parent().filter(|_| cfg!(unix));
        let commands = commands.map(|folder| ("BOITE_CLI_DIR", folder.to_string_lossy().into_owned()));
        let mut core = Self::run(command, folder, env.into_iter().chain(commands).chain(own)).await;
        core.is_ours = false;
        Some(core)
    }

    /// What it has of the machine: a folder of the test, and nothing of whoever runs it.
    fn alone<'a>(command: &mut Command, folder: &Folder, env: impl IntoIterator<Item = (&'a str, String)>) {
        let home = folder.home();
        // Windows finds its folder for the data of programs in there, and Chrome starts for nobody who has none.
        fs::create_dir_all(home.join(if cfg!(windows) { "AppData/Local" } else { "" })).unwrap();
        for name in PROFILES {
            command.env_remove(name);
        }
        command
            .env("BOITE_DATA_DIR", folder.data())
            .env("BOITE_ECHO", "1")
            .env("BOITE_WEB", "127.0.0.1:9")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("PATH", folder.programs())
            // Nothing here is worth keeping the machine of a developer awake.
            .env("BOITE_KEEP_AWAKE", "0")
            // Nor worth an address that others reach.
            .env("BOITE_TAILNET", "0")
            // What the machine of a developer tells its agents is not for these.
            .env("BOITE_BOITEOS_GUIDE", "")
            // Nor is where that developer's own agent runs.
            .env_remove("BOITEOS_PROJECT")
            // And neither is a command that somebody else wants run as root.
            .env("BOITE_ROOT_REQUESTS", "0")
            // The builds of a developer are none of theirs either, nor is the list of who takes them.
            .env("BOITE_FLEET_LINK", "")
            .env_remove("XDG_CONFIG_HOME")
            // It is no hour at which a mochi begins something by itself.
            .env("TZ", afternoon())
            // What a test leaves as it fails is gone soon after, and not in an hour.
            .env("BOITE_HOST_ALONE", "30")
            // How much of the disk is free here says nothing.
            .env("BOITE_SPARE_DISK", "0")
            .envs(env)
            .kill_on_drop(true);
    }

    async fn run(mut command: Command, folder: &Folder, env: impl IntoIterator<Item = (&str, String)>) -> Self {
        let is_new = !folder.data().join("boite.db").exists();
        Self::alone(&mut command, folder, env);
        let mut process = command.stdout(Stdio::piped()).stderr(folder.1.open()).spawn().unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let ready = timeout(PATIENCE, lines.next_line()).await.expect("a core starts at once").unwrap();
        assert!(ready.expect("it says it is ready").starts_with("boite-core ready http://"));
        let (url, token) = Self::written(folder);
        if is_new {
            // The agent of these tests repeats what it is told, which would begin with how to answer.
            let (client, ..) = Client::connect(&url, &token, "test").await.unwrap();
            let change = serde_json::from_value(json!({ "shortAnswers": false })).unwrap();
            client.call::<settings::Set>(&change).await.unwrap();
        }
        let (client, _, events) = Client::connect(&url, &token, "test").await.unwrap();
        Self { process: Some(process), said: lines, url, token, client, events, is_ours: true }
    }

    /// Has the power go `after` so long, wherever the core is then: with it goes all that it started.
    #[cfg(target_os = "linux")]
    pub async fn cut(folder: &Folder, after: Duration) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
        Self::alone(command.args(["core", "--port", "0"]), folder, []);
        let mut process = command.stdout(Stdio::null()).stderr(folder.1.open()).spawn().unwrap();
        sleep(after).await;
        Self::fell(folder);
        process.wait().await.unwrap();
    }

    /// Kills at once all that was started for a folder.
    #[cfg(target_os = "linux")]
    pub fn fell(folder: &Folder) {
        let of_it = format!("BOITE_DATA_DIR={}\0", folder.data().display());
        let is_of_it = |pid: &String| {
            fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|env| env.windows(of_it.len()).any(|some| some == of_it.as_bytes()))
        };
        loop {
            let all = fs::read_dir("/proc").unwrap().filter_map(|file| file.unwrap().file_name().into_string().ok());
            let all = all.filter(is_of_it).collect::<Vec<_>>();
            if all.is_empty() {
                break;
            }
            std::process::Command::new("kill").arg("-9").args(all).status().unwrap();
        }
    }

    /// Where the core of a folder is, and the token of its owner.
    fn written(folder: &Folder) -> (String, String) {
        let record: Value = serde_json::from_slice(&fs::read(folder.data().join("core.json")).unwrap()).unwrap();
        let host = record["host"].as_str().filter(|host| *host != "0.0.0.0").unwrap_or("127.0.0.1");
        let host = if host.contains(':') { format!("[{host}]") } else { host.into() };
        (format!("http://{host}:{}", record["port"]), record["token"].as_str().unwrap().into())
    }

    /// Another core takes the place of this one: one that this one starts, or itself again.
    pub async fn follow(&mut self, folder: &Folder) {
        if timeout(PATIENCE, self.said.next_line()).await.expect("it comes back").unwrap().is_none() {
            self.wait().await;
            self.process = None;
        }
        (self.url, self.token) = Self::written(folder);
        (self.client, _, self.events) = Client::connect(&self.url, &self.token, "test").await.unwrap();
    }

    /// Another client of it.
    pub async fn another(&self) -> (Client, Events) {
        let (client, _, events) = Client::connect(&self.url, &self.token, "another").await.unwrap();
        (client, events)
    }

    pub fn pid(&self) -> u32 {
        self.process.as_ref().and_then(Child::id).expect("it runs")
    }

    pub async fn call<M: Method>(&self, params: M::Params) -> M::Answer {
        accepted::<M>(self.send::<M>(&params).await)
    }

    async fn send<M: Method>(&self, params: &M::Params) -> Result<M::Answer, Problem> {
        let answer = timeout(PATIENCE, self.client.call::<M>(params)).await;
        let answer = answer.unwrap_or_else(|_| panic!("{} has no answer", M::NAME))?;
        self.record("result", M::NAME, &serde_json::to_string(&answer).unwrap());
        Ok(answer)
    }

    /// Asks for something in JSON, for what is written shorter so.
    pub async fn ask<M: Method>(&self, params: Value) -> M::Answer {
        accepted::<M>(self.attempt::<M>(params).await)
    }

    /// The same, where it may be refused.
    pub async fn attempt<M: Method>(&self, params: Value) -> Result<M::Answer, Problem> {
        self.send::<M>(&serde_json::from_value(params).unwrap()).await
    }

    /// Why it was refused.
    pub async fn refused<M: Method>(&self, params: Value) -> Problem {
        self.attempt::<M>(params).await.err().unwrap_or_else(|| panic!("{} was not refused", M::NAME))
    }

    /// The same for parameters that do not read, which nobody here can write as what they are.
    pub async fn misread<M: Method>(&self, params: Value) -> Problem {
        struct Raw<M>(PhantomData<M>);
        impl<M: Method> Method for Raw<M> {
            const NAME: &'static str = M::NAME;
            const CALLERS: api::Callers = M::CALLERS;
            type Params = Value;
            type Answer = Value;
        }
        self.client.call::<Raw<M>>(&params).await.expect_err(M::NAME)
    }

    fn record(&self, kind: &str, name: &str, said: &str) {
        if self.is_ours {
            record(kind, name, said);
        }
    }

    /// Changes the settings that `change` has.
    pub async fn set(&self, change: Value) {
        self.ask::<settings::Set>(change).await;
    }

    /// The next event of a kind that satisfies `wanted`. Those before it are gone.
    pub async fn hear<E: Event + DeserializeOwned>(&mut self, mut wanted: impl FnMut(&E) -> bool) -> E {
        let heard = async {
            loop {
                let told = self.events.next().await.expect("the core still runs");
                self.record("event", &told.name, told.text());
                if told.is::<E>() {
                    let event = told.read::<E>().unwrap();
                    if wanted(&event) {
                        return event;
                    }
                }
            }
        };
        match timeout(PATIENCE, heard).await {
            Ok(event) => event,
            Err(_) => panic!("no {} came{}", E::NAME, self.standing().await),
        }
    }

    /// Everything that was said until now.
    pub fn heard(&mut self) -> Vec<Told> {
        let heard: Vec<Told> = std::iter::from_fn(|| self.events.try_next()).collect();
        heard.iter().for_each(|told| self.record("event", &told.name, told.text()));
        heard
    }

    /// Ends the core as a crash would, and leaves everything else.
    pub async fn crash(mut self) {
        self.process.as_mut().expect("it is a child of the test").kill().await.unwrap();
        // Whoever started a core reads its output to the end, and what outlives it must not hold it open.
        assert!(timeout(PATIENCE, self.said.next_line()).await.expect("its output ends with it").unwrap().is_none());
    }

    /// Ends the core, the host and the agents.
    pub async fn stop(self) {
        assert!(shut_down(&self.url, &self.token), "the core takes the order");
        self.ended().await;
    }

    /// Ends the Boite before this one as an update does. It cuts what is under way, for the next one to go on with.
    pub async fn hand_over(self) {
        let path = format!("/shutdown-for-update?pid={}", self.pid());
        assert!(order(&self.url, &self.token, &path), "it leaves for the next one");
        self.ended().await;
    }

    /// It was told to end, and does.
    pub async fn ended(mut self) {
        self.wait().await;
    }

    pub async fn wait(&mut self) {
        match &mut self.process {
            Some(process) => assert!(timeout(PATIENCE, process.wait()).await.expect("it ends").unwrap().success()),
            None => while timeout(PATIENCE, self.events.next()).await.expect("it ends").is_some() {},
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.heard();
        // A test that failed leaves no agent behind.
        let mut runs = || self.process.as_mut().is_none_or(|it| it.try_wait().is_ok_and(|ended| ended.is_none()));
        if runs() {
            shut_down(&self.url, &self.token);
            for _ in 0..30 {
                if !runs() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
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

fn accepted<M: Method>(answer: Result<M::Answer, Problem>) -> M::Answer {
    answer.unwrap_or_else(|problem| panic!("{}: {problem:?}", M::NAME))
}

pub fn shut_down(url: &str, token: &str) -> bool {
    order(url, token, "/shutdown")
}

/// Has a core do what is asked for at a path, and says whether it takes the order.
fn order(url: &str, token: &str, path: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect(url.trim_start_matches("http://")) else { return false };
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"
    );
    let mut answer = [0; 12];
    // One that is stuck as it closes takes the connection, and never answers.
    stream.set_read_timeout(Some(PATIENCE / 9)).unwrap();
    stream.write_all(request.as_bytes()).is_ok() && stream.read_exact(&mut answer).is_ok() && answer.ends_with(b"202")
}

/// Waits for what nobody tells of.
pub async fn soon(what: &str, mut is_so: impl AsyncFnMut() -> bool) {
    let so = async {
        while !is_so().await {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, so).await.unwrap_or_else(|_| panic!("{what}, not in time"));
}

/// Whether a process runs, as the system says. One that ended and that nobody waited for does not.
pub fn runs(pid: u32) -> bool {
    let said = told(pid, "-ostat=");
    if cfg!(windows) { said.contains(&format!(" {pid} ")) } else { said.starts_with(|state: char| state != 'Z') }
}

/// Ends a process without a word to it.
pub fn end(pid: u32) {
    let (program, how) = if cfg!(windows) { ("taskkill", ["/f", "/pid"]) } else { ("kill", ["-s", "KILL"]) };
    let said = std::process::Command::new(program).args(how).arg(pid.to_string()).output().unwrap();
    assert!(said.status.success(), "{said:?}");
}

/// How many bytes of memory a process has, as the system says.
pub fn memory(pid: u32) -> usize {
    let said = told(pid, "-orss=");
    // Windows says it last, after the number of the process: `12,345 K`.
    let last = said.split("  ").last().unwrap_or_default();
    last.chars().filter(char::is_ascii_digit).collect::<String>().parse::<usize>().expect(&said) << 10
}

/// A line on a process. On Windows it has all there is to know, elsewhere what is asked for.
pub fn told(pid: u32, what: &str) -> String {
    let (program, args) = match cfg!(windows) {
        true => ("tasklist", ["/nh".into(), "/fi".into(), format!("pid eq {pid}")]),
        false => ("ps", [what.into(), "-p".into(), pid.to_string()]),
    };
    let said = std::process::Command::new(program).args(args).output().unwrap().stdout;
    String::from_utf8_lossy(&said).trim().into()
}

/// Keeps what the core said for `scripts/port/wire.ts`, which holds it against the contract.
pub fn record(kind: &str, name: &str, said: &str) {
    if let Some(file) = std::env::var_os("BOITE_WIRE") {
        let mut file = fs::OpenOptions::new().create(true).append(true).open(file).unwrap();
        file.write_all(format!("{kind}\t{name}\t{said}\n").as_bytes()).unwrap();
    }
}

#[tokio::test]
async fn a_stranger_is_turned_away() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    assert!(Client::connect(&core.url, "not the token", "stranger").await.is_err());
    struct Nothing;
    impl Method for Nothing {
        const NAME: &'static str = "nothing.such";
        const CALLERS: api::Callers = api::OWNER;
        type Params = api::Empty;
        type Answer = api::Empty;
    }
    assert_eq!(core.client.call::<Nothing>(&api::Empty {}).await.unwrap_err().code, code::UNKNOWN_METHOD);
    core.stop().await;
}
