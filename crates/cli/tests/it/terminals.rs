//! The shells beside a conversation. They are those of this machine: Unix has at least `sh`, and Windows PowerShell.

use crate::core::{Core, Folder, runs, soon};
use api::{
    ThreadId,
    messages::{Completed, Message, Part, ToolStatus},
    terminals::{self, OpenParams, Printed, RunParams, RunStopParams, TerminalId, TerminalParams, TerminalState},
    threads::{Archive, ArchiveParams},
};
use serde_json::json;
use std::time::{Duration, Instant};

/// What is typed into either: nothing of what it prints is in it, for a terminal shows both.
struct Typed {
    keep: &'static str,
    /// Prints more than comes in one piece.
    long: &'static str,
    kept: &'static str,
    /// Runs until somebody ends it, and prints `runs` once it does.
    endless: &'static str,
    runs: &'static str,
    /// Prints the number of a process that hears of no polite end.
    deaf: &'static str,
    print_and_fail: &'static str,
    /// Leaves something that runs and holds its output.
    leaves: &'static str,
    /// Prints the conversation it is in.
    place: &'static str,
    /// The `one` a shell keeps among its commands.
    one: &'static str,
}

#[cfg(unix)]
const TYPED: Typed = Typed {
    keep: "kept=still; echo be''fore; stty size\r",
    long: "i=0; while [ $i -lt 400 ]; do echo line $i; i=$((i+1)); done; echo la''st\r",
    kept: "echo $kept there; stty size\r",
    // The program says itself that it runs: a Ctrl+C that comes as a shell only begins one ends neither.
    endless: "sh -c 'echo ru\"\"ns; exec sleep 1000'\r",
    runs: "runs",
    // In the background, so that the wait is for its end and not for its output. The old bash of macOS takes a `!` with
    // no space after it for a line of its history.
    deaf: "(trap '' HUP TERM; sleep 1000) & echo pid=$! '.'\r",
    print_and_fail: "echo one; echo two >&2; exit 4",
    leaves: "sleep 1000 &",
    place: "echo $BOITE_THREAD_ID$BOITE_AGENT_TOKEN",
    one: "echo o''ne",
};
#[cfg(windows)]
const TYPED: Typed = Typed {
    keep: "$kept = 'still'; \"be$('')fore\"; $s = $Host.UI.RawUI.WindowSize; \"$($s.Height) $($s.Width)\"\r",
    long: "1..400 | % { \"line $_\" }; \"la$('')st\"\r",
    kept: "\"$kept there\"; $s = $Host.UI.RawUI.WindowSize; \"$($s.Height) $($s.Width)\"\r",
    // PowerShell gives up on a program that it only begins as Ctrl+C comes, and leaves it: ping itself says that it runs.
    endless: "ping -t 127.0.0.1\r",
    runs: "TTL=",
    deaf: "\"pid=$((Start-Process -PassThru -NoNewWindow ping '-n 1000 127.0.0.1').Id).\"\r",
    print_and_fail: "echo one; [Console]::Error.WriteLine('two'); exit 4",
    leaves: "Start-Process -NoNewWindow ping '-n 1000 127.0.0.1'",
    place: "echo $env:BOITE_THREAD_ID$env:BOITE_AGENT_TOKEN",
    one: "echo o$('')ne",
};

/// What a shell prints once it waits for a command: PowerShell marks it.
const PROMPT: &str = if cfg!(windows) { "\x1b]133;D" } else { "$ " };

/// A core whose shells have nothing of the person who runs this.
async fn start(folder: &Folder) -> Core {
    start_in(folder, "/bin/sh").await
}

async fn start_in(folder: &Folder, shell: &str) -> Core {
    let home = folder.path().to_string_lossy().into_owned();
    let history = folder.path().join("history.txt").to_string_lossy().into_owned();
    let own = [("SHELL", shell.into()), ("HOME", home), ("PS1", "$ ".into()), ("BOITE_TERMINAL_HISTORY", history)];
    Core::start_with(folder, own).await
}

