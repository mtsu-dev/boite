//! What the test agent does before it goes on: programs it runs, and calls that take their time.

use super::{
    Output,
    agent::{Agent, CALL, Doing, say},
    shapes::call,
    speech::PACE,
};
use api::messages::{Tool, ToolStatus};
use serde_json::json;
use std::{
    io::Read,
    process::{Command, Stdio},
    thread::{JoinHandle, spawn},
    time::Duration,
};

impl Agent {
    /// Runs a program and gives all that it wrote.
    pub fn run(&mut self, command: &mut Command) -> Doing<String> {
        let mut child = match command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn() {
            Ok(child) => child,
            Err(error) => return Ok(error.to_string()),
        };
        let written = [child.stdout.take().map(read), child.stderr.take().map(read)];
        while written.iter().flatten().any(|reading| !reading.is_finished()) {
            if let Err(end) = self.pause(Duration::from_millis(1)) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(end);
            }
        }
        let _ = child.wait();
        Ok(written.into_iter().flatten().filter_map(|reading| reading.join().ok()).collect())
    }

    /// Makes a call that takes that long.
    pub fn work(&mut self, call: Tool, time: Duration, output: &str) -> Doing<()> {
        say(&Output::Tool(Box::new(Tool { exit_code: None, ..call.clone() })));
        self.pause(time)?;
        let output = Some(output.into());
        say(&Output::Tool(Box::new(Tool { status: ToolStatus::Done, output, ..call })));
        Ok(())
    }

    /// Writes the input of a call piece by piece, as a model does.
    pub fn type_in(&mut self, id: String) -> Doing<()> {
        const BEAT: Duration = Duration::from_millis(120);
        let input = r#"{"command":"echo streamed","description":"a streamed input"}"#;
        let typed = Tool { input_text: Some(Some(String::new())), ..call(id.clone(), "Bash", json!({})) };
        say(&Output::Tool(Box::new(typed)));
        for piece in [&input[..15], &input[15..30], &input[30..45], &input[45..]] {
            self.pause(BEAT)?;
            say(&Output::Typed { id: id.clone(), text: piece.into() });
        }
        self.pause(BEAT)?;
        self.work(call(id, "Bash", serde_json::from_str(input).unwrap_or_default()), PACE, "streamed")
    }

    /// Runs a command that prints a line every 50 ms, each unlike the others.
    pub fn build(&mut self, id: String, time: Duration) -> Doing<()> {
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
        self.full = self.full.map(|full| full + CALL);
        Ok(())
    }
}

/// Reads all of it, beside what else is done.
fn read(mut from: impl Read + Send + 'static) -> JoinHandle<String> {
    spawn(move || {
        let mut written = vec![];
        let _ = from.read_to_end(&mut written);
        String::from_utf8_lossy(&written).into_owned()
    })
}
