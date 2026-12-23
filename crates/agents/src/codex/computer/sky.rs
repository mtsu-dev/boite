//! The broker of Windows: a program in JavaScript, [`HOST`], that holds OpenAI's `@oai/sky` client.
//!
//! The client is a package of the ChatGPT app and no program of its own, so the Node beside it runs the host:
//! `node <host> <package> <helper> <codex>`. It says and asks what the broker of macOS does, so whoever holds one holds
//! the other the same way.

use super::{Answer, Said, Wish, answer};
use crate::{
    Out,
    read::{string, words},
};
use serde_json::{Value, json};
use std::time::Duration;

/// The program that holds the client, as a module of Node.
pub const HOST: &str = include_str!("sky.mjs");

const START: Duration = Duration::from_secs(30);
const REST: Duration = Duration::from_secs(5);
const BUSY: &str = "another Codex Computer Use command of this conversation is still running";

#[derive(Debug)]
struct Call {
    id: u64,
    tool: String,
    given: Value,
    is_told: bool,
    /// The question it waits for.
    asked: Option<Value>,
    refusal: Option<String>,
}

#[derive(Debug, Default)]
pub struct Sky {
    sent: u64,
    is_ready: bool,
    is_used: bool,
    /// The end of a turn that it was asked for.
    resting: Option<u64>,
    call: Option<Call>,
    over: Option<String>,
}

impl Sky {
    /// How long it has for what it does now, when that is not a call.
    pub fn patience(&self) -> Option<Duration> {
        match () {
            () if self.over.is_some() => None,
            () if !self.is_ready => Some(START),
            () => self.resting.map(|_| REST),
        }
    }

    /// It did not answer in time. A turn that does not end holds up nothing, for it ends with the helper.
    pub fn late(&mut self, waited: Duration, out: &mut Out) -> Vec<Said> {
        let seconds = waited.as_secs();
        if !self.is_ready {
            return self.end(format!("the Computer Use host was not ready after {seconds} s"));
        }
        if self.resting.take().is_some() {
            self.go_on(out);
            return vec![Said::Rested];
        }
        let tool = self.call.as_ref().map_or("", |call| &call.tool);
        self.end(format!("the Computer Use helper did not answer {tool} within {seconds} s"))
    }

    pub fn call(&mut self, tool: &str, given: Value, out: &mut Out) -> Result<(), String> {
        if let Some(over) = &self.over {
            return Err(over.clone());
        }
        if self.call.is_some() {
            return Err(BUSY.into());
        }
        self.sent += 1;
        self.call = Some(Call { id: self.sent, tool: tool.into(), given, is_told: false, asked: None, refusal: None });
        self.go_on(out);
        Ok(())
    }

    fn go_on(&mut self, out: &mut Out) {
        let is_free = self.is_ready && self.resting.is_none();
        let Some(call) = self.call.as_mut().filter(|call| !call.is_told && is_free) else { return };
        (call.is_told, self.is_used) = (true, true);
        out.send(&json!({ "type": "call", "id": call.id, "tool": call.tool, "arguments": call.given }));
    }

    pub fn allow(&mut self, decision: Result<(), String>, out: &mut Out) {
        let Some(call) = &mut self.call else { return };
        let Some(id) = call.asked.take() else { return };
        out.send(&json!({ "type": "approval", "id": id, "allow": decision.is_ok() }));
        if let Err(why) = decision {
            call.refusal.get_or_insert(why);
        }
    }

    /// Gives the mouse and the keyboard back to the person. Says whether it is asked to.
    pub fn rest(&mut self, out: &mut Out) -> bool {
        let is_due = self.is_used && self.over.is_none() && self.call.is_none() && self.resting.is_none();
        if is_due {
            self.sent += 1;
            (self.is_used, self.resting) = (false, Some(self.sent));
            out.send(&json!({ "type": "end_turn", "id": self.sent }));
        }
        is_due
    }

    /// Its process ended, after it complained of `complaint`.
    pub fn gone(&mut self, code: Option<i32>, complaint: &str) -> Vec<Said> {
        let code = code.map_or("none".into(), |code| code.to_string());
        let last = complaint.trim().lines().last().map(|line| format!(": {line}")).unwrap_or_default();
        self.end(format!("the Computer Use host exited (code {code}){last}"))
    }

    fn end(&mut self, why: String) -> Vec<Said> {
        if self.over.is_some() {
            return vec![];
        }
        let why = if self.is_ready { why } else { format!("the Codex Computer Use broker did not start: {why}") };
        self.over = Some(why.clone());
        let answer = self.call.take().map(|_| Said::Answer(Err(why.clone())));
        answer.into_iter().chain([Said::Over(why)]).collect()
    }

