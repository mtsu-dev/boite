//! The process of the test agent: it does what its prompts say, one step after the other.

use super::{
    BARE, Input, Output, TOLD,
    prompt::{Step, aside, passed, spoken, steps},
};
use api::{
    Time,
    messages::{Document, Tool, ToolStatus},
    providers::Model,
    questions::QuestionOption,
    threads::{Command, Task, TaskStatus},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env,
    io::{BufRead, ErrorKind, Write, stdin, stdout},
    process,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread::{sleep, spawn},
    time::{Duration, Instant},
};

/// The agent itself: `boite echo`.
pub fn run() {
    say(&Output::Session(format!("echo-{}", process::id())));
    if let Ok(models) = env::var("BOITE_ECHO_MODELS") {
        let model = |id: &str| Model { id: id.into(), name: id.to_uppercase(), ..Model::default() };
        say(&Output::Models(models.split(' ').map(model).collect()));
    }
    let (pass, inputs) = channel();
    spawn(move || {
        let lines = stdin().lock().lines().map_while(Result::ok);
        lines.filter_map(|line| serde_json::from_str(&line).ok()).try_for_each(|input| pass.send(input))
    });
    let mut agent = Agent {
        inputs,
        pace: Duration::ZERO,
        added: VecDeque::new(),
        heard: false,
        answers: VecDeque::new(),
        crowded: 0,
        leave: None,
        linger: Duration::ZERO,
    };
    let bare = env::var_os(BARE).is_some();
    if !bare {
        say(&Output::Commands(commands()));
    }
    while let Ok(input) = agent.inputs.recv() {
        match input {
            Input::Prompt(prompt) => match passed(&prompt) {
                Some(text) => {
                    say(&Output::Text(text));
                    say(&Output::Done { words: 0 });
                }
                None => agent.turn(&if bare { aside(&prompt) } else { steps(&prompt) }),
            },
            Input::Compact => {
                say(&Output::Compacted { before: None, after: 10 });
                say(&Output::Done { words: 0 });
            }
            Input::Add { message, .. } => message.into_iter().for_each(|message| say(&Output::Untold(message))),
            Input::Answer(_) | Input::Interrupt => {}
        }
        if let Some((time, text)) = agent.leave.take() {
            sleep(time);
            say(&Output::Left(None));
            say(&Output::Begin("It is over.".into()));
            say(&Output::Text(text));
            say(&Output::Done { words: 1 });
        }
    }
    sleep(agent.linger);
}

struct Agent {
    inputs: Receiver<Input>,
    /// How long it waits after a word.
    pace: Duration,
    /// What came while it did something else.
    added: VecDeque<String>,
    /// Whether something was added to its turn, however early.
    heard: bool,
    answers: VecDeque<Option<String>>,
    /// How many of its turns there was no room for.
    crowded: u32,
    /// What it does once it has answered.
    leave: Option<(Duration, String)>,
    linger: Duration,
}

/// Something it does, or the way its turn ends before the end of its prompt.
type Doing<T> = Result<T, Output>;

impl Agent {
    fn turn(&mut self, steps: &[Step]) {
        let pace = env::var("BOITE_ECHO_PACE").ok().and_then(|pace| pace.parse().ok());
        self.pace = Duration::from_millis(pace.unwrap_or(15));
        self.answers.clear();
        let only = steps.iter().rev().filter(|step| step.acts).find_map(|step| step.line.strip_prefix("/say "));
        let mut words = 0;
        let ended = steps.iter().enumerate().try_for_each(|(number, step)| {
            words += match only {
                _ if step.acts => self.act(number, &step.line, steps)?,
                None => self.repeat(&step.line)?,
                Some(_) => 0,
            };
            while let Some(more) = self.added.pop_front() {
                words += self.repeat(&format!("{more}\n"))?;
            }
            Ok(())
        });
        if let (Ok(()), Some(text)) = (&ended, only) {
            say(&Output::Text(text.into()));
        }
        say(&ended.err().unwrap_or(Output::Done { words }));
        // The turn ended before it could be said.
        self.added.clear();
        self.heard = false;
    }

