//! The subagents of OpenCode, and what it leaves running beside the conversation.

use crate::read::{text, words};
use serde_json::{Value, json};

#[derive(Debug, Default)]
pub struct Work {
    children: Vec<Child>,
    jobs: Vec<Job>,
    /// What was told of it last.
    told: Vec<Value>,
}

#[derive(Debug, Default)]
struct Child {
    id: String,
    title: String,
    runs: Runs,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Runs {
    #[default]
    Not,
    /// For the prompt that started it.
    Prompt,
    /// Beside the conversation: nobody asked for anything, or the prompt ended well before it.
    Beside,
}

#[derive(Debug)]
struct Job {
    id: String,
    kind: &'static str,
    label: String,
    /// The conversation of the subagent that does it.
    child: String,
}

impl Work {
    /// `own` is the conversation, and `runs` whether a prompt does.
    pub fn note(&mut self, kind: &str, data: &Value, own: &str, runs: bool) {
        let session = words(&data["sessionID"]);
        match kind {
            "experimental.job.updated" => self.job(&data["info"], own),
            "session.created" => {
                let parent = words(&data["parentID"]);
                if parent == own || self.is_child(parent) {
                    self.child(session).title = text(&data["title"]);
                }
            }
            "session.execution.started" => {
                if let Some(child) = self.children.iter_mut().find(|child| child.id == session)
                    && child.runs != Runs::Beside
                {
                    child.runs = if runs { Runs::Prompt } else { Runs::Beside };
                }
            }
            "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted" => {
                self.over(session);
            }
            _ => {}
        }
    }

    pub fn is_child(&self, id: &str) -> bool {
        self.children.iter().any(|child| child.id == id)
    }

    fn child(&mut self, id: &str) -> &mut Child {
        let at = self.children.iter().position(|child| child.id == id).unwrap_or_else(|| {
            self.children.push(Child { id: id.into(), ..Child::default() });
            self.children.len() - 1
        });
        &mut self.children[at]
    }

    fn over(&mut self, child: &str) {
        self.children.iter_mut().filter(|known| known.id == child).for_each(|known| known.runs = Runs::Not);
    }

    fn job(&mut self, told: &Value, own: &str) {
        let (id, session) = (words(&told["id"]), words(&told["sessionID"]));
        if id.is_empty() || session != own && !self.is_child(session) {
            return;
        }
        let known = self.jobs.iter().position(|job| job.id == id);
        let mut child = text(&told["childSessionID"]);
        if told["status"] != "running" {
            // The last word on it can leave out what the first one said.
            let known = known.map(|at| self.jobs.remove(at).child).unwrap_or_default();
            return self.over(if child.is_empty() { &known } else { &child });
        }
        if child.is_empty() {
            child = known.map(|at| self.jobs[at].child.clone()).unwrap_or_default();
        } else {
            self.child(&child);
        }
        let names = ["description", "command", "title", "id"];
        let label = names.iter().map(|name| words(&told[*name])).find(|label| !label.is_empty()).unwrap_or(id);
        let kind = match words(&told["kind"]) {
            "shell" => "shell",
            "subagent" => "agent",
            _ => "other",
        };
        let job = Job { id: id.into(), kind, label: label.into(), child };
        match known {
            Some(at) => self.jobs[at] = job,
            None => self.jobs.push(job),
        }
    }

    /// A prompt is over. What it left running goes on beside the conversation if it ended well.
    pub fn ends(&mut self, well: bool) {
        for child in self.children.iter_mut().filter(|child| child.runs == Runs::Prompt) {
            child.runs = if well { Runs::Beside } else { Runs::Not };
        }
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty() && self.children.iter().all(|child| child.runs == Runs::Not)
    }

    /// What runs beside the conversation, when that is not what was told before.
    pub fn news(&mut self) -> Option<&[Value]> {
        let is_free = |child: &&Child| child.runs == Runs::Beside && self.jobs.iter().all(|job| job.child != child.id);
        let children = self.children.iter().filter(is_free).map(|child| {
            let named = if child.title.is_empty() { format!("subagent {}", child.id) } else { child.title.clone() };
            json!({ "id": child.id, "kind": "agent", "description": named })
        });
        let jobs = self.jobs.iter().map(|job| json!({ "id": job.id, "kind": job.kind, "description": job.label }));
        let all: Vec<_> = children.chain(jobs).collect();
        (all != self.told).then(|| {
            self.told = all;
            &*self.told
        })
    }
}