    pub fn hear(&mut self, line: &str, out: &mut Out) -> Vec<Said> {
        if self.over.is_some() || line.trim().is_empty() {
            return vec![];
        }
        let Ok(told) = serde_json::from_str::<Value>(line) else {
            return self.end("the Computer Use host wrote a line that is not JSON".into());
        };
        match words(&told["type"]) {
            "ready" => {
                self.is_ready = true;
                self.go_on(out);
                vec![Said::Ready]
            }
            "approval" => {
                let Some(call) = self.call.as_mut().filter(|call| call.is_told) else {
                    out.send(&json!({ "type": "approval", "id": told["id"], "allow": false }));
                    return vec![];
                };
                call.asked = Some(told["id"].clone());
                vec![Said::Asks(Wish {
                    message: words(&told["message"]).into(),
                    title: string(&told["toolTitle"]),
                    params: told["toolParams"].clone(),
                })]
            }
            "done" if self.resting.is_some() && told["id"].as_u64() == self.resting => {
                self.resting = None;
                self.go_on(out);
                vec![Said::Rested]
            }
            "done" => self.done(&told),
            _ => vec![],
        }
    }

    fn done(&mut self, told: &Value) -> Vec<Said> {
        let Some(call) = self.call.take_if(|call| told["id"].as_u64() == Some(call.id)) else { return vec![] };
        let error = words(&told["error"]);
        if let Some(why) = call.refusal {
            return vec![Said::Answer(Err(why))];
        }
        if told["ok"] == true {
            return vec![Said::Answer(Ok(answer::windows(&call.tool, &told["value"])))];
        }
        if told["fatal"] == true {
            let answer = Said::Answer(Err(error.into()));
            return [answer].into_iter().chain(self.end(error.into())).collect();
        }
        vec![Said::Answer(Ok(Answer::refusal(error)))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hears(sky: &mut Sky, line: Value) -> (Vec<Said>, Vec<Value>) {
        let mut out = Out::default();
        let said = sky.hear(&line.to_string(), &mut out);
        (said, out.stdin.lines().map(|line| serde_json::from_str(line).unwrap()).collect())
    }

    #[test]
    fn the_client_of_windows_is_held_like_the_one_of_macos() {
        let (mut sky, mut out) = (Sky::default(), Out::default());
        sky.call("click", json!({ "x": 1 }), &mut out).unwrap();
        assert_eq!((out.stdin.len(), sky.patience()), (0, Some(START)), "it is not there yet");
        let (said, told) = hears(&mut sky, json!({ "type": "ready" }));
        assert_eq!(said, [Said::Ready]);
        assert_eq!(told, [json!({ "type": "call", "id": 1, "tool": "click", "arguments": { "x": 1 } })]);
        let ask =
            json!({ "type": "approval", "id": "a", "message": "Allow?", "toolTitle": "Notepad", "toolParams": {} });
        assert!(matches!(&hears(&mut sky, ask).0[..], [Said::Asks(wish)] if wish.message == "Allow?"));
        let mut out = Out::default();
        sky.allow(Ok(()), &mut out);
        let told: Value = serde_json::from_str(&out.stdin).unwrap();
        assert_eq!(told, json!({ "type": "approval", "id": "a", "allow": true }));
        let (said, _) = hears(&mut sky, json!({ "type": "done", "id": 1, "ok": true, "value": null }));
        assert!(matches!(&said[..], [Said::Answer(Ok(_))]), "{said:?}");

        assert!(sky.rest(&mut out));
        sky.call("list_apps", json!({}), &mut out).unwrap();
        let (said, told) = hears(&mut sky, json!({ "type": "done", "id": 2, "ok": true, "value": null }));
        assert_eq!((said, told[0]["id"].clone()), (vec![Said::Rested], json!(3)));
        let no = json!({ "type": "done", "id": 3, "ok": false, "error": "no window", "fatal": false });
        assert!(matches!(&hears(&mut sky, no).0[..], [Said::Answer(Ok(answer))] if answer.is_error));

        sky.call("click", json!({}), &mut out).unwrap();
        let lost = json!({ "type": "done", "id": 4, "ok": false, "error": "helper exited", "fatal": true });
        let expected = [Said::Answer(Err("helper exited".into())), Said::Over("helper exited".into())];
        assert_eq!(hears(&mut sky, lost).0, expected);
        let why = "the Codex Computer Use broker did not start: the Computer Use host exited (code 1): no package";
        assert_eq!(Sky::default().gone(Some(1), "a\nno package\n"), [Said::Over(why.into())]);
    }
}
