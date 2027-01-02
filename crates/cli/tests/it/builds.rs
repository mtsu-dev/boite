//! Two machines of one group, one of which runs the builds of the other. A socket that says again what it hears stands
//! for the fleet.

use crate::{
    core::{Core, Folder, memory, script, soon, words},
    group::join,
    mcp::Agent,
};
use api::{
    Empty,
    builds::{List, Ran, Runs},
    group::{Get, MachineParams, Remove},
    policy,
    threads::{AboutParams, Subscribe},
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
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

/// A machine of the group that asks, one that builds, and their ids.
struct Pair {
    near: Core,
    far: Core,
    own: String,
    id: String,
    folders: [Folder; 2],
}

/// Answers each connection with what comes over it, and ends its side when the other did.
fn echo(folder: &Folder) -> String {
    let path = folder.path().join("link.sock");
    let _ = fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    host::task::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            host::task::spawn(async move {
                let (mut from, mut to) = stream.into_split();
                let _ = copy(&mut from, &mut to).await;
                let _ = to.write_all(b"done").await;
            });
        }
    });
    path.to_string_lossy().into_owned()
}

/// What a machine of these tests has around it: a fleet, and a place for the rules of an administrator.
fn around(folder: &Folder) -> [(&'static str, String); 2] {
    [("BOITE_FLEET_LINK", echo(folder)), ("BOITE_POLICY_FILE", rules(folder).to_string_lossy().into_owned())]
}

fn rules(folder: &Folder) -> PathBuf {
    folder.path().join("policy.json")
}

/// The words that have a machine come back where the others know it.
fn port(core: &Core) -> [String; 2] {
    ["--port".into(), core.url.rsplit(':').next().unwrap().into()]
}

async fn again(folder: &Folder, port: &[String; 2]) -> Core {
    Core::start_as(folder, &port.each_ref().map(|word| &**word), around(folder)).await
}

/// Machines of a group reach each other by an address of the network, whose door opens a moment after the core starts.
async fn opens(near: &Core, id: &str) {
    let group = near.call::<Get>(Empty {}).await.unwrap();
    let machine = group.cores.into_iter().find(|machine| machine.core_id == id).unwrap();
    let doors: Vec<_> = machine.addresses.iter().map(|address| address.trim_start_matches("http://")).collect();
    soon("the other machine opens a door", async || {
        for door in &doors {
            if TcpStream::connect(door).await.is_ok() {
                return true;
            }
        }
        false
    })
    .await;
}

impl Pair {
    async fn new() -> Self {
        let folders = [Folder::new(), Folder::new()];
        let near = Core::start_with(&folders[0], around(&folders[0])).await;
        let far = Core::start_with(&folders[1], around(&folders[1])).await;
        Self::of(near, far, folders).await
    }

    async fn of(mut near: Core, mut far: Core, folders: [Folder; 2]) -> Self {
        let (own, id) = join(&mut near, &mut far).await;
        Self { near, far, own, id, folders }
    }

    async fn lending() -> Self {
        let pair = Self::new().await;
        pair.lend().await;
        pair
    }

    async fn lend(&self) {
        self.near.set(json!({ "groupBuilds": true })).await;
        self.far.set(json!({ "groupBuilds": true })).await;
        self.lends(true).await;
    }

    async fn lends(&self, is_lent: bool) {
        soon("the other machine hears of it", async || {
            self.near.call::<List>(AboutParams::default()).await.machines.iter().any(|machine| machine.lends == is_lent)
        })
        .await;
    }

    /// Where the fleet finds the machines that lend themselves.
    fn listed(&self) -> PathBuf {
        self.folders[0].home().join(format!(".config/fleet.d/boite-{}.json", &self.own[..8]))
    }

    fn list(&self) -> Option<Value> {
        serde_json::from_slice(&fs::read(self.listed()).ok()?).unwrap()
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
        let came = timeout(LIMIT, self.0.stdout.as_mut().unwrap().read_exact(&mut back)).await.unwrap();
        if let Err(error) = came {
            panic!("{error}: {:?}", self.ends().await);
        }
        assert_eq!(&back, b"here");
    }

    async fn over(mut self) -> (Option<i32>, String) {
        self.ends().await
    }

    /// Its code, and the last line of its errors.
    async fn ends(&mut self) -> (Option<i32>, String) {
        let (mut errors, mut from) = (String::new(), self.0.stderr.take().unwrap());
        timeout(LIMIT, from.read_to_string(&mut errors)).await.unwrap().unwrap();
        let status: ExitStatus = timeout(LIMIT, self.0.wait()).await.unwrap().unwrap();
        (status.code(), errors.lines().last().unwrap_or_default().into())
    }
}

#[tokio::test]
async fn a_machine_that_lends_itself_is_reached_and_no_other() {
    let pair = Pair::new().await;
    pair.near.set(json!({ "groupBuilds": true })).await;
    let listed = pair.near.call::<List>(AboutParams::default()).await;
    assert!(listed.fleet && listed.lends && listed.machines.iter().all(|machine| !machine.lends));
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
    // The two are on one machine here, and the fleet takes a box with its own name for itself.
    assert_eq!(list["boxes"][0]["name"], format!("{} 2", host::hostname()));
    assert_eq!(fs::metadata(pair.listed()).unwrap().permissions().mode() & 0o777, 0o600);
    let own = pair.listed().with_file_name("own.json");
    fs::write(&own, "{}").unwrap();
    let mut told = Command::new(env!("CARGO_BIN_EXE_boite"));
    let told = alone(&mut told).arg("builds").env("BOITE_DATA_DIR", pair.folders[0].data()).output().await.unwrap();
    let told = (String::from_utf8(told.stdout).unwrap(), String::from_utf8(told.stderr).unwrap());
    let lends = format!("{} {}: lends itself", pair.id, host::hostname());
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
    assert!(own.exists());
}

/// Whoever lent itself is found again as soon as the switch is back.
#[tokio::test]
async fn the_builds_of_a_machine_that_takes_no_part_stay_there() {
    let pair = Pair::lending().await;
    soon("the fleet can read of it", async || pair.list().is_some()).await;
    let mut open = pair.link();
    open.begin().await;
    pair.near.set(json!({ "groupBuilds": false })).await;
    for link in [open, pair.link()] {
        let (code, why) = link.over().await;
        assert_eq!(code, Some(255));
        assert!(why.starts_with("Builds between machines is off on "), "{why}");
    }
    soon("the list goes", async || pair.list().is_none()).await;
    let listed = pair.near.call::<List>(AboutParams::default()).await;
    assert!(!listed.lends && listed.machines[0].lends, "the other one still lends itself");
    pair.near.set(json!({ "groupBuilds": true })).await;
    soon("the list is back", async || pair.list().is_some()).await;
    pair.link().begin().await;
}

#[tokio::test]
async fn a_policy_that_closes_the_groups_ends_a_stream_from_either_side() {
    let pair = Pair::lending().await;
    let sides = [
        (&pair.near, &pair.folders[0], "key network.groups in "),
        (&pair.far, &pair.folders[1], " does not lend itself to the builds of other machines any more."),
    ];
    for (core, folder, says) in sides {
        let mut open = pair.link();
        open.begin().await;
        fs::write(rules(folder), r#"{ "network": { "groups": false } }"#).unwrap();
        let (code, why) = open.over().await;
        assert_eq!(code, Some(255));
        assert!(why.contains(says), "{why}");
        fs::remove_file(rules(folder)).unwrap();
        core.call::<policy::Get>(Empty {}).await;
    }
}

#[tokio::test]
async fn a_machine_hears_of_the_switch_when_it_is_back() {
    let Pair { near, far, folders, .. } = Pair::new().await;
    let port = port(&near);
    let hears = async |near: &Core| {
        soon("it hears of the switch", async || near.call::<List>(AboutParams::default()).await.machines[0].lends)
            .await;
    };
    near.stop().await;
    far.set(json!({ "groupBuilds": true })).await;
    let near = again(&folders[0], &port).await;
    hears(&near).await;

    // A Boite too old to know what it hears keeps nothing of it, and a newer one takes its place.
    near.stop().await;
    folders[0].journal().execute("DELETE FROM documents WHERE id = 'builds.lenders'", []).unwrap();
    let near = again(&folders[0], &port).await;
    hears(&near).await;
}

/// The first machine has no fleet, and the second one does.
#[tokio::test]
async fn an_agent_hears_of_the_switch_only_for_a_machine_with_a_fleet() {
    let folders = [Folder::new(), Folder::new()];
    let near = Core::start(&folders[0]).await;
    let far = Core::start_with(&folders[1], around(&folders[1])).await;
    let Pair { mut near, mut far, own, id, folders } = Pair::of(near, far, folders).await;
    let none = "has no fleet, so it cannot run the builds of other machines";
    let (listed, asked) = ("\ngroupBuilds false machines#machines\n", "\nchange: groupBuilds false -> true");
    let sides = [(&mut near, &folders[0], id, false), (&mut far, &folders[1], own, true)];
    for (core, folder, other, has_fleet) in sides {
        let thread = core.thread(folder).await.id;
        let ask = "/run boite settings request groupBuilds true --why builds";
        let lines = ["/run boite settings machines", ask, &format!("{ask} --machine {other}")];
        core.turn(thread, &lines.join("\n")).await;
        let said: String = core.messages(thread).await.iter().map(|message| words(&message.parts)).collect();
        assert_eq!(said.contains(listed), has_fleet, "{said}");
        assert_eq!(said.contains(&format!("error: this machine {none}")), !has_fleet, "{said}");
        // The other one is what this one is not.
        assert_eq!(said.contains(&format!("{asked} on ")), !has_fleet, "{said}");
        assert_eq!(said.contains(&format!("{asked}\n")), has_fleet, "{said}");
        assert_eq!(said.matches(none).count(), 1, "{said}");
    }
}

/// The program of a fleet that does not run makes its socket, as the socket of the test here.
#[tokio::test]
async fn a_fleet_is_started_by_its_program() {
    if Path::new("/run/fleet/link.sock").exists() {
        eprintln!("skipped: the fleet of this machine runs");
        return;
    }
    let folders = [Folder::new(), Folder::new()];
    let [near, far] = &folders;
    let (run, log) = (far.path().join("run"), far.path().join("fleet.log"));
    let begins = "echo \"$*\" >> \"$XDG_RUNTIME_DIR/../fleet.log\" && mkdir \"$XDG_RUNTIME_DIR/fleet\"";
    let begins = format!("{begins} && exec ln -s '{}' \"$XDG_RUNTIME_DIR/fleet/link.sock\"", echo(far));
    script(&far.path().join("bin/fleet"), &begins);
    fs::create_dir(&run).unwrap();
    // The machine that asks has no fleet, and the list is there for one that comes.
    let near = Core::start_with(near, [("BOITE_FLEET_LINK", String::new())]).await;
    // Without the variable that keeps the other tests from the fleet of a developer.
    let words = ["-u", "BOITE_FLEET_LINK", env!("CARGO_BIN_EXE_boite"), "core", "--port", "0"];
    let env = [("XDG_RUNTIME_DIR", run.to_string_lossy().into_owned())];
    let far = Core::called(Path::new("/usr/bin/env"), far, &words, env).await;
    let pair = Pair::of(near, far, folders).await;
    pair.lend().await;
    soon("a fleet can read of it", async || pair.list().is_some()).await;
    assert!(!log.exists(), "nobody needs it yet");
    for _ in 0..2 {
        pair.link().begin().await;
        assert_eq!(fs::read_to_string(&log).unwrap(), "link\n");
    }
}

#[tokio::test]
async fn a_stream_ends_with_what_it_goes_through() {
    let Pair { near, far, id, folders, .. } = Pair::lending().await;
    let mut open = Link::to(&folders[0], &id);
    open.begin().await;
    // The other machine goes down, and has its old address when it is back.
    let port = port(&far);
    far.crash().await;
    let (code, why) = open.over().await;
    assert_eq!(code, Some(255));
    assert!(why.starts_with("The stream between the two machines broke: "), "{why}");
    let (code, why) = Link::to(&folders[0], &id).over().await;
    assert_eq!(code, Some(255));
    assert!(why.contains("does not answer"), "{why}");

    // It comes back without a fleet.
    let far = Core::start_as(&folders[1], &port.each_ref().map(|word| &**word), []).await;
    opens(&near, &id).await;
    let (code, why) = Link::to(&folders[0], &id).over().await;
    assert_eq!(code, Some(127), "{why}");
    assert!(why.ends_with(" has no fleet."), "{why}");
    far.stop().await;
    let far = again(&folders[1], &port).await;
    opens(&near, &id).await;
    let mut open = Link::to(&folders[0], &id);
    open.begin().await;
    near.call::<Remove>(MachineParams { core_id: id.clone() }).await;
    let (code, why) = open.over().await;
    assert_eq!(code, Some(255));
    assert!(why.ends_with("are not in one group any more."), "{why}");
    let (_, why) = Link::to(&folders[0], &id).over().await;
    assert!(why.starts_with("No machine of the group is "), "{why}");

    // Whoever comes without a ticket learns nothing.
    let said = asks(&far, "stream", "").await;
    assert!(said.starts_with("HTTP/1.1 403") && said.contains("This Boite gave no such ticket."), "{said}");
}

/// What a core says at once to whoever asks it for a stream.
async fn asks(core: &Core, path: &str, headers: &str) -> String {
    let mut stream = TcpStream::connect(core.url.trim_start_matches("http://")).await.unwrap();
    let asks = format!(
        "GET /builds/{path} HTTP/1.1\r\nhost: 127.0.0.1\r\nconnection: upgrade\r\nupgrade: boite-builds\r\n{headers}\r\n"
    );
    stream.write_all(asks.as_bytes()).await.unwrap();
    let mut said = vec![0; 1024];
    let length = timeout(LIMIT, stream.read(&mut said)).await.unwrap().unwrap();
    String::from_utf8_lossy(&said[..length]).into_owned()
}

#[tokio::test]
async fn only_a_program_of_the_owner_is_led_to_another_machine() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await.token;
    let (owner, agent) = [&core.token, &agent].map(|token| format!("authorization: Bearer {token}\r\n")).into();
    let page = format!("{owner}origin: {}\r\n", core.url);
    for headers in ["", &agent, &page] {
        let said = asks(&core, "link/other", headers).await;
        assert!(said.starts_with("HTTP/1.1 401") && said.contains("Only the owner's own programs"), "{said}");
    }
    let said = asks(&core, "link/other", &owner).await;
    assert!(said.starts_with("HTTP/1.1 101"), "{said}");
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
    let writes = host::task::spawn(async move {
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
    // It is updated under whoever looks, and what comes after says something else first.
    let begins = format!(
        "echo begun >> '{0}'\nif [ \"$(wc -l < '{0}')\" -gt 1 ]; then echo 'an update'; echo '{1}'; exec sleep 600; fi",
        log.display(),
        run("waits")
    );
    script(&program, &format!("{begins}\necho '{}'\nsleep 1\necho '{}'", run("runs"), run("ok")));
    let mut core = Core::start_with(&folder, [("BOITE_FLEET_LINK", "/nowhere/link.sock".into())]).await;
    let thread = core.thread(&folder).await.id;
    assert!(!log.exists(), "nobody looks yet");
    core.ask::<Subscribe>(json!({ "threadId": thread })).await;
    let runs = core.ask::<Runs>(json!({ "threadId": thread })).await;
    assert_eq!((runs.len(), &*runs[0].state, runs[0].machine.as_deref()), (1, "runs", Some("m3")));
    core.hear::<Ran>(|ran| ran.thread_id == thread && ran.runs[0].state == "ok").await;
    core.hear::<Ran>(|ran| ran.thread_id == thread && ran.runs.is_empty()).await;
    core.hear::<Ran>(|ran| ran.thread_id == thread && ran.runs[0].state == "waits").await;
}
