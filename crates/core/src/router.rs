//! From the name of a method to the function that answers it.
//!
//! A domain registers its methods in a `routes` function, each in the kind that fits:
//!
//! - [`Routes::read`] answers from the journal. The answer takes its place among the events: the caller hears
//!   everything that happened after it and nothing it already tells.
//! - [`Routes::write`] changes the journal. The answer leaves when the change is true, after its events.
//! - [`Routes::call`] does anything slow: a process, the network, a large file. The answer leaves when it is ready.
//!
//! The first two are quick by contract, for the other requests of the client wait behind them.

use crate::{
    App, contacts,
    error::{Error, Result, log, misread, refuse},
    hub::{ClientId, Frame, To},
    logs::story,
    mochis, plugins, policy,
    store::{Tx, View},
    stub,
};
use api::{
    Method, Request, SessionId, ThreadId,
    devices::{Focus, Role},
    merges::Merge,
    plugins::{GetSettings, permissions::Permissions},
    policy::Rule,
    secrets,
};
use futures_util::{FutureExt, future::BoxFuture};
use serde::Serialize;
use serde_json::{
    Value, json,
    value::{RawValue, to_raw_value},
};
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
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
    callers: api::Callers,
    /// What an administrator can say to close it.
    closed_by: Option<Rule>,
    run: Run,
}

/// One request, and who waits for its answer.
struct Call<'a> {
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
        self.add::<M>(move |call, params| {
            before(call.app, call.client, &params)?;
            let (view, slot) = View::open(call.app, call.caller, |hub| hub.reserve(call.client))?;
            slot.fill(call.reply.frame(&run(&view, params)));
            Ok(())
        });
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
        self.add::<M>(move |call, mut params| {
            before(call.app, &mut params)?;
            call.app.write_for(call.caller, Some(call.client), |tx| {
                let answer = run(tx, params)?;
                tx.answer = Some(call.reply.frame(&Ok(answer)));
                Ok(())
            })
        });
    }

    pub fn call<M: Method, F>(&mut self, run: fn(Ctx, M::Params) -> F)
    where
        F: Future<Output = Result<M::Answer>> + Send + 'static,
    {
        self.add::<M>(move |call, params| {
            let (work, reply) =
                (run(Ctx { app: call.app, caller: call.caller, client: call.client }, params), call.reply.clone());
            call.answer_later(M::NAME, Box::pin(async move { reply.frame(&work.await) }));
            Ok(())
        });
    }

    fn add<M: Method>(&mut self, run: impl Fn(&Call, M::Params) -> Result<()> + Send + Sync + 'static) {
        let run = Box::new(move |call: &Call| {
            let text = call.params.map_or("{}", RawValue::get);
            run(call, serde_json::from_str(text).map_err(|_| unread::<M>(text))?)
        });
        let known = self.0.insert(M::NAME, Route { callers: M::CALLERS, closed_by: policy::closing(M::NAME), run });
        assert!(known.is_none(), "{} is registered twice", M::NAME);
    }
}

#[cfg(test)]
impl Routes {
    pub fn closed_by(&self, method: &str) -> Option<Rule> {
        self.0.get(method)?.closed_by
    }
}

impl Call<'_> {
    fn run(&self, route: &Route) {
        let (method, started) = (&self.reply.asked.0, Instant::now());
        let run = || catch_unwind(AssertUnwindSafe(|| (route.run)(self)));
        self.end(tokio::task::block_in_place(run).unwrap_or_else(|_| Err(panicked(method))));
        if started.elapsed() > Duration::from_millis(50) {
            log!(Debug, "slow: {method} held its client for {:?}", started.elapsed());
        }
    }

    /// What went well has its answer already, or has it later.
    fn end(&self, done: Result<()>) {
        if let Err(error) = done {
            self.app.hub.lock().send(To::Client(self.client), self.reply.frame(&Err::<(), _>(error)));
        }
    }

    fn answer_later(&self, method: &'static str, answer: BoxFuture<'static, Frame>) {
        let (app, client, reply) = (self.app, self.client, self.reply.clone());
        tokio::spawn(async move {
            let answer = AssertUnwindSafe(answer).catch_unwind().await;
            let answer = answer.unwrap_or_else(|_| reply.frame(&Err::<(), _>(panicked(method))));
            app.hub.lock().send(To::Client(client), answer);
        });
    }
}

impl Reply {
    fn frame(&self, result: &Result<impl Serialize>) -> Frame {
        let (method, caller, at) = &self.asked;
        story::answered(method, *caller, at.elapsed(), result.as_ref().err());
        let refusal = result.as_ref().err().filter(|_| self.refuses).and_then(Error::as_refusal);
        let frame = match refusal {
            Some(refusal) => Frame::answer(&self.id, &Err::<(), _>(refusal)),
            None => Frame::answer(&self.id, result),
        };
        if self.in_pieces { frame.in_pieces(&self.id) } else { frame }
    }
}

/// A bug in one method is an error for whoever called it, not the end of the connection.
fn panicked(method: &str) -> Error {
    Error::Internal(anyhow::anyhow!("{method} panicked"))
}