async fn open(core: &Core, thread_id: ThreadId, cols: u16) -> TerminalState {
    core.call::<terminals::Open>(OpenParams { thread_id, cols, rows: 24, terminal_id: None }).await
}

async fn write(core: &Core, id: TerminalId, data: &str) {
    core.call::<terminals::Write>(terminals::WriteParams { id, data: data.into() }).await;
}

/// What a shell prints up to and with `wanted`.
async fn until(core: &mut Core, wanted: &str) -> String {
    let mut text = String::new();
    core.hear::<Printed>(|event| {
        text += &event.data;
        text.contains(wanted)
    })
    .await;
    text
}

#[tokio::test]
async fn a_shell_outlives_its_core_with_its_screen() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let shell = open(&core, thread, 80).await;
    write(&core, shell.id, TYPED.keep).await;
    until(&mut core, "24 80\r\n").await;
    write(&core, shell.id, TYPED.long).await;
    until(&mut core, "last").await;
    core.crash().await;

    let mut core = start(&folder).await;
    let shell = open(&core, thread, 100).await;
    assert!(shell.output.contains("last"), "whoever comes first sees all of it: {:?}", shell.output);
    write(&core, shell.id, TYPED.kept).await;
    let after = until(&mut core, "24 100\r\n").await;
    assert!(after.contains("still there\r\n"), "the same shell, which kept what it knew: {after:?}");
    let again = open(&core, thread, 100).await;
    assert!(again.output.contains("before\r\n") && again.output.contains("still there"), "{:?}", again.output);

    write(&core, shell.id, "exit 3\r").await;
    let exited = core.hear::<terminals::Exited>(|_| true).await;
    assert_eq!((exited.id, exited.exit_code), (shell.id, Some(3)));
    assert!(core.call::<terminals::List>(api::threads::ThreadParams { thread_id: thread }).await.is_empty());
    core.stop().await;
}

#[tokio::test]
async fn ctrl_c_ends_what_runs_in_a_shell() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let shell = open(&core, thread, 80).await;
    write(&core, shell.id, TYPED.endless).await;
    until(&mut core, TYPED.runs).await;
    write(&core, shell.id, "\x03").await;
    // What is typed before the prompt is back goes with what was ended.
    until(&mut core, PROMPT).await;
    write(&core, shell.id, &format!("{}\r", TYPED.one)).await;
    until(&mut core, "one").await;
    core.stop().await;
}

/// What runs there reads nothing, and the host keeps what is typed until somebody does. The console of Windows takes it.
#[cfg(unix)]
#[tokio::test]
async fn a_shell_that_reads_nothing_does_not_fill_the_memory() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let shell = open(&core, thread, 80).await;
    write(&core, shell.id, TYPED.endless).await;
    until(&mut core, TYPED.runs).await;
    let typed = format!("{}\n", "x".repeat(1023)).repeat(1024);
    for _ in 0..40 {
        write(&core, shell.id, &typed).await;
    }
    until(&mut core, "nothing in this terminal reads it").await;
    // A shell would run the end of a text without its middle, and Ctrl+C gets there all the same.
    write(&core, shell.id, "touch left\n").await;
    write(&core, shell.id, "\x03").await;
    until(&mut core, PROMPT).await;
    write(&core, shell.id, &format!("{}\r", TYPED.one)).await;
    let after = until(&mut core, "one").await;
    assert!(!after.contains("xx"), "the shell ran what was typed to the other: {after:?}");
    assert!(!folder.path().join("project/left").exists());
    core.stop().await;
}

