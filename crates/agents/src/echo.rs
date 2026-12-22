//! An agent that repeats what it is told, for the tests: no account, no network, the same machinery as the others.
//!
//! It runs as `boite echo`, one JSON object a line. A prompt can carry directives, each on its own line:
//! `/tool <output>` makes a call, `/ask <question>` waits for an answer, `/allow <command>` for a permission,
//! `/slow <ms>` pauses between words, `/think <text>` thinks aloud, `/tasks <one>; <two>` lists what is to be done, the
//! first of it done, `/suggest <text>` says what could be asked next, `/context <tokens>` how full its window is,
//! `/used <percent>` how much of its plan is used, `/wake <seconds> <prompt>` asks to be woken, and `/run <command>`
//! says what that command prints. With `/say <text>` the rest is not repeated: the last such text is the answer.
//! `/hear` waits for something to be added to its turn, and repeats it. With `/deaf` it takes something too, and gives
//! it back.
//!
//! It fails with `/fail <message>`, `/busy <message>`, `/limit <ms until the reset>` or `/signout`, and with `/lose` for
//! want of the conversation, unless it is told what was said in it before. After its answer,
//! `/leave <ms> <text>` keeps something running for that long, then says the text in a turn of its own, and
//! `/linger <ms>` takes that long to leave once its input is closed. It offers the models of `BOITE_ECHO_MODELS`, and
//! pauses for `BOITE_ECHO_PACE` between words when nobody says `/slow`, 15 ms without it.
//!
//! What follows `/aside` is for the [bare](Session::bare) session that is shown the prompt, which hears nothing else.

use crate::{About, Ask, Background, Codec, Command, Event, Failure, Launch, Out, Outcome, PartEvent, Reply, Session};
use api::{
    Time,
    accounts::{Limits, Window},
    messages::{Part, Tool, ToolStatus, Trigger},
    providers::Model,
    threads::{BackgroundKind, Task, TaskStatus},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    io::{BufRead, Write, stdin, stdout},
    process,
    thread::sleep,
    time::Duration,
};

/// Set for a session that only answers.
const BARE: &str = "BOITE_ECHO_BARE";

/// What the core writes to it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Input {
    Prompt(String),
    Answer(Value),
    Interrupt,
    Compact,
}

/// What it writes back.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Output {
    Session(String),
    Models(Vec<Model>),
    Text(String),
    Thinking(String),
    Tool(Box<Tool>),
    Ask {
        id: String,
        text: String,
    },
    Allow {
        id: String,
        command: String,
    },
    Tasks(Vec<Task>),
    Suggest(String),
    Context(u64),
    /// How much of its plan is used, in percent.
    Used(f64),
    Compacted,
    /// What runs beside its turns.
    Left(Option<String>),
    /// It starts a turn by itself.
    Begin(String),
    Failed(String),
    Busy(String),
    Limit(i64),
    Lost,
    SignedOut,
    Stopped,
    Done {
        words: u64,
    },
}

