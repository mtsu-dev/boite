//! An errand: a program the core runs for itself, a sign-in or a question to an agent, and follows line by line.

use crate::{App, error::Result};
use host::{Child, Host, Output, Spec};
use std::{collections::VecDeque, time::Duration};

/// Its process ends when this is dropped.
pub struct Errand {
    /// Taken only by `drop`.
    child: Option<Child>,
    said: VecDeque<Said>,
    /// What it wrote that is not a whole line yet, on its output and on its error stream.
    open: [Vec<u8>; 2],
}

/// The last thing is always how it ended.
#[derive(Debug)]
pub enum Said {
    Line(String),
    /// A line of its error stream.
    Complaint(String),
    Ended {
        code: Option<i32>,
    },
}

impl Errand {
    pub fn start(app: &App, spec: Spec) -> Result<Self> {
        let child = app.host.spawn(Host::new_child()?, spec);
        Ok(Self { child: Some(child), said: VecDeque::new(), open: [vec![], vec![]] })
    }

    pub fn write(&mut self, text: String) {
        if let Some(child) = &mut self.child
            && !text.is_empty()
        {
            child.write(text);
        }
    }

    pub async fn next(&mut self) -> Said {
        while self.said.is_empty() {
            let child = self.child.as_mut().expect("held until dropped");
            match child.next().await {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => {
                    child.ack(at + bytes.len() as u64);
                    self.read(0, &bytes);
                }
                Output::Errors(bytes) => self.read(1, &bytes),
                Output::Exited(exit) => self.end(exit.code),
                Output::Lost(why) => {
                    self.read(1, why.as_bytes());
                    self.end(None);
                }
            }
        }
        self.said.pop_front().expect("not empty")
    }

    fn read(&mut self, stream: usize, bytes: &[u8]) {
        let open = &mut self.open[stream];
        open.extend_from_slice(bytes);
        let whole = open.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
        let lines: Vec<u8> = open.drain(..whole).collect();
        self.said.extend(String::from_utf8_lossy(&lines).lines().map(|line| said(stream, line)));
    }

    /// What it was still writing is a line as well.
    fn end(&mut self, code: Option<i32>) {
        for stream in [0, 1] {
            let rest = std::mem::take(&mut self.open[stream]);
            self.said.extend(String::from_utf8_lossy(&rest).lines().map(|line| said(stream, line)));
        }
        self.said.push_back(Said::Ended { code });
    }
}

fn said(stream: usize, line: &str) -> Said {
    if stream == 0 { Said::Line(line.into()) } else { Said::Complaint(line.into()) }
}

impl Drop for Errand {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            child.kill(Duration::ZERO);
            child.forget();
        }
    }
}