/// As in any terminal: `npm run dev &`, then `exit`.
#[cfg(unix)]
#[tokio::test]
async fn what_a_person_left_in_the_background_goes_on() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let shell = open(&core, thread, 80).await;
    // The second is in the group of the shell, which leaves with a signal to it. A space after each `!`, for macOS.
    write(&core, shell.id, "sleep 1007 & echo pid=$! $(nohup sleep 1009 > /dev/null 2>&1 & echo $! ) '.'\r").await;
    let text = until(&mut core, " .\r\n").await;
    let mut pids = text.rsplit_once("pid=").unwrap().1.split(' ').map_while(|pid| pid.parse().ok());
    let (job, inner) = (pids.next().unwrap(), pids.next().unwrap());
    // Until then that signal ends it too, and a busy machine takes its time.
    soon("nohup has given way to what it runs", async || crate::core::told(inner, "-ocommand=").starts_with("sleep"))
        .await;
    write(&core, shell.id, "exit 3\r").await;
    let asked = Instant::now();
    assert_eq!(core.hear::<terminals::Exited>(|_| true).await.exit_code, Some(3));
    assert!(asked.elapsed() < Duration::from_secs(60), "nobody waits for what is left");
    assert!(runs(job) && runs(inner));
    core.stop().await;
    assert!(runs(job), "the shell gave it a group of its own: it outlives Boite as well");
    assert!(std::process::Command::new("kill").arg(job.to_string()).status().unwrap().success());
    soon("what is in a group of Boite ends with it", async || !runs(inner)).await;
}

/// Its tab goes once the shell is gone. The fastest of three: the machine may be busy with other tests.
#[tokio::test]
async fn a_terminal_closes_at_once() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let mut waits = vec![];
    for _ in 0..3 {
        let shell = open(&core, thread, 80).await;
        write(&core, shell.id, TYPED.endless).await;
        until(&mut core, TYPED.runs).await;
        let asked = Instant::now();
        core.call::<terminals::Close>(TerminalParams { id: shell.id }).await;
        waits.push(asked.elapsed());
    }
    assert!(waits.iter().min() < Some(&Duration::from_millis(1500)), "{waits:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_closed_terminal_takes_what_it_started_with_it() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let shell = open(&core, thread, 80).await;
    let params = OpenParams { thread_id: thread, cols: 80, rows: 24, terminal_id: Some("term-2".into()) };
    let second = core.call::<terminals::Open>(params).await;
    assert_eq!(second.id.to_string(), format!("terminal:{thread}:term-2"));
    for name in ["term-17", "term-1", "term-02", "foo"] {
        let asked = json!({ "threadId": thread, "cols": 80, "rows": 24, "terminalId": name });
        let refused = core.refused::<terminals::Open>(asked).await.message;
        assert!(refused.starts_with("terminalId must be term-2 to term-16"), "{refused}");
    }

    write(&core, shell.id, TYPED.deaf).await;
    // On Windows that process prints there too, and may do so before the line of its number ends.
    let (mut text, mut pid) = (String::new(), None);
    core.hear::<Printed>(|event| {
        text += &event.data;
        let mut numbers = text.split("pid=").filter_map(|after| after.split_once([' ', '.']));
        pid = numbers.find_map(|(number, _)| number.parse().ok());
        pid.is_some()
    })
    .await;
    let pid = pid.unwrap();
    assert!(runs(pid));
    core.call::<terminals::Close>(TerminalParams { id: shell.id }).await;
    assert!(!runs(pid), "{pid} is still there");
    // Every window hears of it, for each may show its tab.
    assert_eq!(core.hear::<terminals::Exited>(|_| true).await.id, shell.id);
    let left = core.call::<terminals::List>(api::threads::ThreadParams { thread_id: thread }).await;
    assert_eq!(left.iter().map(|shell| shell.id).collect::<Vec<_>>(), [second.id]);
    let late = core.refused::<terminals::Write>(json!({ "id": shell.id, "data": "x" })).await;
    assert_eq!(late.message, format!("no terminal is running as {}", shell.id));
    open(&core, thread, 80).await;
    core.call::<terminals::Close>(TerminalParams { id: shell.id }).await;
    assert_eq!(core.hear::<terminals::Exited>(|_| true).await.id, shell.id);

    // One that is put away leaves nothing running either.
    core.call::<Archive>(ArchiveParams { thread_id: thread, archived: None, only_if_idle: false }).await;
    assert_eq!(core.hear::<terminals::Exited>(|_| true).await.id, second.id);
    core.stop().await;
}