    /// Says a text word by word, and how many they were.
    fn repeat(&mut self, text: &str) -> Doing<u64> {
        let mut words = 0;
        for word in text.split_inclusive(' ') {
            words += u64::from(!word.trim().is_empty());
            say(&Output::Text(word.into()));
            self.pause(self.pace)?;
        }
        Ok(words)
    }

    /// Does what a directive says. Gives how many words it said, if that counts.
    fn act(&mut self, number: usize, line: &str, steps: &[Step]) -> Doing<u64> {
        let id = format!("echo-{number}");
        let (directive, rest) = line.split_once(' ').unwrap_or((line, ""));
        let millis = |or| Duration::from_millis(rest.parse().unwrap_or(or));
        match directive {
            "/slow" => self.pace = millis(100),
            "/pause" => self.pause(millis(0))?,
            "/linger" => self.linger = millis(100),
            "/leave" => {
                let (time, text) = rest.split_once(' ').unwrap_or((rest, ""));
                say(&Output::Left(Some(text.into())));
                self.leave = Some((Duration::from_millis(time.parse().unwrap_or(100)), text.into()));
            }
            "/fail" => return Err(Output::Failed(rest.into())),
            "/busy" => return Err(Output::Busy(rest.into())),
            "/crowded" if self.crowded < rest.parse().unwrap_or(1) => {
                self.crowded += 1;
                return Err(Output::Busy("Selected model is at capacity. Please try a different model.".into()));
            }
            "/limit" => return Err(Output::Limit(Time::now().0 + rest.parse::<i64>().unwrap_or(0))),
            "/lose" if number == 0 => return Err(Output::Lost),
            "/signout" => return Err(Output::SignedOut),
            "/notice" => say(&Output::Notice(rest.into())),
            "/suggest" => say(&Output::Suggest(rest.into())),
            "/context" => say(&Output::Context(rest.parse().unwrap_or(0))),
            "/compact" => say(&Output::Compacted { before: Some(1800), after: 300 }),
            "/used" => say(&Output::Used(rest.parse().unwrap_or_default())),
            "/tasks" => say(&Output::Tasks(tasks(rest))),
            "/think" if rest.is_empty() => say(&Output::Thinking(format!("thinking about: {}", spoken(steps)))),
            "/think" => say(&Output::Thinking(rest.into())),
            "/shout" => return self.repeat(&format!("{}\n", rest.to_uppercase())),
            "/told" => say(&Output::Text(format!("{}\n{rest}\n", env::var(TOLD).unwrap_or_default()))),
            "/flood" => flood(rest.parse().unwrap_or(0)),
            "/wake" => {
                let (seconds, prompt) = rest.split_once(' ').unwrap_or((rest, ""));
                let input = json!({ "delaySeconds": seconds.parse::<u64>().unwrap_or(60), "prompt": prompt });
                say(&Output::Tool(Box::new(Tool { status: ToolStatus::Done, ..call(id, "ScheduleWakeup", input) })));
            }
            "/tool" => {
                let shell = call(id, "Shell", json!({ "command": format!("echo {rest}") }));
                self.work(Tool { exit_code: Some(0), ..shell }, self.pace, rest)?;
            }
            "/call" => self.work(call(id, "fake_tool", json!({ "echo": true })), millis(5), "ok")?,
            "/show" => self.work(shown(id, rest), millis(5), "shown")?,
            "/type" => self.type_in(id)?,
            "/build" => self.build(id, millis(0))?,
            "/run" => {
                let mut words = rest.split_whitespace().map(String::from);
                let mut command = process::Command::new(words.next().unwrap_or_default());
                command.args(words);
                let running = spawn(move || command.output());
                while !running.is_finished() {
                    self.pause(Duration::from_millis(1))?;
                }
                let ran = running.join().unwrap_or_else(|_| Err(ErrorKind::Other.into()));
                say(&Output::Text(ran.map_or_else(
                    |error| error.to_string(),
                    |ran| [ran.stdout, ran.stderr].map(|text| String::from_utf8_lossy(&text).into_owned()).concat(),
                )));
            }
            "/ask" => {
                say(&Output::Ask { id, text: rest.into(), options: vec![] });
                let answer = self.answer()?.unwrap_or_else(|| "skipped".into());
                say(&Output::Text(format!("{answer}\n")));
            }
            "/choose" => {
                let option = |id: &str, label: &str, description: &str| QuestionOption {
                    id: id.into(),
                    label: label.into(),
                    description: Some(description.into()),
                };
                let options =
                    vec![option("short", "Short", "one line back"), option("long", "Long", "the whole prompt back")];
                say(&Output::Ask { id, text: "Which shape should the echo take?".into(), options });
                let answer = self.answer()?.map(|answer| format!("answered {answer}"));
                say(&Output::Text(answer.unwrap_or_else(|| "question cancelled".into())));
            }
            "/allow" => {
                let answer = self.permit(&id, "Shell", vec![(json!({ "command": rest }), None)])?;
                say(&Output::Text(format!("{answer}\n")));
            }
            "/permit" => {
                let why = "the echo driver asks for a fake tool".to_string();
                let cards = vec![(json!({ "echo": true }), Some(why)); rest.parse().unwrap_or(1)];
                say(&Output::Text(self.permit(&id, "fake_tool", cards)?.into()));
            }
            "/open" => {
                let card = |path| (json!({ "file_path": path }), Some(format!("the echo driver asks to read {path}")));
                say(&Output::Text(self.permit(&id, "fake_read", rest.split('|').map(card).collect())?.into()));
            }
            "/hear" => {
                while !self.heard {
                    let input = self.inputs.recv();
                    self.take(input.map_err(|_| Output::Stopped)?)?;
                }
            }
            "/aside" | "/deaf" | "/say" | "/crowded" => {}
            _ => return self.repeat(&format!("{line}\n")),
        }
        Ok(0)
    }

