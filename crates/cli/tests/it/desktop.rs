//! The desktop of a conversation, with the real programs that make one.
#![cfg(target_os = "linux")]

use crate::{
    core::{Core, Folder, soon},
    internet::Internet,
};
use api::{
    ThreadId,
    desktop::{DesktopSupport, Ran, Run, RunParams, Session, Start, StartParams, Status, Stop, Tool},
    threads::{Archive, ArchiveParams, Thread, ThreadParams},
};
use std::{
    env,
    fs::{self, File},
    os::unix::fs::PermissionsExt as _,
    path::Path,
};
use tokio::join;

/// Whether this machine can make a desktop. A test that cannot run says so.
pub fn is_here(more: &[&str]) -> bool {
    // The last is not for a person to start, so it is seldom where programs are.
    let away =
        |name: &str| ["/usr/libexec", "/usr/lib/at-spi2-core"].iter().all(|to| !Path::new(to).join(name).is_file());
    let is_missing = |name: &&&str| host::locate(name).is_none() && away(name);
    let needed = ["Xvfb", "dbus-daemon", "openbox", "at-spi-bus-launcher"];
    let missing = needed.iter().chain(more).find(is_missing);
    if let Some(missing) = missing {
        eprintln!("skipped: {missing} is not installed here");
    }
    missing.is_none()
}

async fn begun(folder: &Folder) -> (Core, Thread) {
    // What a program of the person has, and one of an agent must not.
    let person = [("DISPLAY", ":4242"), ("WAYLAND_DISPLAY", "wayland-of-the-person"), ("HOME_OF", "the person")];
    let core = Core::start_with(folder, person.map(|(name, value)| (name, value.to_string()))).await;
    let thread = core.thread(folder).await;
    (core, thread)
}

fn asked(thread: &Thread, command: &[&str]) -> RunParams {
    let command = command.iter().map(ToString::to_string).collect();
    RunParams { thread_id: thread.id, command, cwd: thread.cwd.clone().into() }
}

async fn session(core: &Core, thread_id: ThreadId) -> Option<Session> {
    core.call::<Status>(ThreadParams { thread_id }).await.session
}