#[tokio::test]
async fn a_command_of_the_composer_becomes_a_message() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread_id = core.thread(&folder).await.id;
    let run = |command: &str| RunParams { thread_id, command: command.into() };
    let early = core.client.call::<terminals::Run>(&run("true")).await.unwrap_err();
    assert!(early.message.contains("first message"), "{early:?}");
    core.turn(thread_id, "hello").await;

    let printed = core.call::<terminals::Run>(run(TYPED.print_and_fail)).await;
    // The shell is gone at once, and what it left prints until somebody stops it.
    let endless = core.call::<terminals::Run>(run(TYPED.leaves)).await;
    core.hear::<Completed>(|event| event.message_id == printed.message_id).await;
    let placed = core.call::<terminals::Run>(run(TYPED.place)).await;
    core.hear::<Completed>(|event| event.message_id == placed.message_id).await;
    let stop = RunStopParams { thread_id, run_id: endless.run_id };
    assert!(core.call::<terminals::RunStop>(stop).await.stopped);
    core.hear::<Completed>(|event| event.message_id == endless.message_id).await;

    let messages = core.messages(thread_id).await;
    let tool = |message: &Message| match message.parts[0].read().unwrap() {
        Part::Tool(tool) => tool,
        other => panic!("{other:?}"),
    };
    // Each has its place once it ends.
    let [.., first, second, third] = &*messages else { panic!("three messages") };
    let (first, second, third) = (tool(first), tool(second), tool(third));
    let output = first.output.unwrap();
    // Of two pipes, either may be read first, and PowerShell writes the end of a line on its own.
    assert!(["onetwo", "twoone"].contains(&&*output.split_whitespace().collect::<String>()), "{output:?}");
    assert_eq!((first.status, first.exit_code), (ToolStatus::Error, Some(4)));
    assert_eq!(second.output.unwrap().trim(), thread_id.to_string(), "`boite` in it speaks of this conversation");
    assert_eq!((third.exit_code, third.user_run.unwrap().stopped.as_deref()), (None, Some("user")));

    for _ in 0..4 {
        core.call::<terminals::Run>(run("sleep 1000")).await;
    }
    let full = core.client.call::<terminals::Run>(&run("sleep 1000")).await.unwrap_err();
    // The composer waits for one to end, and tries again.
    assert_eq!(full.data.unwrap()["field"], "running");
    core.stop().await;
}

#[tokio::test]
async fn a_shell_marks_its_prompts_and_keeps_its_commands() {
    let folder = Folder::new();
    let mut core = start_in(&folder, "/bin/bash").await;
    let thread = core.thread(&folder).await.id;
    let shell = open(&core, thread, 80).await;
    // On macOS it is a login shell, which reads no file of ours.
    assert_eq!(shell.shell.integrated, !cfg!(target_os = "macos"));
    if !shell.shell.integrated {
        return core.stop().await;
    }
    write(&core, shell.id, &format!("{}\r", TYPED.one)).await;
    // The prompt after it comes once the command is saved.
    let mut text = shell.output;
    core.hear::<Printed>(|event| {
        text += &event.data;
        text.split_once("one\r\n").is_some_and(|(_, rest)| rest.contains("\x1b]133;B"))
    })
    .await;
    let history = core.call::<terminals::History>(TerminalParams { id: shell.id }).await;
    assert_eq!(history.commands, [TYPED.one]);
    core.stop().await;
}

/// A desktop starts what a person clicks on without a language.
#[cfg(unix)]
#[tokio::test]
async fn a_shell_prints_every_letter_where_nothing_names_a_language() {
    for (named, kept) in [("", "UTF-8."), ("C", "=.")] {
        let folder = Folder::new();
        let env = [("SHELL", "/bin/sh"), ("PS1", "$ "), ("LANG", ""), ("LC_ALL", ""), ("LC_CTYPE", named)];
        let mut core = Core::start_with(&folder, env.map(|(name, value)| (name, value.into()))).await;
        let thread = core.thread(&folder).await.id;
        let shell = open(&core, thread, 80).await;
        write(&core, shell.id, "echo la''ng=$LANG'.'\r").await;
        let text = until(&mut core, ".\r\n").await;
        assert!(text.contains("lang=") && text.contains(&format!("{kept}\r\n")), "{text:?}");
        core.stop().await;
    }
}
