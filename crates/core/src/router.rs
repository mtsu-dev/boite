//! From the name of a method to the function that answers it.
//!
//! A domain registers its methods in a `routes` function, each in the kind that fits:
//!
//! - [`Routes::read`] answers from the journal. The answer takes its place among the events: the caller hears
//!   everything that happened after it and nothing it already tells.
//! - [`Routes::write`] changes the journal. The answer leaves when the change is true, after its events.
//! - [`Routes::call`] does anything slow: a process, the network, a large file. The answer leaves when it is ready.
//!   Two of them run at once and may end either way round: what a client says again and again takes [`in_turn`].
//!
//! The first two are quick by contract, for the other requests of the client wait behind them.

mod gate;

use crate::{
    App,
    error::{Error, Result, log, misread},
    hub::{ClientId, Frame, Slot, To, Written},
    logs::story,
    mochis, policy,
    reading::{Misread, read},
    resources::give_back,
    store::{Tx, View},
    stub,
};
use api::{
    Method, Request, SessionId, ThreadId,
    devices::{Focus, Role},
    merges::Merge,
    plugins::permissions::Permissions,
    policy::Rule,
    secrets,
};
use futures_util::{FutureExt, future::BoxFuture};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{
    json,
    value::{RawValue, to_raw_value},
};
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};

/// Who asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The core itself.
    Core,
    /// Whoever holds the owner's token.
    Owner,
    /// A device the owner let in: a phone, a browser, or another computer that may do all the owner may.
    Paired(SessionId, Role),
    /// The agent of a conversation.
    Agent(ThreadId),
    /// A program of a plugin.
    Plugin(Plugin),
}

/// A plugin, and what it may do for as long as its token is good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub id: &'static str,
    pub granted: Permissions,
}

impl Caller {
    pub fn may(self, callers: api::Callers) -> bool {
        match self {
            Self::Core | Self::Owner | Self::Paired(_, Role::Owner) => true,
            Self::Paired(_, Role::Device) => callers & api::DEVICE != 0,
            Self::Agent(_) => callers & api::AGENT != 0,
            // Its permissions name what it may call and hear.
            Self::Plugin(_) => false,
        }
    }

    pub fn is_agent(self) -> bool {
        matches!(self, Self::Agent(_))
    }

    /// What it is, as the log and the refusals name it.
    pub fn principal(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Owner | Self::Paired(_, Role::Owner) => "owner",
            Self::Paired(_, Role::Device) => "session",
            Self::Agent(_) => "agent",
            Self::Plugin(_) => "plugin",
        }
    }

    /// Whether it may do less than the owner: a device, or a plugin, which gets no more than a device does on top of its
    /// permissions.
    pub fn is_guest(self) -> bool {
        matches!(self, Self::Paired(_, Role::Device) | Self::Plugin(_))
    }
}

#[derive(Default)]
pub struct Routes(HashMap<&'static str, Route>);

type Run = Box<dyn Fn(&Call) -> Result<()> + Send + Sync>;

struct Route {
    name: &'static str,
    callers: api::Callers,
    /// What an administrator can say to close it.
    closed_by: Option<Rule>,
    run: Run,
}

/// A request that takes longer is named in the log. It read much, which this process then [gives back](give_back).
const LONG: Duration = Duration::from_millis(20);

/// One request, and who waits for its answer.
struct Call<'a> {
    route: &'static Route,
    app: &'static App,
    caller: Caller,
    client: ClientId,
    reply: Reply,
    params: Option<&'a RawValue>,
}

/// How a request wants its answer.
#[derive(Clone)]
struct Reply {
    id: Box<RawValue>,
    in_pieces: bool,
    /// What was asked, by whom and when, for the log.
    asked: (Arc<str>, Caller, Instant),
    /// Whether a parameter it cannot take is a refusal like any other: see [`REFUSING`].
    refuses: bool,
}

