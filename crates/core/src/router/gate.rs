//! Who may call what.

use super::{Caller, Route};
use crate::{
    App, contacts,
    error::{Error, Result, refuse},
    incognito, mochis, plugins, policy,
    store::Row,
};
use api::{Method, ThreadId, plugins::GetSettings, threads::Thread};
use serde_json::{Value, value::RawValue};

impl App {
    /// Refuses what is not for its caller.
    pub(super) fn check(
        &'static self,
        caller: Caller,
        route: &Route,
        (method, params): (&str, Option<&RawValue>),
    ) -> Result<()> {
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
        // To this one there is no such conversation.
        let hidden = self.hub.lock().live().hidden(caller);
        if let Some(params) = params.filter(|_| !hidden.is_empty())
            && let Some(thread) = incognito::named(&hidden, params.get())?
        {
            return Err(Error::missing(Thread::NAME, thread));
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
