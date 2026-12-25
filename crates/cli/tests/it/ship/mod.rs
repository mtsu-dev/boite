//! The program as it is shipped: called `boite-core`, started with the words that services and the desktop app always
//! had for it, with the command `boite` beside it.

use crate::core::{Core, Folder, PATIENCE, soon};
use api::settings::Set;
use client::Client;
use host::{Host, Output as Said, Spec};
use serde_json::{Value, json};
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tokio::time::timeout;

/// The program under the name it has in a package, and the command of agents that is packed with it. It is on the disk
/// of the program, where that is only another name of it: Linux starts no copy that some process still writes.
struct Package(PathBuf);

impl Package {
    fn new(folder: &Folder) -> Self {
        let place = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(folder.path().file_name().unwrap());
        let _ = fs::remove_dir_all(&place);
        fs::create_dir_all(&place).unwrap();
        let package = Self(place);
        fs::hard_link(env!("CARGO_BIN_EXE_boite"), package.program()).unwrap();
        let command = package.command();
        let shims = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packages/core/shims");
        fs::copy(Path::new(shims).join(command.file_name().unwrap()), command).unwrap();
        package
    }

    fn command(&self) -> PathBuf {
        self.0.join(if cfg!(windows) { "boite.cmd" } else { "boite" })
    }

    fn program(&self) -> PathBuf {
        self.0.join(format!("boite-core{EXE_SUFFIX}"))
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn record(folder: &Folder) -> Value {
    serde_json::from_slice(&fs::read(folder.data().join("core.json")).unwrap()).unwrap()
}

fn said(output: Output) -> (bool, String) {
    let text = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(text).unwrap().trim().into())
}

#[tokio::test]
async fn its_name_is_enough_to_be_the_core() {
    let folder = Folder::new();
    let package = Package::new(&folder);
    let program = package.program();
    let core = Core::called(&program, &folder, &["--port", "0", "--lan", "--not-yet", "--channel", "dev"], []).await;
    let (_, welcome, _) = Client::connect(&core.url, &core.token, "test").await.unwrap();
    assert_eq!((record(&folder)["host"].as_str(), welcome.core.channel.as_str()), (Some("0.0.0.0"), "dev"));
    // Its own command finds it, by the folder it is told.
    let data = folder.data();
    let ask = |program: PathBuf, words: &[&str]| {
        said(Command::new(program).args(words).args(["--data-dir".as_ref(), data.as_os_str()]).output().unwrap())
    };
    let expected = format!("listenOnLan {}", json!(false));
    assert_eq!(ask(program.clone(), &["cli", "settings", "listenOnLan"]), (true, expected.clone()));
    assert_eq!(ask(package.command(), &["settings", "listenOnLan"]), (true, expected));
    core.stop().await;
}

/// It is by this name that its owner finds it among other machines, on a phone too.
#[tokio::test]
async fn it_calls_the_machine_as_its_system_does() {
    let folder = Folder::new();
    let core = Core::called(&Package::new(&folder).program(), &folder, &["--port", "0"], []).await;
    let (_, welcome, _) = Client::connect(&core.url, &core.token, "test").await.unwrap();
    let (_, name) = said(Command::new("hostname").output().unwrap());
    assert_eq!(welcome.core.hostname, name);
    core.stop().await;
}

/// An update of Windows leaves the script of the Boite before when something still reads it, and the app and the command
/// of agents start the core with it for as long as it is there.
#[tokio::test]
async fn a_script_that_stayed_there_changes_nothing() {
    let folder = Folder::new();
    let package = Package::new(&folder);
    let (program, script) = (package.program(), package.0.join("core").join("main.js"));
    let script = script.to_str().unwrap();
    let core = Core::called(&program, &folder, &[script, "--port", "0", "--channel", "dev"], []).await;
    let (_, welcome, _) = Client::connect(&core.url, &core.token, "test").await.unwrap();
    assert_eq!(welcome.core.channel, "dev");
    let mut ask = Command::new(program);
    ask.args([script, "cli", "settings", "listenOnLan", "--data-dir"]).arg(folder.data());
    assert_eq!(said(ask.output().unwrap()), (true, "listenOnLan false".into()));
    core.stop().await;
}

/// The host outlives an update for its agents, and what it starts by itself, as for OpenCode 2, still has to start.
#[tokio::test]
async fn its_host_goes_on_once_another_package_took_its_place() {
    let folder = Folder::new();
    let package = Package::new(&folder);
    let (host, _) = Host::connect(folder.path(), &package.program()).await.unwrap();
    fs::remove_file(package.program()).unwrap();
    fs::hard_link(env!("CARGO_BIN_EXE_boite"), package.program()).unwrap();
    let mut own = host.spawn(Host::new_child().unwrap(), Spec { args: vec!["echo".into()], ..Spec::default() });
    loop {
        match timeout(PATIENCE, own.next()).await.expect("it says who it is") {
            Said::Wrote { .. } => break,
            Said::Exited(_) | Said::Lost(_) => panic!("it did not start"),
            _ => {}
        }
    }
    host.stop().await;
}

/// The window and the installer of Windows judge by these two files whether a core runs, and which.
#[tokio::test]
async fn what_it_leaves_says_whether_it_runs() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (record, lock) = (record(&folder), folder.data().join("core.lock"));
    #[cfg(target_os = "linux")]
    {
        let stat = fs::read_to_string(format!("/proc/{}/stat", record["pid"])).unwrap();
        let born = stat.rsplit_once(')').unwrap().1.split_whitespace().nth(19).unwrap();
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
        assert_eq!(record["startKey"], format!("{}:{born}", boot.trim()));
    }
    assert!(record["startedAt"].is_u64() && lock.exists());
    core.stop().await;
    assert!(!lock.exists(), "the installer takes one that stays for a core that crashed");
}

