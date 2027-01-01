//! What Codex waits for: a permission, or answers to its questions.

use super::Codex;
use crate::{
    About, Ask, Event, Out, Reply,
    command::{LATER, in_words},
    read::{list, options, question, text, words},
    rpc,
};
use api::{Time, threads::PermissionMode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What an answer has to look like.
#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Wait {
    /// Yes or no, to a command or a change.
    Word,
    /// The rights themselves, or none.
    Rights(Value),
    /// Yes or no, to the call of an MCP server.
    Call,
    /// One of the questions of the request, by its name there.
    Question(String),
}

impl Codex {
    pub(super) fn request(&mut self, request: Value, method: &str, params: &Value, out: &mut Out) {
        let why = params["reason"].as_str().or(params["message"].as_str()).map(String::from);
        let permission =
            |tool: &str, input| About::Permission { tool: tool.into(), input, description: why, path: None };
        let (wait, about) = match method {
            "item/commandExecution/requestApproval" => {
                let input = json!({ "command": text(&params["command"]), "cwd": params["cwd"] });
                (Wait::Word, permission("Bash", input))
            }
            "item/fileChange/requestApproval" => {
                (Wait::Word, permission("ApplyPatch", json!({ "grantRoot": params["grantRoot"] })))
            }
            "item/permissions/requestApproval" => {
                let rights = &params["permissions"];
                let input = json!({ "permissions": rights, "cwd": params["cwd"] });
                (Wait::Rights(rights.clone()), permission("Permissions", input))
            }
            "mcpServer/elicitation/request" if takes_a_word(params) => {
                let (tool, meta) = (format!("mcp:{}", text(&params["serverName"])), &params["_meta"]);
                let input = json!({ "message": params["message"], "tool_title": meta["tool_title"],
                    "tool_params": meta["tool_params"] });
                (Wait::Call, permission(&tool, input))
            }
            "mcpServer/elicitation/request" => return rpc::answer(out, &request, json!({ "action": "decline" })),
            "item/tool/requestUserInput" => {
                let is_helper =
                    params["threadId"].as_str().is_some_and(|thread| self.thread.as_deref() != Some(thread));
                for asked in list(&params["questions"]) {
                    self.wait(&request, Wait::Question(text(&asked["id"])), card(asked, is_helper), out);
                }
                return self.questions_over(&request, out);
            }
            "currentTime/read" => return rpc::answer(out, &request, json!({ "currentTimeAt": Time::now().0 / 1000 })),
            _ => return rpc::refuse(out, &request, -32603, &format!("boite does not implement {method}")),
        };
        self.wait(&request, wait, about, out);
    }

    fn wait(&mut self, request: &Value, wait: Wait, about: About, out: &mut Out) {
        let (id, is_question) = match &wait {
            Wait::Question(name) => (format!("{request} {name}"), true),
            Wait::Word | Wait::Rights(_) | Wait::Call => (request.to_string(), false),
        };
        self.turn.asks.insert(id.clone(), (request.clone(), wait));
        if self.session.permission_mode == PermissionMode::Yolo && !is_question {
            return self.reply(&id, Reply::Allow { always: false }, out);
        }
        self.turn.writing.stop();
        out.event(Event::Ask(Box::new(Ask { id, about })));
    }

    pub(super) fn reply(&mut self, ask: &str, reply: Reply, out: &mut Out) {
        let Some((request, wait)) = self.turn.asks.remove(ask) else { return };
        let (is_allowed, always) = match &reply {
            Reply::Allow { always } => (true, *always),
            Reply::Deny | Reply::Answered(_) | Reply::Skipped | Reply::Later => (false, false),
        };
        let answer = match wait {
            Wait::Word if always => json!({ "decision": "acceptForSession" }),
            Wait::Word => json!({ "decision": if is_allowed { "accept" } else { "decline" } }),
            Wait::Rights(rights) => json!({
                "permissions": if is_allowed { rights } else { json!({}) },
                "scope": if always { "session" } else { "turn" },
            }),
            Wait::Call if is_allowed => json!({ "action": "accept", "content": {} }),
            Wait::Call => json!({ "action": "decline" }),
            Wait::Question(name) => {
                let said = match reply {
                    Reply::Answered(answer) => {
                        // What Codex asks by itself is read by no model.
                        let words = if is_its_own(&name) { answer.text.clone() } else { in_words(&answer) };
                        answer.option_ids.into_iter().chain(words).collect()
                    }
                    Reply::Later => vec![LATER.into()],
                    Reply::Allow { .. } | Reply::Deny | Reply::Skipped => vec![],
                };
                self.turn.answers.entry(request.to_string()).or_default().insert(name, json!({ "answers": said }));
                return self.questions_over(&request, out);
            }
        };
        rpc::answer(out, &request, answer);
    }

    /// Codex takes the answers of a request together, once nobody is asked any more.
    fn questions_over(&mut self, request: &Value, out: &mut Out) {
        if !self.turn.asks.values().any(|(asked, _)| asked == request) {
            let answers = self.turn.answers.remove(&request.to_string()).unwrap_or_default();
            rpc::answer(out, request, json!({ "answers": answers }));
        }
    }

    /// The turn is to stop: whatever waits for an answer hears so, for a server may not hear of it from Codex.
    pub(super) fn leave_asks(&mut self, out: &mut Out) {
        let asks = std::mem::take(&mut self.turn.asks);
        let mut questions = vec![];
        for (request, wait) in asks.into_values() {
            let answer = match wait {
                Wait::Word => json!({ "decision": "cancel" }),
                Wait::Rights(_) => json!({ "permissions": {}, "scope": "turn" }),
                Wait::Call => json!({ "action": "cancel" }),
                // One answer for all those of a request.
                Wait::Question(_) if questions.contains(&request) => continue,
                Wait::Question(_) => {
                    questions.push(request.clone());
                    json!({ "answers": self.turn.answers.remove(&request.to_string()).unwrap_or_default() })
                }
            };
            rpc::answer(out, &request, answer);
        }
    }

    /// Codex no longer waits: somebody answered, or it gave up.
    pub(super) fn resolved(&mut self, request: &Value, out: &mut Out) {
        self.turn.answers.remove(&request.to_string());
        for (id, _) in self.turn.asks.extract_if(.., |_, (asked, _)| asked == request) {
            out.event(Event::Withdraw(id));
        }
    }
}

/// Whether yes or no answers an MCP server: it wants a call allowed, or a form it lets us leave empty.
fn takes_a_word(params: &Value) -> bool {
    let is_optional = params["requestedSchema"]["required"].as_array().is_none_or(Vec::is_empty);
    params["_meta"]["codex_approval_kind"] == "mcp_tool_call" || params["mode"] == "form" && is_optional
}

/// What Codex asks by itself through the same request, by the names of its questions: whether a tool may run, and
/// whether to install what a skill needs.
const ITS_OWN: [&str; 2] = ["mcp_tool_call_approval", "skill_mcp_dependency_install"];

fn is_its_own(question: &str) -> bool {
    ITS_OWN.iter().any(|name| question.starts_with(name))
}

/// No message reaches a subagent, and a secret goes to whoever asks for it alone.
fn card(asked: &Value, is_helper: bool) -> About {
    let options = options(asked);
    let allow_text = asked["isOther"] == true || options.is_empty();
    let waits = is_helper || is_its_own(words(&asked["id"])) || asked["isSecret"] == true;
    About::Question { text: question(asked), options, allow_text, multiple: false, waits }
}