    fn take(&mut self, input: Input) -> Doing<()> {
        match input {
            Input::Interrupt => return Err(Output::Stopped),
            Input::Add { text, .. } => {
                self.added.push_back(text);
                self.heard = true;
            }
            Input::Answer(answer) => self.answers.push_back(answer),
            // The core waits for the end of a turn before it asks for another.
            Input::Prompt(_) | Input::Compact => {}
        }
        Ok(())
    }

    fn pause(&mut self, time: Duration) -> Doing<()> {
        let end = Instant::now() + time;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.inputs.recv_timeout(left) {
                Ok(input) => self.take(input)?,
                Err(RecvTimeoutError::Timeout) => return Ok(()),
                // Nobody tells it anything any more, and it still finishes its turn.
                Err(RecvTimeoutError::Disconnected) => {
                    sleep(left);
                    return Ok(());
                }
            }
        }
    }

    fn answer(&mut self) -> Doing<Option<String>> {
        while self.answers.is_empty() {
            let input = self.inputs.recv();
            self.take(input.map_err(|_| Output::Stopped)?)?;
        }
        Ok(self.answers.pop_front().flatten())
    }

    /// Asks for all of it at once, as an agent that makes several calls does.
    fn permit(&mut self, id: &str, tool: &str, cards: Vec<(Value, Option<String>)>) -> Doing<&'static str> {
        let count = cards.len();
        for (index, (input, description)) in cards.into_iter().enumerate() {
            say(&Output::Allow { id: format!("{id}-{index}"), tool: tool.into(), input, description });
        }
        let mut answer = "allowed";
        for _ in 0..count {
            if self.answer()?.is_none_or(|given| given != "allowed") {
                answer = "denied";
            }
        }
        Ok(answer)
    }

    /// Makes a call that takes that long.
    fn work(&mut self, call: Tool, time: Duration, output: &str) -> Doing<()> {
        say(&Output::Tool(Box::new(Tool { exit_code: None, ..call.clone() })));
        self.pause(time)?;
        let output = Some(output.into());
        say(&Output::Tool(Box::new(Tool { status: ToolStatus::Done, output, ..call })));
        Ok(())
    }

    /// Writes the input of a call piece by piece, as a model does.
    fn type_in(&mut self, id: String) -> Doing<()> {
        const PIECE: Duration = Duration::from_millis(120);
        let input = r#"{"command":"echo streamed","description":"a streamed input"}"#;
        say(&Output::Tool(Box::new(call(id.clone(), "Bash", json!({})))));
        for piece in [&input[..15], &input[15..30], &input[30..45], &input[45..]] {
            self.pause(PIECE)?;
            say(&Output::Typed { id: id.clone(), text: piece.into() });
        }
        self.pause(PIECE)?;
        self.work(call(id, "Bash", serde_json::from_str(input).unwrap_or_default()), PIECE, "streamed")
    }

    /// Runs a command that prints a line every 50 ms, each unlike the others.
    fn build(&mut self, id: String, time: Duration) -> Doing<()> {
        const LINE: Duration = Duration::from_millis(50);
        let build = call(id.clone(), "Bash", json!({ "command": "echo build" }));
        say(&Output::Tool(Box::new(build.clone())));
        let mut output = String::new();
        for line in 0..time.as_millis().div_ceil(LINE.as_millis()) as u32 {
            self.pause(LINE)?;
            let text = format!(
                "   Compiling crate-{} v0.{}.{} (/work/target/debug/build/crate-{0}-{:08x}{:08x}) in {} ms\n",
                line % 97,
                line % 13,
                line % 7,
                (line + 1).wrapping_mul(2_654_435_761),
                (line + 7).wrapping_mul(40_503),
                line * 37 % 1000
            );
            output += &text;
            say(&Output::Printed { id: id.clone(), text });
        }
        say(&Output::Tool(Box::new(Tool { status: ToolStatus::Done, output: Some(output), ..build })));
        Ok(())
    }
}