fn runs(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

fn desktops(folder: &Folder) -> usize {
    fs::read_dir(folder.data().join("desktops")).map_or(0, Iterator::count)
}

#[tokio::test]
async fn a_desktop_outlives_the_core_and_ends_with_its_conversation() {
    if !is_here(&["xmessage"]) {
        return;
    }
    let folder = Folder::new();
    let (core, thread) = begun(&folder).await;
    assert!(session(&core, thread.id).await.is_none());
    let Ran { app, session: first } = core.call::<Run>(asked(&thread, &["xmessage", "It is there"])).await;
    assert_eq!((app.exit_code, first.width, first.height), (None, 1280, 800));
    assert!(runs(app.pid));

    core.crash().await;
    let core = Core::start(&folder).await;
    let again = core.call::<Start>(StartParams { thread_id: thread.id, width: None, height: None }).await.session;
    assert_eq!((&again.display, again.started_at), (&first.display, first.started_at), "it is the same one");
    assert_eq!((again.apps[0].pid, again.apps[0].exit_code), (app.pid, None));

    core.call::<Archive>(ArchiveParams { thread_id: thread.id, archived: None, only_if_idle: false }).await;
    assert!(session(&core, thread.id).await.is_none());
    soon("the program ends and the folder goes", async || !runs(app.pid) && desktops(&folder) == 0).await;
    let refused = core.client.call::<Run>(&asked(&thread, &["xmessage", "Again"])).await.unwrap_err();
    assert!(refused.message.contains("archived"), "{}", refused.message);
    core.stop().await;
}

#[tokio::test]
async fn a_program_on_it_reaches_nothing_of_the_person() {
    if !is_here(&["xmessage"]) {
        return;
    }
    let folder = Folder::new();
    let (core, thread) = begun(&folder).await;
    let Ran { app, session } = core.call::<Run>(asked(&thread, &["sh", "-c", "env; echo bad >&2; exit 3"])).await;
    assert_eq!(app.exit_code, Some(3));
    let said = fs::read_to_string(&app.log).unwrap();
    let own = folder.data().join("desktops");
    let has = |name: &str| said.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')).map(String::from);
    assert_eq!(has("DISPLAY").as_ref(), Some(&session.display), "{said}");
    assert_eq!((has("WAYLAND_DISPLAY"), has("HOME_OF").as_deref()), (None, Some("the person")));
    for name in ["HOME", "XDG_RUNTIME_DIR", "XAUTHORITY"] {
        assert!(has(name).is_some_and(|path| Path::new(&path).starts_with(&own)), "{name} in:\n{said}");
    }
    assert!(said.contains("bad\n"), "its errors are there too");
    let key = fs::metadata(&session.env["XAUTHORITY"]).unwrap().permissions().mode();
    assert_eq!(key & 0o777, 0o600);

    // Without the key, another account of this machine is not let in. What it says is kept, whatever became of the folder.
    fs::remove_dir_all(app.log.parent().unwrap()).unwrap();
    let stranger = ["env", "XAUTHORITY=/dev/null", "xmessage", "Who is there"];
    let Ran { app, .. } = core.call::<Run>(asked(&thread, &stranger)).await;
    assert!(app.exit_code.is_some_and(|code| code != 0), "it was let in");
    assert!(fs::read_to_string(&app.log).unwrap().contains("display"), "it says why");
    let missing = core.client.call::<Run>(&asked(&thread, &["no-such-program"])).await.unwrap_err();
    assert!(missing.message.contains("no-such-program did not start"), "{}", missing.message);
    // One ends once what it started is there, as a launcher does.
    let launcher = ["sh", "-c", "setsid sleep 1008 & echo $!"];
    let Ran { app: launcher, .. } = core.call::<Run>(asked(&thread, &launcher)).await;
    let left = fs::read_to_string(&launcher.log).unwrap().trim().parse().unwrap();
    assert!(launcher.exit_code == Some(0) && runs(left), "{launcher:?}");
    let Ran { app, .. } = core.call::<Run>(asked(&thread, &["xmessage", "Until the end"])).await;
    let its = ThreadParams { thread_id: thread.id };
    let (one, two) = tokio::join!(core.client.call::<Stop>(&its), core.client.call::<Stop>(&its));
    assert!(!runs(app.pid) && desktops(&folder) == 0, "it says so once all of it ended");
    soon("so does what was left there", async || !runs(left)).await;
    assert!(one.unwrap().stopped && two.unwrap().stopped);
    assert!(!core.call::<Stop>(ThreadParams { thread_id: thread.id }).await.stopped);

    let Ran { app: launcher, .. } =
        core.call::<Run>(asked(&thread, &["sh", "-c", "setsid sleep 1010 & echo $!"])).await;
    let left = fs::read_to_string(&launcher.log).unwrap().trim().parse().unwrap();
    assert!(runs(left));
    core.stop().await;
    assert!(!runs(left), "it ends with Boite too");
}

#[tokio::test]
async fn a_desktop_that_loses_its_screen_is_none() {
    if !is_here(&["xmessage"]) {
        return;
    }
    let folder = Folder::new();
    let (core, thread) = begun(&folder).await;
    let Ran { app, session: first } = core.call::<Run>(asked(&thread, &["xmessage", "Until the end"])).await;
    let screen = fs::read_dir("/proc").unwrap().find_map(|process| {
        let process = process.ok()?;
        let line = fs::read_to_string(process.path().join("cmdline")).ok()?;
        let is_it = line.contains("-displayfd") && line.contains(&first.env["XAUTHORITY"]);
        is_it.then(|| process.file_name().into_string().ok()?.parse().ok())?
    });
    // One that this test started, by its number.
    let screen: i32 = screen.expect("the screen is a process");
    std::process::Command::new("kill").arg(screen.to_string()).status().unwrap();
    soon("the rest ends with it", async || {
        session(&core, thread.id).await.is_none() && !runs(app.pid) && desktops(&folder) == 0
    })
    .await;
    core.stop().await;
}

#[tokio::test]
async fn an_agent_has_a_desktop_from_its_shell() {
    if !is_here(&["xmessage", "dbus-send"]) {
        return;
    }
    let folder = Folder::new();
    let (mut core, thread) = begun(&folder).await;
    // The bus of the desktop starts what programs ask how their windows are read.
    let ping = "dbus-send --session --print-reply --dest=org.a11y.Bus / org.freedesktop.DBus.Peer.Ping";
    let names =
        "dbus-send --session --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.ListActivatableNames";
    let script = format!(
        "eval \"$(boite desktop env)\"\n{ping} && xmessage -timeout 1 Hello\necho ended $?\n\
         echo names $({names} | grep -c string)\nprintf 'no secret' | boite desktop type @e1 --stdin\n"
    );
    fs::write(Path::new(&thread.cwd).join("script"), script).unwrap();
    // In place of the tool, which is installed when it is not there: it says what it was asked, and where.
    let says = "#!/bin/sh\necho \"asked: $* on $DISPLAY\"\ncase $* in *--stdin) cat;; esac\nexit\n";
    install(&folder, says);
    let lines = [
        "boite desktop",
        "boite desktop snapshot",
        "boite desktop start --size 640x480",
        "boite desktop run xmessage It is there",
        "sh script",
        "boite desktop find --name Fine",
        "boite desktop type @e1 -- --help",
        "boite desktop mcp",
        "boite desktop stop",
    ];
    let prompt = lines.map(|line| format!("/run {line}")).join("\n");
    core.turn(thread.id, &prompt).await;
    let said = core.last_words(thread.id).await;
    for expected in [
        "backend: agent-desktop\ndesktop: not started\n",
        "no desktop yet: boite desktop run <app>",
        "640x480\napps: none\n",
        "xmessage It is there: running as pid ",
        "method return",
        "ended 0\n",
        // The bus itself and that of accessibility: nothing of the person starts on it, such as what keeps passwords.
        "names 2\n",
        "no secret",
        "asked: find --name Fine on :",
        "asked: type @e1 -- --help on :",
        "waits for a client",
        "desktop stopped\n",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    core.stop().await;
}

/// Puts files where those of `agent-desktop` are, as large as they are. The program is a script.
fn install(folder: &Folder, script: &str) {
    let bin = folder.data().join("tools/agent-desktop/1.4.1/package/bin");
    fs::create_dir_all(&bin).unwrap();
    let sizes = if cfg!(target_arch = "x86_64") { [1_958_880, 8_762_240] } else { [1_659_728, 7_025_400] };
    for (name, size) in ["agent-desktop-linux-clipboard-owner", "agent-desktop"].into_iter().zip(sizes) {
        fs::write(bin.join(name), script).unwrap();
        File::options().write(true).open(bin.join(name)).unwrap().set_len(size).unwrap();
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o700)).unwrap();
    }
}