/// The calls whose clients take every "no" for the same one, a wrong parameter too. Each begins with one of these.
const REFUSING: [&str; 11] = [
    "agents.merge",
    "artifacts.viewBlock",
    "attachments.",
    "browser.",
    "collaboration.unarchive",
    "devices.",
    "projects.",
    "questions.ask",
    "secrets.",
    "threads.snooze",
    "transcripts.",
];

/// What an interface asks by itself of every conversation that it lists, or has open somewhere. While the words of
/// those are [still to come](crate::import::Coming), a person who opens one does not wait for all of these.
const LISTING: [&str; 3] = ["sharedProjects.list", "threads.pullRequest", "turns.steps"];

/// The calls whose answer leaves between what else there is to say, once it is long. Whoever asked may hear of a change
/// first and get the answer from before it after: so only what no event brings, or what a page never puts in place of
/// something newer.
const APART: [&str; 13] = [
    "agents.picture.get",
    "artifacts.read",
    "browser.remoteFrame",
    "composer.asset.get",
    "devices.frame",
    "devices.screenshot",
    "files.changeDiff",
    "git.diff",
    "messages.attachment",
    "projects.files",
    "usage.history",
    "usage.thread",
    "windows.frame",
];

/// What a method does once it has answered.
pub type Rest = Option<BoxFuture<'static, ()>>;

/// What a slow method works with.
#[derive(Clone, Copy)]
pub struct Ctx {
    pub app: &'static App,
    pub caller: Caller,
    /// The connection that asked.
    pub client: ClientId,
}

impl Routes {
    pub fn read<M: Method>(&mut self, run: fn(&View, M::Params) -> Result<M::Answer>) {
        self.open::<M>(|_, _, _| Ok(()), run);
    }

