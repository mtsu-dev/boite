//! What agents may not do to the machine of a person. Windows lets one program see to that for another.
#![cfg(windows)]

use crate::{
    core::{Core, Folder, PATIENCE, soon},
    mcp::Agent,
};
use api::{resources::MemoryState, trace};
use host::{Bounds, Child, Host, News, Output, Spec};
use serde_json::json;
use std::{env, fs, path::Path, time::Duration};
use tokio::{
    sync::mpsc::UnboundedReceiver,
    time::{sleep, timeout},
};

/// A host that holds its agents to this, and what it says of them.
async fn holding(folder: &Folder, bounds: Bounds) -> (Host, UnboundedReceiver<News>) {
    let (host, _) = Host::connect(folder.path(), Path::new(env!("CARGO_BIN_EXE_boite"))).await.unwrap();
    let notes = host.notes();
    host.bound(bounds);
    (host, notes)
}

/// Runs this, as an agent or as what a person started.
fn start(host: &Host, agent: Option<&str>, script: &str) -> Child {
    let args = ["-NoProfile", "-STA", "-Command", script].map(String::from).to_vec();
    let spec = Spec { program: "powershell".into(), args, agent: agent.map(String::from), ..Spec::default() };
    host.spawn(Host::new_child().unwrap(), spec)
}

async fn news(notes: &mut UnboundedReceiver<News>) -> News {
    timeout(PATIENCE, notes.recv()).await.expect("it is said").unwrap()
}

/// A window that takes the keyboard as it appears, as those of most programs do.
const WINDOW: &str = "Add-Type -AssemblyName System.Windows.Forms
$form = [System.Windows.Forms.Form]::new()
$form.Text = 'Seen by nobody'
$form.Add_Shown({ $form.Activate() })
[System.Windows.Forms.Application]::Run($form)";

#[tokio::test]
async fn a_window_of_an_agent_goes_behind_that_of_a_person() {
    if env::var_os("CI").is_none() {
        eprintln!("skipped: it shows a window, which is for a machine nobody sits at");
        return;
    }
    let folder = Folder::new();
    let (host, mut notes) = holding(&folder, Bounds { behind: true, silent: true, ..Bounds::default() }).await;
    let both = [None, Some("agent")].map(|agent| start(&host, agent, WINDOW));
    let News::Pushed { whose, title, .. } = news(&mut notes).await else { panic!("a window first") };
    assert_eq!((whose.as_str(), title.as_str()), ("agent", "Seen by nobody"));
    both.iter().for_each(|child| child.kill(Duration::ZERO));
    host.stop().await;
}

#[tokio::test]
async fn an_agent_is_refused_more_memory_than_it_may_use() {
    let most = Some(400 << 20);
    for all in [false, true] {
        let bounds = Bounds { each: most.filter(|_| !all), all: most.filter(|_| all), ..Bounds::default() };
        let folder = Folder::new();
        let (host, mut notes) = holding(&folder, bounds).await;
        let asks = "try { $held = [byte[]]::new(600MB); 'it is given' } catch { 'it is refused' }";
        for (agent, wanted) in [(None, "it is given"), (Some("agent"), "it is refused")] {
            let (mut child, mut said) = (start(&host, agent, asks), String::new());
            loop {
                match timeout(PATIENCE, child.next()).await.expect("it ends") {
                    Output::Wrote { bytes, .. } => said += std::str::from_utf8(&bytes).unwrap(),
                    Output::Exited(_) | Output::Lost(_) => break,
                    _ => {}
                }
            }
            assert_eq!(said.trim(), wanted);
        }
        assert_eq!(news(&mut notes).await, News::Refused { whose: "agent".into(), all });
        host.stop().await;
    }
}