/// What is wrong in parameters that do not read, and where. A second reading finds the place, for the first is made
/// for the requests that are right.
fn unread<M: Method>(text: &str) -> Error {
    let Err(error) = serde_path_to_error::deserialize::<_, M::Params>(&mut serde_json::Deserializer::from_str(text))
    else {
        return Error::Invalid(format!("{}: expected one JSON object", M::NAME));
    };
    let (path, reason) = (error.path().to_string(), error.inner().to_string());
    let field = if path == "." { "" } else { &path };
    // No row can have such an id, so the answer is the one for a row that is gone.
    if let Some((_, got)) = reason.split_once("expected an id such as ").and_then(|(_, id)| id.split_once(", got ")) {
        let name = field.rsplit('.').next().unwrap_or(field);
        let got = got.split('"').nth(1).unwrap_or(got);
        if M::NAME == Merge::NAME && field.starts_with("agentIds") {
            return mochis::absent(got);
        }
        let noun = name.trim_end_matches("Id").to_lowercase();
        return Error::Gone(format!("unknown {noun} {got}"), json!({ name: got, "field": field }));
    }
    let about = if field.is_empty() && !reason.starts_with("missing field") { M::NAME } else { field };
    Error::Invalid(misread(about, &reason)).of_call(M::NAME)
}

/// What a device does with a method and may do no more, when it asks for more: a revision tells what was in a file once,
/// a fresh reading asks the provider, and a card is of the mochi that drew it.
fn narrowed(method: &str, params: Option<&RawValue>) -> Option<&'static str> {
    let is = |name: &str, is: fn(&Value) -> bool| {
        let params = params.and_then(|params| serde_json::from_str::<Value>(params.get()).ok());
        params.as_ref().and_then(|params| params.get(name)).is_some_and(is)
    };
    match method {
        "git.diff" => {
            is("ref", |given| given != "" && given != "HEAD").then_some("compare the working tree with HEAD only")
        }
        "quotas.list" | "subscriptionProxy.quotas" => {
            is("refresh", |given| given == true).then_some("read the last reading; refresh must be false or absent")
        }
        "agents.settings.apply" => {
            is("value", |_| true).then_some("apply a card as it was proposed; value must be absent")
        }
        _ => None,
    }
}

/// The conversation a request is about.
fn named(params: Option<&RawValue>) -> Option<ThreadId> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Named {
        thread_id: ThreadId,
    }
    serde_json::from_str::<Named>(params?.get()).ok().map(|named| named.thread_id)
}

impl App {
    /// Refuses what is not for its caller.
    fn check(&'static self, caller: Caller, route: &Route, (method, params): (&str, Option<&RawValue>)) -> Result<()> {
        if let Caller::Plugin(plugin) = caller {
            // Whose settings it asks for is looked at with the answer.
            if method != GetSettings::NAME {
                plugins::check(plugin, method, params)?;
            }
        } else if caller.is_guest()
            && let Some(what) = narrowed(method, params)
        {
            refuse!({ "method": method, "principal": "session" }, "{method}: paired devices {what}");
        } else if !caller.may(route.callers) {
            if !caller.is_agent() {
                refuse!({ "method": method, "principal": "session" }, "{method} is for the owner only");
            }
            let may_device = route.callers & api::DEVICE != 0;
            let who = if may_device { "the owner and paired devices call it" } else { "it is for the owner only" };
            refuse!({ "method": method, "principal": "agent" }, "{method} is not one of the agent's methods: {who}");
        }
        route.closed_by.map_or(Ok(()), policy::check)?;
        let Caller::Agent(own) = caller else { return Ok(()) };
        let asked = named(params);
        if asked != Some(own) {
            let named = asked.map_or_else(|| "undefined".into(), |asked| asked.to_string());
            refuse!({ "method": method, "threadId": asked }, "{method} is for thread {own}, not thread {named}");
        }
        self.read(|view| mochis::refuse_call(view, own, method))?;
        contacts::refuse_tool(self, own, method)
    }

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
        let call = Call { app: self, caller, client, reply, params: masked.as_deref().or(request.params) };
        let Some(route) = self.routes.0.get(&*request.method) else {
            return call.end(Err(stub::unknown(&request.method)));
        };
        if let Err(error) = self.check(caller, route, (&request.method, request.params)) {
            return call.end(Err(error));
        }
        // Where a person looks is known at once: nothing of it is about what was said there.
        let names = call.params.filter(|_| request.method != Focus::NAME);
        let to_come = self.coming.named(names.map_or("", RawValue::get));
        if to_come.is_empty() {
            return call.run(route);
        }
        // What its client asks of others meanwhile is answered.
        let (reply, params) = (call.reply.clone(), call.params.map(ToOwned::to_owned));
        let is_list = LISTING.contains(&&*request.method);
        self.coming.once_here(to_come, is_list, move |here| {
            let call = Call { app: self, caller, client, reply, params: params.as_deref() };
            here.map_or_else(|error| call.end(Err(error)), |()| call.run(route));
        });
    }
}
