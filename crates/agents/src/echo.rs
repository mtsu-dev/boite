//! An agent that repeats what it is told, for the tests: no account, no network, the same machinery as the others.
//!
//! It runs as `boite echo`, one JSON object a line. A prompt can carry directives, each on its own line:
//! `/tool <output>` makes a call, `/ask <question>` waits for an answer, `/allow <command>` for a permission,
//! `/slow <ms>` pauses between words, `/think <text>` thinks aloud, `/tasks <one>; <two>` lists what is to be done,
//! the first of it done, `/suggest <text>` says what could be asked next, `/context <tokens>` how full its window is,
//! `/cached <seconds>` for how long its provider keeps the turn,
//! `/used <percent>` how much of its plan is used, `/wake <seconds> <prompt>` asks to be woken, `/shout <text>` says
//! it in capitals, `/told <text>` says what it was started with before the text, and `/run <command>` says what that
//! command prints. With `/say <text>` the rest is not repeated: the last such text is the answer. `/hear` waits for
//! something to be added to its turn, and repeats it. With `/deaf` it takes something too, and gives it back.
//!
//! It fails with `/fail <message>`, `/busy <message>`, `/limit <ms until the reset>` or `/signout`, and with `/lose`
//! for want of the conversation, unless it is told what was said in it before. After its answer, `/leave <ms> <text>`
//! keeps something running for that long, then says the text in a turn of its own. With `/drop <ms> <text>` that fails
//! and it says nothing, `/quit` ends it, and `/linger <ms>` takes that long to leave once its input is closed. It offers
//! the models of `BOITE_ECHO_MODELS`, and pauses for `BOITE_ECHO_PACE` between words when nobody says `/slow`, 15 ms
//! without it.
//!
//! A prompt that quotes `"/pass <text>"` as JSON, as those of a pass over the memory of a mochi quote what was said, is
//! answered with that text. A `~` in it is left out of the answer, which may so quote words that nobody said.
//!
//! The end-to-end suite speaks to it as to the test agent of the TypeScript core, with words in brackets anywhere in
//! a line. `BRACKETS` in `prompt.rs` says which directive each one is. A prompt that has any also takes what is added
//! to its turn.
//!
//! In a [bare](Session::bare) session it says what follows `/aside` in the prompt, which nothing else hears. Without
//! any, it makes a title of the first words, or an answer of the question.

mod agent;
mod prompt;
mod shapes;

pub use agent::run;

use crate::{
    About, Ask, Attachment, Background, Cached, Codec, Command, Event, Failure, Launch, Out, Outcome, Reply, Session,
    cache,
};
use api::{
    accounts::{Limits, Window},
    messages::{Part, Tool, Trigger},
    providers::Model,
    questions::QuestionOption,
    threads::{self, BackgroundKind, BackgroundState, PermissionMode, Task},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

/// Set for a session that only answers.
const BARE: &str = "BOITE_ECHO_BARE";
/// The instructions it is started with.
const TOLD: &str = "BOITE_ECHO_TOLD";
/// The one thing it can leave running.
const LEFT: &str = "echo-left";

/// What the core writes to it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Input {
    Prompt(String),
    /// More for the turn that runs, and the message it is from.
    Add {
        text: String,
        message: Option<i64>,
    },
    /// Nothing when the question was skipped.
    Answer(Option<String>),
    Interrupt,
    Compact,
}

/// What it writes back.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Output {
    Session(String),
    Models(Vec<Model>),
    Commands(Vec<threads::Command>),
    Text(String),
    Thinking(String),
    Tool(Box<Tool>),
    /// More of the input of a call, or of its output.
    Typed {
        id: String,
        text: String,
    },
    Printed {
        id: String,
        text: String,
    },
    Ask {
        id: String,
        text: String,
        options: Vec<QuestionOption>,
    },
    Allow {
        id: String,
        tool: String,
        input: Value,
        description: Option<String>,
    },
    Tasks(Vec<Task>),
    Suggest(String),
    Context(u64),
    /// How much of its plan is used, in percent.
    Used(f64),
    Notice(String),
    Compacted {
        before: Option<u64>,
        after: u64,
    },
    /// What runs beside its turns.
    Left(Option<String>),
    /// That failed.
    Dropped,
    /// It starts a turn by itself.
    Begin(String),
    /// This message came after its turn.
    Untold(i64),
    Failed(String),
    Busy(String),
    Limit(i64),
    Lost,
    SignedOut,
    Stopped,
    /// How long its cache lives after this turn, in seconds.
    Cached(u32),
    Done {
        words: u64,
    },
}

pub fn launch(session: &Session) -> Launch {
    let bare = session.bare.then(|| (BARE.into(), Some("1".into())));
    let told = (TOLD.into(), Some(session.instructions.clone()));
    Launch {
        program: session.program.clone(),
        args: vec!["echo".into()],
        env: bare.into_iter().chain([told]).collect(),
    }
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
    /// It does what it wants without asking.
    #[serde(default)]
    trusted: bool,
    /// The letters of its instructions and of its prompt, which stand for how full its window is, and whether this
    /// turn said that by itself.
    #[serde(default)]
    told: u64,
    #[serde(default)]
    written: u64,
    #[serde(default)]
    measured: bool,
    /// How long the cache of this turn lives, when its prompt says it.
    #[serde(default)]
    cached: Option<u32>,
}

const WINDOW: Option<u64> = Some(1000);

/// Whether nothing is to be asked in this mode.
fn trusts(session: &Session) -> bool {
    matches!(session.permission_mode, PermissionMode::Yolo | PermissionMode::BypassPermissions)
}

