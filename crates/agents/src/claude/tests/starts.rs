//! What it starts with, and what a prompt has of it.

use super::*;

fn on(effort: Option<&str>) -> Session {
    Session { effort: effort.map(Into::into), ..Session::default() }
}

/// What comes after an argument, if it is there.
fn after<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|arg| arg == name).map(|at| args[at + 1].as_str())
}

#[test]
fn an_effort_is_an_option_or_a_word_of_the_prompt() {
    let cases =
        [(Some("xhigh"), Some("xhigh"), "ping"), (Some("ultrathink"), None, "ping ultrathink"), (None, None, "ping")];
    for (effort, option, told) in cases {
        let session = on(effort);
        assert_eq!(after(&launch(&session).args, "--effort"), option);
        let sent = Talk::new(&session).command(Command::Prompt(Prompt { text: "ping".into(), ..Prompt::default() }));
        assert_eq!(sent.last().unwrap()["message"]["content"][0]["text"], told);
    }
    // In a process that runs, the word takes the place of the level.
    let (high, word) = (on(Some("high")), on(Some("ultrathink")));
    let mut talk = Talk::new(&high);
    let (_, sent) = talk.does(|codec, out| assert!(codec.adapt(&high, &word, out)));
    assert_eq!(sent[0]["request"]["settings"]["effortLevel"], Value::Null);
}

#[test]
fn a_setting_of_the_person_is_a_variable_of_the_process() {
    let quiet = Session { is_brief: true, sums_up: true, ..Session::default() };
    let names = ["CLAUDE_CODE_SILENT_TURN_REMINDER", "CLAUDE_CODE_EMIT_TOOL_USE_SUMMARIES"];
    let set = |session: &Session| {
        let env = launch(session).env;
        names.map(|name| env.iter().rev().find(|it| it.0 == name).and_then(|it| it.1.clone()))
    };
    assert_eq!(set(&quiet), [Some("0".into()), Some("1".into())]);
    assert_eq!(set(&Session::default()), [None, None], "it decides by itself");
}

#[test]
fn a_fork_leaves_the_conversation_that_it_comes_from() {
    let session = Session { resume: Some("s1".into()), resume_at: Some("m1".into()), ..Session::default() };
    let args = launch(&session).args;
    assert_eq!((after(&args, "--resume"), after(&args, "--resume-session-at")), (Some("s1"), Some("m1")));
    assert!(args.iter().any(|arg| arg == "--fork-session"));
    let args = launch(&Session { resume_at: None, ..session }).args;
    assert!(after(&args, "--resume").is_some() && !args.iter().any(|arg| arg == "--fork-session"));
}
