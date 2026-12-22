//! A server that is a program of this machine. It says one message on each line, and ends by itself once nobody has asked
//! it anything for a while.

use super::{Answer, Ear, Trouble, lines::Lines, reply};
use crate::{
    App,
    mcp::{links, safe::Own},
    secrets::mask::Mask,
};
use agents::{
    Out,
    rpc::{self, Message, Rpc},
};
use api::mcp::{Failure, Server};
use host::{Child, Host, Output, Spec};
use serde_json::{Value, json};
use std::{collections::HashMap, env, time::Duration};
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::{Instant, sleep_until},
};

/// How long it stays with nothing to do.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// What a program finds of the variables of the core, which may hold keys that are none of its business.
const VARIABLES: [&str; 39] = [
    "ALL_PROXY",
    "APPDATA",
    "COMMONPROGRAMFILES",
    "COMSPEC",
    "HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LOCALAPPDATA",
    "NODE_EXTRA_CA_CERTS",
    "NO_PROXY",
    "NPM_CONFIG_REGISTRY",
    "PATH",
    "PATHEXT",
    "PIP_INDEX_URL",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "TMPDIR",
    "TZ",
    "USER",
    "USERPROFILE",
    "UV_INDEX_URL",
    "WINDIR",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
];

/// What its task is told.
pub struct Program(UnboundedSender<Order>);

enum Order {
    Ask {
        number: u64,
        method: String,
        params: Value,
        ear: Option<Ear>,
        answer: oneshot::Sender<Answer>,
    },
    Tell(&'static str),
    /// Nobody waits for this answer any more.
    Leave(u64),
    End,
}

/// Tells the task, once dropped, that nobody waits any more.
struct Left<'a>(&'a UnboundedSender<Order>, u64);

impl Drop for Left<'_> {
    fn drop(&mut self) {
        let _ = self.0.send(Order::Leave(self.1));
    }
}

impl Program {
    /// Starts the program of a server in a folder.
    pub fn start(
        app: &'static App,
        server: &Server,
        (command, args): (&str, &[String]),
        own: Own,
        cwd: &str,
    ) -> Result<Self, Trouble> {
        let Some(program) = host::locate(command) else {
            let text = format!("{command} is not installed on this machine.");
            return Err(Trouble::new(Failure::CommandMissing, text));
        };
        let is_kept = |name: &str| VARIABLES.contains(&&*name.to_uppercase());
        let others = env::vars_os().filter_map(|(name, _)| name.into_string().ok());
        let others = others.filter(|name| !is_kept(name)).map(|name| (name, None));
        let given = server.env.clone().into_iter().chain(own.env).map(|(name, value)| (name, Some(value)));
        let spec = Spec {
            program: program.to_string_lossy().into(),
            args: args.to_vec(),
            env: others.chain(given).collect(),
            cwd: cwd.into(),
            ..Spec::default()
        };
        let child = Host::new_child().map_err(|error| Trouble::new(Failure::Exited, error.to_string()))?;
        let (orders, asked) = unbounded_channel();
        tokio::spawn(serve(app, server.id.clone(), app.host.spawn(child, spec), asked));
        Ok(Self(orders))
    }

    pub fn is_over(&self) -> bool {
        self.0.is_closed()
    }

    pub fn end(&self) {
        let _ = self.0.send(Order::End);
    }

    pub fn tell(&self, method: &'static str) {
        let _ = self.0.send(Order::Tell(method));
    }

    pub async fn ask(&self, number: u64, method: &str, params: Value, ear: Option<Ear>) -> Answer {
        let (answer, answered) = oneshot::channel();
        let _left = Left(&self.0, number);
        let _ = self.0.send(Order::Ask { number, method: method.into(), params, ear, answer });
        answered.await.unwrap_or_else(|_| Err(Trouble::cut()))
    }
}

/// What somebody waits for.
struct Waiting {
    /// The name of the request, as the program knows it.
    id: u64,
    ear: Option<Ear>,
    answer: oneshot::Sender<Answer>,
}

/// Follows a program until it ends, or has had nothing to do for long enough.
async fn serve(app: &'static App, server: String, mut child: Child, mut orders: UnboundedReceiver<Order>) {
    let (mut rpc, mut waiting) = (Rpc::<u64>::default(), HashMap::<u64, Waiting>::new());
    let (mut lines, mut complaint, mut mask) = (Lines::default(), String::new(), Mask::default());
    let mut rests = Instant::now();
    let why = loop {
        let mut out = Out::default();
        tokio::select! {
            output = child.next() => match output {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => {
                    child.ack(at + bytes.len() as u64);
                    if let Err(trouble) = lines.push(&bytes) {
                        break trouble;
                    }
                    while let Some(line) = lines.next() {
                        match rpc.read(&app.secrets.known.over(&line)) {
                            Some(Message::Answer { to, result }) => {
                                if let Some(waiting) = waiting.remove(&to) {
                                    let _ = waiting.answer.send(result.map_err(Trouble::Said));
                                }
                            }
                            Some(Message::Notice { method, params }) => {
                                waiting.values().flat_map(|one| &one.ear).for_each(|ear| ear.hear(&method, &params));
                                links::noticed(app, &server, &method);
                            }
                            Some(Message::Request { id, method, .. }) => reply(&mut out, &id, &method),
                            // Many a program greets a person first.
                            None => {}
                        }
                    }
                }
                Output::Errors(bytes) => {
                    complaint += &mask.over(&app.secrets.known, String::from_utf8_lossy(&bytes));
                    let extra = complaint.len().saturating_sub(700);
                    complaint.drain(..complaint.ceil_char_boundary(extra));
                }
                Output::Exited(exit) => {
                    child.forget();
                    complaint += &mask.rest(&app.secrets.known);
                    let how = exit.code.map_or_else(|| "a signal".into(), |code| format!("code {code}"));
                    let text = format!("The MCP server ended with {how}. {}", complaint.trim());
                    return leave(waiting, &Trouble::new(Failure::Exited, text.trim()));
                }
                Output::Lost(error) => {
                    let text = format!("The MCP server could not run: {error}");
                    return leave(waiting, &Trouble::new(Failure::Exited, text));
                }
            },
            order = orders.recv() => match order {
                Some(Order::Ask { number, method, params, ear, answer }) => {
                    let id = rpc.ask(&mut out, &method, params, number);
                    waiting.insert(number, Waiting { id, ear, answer });
                }
                Some(Order::Tell(method)) => rpc::notify(&mut out, method, json!({})),
                Some(Order::Leave(number)) => {
                    if let Some(waiting) = waiting.remove(&number) {
                        rpc::notify(&mut out, "notifications/cancelled", json!({ "requestId": waiting.id }));
                    }
                }
                Some(Order::End) | None => break Trouble::cut(),
            },
            () = sleep_until(rests + IDLE), if waiting.is_empty() => break Trouble::cut(),
        }
        if !waiting.is_empty() {
            rests = Instant::now();
        }
        if !out.stdin.is_empty() {
            child.write(out.stdin);
        }
    };
    // From here on whoever comes starts another.
    drop(orders);
    leave(waiting, &why);
    child.close_input();
    child.kill(Duration::from_secs(2));
    while !matches!(child.next().await, Output::Exited(_) | Output::Lost(_)) {}
    child.forget();
}

fn leave(waiting: HashMap<u64, Waiting>, why: &Trouble) {
    waiting.into_values().for_each(|one| drop(one.answer.send(Err(why.clone()))));
}
