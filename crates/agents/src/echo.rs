//! An agent that repeats what it is told, for the tests: no account, no network, the same machinery as the others.
//!
//! It runs as `boite echo`, one JSON object a line, and says a prompt back to the letter. A prompt can carry
//! directives, each on its own line, which is then no part of what it says: `/tool <output>` makes a call,
//! `/ask <question>` waits for an answer, `/allow <command>` for a permission, `/slow <ms>` goes word by word with that
//! pause between two, `/think <text>` thinks aloud, `/tasks <one>; <two>` lists what is to be done, the first of it
//! done, `/suggest <text>` says what could be asked next, `/context <tokens>` how full its window is, `/used <percent>`
//! how much of its plan is used, `/cached <seconds>` for how long its provider keeps the turn, `/wake <seconds>
//! <prompt>` asks to be woken, `/told <text>` says what it was started with before the text, `/run <command>` says what
//! that command prints, and `/shell <line>` what a shell makes of that line. With `/say <text>` the rest is not
//! repeated: the last such text is the answer. A prompt that begins with `/shout ` is said in capitals.
//!
//! It takes what is added to its turn, and repeats it once it is done with what it does. `/hear` waits for that. With
//! `/deaf` it takes it too, and gives it back. With `/alone` it takes nothing, nor other
//! permissions, before its turn ends.
//!
//! It fails with `/fail <message>`, `/busy <message>`, `/limit <ms until the reset>` or `/signout`, and with `/lose`
//! for want of the conversation, unless it is told what was said in it before. After its answer, `/leave <ms> <text>`
//! keeps something running for that long, then says the text in a turn of its own. With `/drop <ms> <text>` that fails
//! and it says nothing, with `/forget <ms> <text>` that ends well and it says nothing either, `/quit` ends it, and `/linger <ms>` takes that long to leave once its input is closed. It offers
//! the models of `BOITE_ECHO_MODELS`, and pauses for `BOITE_ECHO_PACE` between words when nobody says `/slow`.
//!
//! A prompt that quotes `"/pass <text>"` as JSON, as those of a pass over the memory of a mochi quote what was said, is
//! answered with that text. A `~` in it is left out of the answer, which may so quote words that nobody said.
//!
//! The tests of the TypeScript core and the end-to-end suite speak to it as to the test agent of that core, with words
//! in brackets anywhere in a prompt. `BRACKETS` in `prompt.rs` says which directive each one is.
//!
//! In a [bare](Session::bare) session it says what follows `/aside` in the prompt, which nothing else hears. Without
//! any, it makes a title of the first words, or an answer of the question.

mod agent;
mod calls;
mod prompt;
mod shapes;
mod speech;

pub use agent::run;

