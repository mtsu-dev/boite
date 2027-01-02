//! The process of the test agent: it does what its prompts say, one step after the other.

use super::{
    BARE, Input, LEFT, Output, SESSION, TOLD, keeps,
    prompt::{Step, aside, passed, spoken, steps},
    shapes::{COMPACTED, call, commands, compacted, shown, tasks},
    speech::{PACE, Said},
};
use api::{
    Time,
    messages::{Tool, ToolStatus},
    providers::Model,
    questions::QuestionOption,
    threads::BackgroundState,
    turns::Usage,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env,
    io::{BufRead, Write, stdin, stdout},
    mem::take,
    process::{self, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread::{sleep, spawn},
    time::{Duration, Instant},
};

/// How full its window is before all it is told, and what a call adds.
const FLOOR: u64 = 100;
pub const CALL: u64 = 25;
/// How long it takes to go on once what it left running is over.
const LOOKS: Duration = Duration::from_millis(60);

/// The agent itself: `boite echo`.
pub fn run() {
    // Before its first word: one that the system has no thread left for has then said nothing, and starts again.
    let (pass, inputs) = channel();
    spawn(move || {
        let lines = stdin().lock().lines().map_while(Result::ok);
        lines.filter_map(|line| serde_json::from_str(&line).ok()).try_for_each(|input| pass.send(input))
    });
    let thread = env::var(api::agent::env::THREAD).unwrap_or_default();
    say(&Output::Session(env::var(SESSION).unwrap_or_else(|_| format!("echo-{thread}"))));
    if let Ok(models) = env::var("BOITE_ECHO_MODELS") {
        let model = |id: &str| Model { id: id.into(), name: id.to_uppercase(), ..Model::default() };
        say(&Output::Models(models.split(' ').map(model).collect()));
    }
    let mut agent = Agent {
        inputs,
        seen: String::new(),
        pace: None,
        said: Said::default(),
        full: None,
        cached: None,
        added: VecDeque::new(),
        heard: false,
        answers: VecDeque::new(),
        crowded: 0,
        leave: None,
        quits: false,
        linger: Duration::ZERO,
    };
    let bare = env::var_os(BARE).is_some();
    if !bare {
        say(&Output::Commands(commands()));
    }
    let told = env::var(TOLD).map_or(0, |told| told.encode_utf16().count() as u64);
    let mut next = None;
    while let Some(input) = next.take().or_else(|| agent.inputs.recv().ok()) {
        match input {
            Input::See(images) => agent.seen = images,
            Input::Prompt(prompt) => match passed(&prompt) {
                Some(text) => {
                    say(&Output::Text(text));
                    say(&Output::Done { words: 0 });
                }
                None => {
                    agent.full = Some(FLOOR + told + prompt.encode_utf16().count() as u64);
                    // Apart from a conversation, its images are no part of the answer.
                    let sees = bare && !take(&mut agent.seen).is_empty();
                    agent.turn(&if bare { aside(&prompt, sees) } else { steps(&prompt) });
                }
            },
            Input::Compact if keeps() => say(&Output::Failed("It keeps all of it.".into())),
            Input::Compact => {
                say(&compacted(Some(COMPACTED), true));
                say(&Output::Done { words: 0 });
            }
            Input::Add { message, .. } => message.into_iter().for_each(|message| say(&Output::Untold(message))),
            Input::Answer(_) | Input::Interrupt => {}
        }
        if agent.quits {
            return;
        }
        if let Some((time, left)) = agent.leave.take() {
            sleep(time);
            let text = match left {
                Left::Says(text) => text,
                Left::Ends(state) => {
                    say(&Output::Over { id: LEFT.into(), state });
                    say(&Output::Left(None));
                    continue;
                }
            };
            say(&Output::Left(None));
            // It takes a moment to look at what that gave, and is gone if its input was closed meanwhile.
            match agent.inputs.recv_timeout(LOOKS) {
                Err(RecvTimeoutError::Disconnected) => break,
                came => next = came.ok(),
            }
            say(&Output::Begin("It is over.".into()));
            if let Some(why) = text.strip_prefix("/busy ") {
                say(&Output::Busy(why.into()));
                continue;
            }
            say(&Output::Text(text));
            say(&Output::Done { words: 1 });
        }
    }
    sleep(agent.linger);
}

/// What comes of what it left running.
enum Left {
    /// It says so in a turn of its own.
    Says(String),
    /// Nothing is said of it, however it ended.
    Ends(BackgroundState),
}

pub struct Agent {
    inputs: Receiver<Input>,
    /// What it says of the images of its next prompt.
    seen: String,
    /// How long it waits after a word, when it goes word by word.
    pub pace: Option<Duration>,
    pub said: Said,
    /// How full its window is, while it knows.
    pub full: Option<u64>,
    /// How much of each of its turns its provider had at hand, once a prompt said it.
    cached: Option<u64>,
    /// What came while it did something else.
    added: VecDeque<(Option<i64>, String)>,
    /// Whether something was added to its turn, however early.
    heard: bool,
    answers: VecDeque<Option<String>>,
    /// How many of its turns there was no room for.
    crowded: u32,
    /// What it leaves running once it has answered, for how long, and what comes of it.
    leave: Option<(Duration, Left)>,
    /// It ends once it has answered.
    quits: bool,
    linger: Duration,
}

/// Something it does, or the way its turn ends before the end of its prompt.
pub type Doing<T> = Result<T, Output>;

impl Agent {
    fn turn(&mut self, steps: &[Step]) {
        let pace = env::var("BOITE_ECHO_PACE").ok().and_then(|pace| pace.parse().ok());
        self.pace = pace.map(Duration::from_millis);
        self.said = Said::default();
        self.answers.clear();
        let only = steps.iter().rev().filter(|step| step.acts).find_map(|step| step.line.strip_prefix("/say "));
        let ended = match env::var(SESSION).as_deref() {
            // The one it never heard of.
            Ok("gone") => Err(Output::Lost),
            _ => self.follow(steps, only.is_none()),
        };
        if let (Ok(()), Some(text)) = (&ended, only) {
            self.tell(text);
        }
        if let Some(full) = self.full.filter(|_| matches!(ended, Ok(()) | Err(Output::Stopped))) {
            say(&Output::Context(full));
        }
        let words = self.said.words;
        say(&match ended {
            Ok(()) => {
                if let Some(cache_read_tokens) = self.cached {
                    say(&Output::Cost(Usage { output_tokens: words, cache_read_tokens, ..Usage::default() }));
                }
                Output::Done { words }
            }
            Err(end) => {
                say(&Output::Spent(words));
                end
            }
        });
        // The turn ended before it could be said.
        self.added.clear();
        self.heard = false;
    }

    /// Does one thing after the other, and says what was added in between.
    fn follow(&mut self, steps: &[Step], repeats: bool) -> Doing<()> {
        let images = take(&mut self.seen);
        self.repeat(&images)?;
        for (number, step) in steps.iter().enumerate() {
            if step.acts {
                self.act(number, &step.line, steps)?;
            } else if repeats {
                self.repeat(&step.line)?;
            }
            while let Some((message, more)) = self.added.pop_front() {
                message.into_iter().for_each(|message| say(&Output::Taken(message)));
                self.repeat(&more)?;
            }
        }
        Ok(())
    }

    /// Does what a directive says.
    fn act(&mut self, number: usize, line: &str, steps: &[Step]) -> Doing<()> {
        let id = format!("echo-{number}");
        let (directive, rest) = line.split_once(' ').unwrap_or((line, ""));
        let millis = |or| Duration::from_millis(rest.parse().unwrap_or(or));
        match directive {
            "/slow" => self.pace = Some(millis(100)),
            "/pause" => self.pause(millis(0))?,
            "/linger" => self.linger = millis(100),
            "/leave" | "/drop" | "/forget" => {
                let (time, text) = rest.split_once(' ').unwrap_or((rest, ""));
                say(&Output::Left(Some(text.into())));
                let left = match directive {
                    "/leave" => Left::Says(text.into()),
                    "/drop" => Left::Ends(BackgroundState::Error),
                    _ => Left::Ends(BackgroundState::Completed),
                };
                self.leave = Some((Duration::from_millis(time.parse().unwrap_or(100)), left));
            }
            "/quit" => self.quits = true,
            "/fail" => return Err(Output::Failed(rest.into())),
            "/busy" => return Err(Output::Busy(rest.into())),
            "/crowded" if self.crowded < rest.parse().unwrap_or(1) => {
                self.crowded += 1;
                return Err(Output::Busy("Selected model is at capacity. Please try a different model.".into()));
            }
            "/limit" => return Err(Output::Limit(Time::now().0 + rest.parse::<i64>().unwrap_or(0))),
            "/lose" if number == 0 || env::var_os(SESSION).is_some() => return Err(Output::Lost),
            "/signout" => return Err(Output::SignedOut),
            "/alive" => say(&Output::Alive),
            "/notice" => say(&Output::Notice(rest.into())),
            "/cut" => say(&Output::Cut(rest.into())),
            "/suggest" => say(&Output::Suggest(rest.into())),
            "/cached" => {
                let (seconds, tokens) = rest.split_once(' ').unwrap_or((rest, ""));
                self.cached = tokens.parse().ok().or(self.cached);
                say(&Output::Cached(seconds.parse().unwrap_or(0)));
            }
            "/context" => self.fills(rest.parse().unwrap_or(0)),
            "/compact" => {
                self.full = rest.is_empty().then_some(COMPACTED);
                say(&compacted(self.full, false));
            }
            "/used" => say(&Output::Used(rest.parse().unwrap_or_default())),
            "/tasks" => say(&Output::Tasks(tasks(rest))),
            "/think" if rest.is_empty() => self.think(&format!("thinking about: {}", spoken(steps, "")))?,
            "/think" => self.think(rest)?,
            "/told" => self.tell(&format!("{}\n{rest}\n", env::var(TOLD).unwrap_or_default())),
            "/flood" => self.flood(rest.parse().unwrap_or(0)),
            "/wake" => {
                let (seconds, prompt) = rest.split_once(' ').unwrap_or((rest, ""));
                let input = json!({ "delaySeconds": seconds.parse::<u64>().unwrap_or(60), "prompt": prompt });
                let output = Some(format!("Next wakeup scheduled (in {seconds}s)."));
                let asks = call(id, "ScheduleWakeup", input);
                say(&Output::Tool(Box::new(Tool { status: ToolStatus::Done, output, ..asks })));
            }
            "/tool" => {
                let shell = call(id, "Shell", json!({ "command": format!("echo {rest}") }));
                self.work(Tool { exit_code: Some(0), ..shell }, self.pace.unwrap_or(PACE), rest)?;
            }
            "/call" => {
                self.work(call(id, "fake_tool", json!({ "echo": true })), millis(5), "ok")?;
                // Its next request says how much that was, whatever was known before.
                self.fills(self.full.unwrap_or(COMPACTED) + CALL);
            }
            "/show" => {
                let (shown, output) = shown(id, rest);
                self.work(shown, PACE, output)?;
            }
            "/type" => self.type_in(id)?,
            "/build" => self.build(id, millis(0))?,
            "/run" => {
                let mut words = rest.split_whitespace();
                let mut command = process::Command::new(words.next().unwrap_or_default());
                let said = self.run(command.args(words).stderr(Stdio::piped()))?;
                self.tell(&said);
            }
            "/shell" => {
                let (shell, flag) = if cfg!(windows) { ("cmd", "/c") } else { ("sh", "-c") };
                let said = self.run(process::Command::new(shell).args([flag, rest]).stderr(Stdio::null()))?;
                self.repeat(&said)?;
            }
            "/ask" | "/wonder" | "/choose" | "/allow" | "/permit" | "/open" => {
                let answer = self.ask(id, directive, rest)?;
                self.repeat(&answer)?;
            }
            "/hear" => {
                while !self.heard {
                    let input = self.inputs.recv();
                    self.take(input.map_err(|_| Output::Stopped)?)?;
                }
            }
            // Of the whole prompt, or said once already.
            _ => {}
        }
        Ok(())
    }

    /// Its window is that full, as its last request says.
    fn fills(&mut self, tokens: u64) {
        self.full = Some(tokens);
        say(&Output::Context(tokens));
    }

    /// Asks the person, in the shape that the directive names, and gives what it says of the answer.
    fn ask(&mut self, id: String, directive: &str, rest: &str) -> Doing<String> {
        let (tool, cards) = match directive {
            "/ask" | "/wonder" => {
                let (text, waits) = (rest.into(), directive == "/ask");
                say(&Output::Ask { id, text, options: vec![], closed: false, multiple: false, waits });
                return Ok(format!("{}\n", self.answer()?.unwrap_or_else(|| "skipped".into())));
            }
            "/choose" => {
                let option = |(id, label, description): (&str, &str, &str)| QuestionOption {
                    id: id.into(),
                    label: label.into(),
                    description: Some(description.into()),
                };
                let options = [("short", "Short", "one line back"), ("long", "Long", "the whole prompt back")];
                let text = "Which shape should the echo take?".into();
                let options = options.map(option).into();
                say(&Output::Ask { id, text, options, closed: false, multiple: false, waits: true });
                let answer = self.answer()?.map(|answer| format!("answered {answer}"));
                return Ok(answer.unwrap_or_else(|| "question cancelled".into()));
            }
            "/allow" => ("Shell", vec![(json!({ "command": rest }), None)]),
            "/open" => {
                let card = |path| (json!({ "file_path": path }), Some(format!("the echo driver asks to read {path}")));
                ("fake_read", rest.split('|').map(card).collect())
            }
            _ => {
                let why = "the echo driver asks for a fake tool".to_string();
                ("fake_tool", vec![(json!({ "echo": true }), Some(why)); rest.parse().unwrap_or(1)])
            }
        };
        let answer = self.permit(&id, tool, cards)?;
        Ok(if directive == "/allow" { format!("{answer}\n") } else { answer.into() })
    }

    fn take(&mut self, input: Input) -> Doing<()> {
        match input {
            Input::Interrupt => return Err(Output::Stopped),
            Input::Add { text, message } => {
                self.added.push_back((message, text));
                self.heard = true;
            }
            Input::Answer(answer) => self.answers.push_back(answer),
            // The core waits for the end of a turn before it asks for another.
            Input::See(_) | Input::Prompt(_) | Input::Compact => {}
        }
        Ok(())
    }

    pub fn pause(&mut self, time: Duration) -> Doing<()> {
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
}

pub fn say(output: &Output) {
    let mut out = stdout().lock();
    // Nobody left to read it: the core and its host are gone, so there is nothing to finish for.
    if serde_json::to_writer(&mut out, output).is_err() || out.write_all(b"\n").and_then(|()| out.flush()).is_err() {
        process::exit(0);
    }
}
