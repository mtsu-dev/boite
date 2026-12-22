//! An agent that repeats what it is told, for the tests: no account, no network, the same machinery as the others.
//!
//! It runs as `boite echo`, one JSON object a line. A prompt can carry directives, each on its own line:
//! `/tool <output>` makes a call, `/ask <question>` waits for an answer, `/allow <command>` for a permission,
//! `/slow <ms>` pauses between words, `/fail <message>` ends in an error, `/think <text>` thinks aloud and
//! `/linger <ms>` takes that long to leave once its input is closed.

use crate::{About, Ask, Codec, Command, Event, Failure, Launch, Out, Outcome, Prompt, Reply, Session};
use api::{
    messages::{Tool, ToolStatus},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write, stdin, stdout},
    thread::sleep,
    time::Duration,
};

/// What the core writes to it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Input {
    Prompt(String),
    Answer(Value),
    Interrupt,
}

/// What it writes back.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Output {
    Session(String),
    Text(String),
    Thinking(String),
    Tool(Box<Tool>),
    Ask { id: String, text: String },
    Allow { id: String, command: String },
    Failed(String),
    Stopped,
    Done { words: u64 },
}

pub fn launch(session: &Session) -> Launch {
    Launch { program: session.program.clone(), args: vec!["echo".into()], env: vec![] }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Echo {
    /// Words of the prompt, which stand for tokens.
    prompt: u64,
    /// Its name for the conversation, and how many turns that has.
    session: String,
    turns: u64,
}

impl Echo {
    pub fn open(_: &Session, _: &mut Out) -> Self {
        Self::default()
    }
}

impl Codec for Echo {
    fn line(&mut self, line: &str, out: &mut Out) {
        let Ok(output) = serde_json::from_str(line) else { return };
        let event = match output {
            Output::Session(id) => {
                self.session = id.clone();
                Event::Session { id, resume_at: None }
            }
            Output::Text(text) => Event::Text(text),
            Output::Thinking(text) => Event::Thinking(text),
            Output::Tool(tool) => Event::Tool(tool),
            Output::Ask { id, text } => Event::Ask(Box::new(Ask {
                id,
                about: About::Question { text, options: vec![], allow_text: true, multiple: false },
            })),
            Output::Allow { id, command } => Event::Ask(Box::new(Ask {
                id,
                about: About::Permission {
                    tool: "Shell".into(),
                    input: json!({ "command": command }),
                    description: None,
                },
            })),
            Output::Failed(message) => Event::Done(Outcome::Failed { why: Failure::Other, message }),
            Output::Stopped => Event::Done(Outcome::Stopped),
            Output::Done { words } => {
                self.turns += 1;
                out.event(Event::Session { id: self.session.clone(), resume_at: Some(format!("turn-{}", self.turns)) });
                out.event(Event::Usage(Usage { input_tokens: self.prompt, output_tokens: words, ..Usage::default() }));
                Event::Done(Outcome::Done)
            }
        };
        out.event(event);
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        out.send(&match command {
            Command::Prompt(Prompt { text, .. }) | Command::Steer(Prompt { text, .. }) => {
                self.prompt = text.split_whitespace().count() as u64;
                Input::Prompt(text)
            }
            Command::Interrupt => Input::Interrupt,
            Command::Compact => Input::Prompt(String::new()),
            Command::Answer { reply, .. } => Input::Answer(match reply {
                Reply::Allow { .. } => json!("allowed"),
                Reply::Deny => json!("denied"),
                Reply::Answered(answer) => json!(answer.text),
                Reply::Skipped => json!("skipped"),
            }),
        });
    }

    /// It repeats whatever it may do, so only its permissions can change on the way.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        Session { permission_mode: to.permission_mode, ..from.clone() } == *to
    }

    fn save(&self) -> Value {
        json!(self)
    }
}

/// The agent itself: `boite echo`.
pub fn run() {
    let mut inputs = stdin().lock().lines().map_while(Result::ok).filter_map(|line| serde_json::from_str(&line).ok());
    say(&Output::Session(format!("echo-{}", std::process::id())));
    let mut linger = Duration::ZERO;
    while let Some(input) = inputs.next() {
        if let Input::Prompt(prompt) = input {
            say(&answer(&prompt, &mut inputs, &mut linger));
        }
    }
    sleep(linger);
}

fn answer(prompt: &str, inputs: &mut impl Iterator<Item = Input>, linger: &mut Duration) -> Output {
    let (mut pause, mut words) = (Duration::from_millis(15), 0);
    // The next answer, or nothing when the turn was interrupted instead.
    let mut wait = |ask: Output| {
        say(&ask);
        match inputs.next() {
            Some(Input::Answer(answer)) => Some(answer.as_str().unwrap_or_default().to_string()),
            _ => None,
        }
    };
    for (number, line) in prompt.lines().enumerate() {
        let id = format!("echo-{number}");
        let (directive, rest) = line.split_once(' ').unwrap_or((line, ""));
        match directive {
            "/slow" => pause = Duration::from_millis(rest.parse().unwrap_or(100)),
            "/linger" => *linger = Duration::from_millis(rest.parse().unwrap_or(100)),
            "/fail" => return Output::Failed(rest.into()),
            "/think" => say(&Output::Thinking(rest.into())),
            "/tool" => {
                let call = Tool {
                    tool_id: id,
                    name: "Shell".into(),
                    input: json!({ "command": format!("echo {rest}") }),
                    ..Tool::default()
                };
                say(&Output::Tool(Box::new(call.clone())));
                sleep(pause);
                say(&Output::Tool(Box::new(Tool {
                    status: ToolStatus::Done,
                    output: Some(rest.into()),
                    exit_code: Some(0),
                    ..call
                })));
            }
            "/ask" | "/allow" => {
                let asked = if directive == "/ask" {
                    Output::Ask { id, text: rest.into() }
                } else {
                    Output::Allow { id, command: rest.into() }
                };
                let Some(answer) = wait(asked) else { return Output::Stopped };
                say(&Output::Text(format!("{answer}\n")));
            }
            _ => {
                for word in line.split_inclusive(' ') {
                    words += 1;
                    say(&Output::Text(word.into()));
                    sleep(pause);
                }
                say(&Output::Text("\n".into()));
            }
        }
    }
    Output::Done { words }
}

fn say(output: &Output) {
    let mut out = stdout().lock();
    // Nobody left to read it: the core and its host are gone, so there is nothing to finish for.
    if serde_json::to_writer(&mut out, output).is_err() || out.write_all(b"\n").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_goes_in_and_events_come_out() {
        let mut out = Out::default();
        let mut echo = Echo::open(&Session::default(), &mut out);
        echo.command(Command::Prompt(Prompt { text: "one two".into(), ..Prompt::default() }), &mut out);
        assert_eq!(out.stdin, "{\"prompt\":\"one two\"}\n");
        echo.line(r#"{"text":"one "}"#, &mut out);
        echo.line(r#"{"done":{"words":2}}"#, &mut out);
        let usage = Usage { input_tokens: 2, output_tokens: 2, ..Usage::default() };
        let point = Event::Session { id: String::new(), resume_at: Some("turn-1".into()) };
        assert_eq!(out.events, [Event::Text("one ".into()), point, Event::Usage(usage), Event::Done(Outcome::Done)]);
    }
}