#[tokio::test]
async fn it_says_why_it_does_not_start() {
    let folder = Folder::new();
    let package = Package::new(&folder);
    let start = |args: &[&str]| {
        said(Command::new(package.program()).args(args).env("BOITE_DATA_DIR", folder.data()).output().unwrap())
    };
    let told = "boite-core: --port expects an integer between 0 and 65535, got no";
    assert_eq!(start(&["--port", "no"]), (false, told.into()));
    assert!(!start(&["--host", "nowhere.invalid"]).0);
    let url = start(&["--port", "0", "--public-url", "http://plain.example"]);
    let why = "publicUrl: expected an https address with nothing after its host";
    assert!(!url.0 && url.1.lines().any(|line| line.ends_with(why)), "{url:?}");
}

/// Every phone that was paired looks for it at the port it had.
#[tokio::test]
async fn it_says_that_its_port_was_taken() {
    let folder = Folder::new();
    let package = Package::new(&folder);
    Core::start(&folder).await.stop().await;
    let before = record(&folder)["port"].as_u64().unwrap() as u16;
    let _other = std::net::TcpListener::bind(("127.0.0.1", before)).unwrap();
    let core = Core::called(&package.program(), &folder, &["--channel", "dev"], []).await;
    let told = format!("port {before} of the previous run is taken, listening on {}", record(&folder)["port"]);
    let log = folder.data().join("logs/core.ndjson");
    soon("the log says so", async || fs::read_to_string(&log).is_ok_and(|log| log.contains(&told))).await;
    core.stop().await;
}

#[cfg_attr(target_os = "macos", ignore = "a Mac has no second address of its own")]
#[tokio::test]
async fn it_listens_at_the_address_it_was_told_and_nowhere_else() {
    let folder = Folder::new();
    let package = Package::new(&folder);
    let env = [("BOITE_PUBLIC_URL", "https://box.example".to_string())];
    let core = Core::called(&package.program(), &folder, &["--host", "127.0.0.2", "--port", "0"], env).await;
    assert_eq!(core.url, format!("http://127.0.0.2:{}", record(&folder)["port"]));
    let settings = core.ask::<Set>(json!({ "listenOnLan": true })).await;
    assert_eq!(settings.public_url.unwrap().0, "https://box.example");
    let port = record(&folder)["port"].as_u64().unwrap() as u16;
    let answers = |host: &str| std::net::TcpStream::connect((host, port)).is_ok();
    soon("its own door is open", async || answers("127.0.0.2")).await;
    // The core of another test may have that port there, and does not know this token.
    assert!(Client::connect(&format!("http://127.0.0.1:{port}"), &core.token, "test").await.is_err());
    core.stop().await;
}
