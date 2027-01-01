//! An agent that repeats what it is told, for the tests: no account, no network, the same machinery as the others.
//!
//! It runs as `boite echo`, one JSON object a line, and says a prompt back to the letter. A prompt can carry
//! directives, each on its own line, which is then no part of what it says: `/tool <output>` makes a call,
//! `/ask <question>` waits for an answer, `/wonder <question>` asks one that does not,
//! `/allow <command>` waits for a permission, `/slow <ms>` goes word by word with that
//! pause between two, `/think <text>` thinks aloud, `/tasks <one>; <two>` lists what is to be done, the first of it
//! done, `/suggest <text>` says what could be asked next, `/context <tokens>` how full its window is, `/used <percent>`
//! how much of its plan is used, `/cached <seconds> <tokens>` for how long its provider keeps the turn, and what it had
//! at hand from here on of every turn, `/alive` gives a sign of life and nothing else, `/wake <seconds> <prompt>` asks to be woken, `/told <text>` says what it was started with before the text, `/run <command>` says what
//! that command prints, and `/shell <line>` what a shell makes of that line. With `/say <text>` the rest is not
//! repeated: the last such text is the answer. A prompt that begins with `/shout ` is said in capitals.
//!
//! It takes what is added to its turn, and repeats it once it is done with what it does. `/hear` waits for that. With
//! `/deaf` it takes it too, and gives it back. With `/alone` it takes nothing before
//! its turn ends, nor other permissions.
//!
//! It fails with `/fail <message>`, `/busy <message>`, `/limit <ms until the reset>` or `/signout`, and with `/lose`
//! for want of the conversation, unless it is told what was said in it before. It never has the one of the session
//! `gone`. After its answer, `/leave <ms> <text>`
//! keeps something running for that long, then says the text in a turn of its own, which `/busy <message>` as its text
//! fails. With `/drop <ms> <text>` that fails
//! and it says nothing, with `/forget <ms> <text>` that ends well and it says nothing either, `/quit` ends it, and `/linger <ms>` takes that long to leave once its input is closed. It offers
//! the models of `BOITE_ECHO_MODELS`, compacts no copy with `BOITE_ECHO_KEEPS`, and pauses for `BOITE_ECHO_PACE` between words when nobody says `/slow`.
//!
//! A prompt that quotes `"/pass <text>"` as JSON, as those of a pass over the memory of a mochi quote what was said, is
//! answered with that text. A `~` in it is left out of the answer, which may so quote words that nobody said, and only the
//! first one of several.
//!
//! The tests of the TypeScript core and the end-to-end suite speak to it as to the test agent of that core, with words
//! in brackets anywhere in a prompt. `BRACKETS` in `prompt.rs` says which directive each one is.
//!
//! In a [bare](Session::bare) session it says what follows `/aside` in the prompt, which nothing else hears. Without
//! any, it makes a title of the first words, or an answer of the question.

mod agent;
mod calls;
mod lines;
mod prompt;
mod shapes;
mod speech;

pub use agent::run;

use crate::{
    About, Ask, Attachment, Background, Cached, Codec, Command, Event, Failure, Launch, Out, Outcome, Reply, Session,
    cache,
    command::{LATER, in_words},
    read::string,
    written,
};
use api::{
    accounts::{Limits, Window},
    messages::{Part, Trigger},
    threads::{BackgroundKind, PermissionMode},
    turns::Usage,
};
use lines::{Input, Output};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{env, mem::take, path::Path};

/// Set for a session that only answers.
const BARE: &str = "BOITE_ECHO_BARE";
/// The instructions it is started with.
const TOLD: &str = "BOITE_ECHO_TOLD";
/// The one thing it can leave running.
const LEFT: &str = "echo-left";
/// The one request it can lose.
const CUT: &str = "echo-cut";
/// The name of the conversation it goes on with.
const SESSION: &str = "BOITE_ECHO_SESSION";
/// Set for a mochi, whose first prompts are long: it says a text in fewer pieces.
const MOCHI: &str = "BOITE_ECHO_MOCHI";

/// Whether this is a copy of a conversation, in a test where none is compacted.
fn keeps() -> bool {
    env::var_os("BOITE_ECHO_KEEPS").is_some() && env::var(SESSION).is_ok_and(|name| name.contains('~'))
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
        ..Launch::default()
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
    /// It said that it is there since the core last asked.
    #[serde(skip)]
    is_alive: bool,
    /// How long the cache of this turn lives, when its prompt says it.
    #[serde(default)]
    cached: Option<u32>,
}

