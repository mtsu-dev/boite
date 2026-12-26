//! What a person does on the machine comes before what an agent does.

use crate::core::{Core, Folder, PATIENCE};
use host::{Host, Output, Spec};
use std::{path::Path, process::Command};
use tokio::time::timeout;

/// What says how the system ranks whoever runs it.
#[cfg(windows)]
const RANK: (&str, [&str; 2]) = ("powershell", ["-Command", "(Get-Process -Id $PID).PriorityClass"]);
#[cfg(unix)]
const RANK: (&str, [&str; 2]) = ("sh", ["-c", "ps -o nice= -p $$"]);

async fn rank(host: &Host, agent: Option<&str>) -> String {
    let (program, args) = RANK;
    let args = args.map(String::from).to_vec();
    let spec = Spec { program: program.into(), args, agent: agent.map(String::from), ..Spec::default() };
    let (mut child, mut said) = (host.spawn(Host::new_child().unwrap(), spec), String::new());
    loop {
        match timeout(PATIENCE, child.next()).await.expect("it ends") {
            Output::Wrote { bytes, .. } => said += std::str::from_utf8(&bytes).unwrap(),
            Output::Exited(_) | Output::Lost(_) => return said.trim().into(),
            _ => {}
        }
    }
}

#[tokio::test]
async fn an_agent_ranks_below_the_programs_of_a_person() {
    let folder = Folder::new();
    let (host, _) = Host::connect(folder.path(), Path::new(env!("CARGO_BIN_EXE_boite"))).await.unwrap();
    // Whoever runs this may have put it behind everything else already.
    let own = Command::new(RANK.0).args(RANK.1).output().unwrap().stdout;
    let own = str::from_utf8(&own).unwrap().trim();
    assert_eq!(rank(&host, None).await, own);
    let agent =
        if cfg!(windows) { "BelowNormal".into() } else { (own.parse::<i32>().unwrap() + 10).min(19).to_string() };
    assert_eq!(rank(&host, Some("agent")).await, agent);
    host.stop().await;
}

/// A desktop gives each program a group of its own, and then the weight of the group is what counts. Whoever stops the
/// one of Boite stops its agents too.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn agents_are_in_the_background_of_a_desktop_and_end_with_boite() {
    use crate::core::{runs, soon};
    use std::fs;
    if !Command::new("systemctl").args(["--user", "show-environment"]).output().is_ok_and(|it| it.status.success()) {
        return eprintln!("skipped: whoever runs this has no systemd");
    }
    let folder = Folder::new();
    let boite = env!("CARGO_BIN_EXE_boite");
    let words = ["--user", "--scope", "--quiet", "--collect", "--slice=app.slice", boite, "core", "--port", "0"];
    let mut core = Core::called(Path::new("systemd-run"), &folder, &words, []).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/shell cat /proc/self/cgroup\n/ask forever?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains("/background.slice/boite-agents-"), "{said}");

    let agent = core.call::<api::resources::List>(api::Empty {}).await[0].live[0].pid;
    let groups = fs::read_to_string(format!("/proc/{}/cgroup", core.pid())).unwrap();
    let scope = groups.trim().rsplit('/').next().unwrap();
    let own =
        said.split('/').find_map(|part| part.split_whitespace().next().filter(|it| it.starts_with("boite-agents-")));
    let shown = Command::new("systemctl").args(["--user", "show", own.unwrap(), "--property=Before"]).output().unwrap();
    let last = String::from_utf8(shown.stdout).unwrap();
    assert!(last.contains(scope), "when all goes down, Boite does before its agents: {last}");
    assert!(Command::new("systemctl").args(["--user", "stop", scope]).status().unwrap().success(), "{groups}");
    core.crash().await;
    soon("its agent is gone too", async || !runs(agent)).await;
}
