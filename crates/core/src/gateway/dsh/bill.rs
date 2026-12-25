//! Who paid for an answer of OpenCode Go. Only that one says it, and only it can spend a balance beside its plan.

use serde_json::Value;
use std::mem::take;

/// Whether the plan paid for an answer.
pub fn is_paid(answer: &Value) -> bool {
    source(answer).is_some_and(|source| source == "go")
}

fn source(answer: &Value) -> Option<&Value> {
    let usage = &answer["usage"];
    let told = if usage["opencode"].is_object() { &usage["opencode"] } else { usage };
    told.get("billing_source")
}

/// An answer that comes in pieces: who paid is said near its end.
#[derive(Default)]
pub struct Bill {
    line: Vec<u8>,
    is_paid: bool,
}

impl Bill {
    /// Whether nothing speaks against passing these bytes on.
    pub fn read(&mut self, bytes: &[u8]) -> bool {
        for byte in bytes {
            if *byte != b'\n' {
                self.line.push(*byte);
            } else if !self.is_fine() {
                return false;
            }
        }
        true
    }

    fn is_fine(&mut self) -> bool {
        let line = take(&mut self.line);
        let Some(told) = line.strip_prefix(b"data:").map(<[u8]>::trim_ascii) else { return true };
        if told == b"[DONE]" {
            return self.is_paid;
        }
        let told: Value = serde_json::from_slice(told).unwrap_or_default();
        let Some(source) = source(&told) else { return true };
        self.is_paid = source == "go";
        self.is_paid
    }

    /// The same, once all of it was read.
    pub fn ends(&mut self) -> bool {
        self.is_fine() && self.is_paid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bill(pieces: &[&str]) -> bool {
        let mut bill = Bill::default();
        pieces.iter().all(|piece| bill.read(piece.as_bytes())) && bill.ends()
    }

    #[test]
    fn an_answer_says_that_the_plan_paid_or_is_refused() {
        let go = r#"data: {"usage":{"opencode":{"billing_source":"go"}}}"#;
        assert!(bill(&[go, "\n\n", "data: [DONE]\n\n"]) && bill(&[&go[..30], &go[30..]]));
        assert!(bill(&["data: {\"usage\":{\"billing_source\":\"go\"}}\n"]));
        // Nobody said, or somebody else pays, whatever came before.
        assert!(!bill(&["data: {\"choices\":[]}\n\n", "data: [DONE]\n\n"]) && !bill(&["data: {\"choices\":[]}\n"]));
        assert!(!bill(&[go, "\n", "data: {\"usage\":{\"billing_source\":\"zen\"}}\n", go, "\n"]));
    }
}
