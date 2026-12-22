//! The shells beside a conversation. They are those of this machine, which on Unix has at least `sh`.
#![cfg(unix)]

use crate::core::{Core, Folder};
use api::{
    ThreadId,
    messages::{Completed, Message, Part, ToolStatus},
    terminals::{self, OpenParams, Printed, RunParams, RunStopParams, TerminalId, TerminalParams, TerminalState},
    threads::{Archive, ArchiveParams},
};

/// A core whose shells are `sh` with nothing of the person who runs this.
async fn start(folder: &Folder) -> Core {
    let home = folder.path().to_string_lossy().into_owned();
    Core::start_with(folder, [("SHELL", "/bin/sh".into()), ("HOME", home), ("PS1", "$ ".into())]).await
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
    write(&core, shell.id, "kept=still; echo be''fore; stty size\n").await;
    until(&mut core, "24 80\r\n").await;
    core.crash().await;

    let mut core = start(&folder).await;
    let shell = open(&core, thread, 100).await;
    if !shell.output.contains("24 80\r\n") {
        until(&mut core, "24 80\r\n").await;
    }
    write(&core, shell.id, "echo $kept there; stty size\n").await;
    let after = until(&mut core, "24 100\r\n").await;
    assert!(after.contains("still there\r\n"), "the same shell, which kept what it knew: {after:?}");
    let again = open(&core, thread, 100).await;
    assert!(again.output.contains("before\r\n") && again.output.contains("still there"), "{:?}", again.output);

    write(&core, shell.id, "exit 3\n").await;
    let exited = core.hear::<terminals::Exited>(|_| true).await;
    assert_eq!((exited.id, exited.exit_code), (shell.id, Some(3)));
    assert!(core.call::<terminals::List>(terminals::ListParams { thread_id: thread }).await.is_empty());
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

    // Deaf to the polite signal, and in a file so that the wait is for its end and not for its output.
    write(&core, shell.id, "(trap '' HUP TERM; sleep 1000) & echo pid=$!.\n").await;
    let text = until(&mut core, ".\r\n").await;
    let pid = text.rsplit("pid=").next().unwrap().split('.').next().unwrap().to_string();
    core.call::<terminals::Close>(TerminalParams { id: shell.id }).await;
    let alive = std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| !line.is_empty());
    assert!(!alive, "{pid} is still there");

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
    let turn = core.prompt(thread_id, "hello").await;
    core.finished(turn.id).await;

    let printed = core.call::<terminals::Run>(run("echo one; echo two >&2; exit 4")).await;
    let endless = core.call::<terminals::Run>(run("sleep 1000")).await;
    core.hear::<Completed>(|event| event.message_id == printed.message_id).await;
    let stop = RunStopParams { thread_id, run_id: endless.run_id };
    assert!(core.call::<terminals::RunStop>(stop).await.stopped);
    core.hear::<Completed>(|event| event.message_id == endless.message_id).await;

    let messages = core.messages(thread_id).await;
    let tool = |message: &Message| match message.parts[0].read().unwrap() {
        Part::Tool(tool) => tool,
        other => panic!("{other:?}"),
    };
    let [.., first, second] = &*messages else { panic!("two messages") };
    let (first, second) = (tool(first), tool(second));
    let output = first.output.unwrap();
    assert!(output.contains("one\n") && output.contains("two\n"), "{output:?}");
    assert_eq!((first.status, first.exit_code), (ToolStatus::Error, Some(4)));
    assert_eq!((second.exit_code, second.user_run.unwrap().stopped.as_deref()), (None, Some("user")));
    core.stop().await;
}

#[tokio::test]
async fn bash_marks_its_prompts_and_keeps_its_commands() {
    if !std::path::Path::new("/bin/bash").exists() {
        return;
    }
    let folder = Folder::new();
    let home = folder.path().to_string_lossy().into_owned();
    let mut core = Core::start_with(&folder, [("SHELL", "/bin/bash".into()), ("HOME", home)]).await;
    let thread = core.thread(&folder).await.id;
    let shell = open(&core, thread, 80).await;
    assert!(shell.shell.integrated);
    write(&core, shell.id, "echo o''ne\n").await;
    // The prompt after it comes once the command is saved.
    let mut text = shell.output;
    core.hear::<Printed>(|event| {
        text += &event.data;
        text.split_once("one\r\n").is_some_and(|(_, rest)| rest.contains("\x1b]133;B"))
    })
    .await;
    let history = core.call::<terminals::History>(TerminalParams { id: shell.id }).await;
    assert_eq!(history.commands, ["echo o''ne"]);
    core.stop().await;
}
