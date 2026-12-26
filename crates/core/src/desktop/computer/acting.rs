//! The task that has a broker act for a conversation, one command after the other.

use super::{answers, broker::Broker, check, look, pictures, system};
use crate::{
    App,
    error::{Error, Result, log},
};
use api::{
    ThreadId,
    desktop::computer::{self, Did},
};
use serde_json::{Map, Value};
use std::{pin::pin, time::Duration};
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::{Instant, sleep_until},
};

/// How long after a command the mouse and the keyboard are the person's again.
const IDLE: Duration = Duration::from_secs(15);

pub const STOPPED: &str = "Codex Computer Use was stopped while it started";

const UNSTARTED: &str = "the Codex Computer Use broker did not start";

pub enum Order {
    Call(Call),
    Rest,
    End,
}

/// One command, and who waits for it.
pub struct Call {
    pub tool: String,
    pub arguments: Map<String, Value>,
    pub answer: oneshot::Sender<Result<Did>>,
}

pub fn start(app: &'static App, thread: ThreadId) -> UnboundedSender<Order> {
    let (orders, asked) = unbounded_channel();
    host::task::spawn(act(app, thread, orders.clone(), asked));
    orders
}

/// Follows the orders until one of them ends it, or its broker does.
async fn act(app: &'static App, thread: ThreadId, own: UnboundedSender<Order>, mut orders: UnboundedReceiver<Order>) {
    let _alone = app.desktops.computer.alone.lock(thread).await;
    let mut broker = None::<Broker>;
    let mut rests_at = Instant::now();
    let why = loop {
        let tired = broker.as_ref().is_some_and(Broker::is_used);
        let over = async {
            match &mut broker {
                Some(broker) => broker.over().await,
                None => std::future::pending().await,
            }
        };
        let order = tokio::select! {
            order = orders.recv() => order,
            () = sleep_until(rests_at), if tired => Some(Order::Rest),
            why = over => break why,
        };
        let done = match order {
            Some(Order::Call(call)) => {
                let Call { tool, arguments, answer } = call;
                let done = attend(&mut orders, serve(app, thread, &mut broker, &tool, arguments)).await;
                let is_stopped = done.is_none();
                let _ = answer.send(done.unwrap_or_else(|| {
                    let was_ready = broker.as_ref().is_some_and(Broker::is_ready);
                    let why = if was_ready { failed(&tool, "the broker was stopped") } else { STOPPED.into() };
                    Err(Error::Refused(why))
                }));
                rests_at = Instant::now() + IDLE;
                if let Some(Broker { started_at, calls, .. }) = &broker {
                    super::acts(app, thread, *started_at, *calls, &own);
                }
                (!is_stopped).then_some(())
            }
            Some(Order::Rest) => {
                // A command that comes meanwhile waits for it: it is soon over.
                if let Some(broker) = &mut broker {
                    broker.rest().await;
                }
                Some(())
            }
            Some(Order::End) | None => None,
        };
        if done.is_none() {
            break "it was stopped".into();
        }
        match &broker {
            Some(broker) if broker.end.is_none() => {}
            Some(broker) => break broker.end.clone().unwrap_or_default(),
            None => break String::new(),
        }
    };
    {
        let mut acting = app.desktops.computer.acting.lock();
        if acting.get(&thread).is_some_and(|session| session.orders.same_channel(&own)) {
            acting.remove(&thread);
        }
    }
    drop(orders);
    if let Some(broker) = broker {
        broker.close().await;
        log!(Info, "Codex Computer Use ended for {thread}: {why}");
    }
}

/// Waits for some work while more orders come: another command is refused, for there is one mouse. `None` when the work
/// is to stop.
async fn attend<T>(orders: &mut UnboundedReceiver<Order>, work: impl Future<Output = T>) -> Option<T> {
    let mut work = pin!(work);
    loop {
        tokio::select! {
            done = &mut work => return Some(done),
            order = orders.recv() => match order {
                Some(Order::Call(Call { tool, answer, .. })) => {
                    let busy = "another Codex Computer Use command of this conversation is still running";
                    let _ = answer.send(Err(Error::Refused(failed(&tool, busy))));
                }
                // It rests a while after this one anyway.
                Some(Order::Rest) => {}
                Some(Order::End) | None => return None,
            },
        }
    }
}

fn failed(tool: &str, why: &str) -> String {
    format!("Codex Computer Use {tool} failed: {why}")
}

/// One command, for which the broker starts where there is none.
async fn serve(
    app: &'static App,
    thread: ThreadId,
    broker: &mut Option<Broker>,
    tool: &str,
    arguments: Map<String, Value>,
) -> Result<Did> {
    let found =
        look(app).await.map_err(|why| Error::Refused(format!("no Codex Computer Use on this machine: {why}")))?;
    // Its owner may have changed their mind meanwhile.
    check(app)?;
    let system = system(&found);
    if let Some(problem) = computer::problem(system, tool, &arguments) {
        return Err(Error::Invalid(problem));
    }
    if broker.is_none() {
        let started = |error| Error::Unavailable(format!("{UNSTARTED}: {error:#}"));
        *broker = Some(Broker::launch(app, &found).await.map_err(started)?);
        log!(Info, "Codex Computer Use starts for {thread}: {}", found.version);
    }
    let Some(broker) = broker else { return Err(Error::Refused(STOPPED.into())) };
    broker.ready().await.map_err(|why| Error::Unavailable(format!("{UNSTARTED}: {why}")))?;
    let mut approvals = 0;
    let answer = broker.call(app, thread, tool, arguments, &mut approvals).await;
    let answer = answer.map_err(|why| Error::Refused(failed(tool, &why)))?;
    answers::saved(pictures(app, thread), tool, system, answer, approvals).await
}