pub fn launch(session: &Session) -> Launch {
    let bare = session.bare.then(|| (BARE.into(), Some("1".into())));
    Launch { program: session.program.clone(), args: vec!["echo".into()], env: bare.into_iter().collect() }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Echo {
    /// Words of the prompt, which stand for tokens.
    prompt: u64,
    /// Its name for the conversation, and how many turns that has.
    session: String,
    turns: u64,
    /// Whether its prompt has it take an addition, and whether it then gives that back.
    hears: bool,
    deaf: bool,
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
            Output::Models(models) => Event::Models(models),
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
            Output::Tasks(tasks) => Event::Tasks(tasks),
            Output::Suggest(text) => Event::Suggestion(text),
            Output::Context(tokens) => Event::Context { tokens, window: Some(1000) },
            Output::Used(used_percent) => {
                let window = Window {
                    id: "session".into(),
                    label: "5h".into(),
                    used_percent,
                    resets_at: None,
                    primary: None,
                    outside_percent: None,
                };
                Event::Limits(Limits { windows: vec![window], ..Limits::default() })
            }
            Output::Compacted => {
                out.event(Event::Context { tokens: 10, window: Some(1000) });
                let trigger = Trigger::Manual;
                let part = Part::Compaction { trigger, pre_tokens: None, post_tokens: Some(10), summary: None };
                Event::Part(Box::new(PartEvent(part)))
            }
            Output::Left(work) => Event::Background(
                work.into_iter()
                    .map(|description| Background {
                        id: "echo-left".into(),
                        kind: BackgroundKind::Shell,
                        description,
                        tool_id: None,
                    })
                    .collect(),
            ),
            Output::Begin(text) => Event::Begin { text, label: None },
            Output::Failed(message) => failed(Failure::Other, &message),
            Output::Busy(message) => failed(Failure::Busy, &message),
            Output::Limit(resets_at) => {
                failed(Failure::Limit { resets_at: Some(resets_at) }, "You have reached your limit.")
            }
            Output::Lost => failed(Failure::Lost, "The agent no longer has this conversation."),
            Output::SignedOut => failed(Failure::SignedOut, "401"),
            Output::Stopped => Event::Done(Outcome::Stopped),
            Output::Done { words } => {
                (self.turns, self.hears) = (self.turns + 1, false);
                out.event(Event::Session { id: self.session.clone(), resume_at: Some(format!("turn-{}", self.turns)) });
                out.event(Event::Usage(Usage { input_tokens: self.prompt, output_tokens: words, ..Usage::default() }));
                Event::Done(Outcome::Done)
            }
        };
        out.event(event);
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        out.send(&match command {
            Command::Steer(prompt) => {
                self.hears = false;
                if self.deaf {
                    return out.untold(&prompt);
                }
                Input::Prompt(prompt.split().0)
            }
            Command::Prompt(prompt) => {
                let (text, _) = prompt.split();
                self.deaf = lines(&text).any(|line| line == "/deaf");
                self.hears = self.deaf || lines(&text).any(|line| line == "/hear");
                self.prompt = text.split_whitespace().count() as u64;
                Input::Prompt(text)
            }
            Command::Interrupt => Input::Interrupt,
            Command::Compact => Input::Compact,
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

    /// It reads the next thing once it is done with this one, unless it was told to wait for one more.
    fn steers(&self) -> bool {
        self.hears
    }

    fn save(&self) -> Value {
        json!(self)
    }
}

fn failed(why: Failure, message: &str) -> Event {
    Event::Done(Outcome::Failed { why, message: message.into() })
}

/// What it does once it has answered.
#[derive(Default)]
struct After {
    leave: Option<(Duration, String)>,
    linger: Duration,
}

/// The agent itself: `boite echo`.
pub fn run() {
    let mut inputs = stdin().lock().lines().map_while(Result::ok).filter_map(|line| serde_json::from_str(&line).ok());
    say(&Output::Session(format!("echo-{}", process::id())));
    if let Ok(models) = env::var("BOITE_ECHO_MODELS") {
        let model = |id: &str| Model { id: id.into(), name: id.to_uppercase(), ..Model::default() };
        say(&Output::Models(models.split(' ').map(model).collect()));
    }
    let bare = env::var_os(BARE).is_some();
    let mut after = After::default();
    while let Some(input) = inputs.next() {
        match input {
            Input::Prompt(prompt) if bare => {
                let aside: Vec<_> = prompt.lines().filter_map(|line| line.strip_prefix("/aside ")).collect();
                say(&answer(&aside.join("\n"), &mut inputs, &mut after));
            }
            Input::Prompt(prompt) => say(&answer(&prompt, &mut inputs, &mut after)),
            Input::Compact => {
                say(&Output::Compacted);
                say(&Output::Done { words: 0 });
            }
            Input::Answer(_) | Input::Interrupt => {}
        }
        if let Some((time, text)) = after.leave.take() {
            sleep(time);
            say(&Output::Left(None));
            say(&Output::Begin("It is over.".into()));
            say(&Output::Text(text));
            say(&Output::Done { words: 1 });
        }
    }
    sleep(after.linger);
}

fn answer(prompt: &str, inputs: &mut impl Iterator<Item = Input>, after: &mut After) -> Output {
    let pace = env::var("BOITE_ECHO_PACE").ok().and_then(|pace| pace.parse().ok());
    let (mut pause, mut words) = (Duration::from_millis(pace.unwrap_or(15)), 0);
    // What comes next, or nothing when the turn was interrupted instead.
    let mut wait = || match inputs.next() {
        Some(Input::Answer(answer)) => Some(answer.as_str().unwrap_or_default().to_string()),
        Some(Input::Prompt(more)) => Some(more),
        _ => None,
    };
    let only = lines(prompt).filter_map(|line| line.strip_prefix("/say ").map(str::to_string)).last();
    for (number, line) in lines(prompt).enumerate() {
        let line = &*line;
        let id = format!("echo-{number}");
        let (directive, rest) = line.split_once(' ').unwrap_or((line, ""));
        match directive {
            "/slow" => pause = Duration::from_millis(rest.parse().unwrap_or(100)),
            "/linger" => after.linger = Duration::from_millis(rest.parse().unwrap_or(100)),
            "/leave" => {
                let (time, text) = rest.split_once(' ').unwrap_or((rest, ""));
                say(&Output::Left(Some(text.into())));
                after.leave = Some((Duration::from_millis(time.parse().unwrap_or(100)), text.into()));
            }
            "/aside" | "/deaf" | "/say" => {}
            "/fail" => return Output::Failed(rest.into()),
            "/busy" => return Output::Busy(rest.into()),
            "/limit" => return Output::Limit(Time::now().0 + rest.parse::<i64>().unwrap_or(0)),
            "/lose" if number == 0 => return Output::Lost,
            "/signout" => return Output::SignedOut,
            "/suggest" => say(&Output::Suggest(rest.into())),
            "/context" => say(&Output::Context(rest.parse().unwrap_or(0))),
            "/used" => say(&Output::Used(rest.parse().unwrap_or_default())),
            "/tasks" => say(&Output::Tasks(tasks(rest))),
            "/wake" => {
                let (seconds, prompt) = rest.split_once(' ').unwrap_or((rest, ""));
                say(&Output::Tool(Box::new(Tool {
                    tool_id: id,
                    name: "ScheduleWakeup".into(),
                    input: json!({ "delaySeconds": seconds.parse::<u64>().unwrap_or(60), "prompt": prompt }),
                    status: ToolStatus::Done,
                    ..Tool::default()
                })));
            }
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
            "/run" => {
                let mut words = rest.split_whitespace();
                let ran = process::Command::new(words.next().unwrap_or_default()).args(words).output();
                say(&Output::Text(ran.map_or_else(
                    |error| error.to_string(),
                    |ran| [ran.stdout, ran.stderr].map(|text| String::from_utf8_lossy(&text).into_owned()).concat(),
                )));
            }
            "/ask" | "/allow" => {
                let asked = if directive == "/ask" {
                    Output::Ask { id, text: rest.into() }
                } else {
                    Output::Allow { id, command: rest.into() }
                };
                say(&asked);
                let Some(answer) = wait() else { return Output::Stopped };
                say(&Output::Text(format!("{answer}\n")));
            }
            "/hear" => {
                let Some(more) = wait() else { return Output::Stopped };
                say(&Output::Text(format!("{more}\n")));
            }
            _ if only.is_some() => {}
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
    if let Some(text) = only {
        say(&Output::Text(text));
    }
    Output::Done { words }
}

/// What it is told, line by line. A subagent has its task as one JSON string, which stands for the lines in it.
fn lines(prompt: &str) -> impl Iterator<Item = String> {
    prompt.lines().flat_map(|line| {
        let text = serde_json::from_str::<String>(line).unwrap_or_else(|_| line.into());
        text.split('\n').map(str::to_string).collect::<Vec<_>>()
    })
}

fn tasks(list: &str) -> Vec<Task> {
    let status = |index| if index == 0 { TaskStatus::Completed } else { TaskStatus::Pending };
    let task = |(index, text): (usize, &str)| Task {
        id: format!("t{}", index + 1),
        text: text.trim().into(),
        status: status(index),
    };
    list.split(';').enumerate().map(task).collect()
}

fn say(output: &Output) {
    let mut out = stdout().lock();
    // Nobody left to read it: the core and its host are gone, so there is nothing to finish for.
    if serde_json::to_writer(&mut out, output).is_err() || out.write_all(b"\n").and_then(|()| out.flush()).is_err() {
        process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Prompt;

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