use crate::{
    About, Ask, Attachment, Background, Cached, Codec, Command, Event, Failure, Launch, Out, Outcome, Reply, Session,
    cache, read::string,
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
/// The name of the conversation it goes on with.
const SESSION: &str = "BOITE_ECHO_SESSION";
/// Set for a mochi, whose first prompts are long: it says a text in fewer pieces.
const MOCHI: &str = "BOITE_ECHO_MOCHI";

/// What the core writes to it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Input {
    /// The line it says of the images of the next prompt.
    See(String),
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
        /// Whether only its options answer it.
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        multiple: bool,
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
    /// Nothing after when it will only know with its next request.
    Compacted {
        before: Option<u64>,
        after: Option<u64>,
        /// Whether the person asked for it.
        #[serde(default)]
        asked: bool,
    },
    /// What runs beside its turns.
    Left(Option<String>),
    /// The same, each with what it is.
    Beside(Vec<Background>),
    /// How one of them ended.
    Over {
        id: String,
        state: BackgroundState,
    },
    /// It starts a turn by itself.
    Begin(String),
    /// This message came after its turn.
    Untold(i64),
    /// The words it said in a turn that does not reach its end.
    Spent(u64),
    /// What the turn used, where words do not stand for tokens.
    Cost(Usage),
    /// It takes what is added to this turn.
    Hears,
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
    // From a point in it on, it goes on with a copy, which has a name of its own.
    let name = session.resume.as_ref().map(|name| match &session.resume_at {
        Some(point) => format!("{name}~{point}"),
        None => name.clone(),
    });
    let set = [
        (TOLD, Some(session.instructions.clone())),
        (SESSION, name),
        (BARE, session.bare.then(|| "1".into())),
        (MOCHI, session.mochi.then(|| "1".into())),
    ];
    Launch {
        program: session.program.clone(),
        args: vec!["echo".into()],
        env: set.into_iter().filter(|(_, value)| value.is_some()).map(|(key, value)| (key.into(), value)).collect(),
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Echo {
    /// Words of the prompt, which stand for tokens.
    prompt: u64,
    /// Its name for the conversation, and how many turns that has.
    session: String,
    turns: u64,
    /// Whether a turn runs that takes an addition, and whether it then gives that back.
    hears: bool,
    deaf: bool,
    /// Whether it said itself what its turn used.
    #[serde(default)]
    counted: bool,
    /// It does what it wants without asking.
    #[serde(default)]
    trusted: bool,
    /// How long the cache of this turn lives, when its prompt says it.
    #[serde(default)]
    cached: Option<u32>,
}

const WINDOW: Option<u64> = Some(2000);

/// Whether nothing is to be asked in this mode.
fn trusts(session: &Session) -> bool {
    matches!(session.permission_mode, PermissionMode::Yolo | PermissionMode::BypassPermissions)
}

impl Echo {
    pub fn open(session: &Session, _: &mut Out) -> Self {
        Self { trusted: trusts(session), ..Self::default() }
    }

    fn usage(&self, words: u64) -> Event {
        Event::Usage(Usage { input_tokens: self.prompt, output_tokens: words, ..Usage::default() })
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
            Output::Ask { id, text, options, closed, multiple } => {
                let about = About::Question { text, options, allow_text: !closed, multiple };
                Event::Ask(Box::new(Ask { id, about }))
            }
            Output::Allow { .. } if self.trusted => return out.send(&Input::Answer(Some("allowed".into()))),
            Output::Allow { id, tool, input, description } => {
                let path = string(&input["file_path"]);
                Event::Ask(Box::new(Ask { id, about: About::Permission { tool, input, description, path } }))
            }
            Output::Tasks(tasks) => Event::Tasks(tasks),
            Output::Suggest(text) => Event::Suggestion(text),
            Output::Cached(seconds) => {
                self.cached = Some(seconds);
                return;
            }
            Output::Context(tokens) => Event::Context { tokens, window: WINDOW },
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
            Output::Compacted { before, after, asked } => {
                if let Some(tokens) = after {
                    out.event(Event::Context { tokens, window: WINDOW });
                }
                let trigger = if asked { Trigger::Manual } else { Trigger::Auto };
                Event::part(Part::Compaction { trigger, pre_tokens: before, post_tokens: after, summary: None })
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
            Output::Beside(tasks) => Event::Background(tasks),
            Output::Over { id, state } => Event::Over { id, state },
            Output::Dropped => Event::Over { id: LEFT.into(), state: BackgroundState::Error },
            Output::Begin(text) => Event::Begin { text, label: None, is_wake: false },
            Output::Untold(message) => Event::Untold(message),
            Output::Spent(words) => self.usage(words),
            Output::Cost(usage) => {
                self.counted = true;
                Event::Usage(usage)
            }
            Output::Hears => {
                self.hears = true;
                return;
            }
            Output::Failed(message) => failed(Failure::Other, &message),
            Output::Busy(message) => failed(Failure::Busy, &message),
            Output::Limit(resets_at) => {
                failed(Failure::Limit { resets_at: Some(resets_at) }, "You've hit your usage limit.")
            }
            Output::Lost => failed(Failure::Lost, "The agent no longer has this conversation."),
            Output::SignedOut => failed(Failure::SignedOut, "401"),
            Output::Stopped => Event::Done(Outcome::Stopped),
            Output::Done { words } => {
                self.turns += 1;
                out.event(Event::Session { id: self.session.clone(), resume_at: Some(format!("turn-{}", self.turns)) });
                if !self.counted {
                    out.event(self.usage(words));
                }
                let seconds = self.cached.take().unwrap_or(cache::ANTHROPIC.seconds);
                out.event(Event::Cached(Some(Cached { seconds, ..cache::ANTHROPIC })));
                Event::Done(Outcome::Done)
            }
        };
        if matches!(event, Event::Done(_)) {
            (self.hears, self.counted) = (false, false);
        }
        out.event(event);
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        let input = match command {
            Command::Steer(prompt) if self.deaf => {
                // The core would give it again and again.
                self.hears = false;
                return out.untold(&prompt);
            }
            Command::Steer(prompt) => {
                let seen: String = prompt.attachments.iter().filter_map(|file| seen(file, false)).collect();
                Input::Add { message: prompt.added, text: seen + &prompt.split().0 }
            }
            Command::Prompt(prompt) => {
                let seen: String = prompt.attachments.iter().filter_map(|file| seen(file, true)).collect();
                if !seen.is_empty() {
                    out.send(&Input::See(seen));
                }
                let (text, _) = prompt.split();
                (self.deaf, self.hears) = prompt::hears(&text);
                self.prompt = text.split_whitespace().count() as u64;
                Input::Prompt(text)
            }
            Command::Interrupt => Input::Interrupt,
            Command::Compact => Input::Compact,
            Command::Answer { reply, .. } => Input::Answer(match reply {
                Reply::Allow { .. } => Some("allowed".into()),
                Reply::Deny => Some("denied".into()),
                Reply::Answered(answer) => {
                    let said = answer.option_ids.into_iter().chain(answer.text).filter(|said| !said.is_empty());
                    Some(said.collect::<Vec<_>>().join(" "))
                }
                Reply::Skipped => None,
            }),
        };
        out.send(&input);
    }

    /// Neither its effort nor its speed changes what it says, and it asks before its calls or not as it is told last.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        self.trusted = trusts(to);
        let Session { permission_mode, effort, speed, .. } = to.clone();
        Session { permission_mode, effort, speed, ..from.clone() } == *to
    }

    fn adapt_now(&mut self, from: &Session, to: &Session, _: &mut Out) -> Session {
        if !self.hears {
            return from.clone();
        }
        self.trusted = trusts(to);
        to.clone()
    }

    fn steers(&self) -> bool {
        self.hears
    }

    fn save(&self) -> Value {
        json!(self)
    }
}

/// What it says of an image it was given, with its name or without.
fn seen(file: &Attachment, is_named: bool) -> Option<String> {
    let Attachment::Image { mime_type, path, data } = file else { return None };
    let bytes = data.trim_end_matches('=').len() * 3 / 4;
    let name = Path::new(path).file_name()?.to_string_lossy();
    // The core puts this before the name of a file it keeps.
    let name = name.strip_prefix("file-").unwrap_or(&name);
    let name = if is_named { format!(", {name}") } else { String::new() };
    Some(format!("[image {mime_type}, {bytes} bytes{name}] "))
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
        let cached = Event::Cached(Some(cache::ANTHROPIC));
        let said = [Event::Text("one ".into()), point, Event::Usage(usage), cached, Event::Done(Outcome::Done)];
        assert_eq!(out.events, said);
    }
}