/// What a test suite does to the programs it started: it ends the job it put them in.
const NESTED: &str = "$jobs = Add-Type -PassThru -Name Jobs -MemberDefinition '
[DllImport(\"kernel32\")] public static extern IntPtr CreateJobObjectW(IntPtr a, IntPtr b);
[DllImport(\"kernel32\")] public static extern int AssignProcessToJobObject(IntPtr job, IntPtr process);
[DllImport(\"kernel32\")] public static extern int TerminateJobObject(IntPtr job, uint code);'
$job = $jobs::CreateJobObjectW([IntPtr]::Zero, [IntPtr]::Zero)
$ping = Start-Process ping -ArgumentList '-n 1002 127.0.0.1' -PassThru -NoNewWindow
$null = $jobs::AssignProcessToJobObject($job, $ping.Handle)
while (!(Test-Path $env:ENDS)) { Start-Sleep -Milliseconds 50 }
$null = $jobs::TerminateJobObject($job, 9)
Start-Sleep 1000";

#[tokio::test]
async fn a_process_that_a_job_of_an_agent_ends_is_seen_to_end() {
    let folder = Folder::new();
    let (host, _notes) = holding(&folder, Bounds::default()).await;
    let ends = folder.path().join("ends");
    let agent = start(&host, Some("agent"), &NESTED.replace("$env:ENDS", &format!("'{}'", ends.display())));
    let ping = async || {
        let inside = host.measure(vec![agent.id]).await.remove(0).inside;
        inside.into_iter().find(|one| one.program.to_lowercase().ends_with("ping.exe"))
    };
    soon("it runs", async || ping().await.is_some_and(|ping| ping.ended.is_none())).await;
    fs::write(ends, "").unwrap();
    let mut code = None;
    soon("it ended", async || {
        code = ping().await.and_then(|ping| ping.ended).map(|ended| ended.code);
        code.is_some()
    })
    .await;
    assert_eq!(code, Some(9));
    assert!(ping().await.is_none(), "that is told once");
    agent.kill(Duration::ZERO);
    host.stop().await;
}

#[tokio::test]
async fn agents_leave_the_processors_to_everybody_else() {
    let folder = Folder::new();
    let (host, mut notes) = holding(&folder, Bounds { busy: Some(5), ..Bounds::default() }).await;
    let agent = start(&host, Some("agent"), "while ($true) {}");
    let mut percent = vec![];
    for _ in 0..4 {
        sleep(Duration::from_secs(1)).await;
        percent.extend(host.measure(vec![]).await.into_iter().map(|measure| measure.load.cpu_percent));
    }
    // The tests beside it may take all there is for a second, and leave it nothing.
    let (some, all) = (percent.iter().any(|one| *one > 0.1), percent[1..].iter().all(|one| *one < 8.0));
    assert!(some && all, "{percent:?}");
    host.bound(Bounds::default());
    let free = async || {
        sleep(Duration::from_secs(1)).await;
        host.measure(vec![]).await.remove(0).load.cpu_percent
    };
    // The machine may be busy with other tests just then.
    soon("it may take what it wants again", async || free().await > 10.0).await;
    assert!(notes.try_recv().is_err(), "and nobody hears of any of that");
    agent.kill(Duration::ZERO);
    host.stop().await;
}

#[tokio::test]
async fn what_an_agent_left_with_nobody_above_it_is_ended() {
    let folder = Folder::new();
    let (host, mut notes) = holding(&folder, Bounds::default()).await;
    let leaves = "cmd /c 'start /b ping -n 1000 127.0.0.1 >nul'; ping -n 1001 127.0.0.1";
    let agent = start(&host, Some("agent"), leaves);
    let told = async {
        loop {
            sleep(Duration::from_secs(1)).await;
            host.tidy(agent.id);
            if let Ok(news) = notes.try_recv() {
                return news;
            }
        }
    };
    let told = timeout(PATIENCE, told).await.expect("it is told");
    let News::Tidied { whose, program, .. } = told else { panic!("{told:?}") };
    assert!(whose == "agent" && program.to_lowercase().ends_with("ping.exe"), "{program}");
    let inside = host.measure(vec![agent.id]).await.remove(0).inside;
    let pings = inside.iter().filter(|one| one.ended.is_none()).filter_map(|one| one.line.as_deref());
    let pings: Vec<_> = pings.filter(|line| line.contains("127.0.0.1") && !line.contains("start")).collect();
    assert!(matches!(&*pings, [one] if one.contains("1001")), "what it still waits for stays: {pings:?}");
    agent.kill(Duration::ZERO);
    host.stop().await;
}

#[tokio::test]
async fn an_agent_hears_why_it_was_refused_memory() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let cap = json!({ "threadMemoryCapMb": 400 });
    core.call::<api::settings::Set>(cap.as_object().unwrap().clone()).await;
    let hog = folder.path().join("hog.ps1");
    fs::write(&hog, "try { $held = [byte[]]::new(800MB) } catch { 'no' }; Start-Sleep 5").unwrap();
    let run = format!("/alone\n/run powershell -NoProfile -ExecutionPolicy Bypass -File {}", hog.display());
    let turn = core.prompt(thread.id, &run).await;
    let told = core.hear::<trace::MemoryEvent>(|it| it.what != trace::MemoryNews::Pressure).await;
    let wanted = (trace::MemoryNews::ThreadCap, Some(thread.id), MemoryState::Critical);
    assert_eq!((told.what, told.thread_id, told.state), wanted);
    core.finished(turn.id).await;
    core.turn(thread.id, "and now?").await;
    let said = core.last_words(thread.id).await;
    assert!(
        said.contains("[Boite memory guard] An allocation was refused") && said.trim().ends_with("and now?"),
        "{said}"
    );
    core.stop().await;
}

/// More than an agent may have here. How a program stands with the processors would not tell: it has that of whoever
/// started it, and a machine may start its tests low.
const ASKS: &str = "try { [byte[]]::new(800MB).Length } catch { 'refused' }";

/// A server that writes down what it was given, and greets whoever does. It names no command: in a home where it never
/// ran, PowerShell first reads all the modules of the machine to find one, which can take a minute.
const HELD: &str = r#"[IO.File]::WriteAllText($env:LOG, ASKS)
while ($null -ne ($line = [Console]::In.ReadLine())) {
    if ($line -notmatch '"id":(\d+)') { continue }
    $result = '{"protocolVersion":"2025-06-18","capabilities":{}}'
    [Console]::Out.WriteLine('{"jsonrpc":"2.0","id":' + $Matches[1] + ',"result":' + $result + '}')
}"#;

/// Its windows and its sound are held with it, for one flag brings all of them.
#[tokio::test]
async fn what_boite_starts_for_an_agent_is_held_as_the_agent_is() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    core.ask::<api::settings::Set>(json!({ "threadMemoryCapMb": 400 })).await;
    let thread = core.thread(&folder).await;
    let (script, log) = (folder.path().join("held.ps1"), folder.path().join("held.log"));
    fs::write(&script, HELD.replace("ASKS", &format!("$({ASKS})"))).unwrap();
    let words = json!(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script]);
    let server = json!({ "name": "Held", "transport": "stdio", "command": "powershell", "args": words,
        "scope": "global", "projectIds": [], "enabled": true, "env": { "LOG": log } });
    core.ask::<api::mcp::Save>(server).await;
    let agent = Agent::new(&mut core, thread.id).await;
    let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {} });
    let answer = agent.ask("held", "initialize", hello).await;
    let given = fs::read_to_string(&log).unwrap_or_default();
    assert_eq!(given.trim(), "refused", "{answer}");

    let words = ["powershell", "-NoProfile", "-Command", ASKS];
    let asked = json!({ "threadId": thread.id, "command": words, "cwd": thread.cwd });
    let program = core.ask::<api::desktop::Run>(asked).await.app;
    let mut said = String::new();
    let says = async || {
        said = fs::read_to_string(&program.log).unwrap();
        !said.trim().is_empty()
    };
    soon("a program of its desktop says what it was given", says).await;
    assert_eq!(said.trim(), "refused");
    core.stop().await;
}

/// Its number is that of the task manager of the system. The limits count what it asked for, touched or not.
#[tokio::test]
async fn what_an_agent_asked_for_and_never_touched_is_not_shown() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let hog = folder.path().join("hog.ps1");
    fs::write(&hog, "$held = [byte[]]::new(800MB); Start-Sleep 1004").unwrap();
    let run = format!("/run powershell -NoProfile -ExecutionPolicy Bypass -File {}", hog.display());
    let turn = core.prompt(thread.id, &run).await;
    let counted = async || core.call::<api::resources::Memory>(api::Empty {}).await.agent_bytes;
    soon("it asked for all of it", async || counted().await > 800 << 20).await;
    let all = core.call::<api::resources::List>(api::Empty {}).await;
    let shown = all.iter().find(|one| one.thread_id == thread.id).unwrap().load.memory_bytes;
    assert!((1 << 20..600 << 20).contains(&shown), "{shown}");
    core.call::<api::resources::KillTree>(api::threads::ThreadParams { thread_id: thread.id }).await;
    core.finished(turn.id).await;
    core.stop().await;
}
