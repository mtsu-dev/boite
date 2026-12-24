//! Two machines of one group, one of which runs the builds of the other. A socket that says again what it hears stands
//! for the fleet.

use crate::{
    core::{Core, Folder, memory, soon},
    group::join,
};
use api::{
    Empty,
    builds::{List, Ran, Runs},
    group::{MachineParams, Remove},
    threads::Subscribe,
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{ExitStatus, Stdio},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy},
    net::{TcpStream, UnixListener},
    process::{Child, Command},
    time::{sleep, timeout},
};

const LIMIT: Duration = Duration::from_secs(60);

/// A machine of the group that asks, one that builds, and the id of that one.
struct Pair {
    near: Core,
    far: Core,
    id: String,
    folders: [Folder; 2],
}

/// Answers each connection with what comes over it, and ends its side when the other did.
fn echo(folder: &Folder) -> String {
    let path = folder.path().join("link.sock");
    let _ = fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut from, mut to) = stream.into_split();
                let _ = copy(&mut from, &mut to).await;
                let _ = to.write_all(b"done").await;
            });
        }
    });
    path.to_string_lossy().into_owned()
}

impl Pair {
    async fn new() -> Self {
        let folders = [Folder::new(), Folder::new()];
        let mut near = Core::start_with(&folders[0], [("BOITE_FLEET_LINK", echo(&folders[0]))]).await;
        let mut far = Core::start_with(&folders[1], [("BOITE_FLEET_LINK", echo(&folders[1]))]).await;
        let (_, id) = join(&mut near, &mut far).await;
        Self { near, far, id, folders }
    }

    async fn lending() -> Self {
        let pair = Self::new().await;
        pair.far.set(json!({ "groupBuilds": true })).await;
        pair.lends(true).await;
        pair
    }

    async fn lends(&self, is_lent: bool) {
        soon("the other machine hears of it", async || {
            self.near.call::<List>(Empty {}).await.machines.iter().any(|machine| machine.lends == is_lent)
        })
        .await;
    }

    fn list(&self) -> Option<Value> {
        let file = self.folders[0].home().join(".config/fleet.d/boite.json");
        serde_json::from_slice(&fs::read(file).ok()?).unwrap()
    }

    fn link(&self) -> Link {
        Link::to(&self.folders[0], &self.id)
    }
}

/// Has a command run as the owner does it, and not an agent of whoever runs the tests.
fn alone(command: &mut Command) -> &mut Command {
    ["BOITE_CORE_URL", "BOITE_CORE_TOKEN", "BOITE_THREAD_ID"].iter().for_each(|name| {
        command.env_remove(name);
    });
    command
}

/// `boite builds link` at work.
struct Link(Child);

impl Link {
    fn to(folder: &Folder, machine: &str) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
        alone(&mut command).args(["builds", "link", machine, "--data-dir"]).arg(folder.data()).arg("fleet link");
        let command = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        Self(command.spawn().unwrap())
    }

    /// It is there once something came back.
    async fn begin(&mut self) {
        self.0.stdin.as_mut().unwrap().write_all(b"here").await.unwrap();
        let mut back = [0; 4];
        timeout(LIMIT, self.0.stdout.as_mut().unwrap().read_exact(&mut back)).await.unwrap().unwrap();
        assert_eq!(&back, b"here");
    }

    /// Its code, and the last line of its errors.
    async fn over(mut self) -> (Option<i32>, String) {
        let (mut errors, mut from) = (String::new(), self.0.stderr.take().unwrap());
        timeout(LIMIT, from.read_to_string(&mut errors)).await.unwrap().unwrap();
        let status: ExitStatus = timeout(LIMIT, self.0.wait()).await.unwrap().unwrap();
        (status.code(), errors.lines().last().unwrap_or_default().into())
    }
}

