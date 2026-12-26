//! The desktop app that shows the tabs in its own window. The core drives them as it does those of a Chrome of its own:
//! it sends its orders to the app, one connection for each profile, and the app has each view do them and answers. They
//! are gone once the app leaves, and the next tab is in a Chrome again.

use super::{failed, limits, profiles};
use crate::{
    App, Caller,
    error::{Error, Result, refuse},
    hub::{ClientId, Frame, To},
    router::Ctx,
};
use ::browser::{Chrome, Told};
use api::{
    DONE, Done, Empty,
    browser::{HostMessage, HostReplyParams},
};
use parking_lot::Mutex;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// What one reply may hold: a frame of the socket without the rest of the message.
const MESSAGES: usize = 256;
const LARGEST: usize = (16 << 20) - (64 << 10);

/// The app that shows the tabs, the last that said it does.
#[derive(Default)]
pub struct Host(Mutex<Option<Hosting>>);

struct Hosting {
    client: ClientId,
    /// Its views, by the profile they are of.
    of: HashMap<String, Arc<Chrome>>,
}

impl Host {
    pub fn is_attached(&self) -> bool {
        self.0.lock().is_some()
    }
}

pub async fn attach(Ctx { app, caller, client }: Ctx, _: Empty) -> Result<Done> {
    // A client that left in the meantime hosts nothing.
    let (near, leaves) = {
        let hub = app.hub.lock();
        (hub.desktop(client) == Some(true) && hub.knows(client), hub.departure(client))
    };
    if caller != Caller::Owner || !near {
        refuse!("only the desktop app on this machine, signed in as the owner, can host the agent browser");
    }
    let before = {
        let mut host = app.browsers.host.0.lock();
        if host.as_ref().is_some_and(|host| host.client == client) {
            return Ok(DONE);
        }
        host.replace(Hosting { client, of: HashMap::new() })
    };
    app.ends(before);
    host::task::spawn(async move {
        leaves.await;
        app.host_leaves(client);
    });
    Ok(DONE)
}

pub async fn detach(Ctx { app, client, .. }: Ctx, _: Empty) -> Result<Done> {
    app.host_leaves(client);
    Ok(DONE)
}

pub async fn reply(Ctx { app, client, .. }: Ctx, asked: HostReplyParams) -> Result<Done> {
    let HostReplyParams { profile, messages } = asked;
    let views = match &*app.browsers.host.0.lock() {
        Some(host) if host.client == client => host.of.get(&profile).cloned(),
        _ => refuse!("this connection does not host the agent browser: call browser.hostAttach first"),
    };
    let is_named = || limits::check_profile(&profile).is_ok();
    if ![profiles::DEFAULT, profiles::PRIVATE].contains(&profile.as_str()) && !is_named() {
        return Err(Error::Invalid("browser.hostReply profile must be a profile id from browser.hostMessage".into()));
    }
    if !(1..=MESSAGES).contains(&messages.len()) {
        let wrong = format!("browser.hostReply messages must be a list of 1 to {MESSAGES} DevTools messages");
        return Err(Error::Invalid(wrong));
    }
    if messages.iter().any(|message| message.len() > LARGEST) {
        let wrong = format!("each browser.hostReply message must be a string of at most {LARGEST} characters");
        return Err(Error::Invalid(wrong));
    }
    // What is said of views that are gone interests nobody.
    if let Some(views) = views {
        messages.iter().for_each(|message| views.heard(message));
    }
    Ok(DONE)
}

impl App {
    fn host_leaves(&'static self, client: ClientId) {
        let mut host = self.browsers.host.0.lock();
        if host.as_ref().is_some_and(|host| host.client == client) {
            let gone = host.take();
            drop(host);
            self.ends(gone);
        }
    }

    /// The views of an app are gone: what waits for them learns so, and the next tab finds none of them.
    fn ends(&'static self, host: Option<Hosting>) {
        for (profile, views) in host.into_iter().flat_map(|host| host.of) {
            let mut chromes = self.browsers.chromes.0.lock();
            if chromes.get(&profile).is_some_and(|known| Arc::ptr_eq(known, &views)) {
                chromes.remove(&profile);
            }
            drop(chromes);
            views.let_go();
        }
    }

    /// The views of a profile, once the app answers.
    pub(super) async fn views(&'static self, profile: &str, told: UnboundedSender<Told>) -> Result<Arc<Chrome>> {
        let (orders, mut ordered) = unbounded_channel();
        let views = Chrome::hosted(orders, told);
        let (client, before) = match &mut *self.browsers.host.0.lock() {
            Some(host) => (host.client, host.of.insert(profile.into(), views.clone())),
            None => refuse!("no desktop app hosts the agent browser on this machine"),
        };
        if let Some(before) = before {
            before.let_go();
        }
        let profile = profile.to_string();
        host::task::spawn(async move {
            while let Some(message) = ordered.recv().await {
                let event = Frame::event(&HostMessage { profile: profile.clone(), message });
                self.hub.lock().send(To::Client(client), event);
            }
        });
        if let Err(error) = views.greet().await {
            views.let_go();
            return Err(failed(error.context("the desktop app could not open the agent browser")));
        }
        Ok(views)
    }
}