fn call(tool_id: String, name: &str, input: Value) -> Tool {
    Tool { tool_id, name: name.into(), input, ..Tool::default() }
}

/// A call that gives something to look at.
fn shown(id: String, kind: &str) -> Tool {
    let (name, input, document) = match kind {
        "diff" => {
            let old_text = "export function boot() {\n  return start();\n}".to_string();
            let new_text = "export function boot() {\n  return start({ warm: true });\n  log('booted');\n}".to_string();
            let path = "src/app.ts".to_string();
            let input = json!({ "file_path": path, "old_string": old_text, "new_string": new_text });
            ("Edit", input, Document::Diff { path, old_text, new_text })
        }
        "image" => {
            let data =
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
            let (mime_type, alt) = ("image/png".into(), Some("one pixel".into()));
            ("Screenshot", json!({ "region": "window" }), Document::Image { mime_type, data: data.into(), alt })
        }
        _ => {
            let title = Some("README.md".into());
            let text = "# README\n- the first item\n- the second item\n```ts\nexport const answer = 42;\n```".into();
            ("Read", json!({ "file_path": "README.md" }), Document::Markdown { title, text })
        }
    };
    Tool { documents: vec![document], ..call(id, name, input) }
}

/// So many characters, as fast as they go.
fn flood(mut left: usize) {
    for line in 0.. {
        if left == 0 {
            break;
        }
        let mut text = format!("flood {line:010} {}\n", ".".repeat(46));
        text.truncate(left);
        left -= text.len();
        say(&Output::Text(text));
    }
}

fn commands() -> Vec<Command> {
    let command = |name: &str, description: &str, hint: Option<&str>| Command {
        name: name.into(),
        description: Some(description.into()),
        hint: hint.map(Into::into),
    };
    vec![
        command("shout", "The prompt back in capitals", Some("<text>")),
        command("whisper", "The prompt back as it came", None),
    ]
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
