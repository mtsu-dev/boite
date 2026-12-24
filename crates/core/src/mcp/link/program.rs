//! A server that is a program of this machine, which says one message on each line. It lives as long as somebody holds it.

use super::{Answer, Ear, Trouble, answer, lines::Lines};
use crate::{
    App,
    mcp::{cover::Cover, launch::Launch},
    words::keep_end,
};
use api::{ThreadId, mcp::Failure};
use host::{Child, Host, Output, Spec};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::timeout,
};

/// How long a program has to leave once it was told to.
const FORCE: Duration = Duration::from_secs(2);
/// What is kept of its complaints, and what is said of them.
const COMPLAINT: usize = 2000;
const TOLD: usize = 500;

/// What its task is told.
pub struct Program(UnboundedSender<Order>);

enum Order {
    Ask {
        number: u64,
        message: Value,
        to: oneshot::Sender<Answer>,
    },
    Tell(Value),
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
    /// Starts it in a folder. It has some time to leave once nobody has it any more.
    pub fn start(
        app: &'static App,
        launch: Launch,
        agent: Option<ThreadId>,
        (cwd, grace): (&str, Duration),
        cover: Cover,
        ear: Ear,
    ) -> Result<Self, Trouble> {
        let Launch { program, args, env } = launch;
        let spec = Spec {
            program,
            args,
            env,
            cwd: cwd.into(),
            agent: agent.map(|thread| thread.to_string()),
            ..Spec::default()
        };
        let child = Host::new_child().map_err(|error| Trouble::new(Failure::Exited, error.to_string()))?;
        if let Some(thread) = agent {
            app.mcp.servers.lock().insert(child, thread);
        }
        let (orders, asked) = unbounded_channel();
        let work = Work { child: app.host.spawn(child, spec), grace, cover, ear, waiting: HashMap::new() };
        tokio::spawn(async move {
            work.serve(asked).await;
            app.mcp.servers.lock().remove(&child);
        });
        Ok(Self(orders))
    }

    pub fn is_over(&self) -> bool {
        self.0.is_closed()
    }

    pub fn end(&self) {
        let _ = self.0.send(Order::End);
    }

    pub fn tell(&self, message: Value) {
        let _ = self.0.send(Order::Tell(message));
    }

    pub async fn ask(&self, number: u64, message: Value) -> Answer {
        let (to, answered) = oneshot::channel();
        let _left = Left(&self.0, number);
        let _ = self.0.send(Order::Ask { number, message, to });
        answered.await.unwrap_or_else(|_| Err(Trouble::cut()))
    }
}

struct Work {
    child: Child,
    grace: Duration,
    cover: Cover,
    ear: Ear,
    /// Those who wait for an answer, by its number.
    waiting: HashMap<u64, oneshot::Sender<Answer>>,
}

impl Work {
    /// Follows the program until it ends, or nobody has it any more.
    async fn serve(mut self, mut orders: UnboundedReceiver<Order>) {
        let (mut lines, mut complaint, mut said) = (Lines::default(), Vec::<u8>::new(), 0);
        let why = loop {
            tokio::select! {
                output = self.child.next() => match output {
                    Output::Started { .. } => {}
                    Output::Wrote { at, bytes, .. } => {
                        self.child.ack(at + bytes.len() as u64);
                        if let Err(trouble) = lines.push(&bytes) {
                            break trouble;
                        }
                        while let Some(line) = lines.next() {
                            self.hear(&line);
                        }
                    }
                    Output::Errors(bytes) => {
                        said += bytes.len();
                        complaint.extend_from_slice(&bytes);
                        // More than is said of it, so that a key is covered before it is cut.
                        let long = complaint.len().saturating_sub(16 * COMPLAINT);
                        complaint.drain(..long);
                    }
                    Output::Exited(_) => {
                        self.child.forget();
                        let mut last = self.cover.text(&String::from_utf8_lossy(&complaint)).trim().to_string();
                        keep_end(&mut last, TOLD);
                        return leave(self.waiting, &Trouble::Gone { last, is_whole: said <= COMPLAINT });
                    }
                    Output::Lost(error) => {
                        let why = Trouble::new(Failure::Exited, format!("The MCP server could not run: {error}"));
                        return leave(self.waiting, &why);
                    }
                },
                order = orders.recv() => match order {
                    Some(Order::Ask { number, message, to }) => {
                        self.waiting.insert(number, to);
                        self.say(&message);
                    }
                    Some(Order::Tell(message)) => self.say(&message),
                    Some(Order::Leave(number)) => {
                        if self.waiting.remove(&number).is_some() {
                            let params = json!({ "requestId": number });
                            self.say(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params }));
                        }
                    }
                    Some(Order::End) | None => break Trouble::cut(),
                },
            }
        };
        // From here on whoever comes starts another.
        drop(orders);
        leave(self.waiting, &why);
        end(self.child, self.grace).await;
    }

    fn say(&mut self, message: &Value) {
        self.child.write(format!("{message}\n"));
    }

    fn hear(&mut self, line: &str) {
        // Many a program greets a person first.
        let Ok(mut message @ Value::Object(_)) = serde_json::from_str::<Value>(line) else { return };
        self.cover.message(&mut message);
        if message["method"].is_string() {
            if let Some(reply) = (self.ear)(message) {
                self.say(&reply);
            }
        } else if let Some(to) = message["id"].as_u64().and_then(|number| self.waiting.remove(&number)) {
            let _ = to.send(answer(&mut message));
        }
    }
}

/// Closing its input says goodbye to a program. One that stays is ended.
async fn end(mut child: Child, grace: Duration) {
    async fn over(child: &mut Child) {
        while !matches!(child.next().await, Output::Exited(_) | Output::Lost(_)) {}
    }
    child.close_input();
    if timeout(grace, over(&mut child)).await.is_err() {
        child.kill(FORCE);
        over(&mut child).await;
    }
    child.forget();
}

fn leave(waiting: HashMap<u64, oneshot::Sender<Answer>>, why: &Trouble) {
    waiting.into_values().for_each(|to| drop(to.send(Err(why.clone()))));
}