    /// A read with something to do first: `before` runs just ahead of the moment the answer shows.
    pub fn open<M: Method>(
        &mut self,
        before: fn(&'static App, ClientId, &M::Params) -> Result<()>,
        run: fn(&View, M::Params) -> Result<M::Answer>,
    ) {
        self.add::<M>(open(before, run));
    }

    pub fn write<M: Method>(&mut self, run: fn(&mut Tx, M::Params) -> Result<M::Answer>) {
        self.write_after::<M>(|_, _| Ok(()), run);
    }

    /// A write with something to do first that takes too long for a transaction, which everybody waits for.
    pub fn write_after<M: Method>(
        &mut self,
        before: fn(&'static App, &mut M::Params) -> Result<()>,
        run: fn(&mut Tx, M::Params) -> Result<M::Answer>,
    ) {
        self.add::<M>(write(before, run));
    }

    pub fn call<M: Method, F>(&mut self, run: fn(Ctx, M::Params) -> F)
    where
        F: Future<Output = Result<M::Answer>> + Send + 'static,
    {
        self.add::<M>(call(run, |answer| (answer.map(boxed), None)));
    }

    /// The same, of a method that has more to do once its client has the answer: what that tells comes after it.
    pub fn call_then<M: Method, F>(&mut self, run: fn(Ctx, M::Params) -> F)
    where
        F: Future<Output = Result<(M::Answer, Rest)>> + Send + 'static,
    {
        self.add::<M>(call(run, |answer| match answer {
            Ok((answer, rest)) => (Ok(boxed(answer)), rest),
            Err(error) => (Err(error), None),
        }));
    }

    fn add<M: Method>(&mut self, run: Run) {
        self.insert(Route { name: M::NAME, callers: M::CALLERS, closed_by: policy::closing(M::NAME), run });
    }

    fn insert(&mut self, route: Route) {
        let name = route.name;
        assert!(self.0.insert(name, route).is_none(), "{name} is registered twice");
    }
}

/// Does the work of a call until its first wait in the call's own turn, so that what a client says first counts first.
/// The rest runs beside the calls after it.
pub fn in_turn<T>(work: impl Future<Output = T>) -> impl Future<Output = T> {
    let mut work = Box::pin(work);
    let begun = work.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    async move {
        match begun {
            Poll::Ready(done) => done,
            Poll::Pending => work.await,
        }
    }
}

// What follows is compiled once for all the methods that take and give the same types, and holds only what needs those.

fn open<P: DeserializeOwned + 'static, A: Serialize + 'static>(
    before: fn(&'static App, ClientId, &P) -> Result<()>,
    run: fn(&View, P) -> Result<A>,
) -> Run {
    Box::new(move |call| {
        let params = call.params()?;
        before(call.app, call.client, &params)?;
        let (view, slot) = call.view()?;
        slot.fill(call.reply.frame(said(&run(&view, params))));
        Ok(())
    })
}

fn write<P: DeserializeOwned + 'static, A: Serialize + 'static>(
    before: fn(&'static App, &mut P) -> Result<()>,
    run: fn(&mut Tx, P) -> Result<A>,
) -> Run {
    Box::new(move |call| {
        let mut params = call.params()?;
        before(call.app, &mut params)?;
        let mut params = Some(params);
        call.change(&mut |tx| {
            let answer = run(tx, params.take().expect("a change runs once"))?;
            tx.answer = Some(call.reply.frame(Ok(&answer)));
            Ok(())
        })
    })
}

fn call<P: DeserializeOwned + 'static, F: Future + Send + 'static>(
    run: fn(Ctx, P) -> F,
    answer: fn(F::Output) -> Answered,
) -> Run {
    Box::new(move |call| {
        let work = run(Ctx { app: call.app, caller: call.caller, client: call.client }, call.params()?);
        call.answer_later(Box::pin(work.map(answer)));
        Ok(())
    })
}

/// An answer of any type as one type.
fn said<A: Serialize>(result: &Result<A>) -> Result<&dyn Written, &Error> {
    result.as_ref().map(|answer| answer as &dyn Written)
}

/// The same of one that is not there yet, and what there is to do after it.
type Answered = (Result<Box<dyn Written + Send>>, Rest);

fn boxed<A: Serialize + Send + 'static>(answer: A) -> Box<dyn Written + Send> {
    Box::new(answer)
}

#[cfg(test)]
impl Routes {
    pub fn closed_by(&self, method: &str) -> Option<Rule> {
        self.0.get(method)?.closed_by
    }
}

impl Call<'_> {
    fn run(&self) {
        let (method, started) = (self.route.name, Instant::now());
        let run = || catch_unwind(AssertUnwindSafe(|| (self.route.run)(self)));
        self.end(tokio::task::block_in_place(run).unwrap_or_else(|_| Err(panicked(method))));
        if started.elapsed() > LONG {
            log!(Debug, "slow: {method} held its client for {:?}", started.elapsed());
            give_back();
        }
    }

    /// What went well has its answer already, or has it later.
    fn end(&self, done: Result<()>) {
        if let Err(error) = done {
            self.app.refuse(self.client, &self.reply, &error);
        }
    }

    fn params<P: DeserializeOwned>(&self) -> Result<P> {
        read(self.params.map_or("{}", RawValue::get)).map_err(|wrong| unread(self.route.name, wrong))
    }

    /// The journal as it is now, and the place of the answer among what its client hears.
    fn view(&self) -> Result<(View, Slot)> {
        View::open(self.app, self.caller, |hub| hub.reserve(self.client))
    }

    fn change(&self, change: &mut dyn FnMut(&mut Tx) -> Result<()>) -> Result<()> {
        self.app.write_for(self.caller, Some(self.client), change)
    }

    fn answer_later(&self, answer: BoxFuture<'static, Answered>) {
        let (app, client, reply, started) = (self.app, self.client, self.reply.clone(), Instant::now());
        let method = self.route.name;
        host::task::spawn(async move {
            let answer = answer.map(|(answer, rest)| {
                let answer = answer.as_ref().map(|answer| &**answer as &dyn Written);
                let frame = reply.frame(answer);
                (if rest.is_none() && APART.contains(&method) { frame.apart() } else { frame }, rest)
            });
            let answer = AssertUnwindSafe(answer).catch_unwind().await;
            let (answer, rest) = answer.unwrap_or_else(|_| (reply.frame(Err(&panicked(method))), None));
            app.hub.lock().send(To::Client(client), answer);
            if started.elapsed() > LONG {
                give_back();
            }
            if let Some(rest) = rest {
                rest.await;
            }
        });
    }
}

impl Reply {
    fn frame(&self, result: Result<&dyn Written, &Error>) -> Frame {
        let (method, caller, at) = &self.asked;
        story::answered(method, *caller, at.elapsed(), result.err());
        let refusal = result.err().filter(|_| self.refuses).and_then(Error::as_refusal);
        let frame = Frame::answer(&self.id, refusal.as_ref().map_or(result, Err));
        if self.in_pieces { frame.in_pieces(&self.id) } else { frame }
    }
}

/// A bug in one method is an error for whoever called it, not the end of the connection.
fn panicked(method: &str) -> Error {
    Error::Internal(anyhow::anyhow!("{method} panicked"))
}

/// What is said of parameters that do not read.
fn unread(method: &str, Misread { path: field, reason }: Misread) -> Error {
    // No row can have such an id, so the answer is the one for a row that is gone.
    if let Some((_, got)) = reason.split_once("expected an id such as ").and_then(|(_, id)| id.split_once(", got ")) {
        let name = field.rsplit('.').next().unwrap_or(&field);
        let got = got.split('"').nth(1).unwrap_or(got);
        if method == Merge::NAME && field.starts_with("agentIds") {
            return mochis::absent(got);
        }
        let noun = name.trim_end_matches("Id").to_lowercase();
        return Error::Gone(format!("unknown {noun} {got}"), json!({ name: got, "field": field }));
    }
    let about = if field.is_empty() && !reason.starts_with("missing field") { method } else { &field };
    Error::Invalid(misread(about, &reason)).of_call(method)
}

impl App {
    /// Answers one request of a client.
    pub fn dispatch(&'static self, caller: Caller, client: ClientId, request: Request) {
        let id = request.id.unwrap_or_else(|| to_raw_value(&()).expect("null"));
        // What an agent was shown it may repeat, in a question or a prompt. What it gives a command stays as it is.
        let repeats = matches!(caller, Caller::Agent(_)) && request.method != secrets::Use::NAME;
        let masked = request.params.filter(|_| repeats).map(|params| {
            let masked = self.secrets.known.over(params.get()).into_owned();
            RawValue::from_string(masked).unwrap_or_else(|_| to_raw_value(&()).expect("null"))
        });
        let asked = (Arc::from(&*request.method), caller, Instant::now());
        let refuses = REFUSING.iter().any(|calls| request.method.starts_with(calls));
        let reply = Reply { id, in_pieces: request.progress, asked, refuses };
        let Some(route) = self.routes.0.get(&*request.method) else {
            return self.refuse(client, &reply, &stub::unknown(&request.method));
        };
        if let Err(error) = self.check(caller, route, (&request.method, request.params)) {
            return self.refuse(client, &reply, &error);
        }
        let call = Call { route, app: self, caller, client, reply, params: masked.as_deref().or(request.params) };
        // Where a person looks is known at once: nothing of it is about what was said there.
        let names = call.params.filter(|_| request.method != Focus::NAME);
        let to_come = self.coming.named(names.map_or("", RawValue::get));
        if to_come.is_empty() {
            return call.run();
        }
        // What its client asks of others meanwhile is answered.
        let (reply, params) = (call.reply.clone(), call.params.map(ToOwned::to_owned));
        let is_list = LISTING.contains(&&*request.method);
        self.coming.once_here(to_come, is_list, move |here| {
            let call = Call { route, app: self, caller, client, reply, params: params.as_deref() };
            here.map_or_else(|error| call.end(Err(error)), |()| call.run());
        });
    }

    fn refuse(&self, client: ClientId, reply: &Reply, error: &Error) {
        self.hub.lock().send(To::Client(client), reply.frame(Err(error)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_an_event_makes_old_keeps_its_place() {
        let routes = crate::methods::routes();
        for method in APART {
            assert!(routes.0.contains_key(method), "{method}");
        }
        for method in ["workflows.control", "design.read", "panelApps.read", "files.read"] {
            assert!(!APART.contains(&method), "{method}");
        }
    }
}