impl Echo {
    pub fn open(session: &Session, _: &mut Out) -> Self {
        Self { trusted: trusts(session), told: session.instructions.len() as u64, ..Self::default() }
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
            Output::Commands(commands) => Event::Commands(commands),
            Output::Text(text) => Event::Text(text),
            Output::Thinking(text) => Event::Thinking(text),
            Output::Tool(tool) => Event::Tool(tool),
            Output::Typed { id: tool_id, text } => Event::Input { tool_id, text },
            Output::Printed { id: tool_id, text } => Event::Output { tool_id, text },
            Output::Ask { id, text, options } => Event::Ask(Box::new(Ask {
                id,
                about: About::Question { text, options, allow_text: true, multiple: false },
            })),
            Output::Allow { .. } if self.trusted => return out.send(&Input::Answer(Some("allowed".into()))),
            Output::Allow { id, tool, input, description } => {
                Event::Ask(Box::new(Ask { id, about: About::Permission { tool, input, description } }))
            }
            Output::Tasks(tasks) => Event::Tasks(tasks),
            Output::Suggest(text) => Event::Suggestion(text),
            Output::Cached(seconds) => {
                self.cached = Some(seconds);
                return;
            }
            Output::Context(tokens) => {
                self.measured = true;
                Event::Context { tokens, window: WINDOW }
            }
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
            Output::Notice(message) => Event::part(Part::Error { message }),
            Output::Compacted { before, after } => {
                self.measured = true;
                out.event(Event::Context { tokens: after, window: WINDOW });
                // It says how much there was when it compacts by itself.
                let trigger = if before.is_some() { Trigger::Auto } else { Trigger::Manual };
                let part = Part::Compaction { trigger, pre_tokens: before, post_tokens: Some(after), summary: None };
                Event::part(part)
            }
            Output::Left(work) => Event::Background(
                work.into_iter()
                    .map(|description| Background {
                        id: LEFT.into(),
                        kind: BackgroundKind::Shell,
                        description,
                        tool_id: None,
                    })
                    .collect(),
            ),
            Output::Dropped => Event::Over { id: LEFT.into(), how: BackgroundState::Error },
            Output::Begin(text) => Event::Begin { text, label: None },
            Output::Untold(message) => Event::Untold(message),
            Output::Failed(message) => failed(Failure::Other, &message),
            Output::Busy(message) => failed(Failure::Busy, &message),
            Output::Limit(resets_at) => {
                failed(Failure::Limit { resets_at: Some(resets_at) }, "You've hit your usage limit.")
            }
            Output::Lost => failed(Failure::Lost, "The agent no longer has this conversation."),
            Output::SignedOut => failed(Failure::SignedOut, "401"),
            Output::Stopped => Event::Done(Outcome::Stopped),
            Output::Done { words } => {
                (self.turns, self.hears) = (self.turns + 1, false);
                if !self.measured {
                    out.event(Event::Context { tokens: self.told + self.written, window: WINDOW });
                }
                out.event(Event::Session { id: self.session.clone(), resume_at: Some(format!("turn-{}", self.turns)) });
                out.event(Event::Usage(Usage { input_tokens: self.prompt, output_tokens: words, ..Usage::default() }));
                let seconds = self.cached.take().unwrap_or(cache::ANTHROPIC.seconds);
                out.event(Event::Cached(Some(Cached { seconds, ..cache::ANTHROPIC })));
                Event::Done(Outcome::Done)
            }
        };
        out.event(event);
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        out.send(&match command {
            Command::Steer(prompt) if self.deaf => {
                // The core would give it again and again.
                self.hears = false;
                return out.untold(&prompt);
            }
            Command::Steer(prompt) => Input::Add { message: prompt.added, text: prompt.split().0 },
            Command::Prompt(prompt) => {
                let seen: String = prompt.attachments.iter().filter_map(seen).collect();
                let (text, _) = prompt.split();
                (self.deaf, self.hears) = prompt::hears(&text);
                self.prompt = text.split_whitespace().count() as u64;
                (self.written, self.measured) = (text.len() as u64, false);
                Input::Prompt(seen + &text)
            }
            Command::Interrupt => Input::Interrupt,
            Command::Compact => Input::Compact,
            Command::Answer { reply, .. } => Input::Answer(match reply {
                Reply::Allow { .. } => Some("allowed".into()),
                Reply::Deny => Some("denied".into()),
                Reply::Answered(answer) => {
                    Some(answer.option_ids.into_iter().chain(answer.text).collect::<Vec<_>>().join(" "))
                }
                Reply::Skipped => None,
            }),
        });
    }

    /// It repeats whatever it may do, so only its permissions can change on the way.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        self.trusted = trusts(to);
        Session { permission_mode: to.permission_mode, ..from.clone() } == *to
    }

    /// What is added to the others waits for the next turn, as it does with an agent that takes nothing more.
    fn steers(&self) -> bool {
        self.hears
    }

    fn save(&self) -> Value {
        json!(self)
    }
}

/// The line it says of an image it was given.
fn seen(file: &Attachment) -> Option<String> {
    let Attachment::Image { mime_type, path, data } = file else { return None };
    let bytes = data.trim_end_matches('=').len() * 3 / 4;
    let name = Path::new(path).file_name()?.to_string_lossy();
    // The core puts this before the name of a file it keeps.
    let name = name.strip_prefix("file-").unwrap_or(&name);
    Some(format!("[image {mime_type}, {bytes} bytes, {name}]\n"))
}

fn failed(why: Failure, message: &str) -> Event {
    Event::Done(Outcome::Failed { why, message: message.into() })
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
        let full = Event::Context { tokens: 7, window: WINDOW };
        let cached = Event::Cached(Some(cache::ANTHROPIC));
        let said = [Event::Text("one ".into()), full, point, Event::Usage(usage), cached, Event::Done(Outcome::Done)];
        assert_eq!(out.events, said);
    }
}
