//! What agents may not do to the machine of a person. Windows lets one program see to that for another.
#![cfg(windows)]

use crate::core::{Core, Folder, PATIENCE, soon};
use api::{resources::MemoryState, trace};
use host::{Bounds, Child, Host, News, Output, Spec};
use std::{env, path::Path, time::Duration};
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
    let folder = Folder::new();
    let (host, mut notes) = holding(&folder, Bounds { each: Some(400 << 20), ..Bounds::default() }).await;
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
    assert_eq!(news(&mut notes).await, News::Refused { whose: "agent".into(), all: false });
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
    let cap = serde_json::json!({ "threadMemoryCapMb": 400 });
    core.call::<api::settings::Set>(cap.as_object().unwrap().clone()).await;
    let hog = folder.path().join("hog.ps1");
    std::fs::write(&hog, "try { $held = [byte[]]::new(800MB) } catch { 'no' }; Start-Sleep 5").unwrap();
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