#[tokio::test]
async fn a_machine_that_lends_itself_is_reached_and_no_other() {
    let pair = Pair::new().await;
    let listed = pair.near.call::<List>(Empty {}).await;
    assert!(listed.fleet && !listed.lends && listed.machines.iter().all(|machine| !machine.lends));
    let (code, why) = pair.link().over().await;
    assert_eq!(code, Some(255));
    assert!(why.ends_with("does not lend itself to the builds of other machines."), "{why}");
    assert_eq!(pair.list(), None);

    pair.far.set(json!({ "groupBuilds": true })).await;
    pair.lends(true).await;
    soon("the fleet can read of it", async || pair.list().is_some()).await;
    let list = pair.list().unwrap();
    let via: Vec<_> = list["boxes"][0]["via"].as_array().unwrap().iter().map(|word| word.as_str().unwrap()).collect();
    assert_eq!(via[1..5], ["builds", "link", &pair.id, "--data-dir"]);
    let folder = pair.folders[0].home().join(".config/fleet.d");
    let mode = fs::metadata(folder.join("boite.json")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    fs::write(folder.join("own.json"), "{}").unwrap();
    let mut told = Command::new(env!("CARGO_BIN_EXE_boite"));
    let told = alone(&mut told).arg("builds").env("BOITE_DATA_DIR", pair.folders[0].data()).output().await.unwrap();
    let told = (String::from_utf8(told.stdout).unwrap(), String::from_utf8(told.stderr).unwrap());
    let lends = format!("{} {}: lends itself", pair.id, list["boxes"][0]["name"].as_str().unwrap());
    assert!(told.0.lines().any(|line| line == lends), "{told:?}");

    // The words of the list are those that lead there. This side is done first, and hears the rest.
    let mut link = Command::new(via[0]);
    let link = link.args(&via[1..]).arg("fleet link").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut link = Link(link);
    link.begin().await;
    link.0.stdin.take().unwrap().shutdown().await.unwrap();
    let mut rest = String::new();
    link.0.stdout.take().unwrap().read_to_string(&mut rest).await.unwrap();
    assert_eq!((&*rest, link.0.wait().await.unwrap().code()), ("done", Some(0)));

    let mut open = pair.link();
    open.begin().await;
    pair.far.set(json!({ "groupBuilds": false })).await;
    let (code, why) = open.over().await;
    assert_eq!(code, Some(255));
    assert!(why.ends_with("does not lend itself to the builds of other machines any more."), "{why}");
    pair.lends(false).await;
    soon("the list goes", async || pair.list().is_none()).await;
    assert!(folder.join("own.json").exists());
}

#[tokio::test]
async fn a_stream_ends_with_what_it_goes_through() {
    let Pair { near, far, id, folders } = Pair::lending().await;
    let mut open = Link::to(&folders[0], &id);
    open.begin().await;
    // The other machine goes down, and has its old address when it is back.
    let port = far.url.rsplit(':').next().unwrap().to_string();
    let port = ["--port", &*port];
    far.crash().await;
    let (code, why) = open.over().await;
    assert_eq!(code, Some(255));
    assert!(why.starts_with("The stream between the two machines broke: "), "{why}");
    let (code, why) = Link::to(&folders[0], &id).over().await;
    assert_eq!(code, Some(255));
    assert!(why.contains("does not answer"), "{why}");

    // It comes back without a fleet.
    let far = Core::start_as(&folders[1], &port, []).await;
    let (code, why) = Link::to(&folders[0], &id).over().await;
    assert_eq!(code, Some(127), "{why}");
    assert!(why.ends_with(" has no fleet."), "{why}");
    far.stop().await;
    let far = Core::start_as(&folders[1], &port, [("BOITE_FLEET_LINK", echo(&folders[1]))]).await;
    let mut open = Link::to(&folders[0], &id);
    open.begin().await;
    near.call::<Remove>(MachineParams { core_id: id.clone() }).await;
    let (code, why) = open.over().await;
    assert_eq!(code, Some(255));
    assert!(why.ends_with("are not in one group any more."), "{why}");
    let (_, why) = Link::to(&folders[0], &id).over().await;
    assert!(why.starts_with("No machine of the group is "), "{why}");

    // Whoever comes without a ticket learns nothing.
    let mut stranger = TcpStream::connect(far.url.trim_start_matches("http://")).await.unwrap();
    let asks = "GET /builds/stream HTTP/1.1\r\nhost: 127.0.0.1\r\nconnection: upgrade\r\nupgrade: boite-builds\r\n\r\n";
    stranger.write_all(asks.as_bytes()).await.unwrap();
    let mut said = vec![0; 1024];
    let length = stranger.read(&mut said).await.unwrap();
    let said = String::from_utf8_lossy(&said[..length]);
    assert!(said.starts_with("HTTP/1.1 403") && said.contains("This Boite gave no such ticket."), "{said}");
}

/// Both ways at once, with somebody who reads slowly at the end of one: nothing piles up.
#[tokio::test]
async fn much_goes_both_ways_through_little_memory() {
    const ALL: usize = 200 << 20;
    let pair = Pair::lending().await;
    let mut link = pair.link();
    let begun = Instant::now();
    link.begin().await;
    let first = begun.elapsed();
    let (mut to, mut from) = (link.0.stdin.take().unwrap(), link.0.stdout.take().unwrap());
    let before = [memory(pair.near.pid()), memory(pair.far.pid())];
    let begun = Instant::now();
    let writes = tokio::spawn(async move {
        let mut part = vec![0; 1 << 20];
        for at in 0..ALL >> 20 {
            part.fill(at as u8);
            to.write_all(&part).await.unwrap();
        }
        to.shutdown().await.unwrap();
    });
    let (mut part, mut length, mut most) = (vec![0; 1 << 20], 0, [0; 2]);
    // The first half of it slowly, which is when something would pile up.
    let mut quick = None;
    loop {
        let more = timeout(LIMIT, from.read(&mut part)).await.unwrap().unwrap();
        if more == 0 {
            break;
        }
        if length + more <= ALL {
            assert!(part[..more].iter().enumerate().all(|(at, byte)| *byte == ((length + at) >> 20) as u8));
        }
        let was = length;
        length += more;
        if length < ALL / 2 {
            if was >> 22 != length >> 22 {
                sleep(Duration::from_millis(40)).await;
                most = [most[0].max(memory(pair.near.pid())), most[1].max(memory(pair.far.pid()))];
            }
        } else if quick.is_none() {
            quick = Some((Instant::now(), length));
        }
    }
    let (since, at) = quick.unwrap();
    let speed = ((length - at) >> 20) as f64 / since.elapsed().as_secs_f64();
    writes.await.unwrap();
    assert_eq!((length, link.0.wait().await.unwrap().code()), (ALL + 4, Some(0)));
    let grown = [most[0].saturating_sub(before[0]) >> 20, most[1].saturating_sub(before[1]) >> 20];
    println!("first byte after {first:?}; {speed:.0} MB/s each way; all in {:?}; grown {grown:?} MB", begun.elapsed());
    assert!(grown.iter().all(|grown| *grown < 24), "the cores grew by {grown:?} MB");
}

#[tokio::test]
async fn whoever_looks_sees_what_the_fleet_runs() {
    let folder = Folder::new();
    let program = folder.path().join("bin/fleet");
    let project = folder.path().join("project").to_string_lossy().into_owned();
    let run = |state: &str| {
        let run =
            json!({ "run": "project-1", "path": project, "state": state, "box": "m3", "asked": 5, "cmd": "make" });
        json!({ "runs": [run], "boxes": [] }).to_string()
    };
    let log = folder.path().join("fleet.log");
    let script = format!(
        "#!/bin/sh\necho begun >> '{0}'\necho '{1}'\nsleep 1\necho '{2}'\nexec sleep 600\n",
        log.display(),
        run("runs"),
        run("ok")
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let mut core = Core::start_with(&folder, [("BOITE_FLEET_LINK", "/nowhere/link.sock".into())]).await;
    let thread = core.thread(&folder).await.id;
    assert!(!log.exists(), "nobody looks yet");
    core.ask::<Subscribe>(json!({ "threadId": thread })).await;
    let runs = core.ask::<Runs>(json!({ "threadId": thread })).await;
    assert_eq!((runs.len(), &*runs[0].state, runs[0].machine.as_deref()), (1, "runs", Some("m3")));
    core.hear::<Ran>(|ran| ran.thread_id == thread && ran.runs[0].state == "ok").await;
}
