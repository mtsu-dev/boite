//! A sign-in that is a request to the agent, not a program of its own.

use crate::providers::{Login, Provider};
use agents::{
    Out,
    rpc::{self, Message, Rpc},
};
use api::code;
use serde_json::{Value, json};

pub struct Talk {
    way: Way,
    rpc: Rpc<Step>,
    /// What the agent answered when it was greeted.
    pub hello: String,
}

enum Way {
    /// ACP, with the method of signing in that Boite wants. The agent writes the address on its error stream.
    Acp { method: String, client: Value },
    /// Codex, which answers with an address and a code to type there.
    Codex,
}

enum Step {
    Greeting,
    SigningIn,
}

pub enum Heard {
    Nothing,
    Text(String),
    Ended(Result<(), String>),
}

impl Talk {
    /// That of an agent which signs in this way.
    pub fn with(provider: &Provider, login: &Login) -> Option<Self> {
        let way = match &login.acp {
            _ if provider.speaks == "codex-appserver" => Way::Codex,
            Some(acp) => Way::Acp { method: acp.method_id.clone(), client: agents::acp::client(&provider.quirks) },
            None => return None,
        };
        Some(Self { way, rpc: Rpc::default(), hello: String::new() })
    }

    pub fn is_codex(&self) -> bool {
        matches!(self.way, Way::Codex)
    }

    pub fn open(&mut self) -> String {
        let mut out = Out::default();
        let info = json!({ "name": "boite", "title": "Boite", "version": *crate::update::VERSION });
        let hello = match &self.way {
            Way::Acp { client, .. } => {
                json!({ "protocolVersion": 1, "clientCapabilities": {}, "clientInfo": client })
            }
            Way::Codex => json!({ "clientInfo": info, "capabilities": null }),
        };
        self.rpc.ask(&mut out, "initialize", hello, Step::Greeting);
        out.stdin
    }

    /// What to say of an agent that ended before it was signed in, after these last words.
    pub fn gone(&self, code: Option<i32>, last: String) -> String {
        let code = code.map_or("unknown".into(), |code| code.to_string());
        if self.is_codex() {
            return format!("Codex closed during sign-in (exit {code}). Retry the connection.");
        }
        let why = format!("the agent exited with code {code} before it authenticated");
        if last.is_empty() { why } else { format!("{why}: {last}") }
    }

    pub fn hear(&mut self, line: &str, out: &mut Out) -> Heard {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        match (self.rpc.read(line), &self.way) {
            (Some(Message::Answer { result: Err(fault), .. }), _) => Heard::Ended(Err(fault.message)),
            (Some(Message::Answer { to: Step::Greeting, result: Ok(told) }), Way::Acp { method, .. }) => {
                let offers = told["authMethods"].as_array().into_iter().flatten();
                let offers: Vec<_> = offers.map(|offer| text(&offer["id"])).collect();
                if !offers.is_empty() && !offers.contains(method) {
                    let offers = offers.join(", ");
                    return Heard::Ended(Err(format!("the agent offers no {method} sign-in, only {offers}")));
                }
                self.hello = line.into();
                self.rpc.ask(out, "authenticate", json!({ "methodId": method }), Step::SigningIn);
                Heard::Nothing
            }
            (Some(Message::Answer { to: Step::Greeting, .. }), Way::Codex) => {
                rpc::notify(out, "initialized", json!({}));
                self.rpc.ask(out, "account/login/start", json!({ "type": "chatgptDeviceCode" }), Step::SigningIn);
                Heard::Nothing
            }
            (Some(Message::Answer { to: Step::SigningIn, .. }), Way::Acp { .. }) => Heard::Ended(Ok(())),
            (Some(Message::Answer { to: Step::SigningIn, result: Ok(given) }), Way::Codex) => {
                Heard::Text(format!("{}\n{}", text(&given["verificationUrl"]), text(&given["userCode"])))
            }
            (Some(Message::Notice { method, params }), Way::Codex) if method == "account/login/completed" => {
                let refused =
                    || params["error"].as_str().unwrap_or("Codex refused the sign-in. Try again.").to_string();
                Heard::Ended(if params["success"] == json!(true) { Ok(()) } else { Err(refused()) })
            }
            // An agent that signs in has nothing to ask of a client.
            (Some(Message::Request { id, method, .. }), _) => {
                rpc::refuse(out, &id, code::UNKNOWN_METHOD, &format!("no {method} during a sign-in"));
                Heard::Nothing
            }
            // Some print a line of text among their messages.
            (None, Way::Acp { .. }) if !line.starts_with('{') => Heard::Text(line.into()),
            _ => Heard::Nothing,
        }
    }
}
