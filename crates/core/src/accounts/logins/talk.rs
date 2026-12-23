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
}

enum Way {
    /// ACP, with the method of signing in that Boite wants. The agent writes the address on its error stream.
    Acp(String),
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
            Some(acp) => Way::Acp(acp.method_id.clone()),
            None => return None,
        };
        Some(Self { way, rpc: Rpc::default() })
    }

    pub fn is_codex(&self) -> bool {
        matches!(self.way, Way::Codex)
    }

    pub fn open(&mut self) -> String {
        let mut out = Out::default();
        let info = json!({ "name": "boite", "title": "Boite", "version": *crate::update::VERSION });
        let hello = match self.way {
            Way::Acp(_) => json!({ "protocolVersion": 1, "clientCapabilities": {}, "clientInfo": info }),
            Way::Codex => json!({ "clientInfo": info, "capabilities": null }),
        };
        self.rpc.ask(&mut out, "initialize", hello, Step::Greeting);
        out.stdin
    }

    pub fn hear(&mut self, line: &str, out: &mut Out) -> Heard {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        match (self.rpc.read(line), &self.way) {
            (Some(Message::Answer { result: Err(fault), .. }), _) => Heard::Ended(Err(fault.message)),
            (Some(Message::Answer { to: Step::Greeting, .. }), Way::Acp(method)) => {
                self.rpc.ask(out, "authenticate", json!({ "methodId": method }), Step::SigningIn);
                Heard::Nothing
            }
            (Some(Message::Answer { to: Step::Greeting, .. }), Way::Codex) => {
                rpc::notify(out, "initialized", json!({}));
                self.rpc.ask(out, "account/login/start", json!({ "type": "chatgptDeviceCode" }), Step::SigningIn);
                Heard::Nothing
            }
            (Some(Message::Answer { to: Step::SigningIn, .. }), Way::Acp(_)) => Heard::Ended(Ok(())),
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
            (None, _) if !line.starts_with('{') => Heard::Text(line.into()),
            _ => Heard::Nothing,
        }
    }
}