#[tokio::test]
async fn a_tool_that_is_not_the_one_we_know_is_not_installed() {
    if !is_here(&[]) {
        return;
    }
    let (folder, internet) = (Folder::new(), Internet::new().await);
    // The one that is there was cut short, so it is brought again.
    install(&folder, "#!/bin/sh\n");
    let program = folder.data().join("tools/agent-desktop/1.4.1/package/bin/agent-desktop");
    fs::write(&program, "cut").unwrap();
    internet.put("registry.npmjs.org/agent-desktop/-/agent-desktop-1.4.1.tgz", vec![0; 19_206_529]);
    let mut core = internet.core(&folder).await;
    let thread = core.thread(&folder).await;
    let refused = core.client.call::<Tool>(&ThreadParams { thread_id: thread.id }).await.unwrap_err();
    assert!(refused.message.contains("hashes to"), "{}", refused.message);
    assert_eq!(refused.code, api::code::UNAVAILABLE, "an agent may go on with one of its own");
    let left: Vec<_> = fs::read_dir(folder.data().join("tools/agent-desktop")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");

    // An agent that has one of its own goes on with it.
    let own = folder.path().join("bin/agent-desktop");
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&own, "#!/bin/sh\necho \"mine: $*\"\n").unwrap();
    fs::set_permissions(&own, fs::Permissions::from_mode(0o700)).unwrap();
    core.turn(thread.id, "/run boite desktop start\n/run boite desktop click @e1").await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains("mine: click @e1\n"), "{said}");
    core.stop().await;
}