const WINDOW: Option<u64> = Some(2000);

/// Whether nothing is to be asked in this mode.
fn trusts(mode: PermissionMode) -> bool {
    matches!(mode, PermissionMode::Yolo | PermissionMode::BypassPermissions)
}

impl Echo {
    pub fn open(session: &Session, _: &mut Out) -> Self {
        Self { trusted: trusts(session.permission_mode), ..Self::default() }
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
            Output::Ask { id, text, options, closed, multiple, waits } => {
                let about = About::Question { text, options, allow_text: !closed, multiple, waits };
                Event::Ask(Box::new(Ask { id, about }))
            }
            Output::Allow { .. } if self.trusted => return out.send(&Input::Answer(Some("allowed".into()))),
            Output::Allow { id, tool, input, description } => {
                let path = string(&input["file_path"]);
                Event::Ask(Box::new(Ask { id, about: About::Permission { tool, input, description, path } }))
            }
            Output::Tasks(tasks) => Event::Tasks(tasks),
            Output::Suggest(text) => Event::Suggestion(text),
            Output::Context(tokens) => Event::Context { tokens, window: WINDOW, breakdown: None },
            Output::Cached(seconds) => {
                self.cached = Some(seconds);
                return;
            }
            Output::Used(used_percent) => {
                let window = Window {
                    id: "session".into(),
                    label: "5h".into(),
                    used_percent,
                    resets_at: None,
                    duration_ms: None,
                    primary: None,
                    outside_percent: None,
                };
                Event::Limits(Limits { windows: vec![window], ..Limits::default() })
            }
            Output::Notice(message) => Event::part(Part::Error { message }),
            Output::Cut(text) => {
                out.event(Event::Request(CUT.into()));
                out.event(Event::Text(text));
                Event::TakeBack(CUT.into())
            }
            Output::Compacted { before: pre_tokens, after: post_tokens, asked } => {
                if let Some(tokens) = post_tokens {
                    out.event(Event::Context { tokens, window: WINDOW, breakdown: None });
                }
                let trigger = if asked { Trigger::Manual } else { Trigger::Auto };
                Event::part(Part::Compaction { trigger, pre_tokens, post_tokens, summary: None, background: None })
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
            Output::Begin(text) => Event::Begin { text, label: None, is_wake: false },
            Output::Untold(message) => Event::Untold(message),
            Output::Taken(message) => Event::Taken(message),
            Output::Spent(words) => self.usage(words),
            Output::Cost(usage) => {
                self.counted = true;
                Event::Usage(usage)
            }
            Output::Alive => {
                self.is_alive = true;
                return;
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

    fn is_heard(&mut self) -> bool {
        take(&mut self.is_alive)
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        let input = match command {
            Command::Steer(prompt) if self.deaf => return out.untold(&prompt),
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
                    let words = in_words(&answer);
                    let said = answer.option_ids.into_iter().chain(words).filter(|said| !said.is_empty());
                    Some(said.collect::<Vec<_>>().join(" "))
                }
                Reply::Later => Some(LATER.into()),
                Reply::Skipped => None,
            }),
        };
        out.send(&input);
    }

    /// Neither its effort nor its speed changes what it says, and it asks before its calls or not as it is told last.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        self.trusted = trusts(to.permission_mode);
        let Session { permission_mode, effort, speed, .. } = to.clone();
        Session { permission_mode, effort, speed, ..from.clone() } == *to
    }

    fn retune(&mut self, _: &Session, to: &Session, out: &mut Out) {
        if self.hears {
            out.events.extend([Event::Effort(to.effort.clone()), Event::Speed(to.speed.clone())]);
        }
    }

    fn allow(&mut self, mode: PermissionMode, _: &mut Out) -> bool {
        self.trusted = if self.hears { trusts(mode) } else { self.trusted };
        self.hears
    }

    fn steers(&self) -> bool {
        self.hears
    }

    fn says_taken(&self) -> bool {
        true
    }

    fn save(&self) -> Box<RawValue> {
        written(self)
    }
}

/// What it says of an image it was given, with its name or without.
fn seen(file: &Attachment, is_named: bool) -> Option<String> {
    let Attachment::Image { mime_type, path, data, .. } = file else { return None };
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