#[tokio::test]
async fn what_is_missing_is_said_with_what_brings_it() {
    let folder = Folder::new();
    let nowhere = folder.path().join("bin").to_string_lossy().into_owned();
    let core = Core::start_with(&folder, [("PATH", nowhere)]).await;
    let thread = core.thread(&folder).await;
    let its = ThreadParams { thread_id: thread.id };
    let DesktopSupport { support, missing } = core.call::<Status>(its).await.support;
    let (why, missing) = (support.reason.unwrap(), missing.unwrap());
    assert!(!support.available && missing[..2] == ["xvfb", "dbus-daemon"], "{missing:?}");
    assert!(why.starts_with("missing xvfb, dbus-daemon, ") && why.contains("apt install xvfb dbus-daemon "), "{why}");
    let refused = core.client.call::<Run>(&asked(&thread, &["xmessage", "It is there"])).await.unwrap_err();
    assert!(refused.message.contains(&why), "{}", refused.message);
    assert!(!core.call::<Stop>(its).await.stopped && desktops(&folder) == 0);
    core.stop().await;
}

#[tokio::test]
async fn a_desktop_that_still_starts_is_stopped_as_another_is() {
    if !is_here(&[]) {
        return;
    }
    let folder = Folder::new();
    let [bin, began, go] = ["bin", "began", "go"].map(|name| folder.path().join(name));
    let real = host::locate("Xvfb").unwrap();
    let late = format!(
        "#!/bin/sh\necho $$ >> {}\nuntil [ -e {} ]; do sleep 0.02; done\nexec {} \"$@\"\n",
        began.display(),
        go.display(),
        real.display()
    );
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("Xvfb"), late).unwrap();
    fs::set_permissions(bin.join("Xvfb"), fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:{}", bin.display(), env::var("PATH").unwrap());
    let core = Core::start_with(&folder, [("PATH", path)]).await;
    let thread = core.thread(&folder).await;
    let (its, start) =
        (ThreadParams { thread_id: thread.id }, StartParams { thread_id: thread.id, width: None, height: None });
    let begins = async |times: usize| {
        soon("the screen begins", async || fs::read_to_string(&began).is_ok_and(|all| all.lines().count() == times))
            .await;
    };
    let goes = async || {
        // Whoever stopped it was heard before this is answered.
        core.call::<Status>(its).await;
        fs::write(&go, "").unwrap();
    };

    let (started, (stopped, ())) = join!(core.client.call::<Start>(&start), async {
        begins(1).await;
        join!(core.call::<Stop>(its), goes())
    });
    assert!(started.is_ok() && stopped.stopped, "{started:?} {stopped:?}");
    assert!(session(&core, thread.id).await.is_none() && desktops(&folder) == 0);

    fs::remove_file(&go).unwrap();
    let archive = ArchiveParams { thread_id: thread.id, archived: Some(true), only_if_idle: false };
    let (started, _) = join!(core.client.call::<Start>(&start), async {
        begins(2).await;
        core.call::<Archive>(archive).await;
        fs::write(&go, "").unwrap();
    });
    let refused = started.unwrap_err().message;
    assert!(refused.contains("archived"), "{refused}");
    soon("nothing of it is left", async || {
        let all = fs::read_to_string(&began).unwrap();
        desktops(&folder) == 0 && !all.lines().any(|pid| runs(pid.parse().unwrap()))
    })
    .await;
    core.stop().await;
}
