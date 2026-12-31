//! What a phone is told by once Boite is closed: Google Play services, which has one connection for all of its apps and
//! wakes the one that a notification is for. It takes those of a core as it takes them for a page of a browser: nothing
//! has an account there, and what it brings is sealed.

use super::{java, origin, page, sealed::Own, ways::PUSH};
use crate::{tasks, texts::Text};
use api::push::{Subscription, Wanted};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    select,
    sync::oneshot::{Receiver, Sender, channel},
};

/// Where the core sends what is for the phone that has the name after it.
const SERVICE: &str = "https://fcm.googleapis.com/fcm/send/";
/// How long that takes to give one.
const ANSWERS: Duration = Duration::from_secs(30);
/// What is kept once the person wants none here.
const OFF: &str = "off";

pub const NONE: Text = Text(
    "This phone has no Google Play services, which bring notifications while Boite is closed.",
    "Ce téléphone n'a pas les services Google Play, qui apportent les notifications quand Boite est fermé.",
);

/// What Java says later, to who asked last.
struct Later<T>(Mutex<Option<Sender<T>>>);

impl<T> Later<T> {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn waits(&self) -> Receiver<T> {
        let (gives, given) = channel();
        if let Ok(mut waits) = self.0.lock() {
            *waits = Some(gives);
        }
        given
    }

    fn came(&self, what: T) {
        if let Some(waits) = self.0.lock().ok().and_then(|mut waits| waits.take()) {
            let _ = waits.send(what);
        }
    }
}

static ALLOWED: Later<bool> = Later::new();
static REACHED: Later<Option<String>> = Later::new();

/// Hears whether the person lets this app show notifications.
pub fn allowed(is: bool) {
    ALLOWED.came(is);
}

/// Hears the name of this phone at Google, or that there is none.
pub fn reached(name: Option<String>) {
    REACHED.came(name);
}

pub fn lacks() -> String {
    if java::carries() { String::new() } else { "push".into() }
}

fn read(kept: Option<String>) -> Option<Own> {
    serde_json::from_str(&kept?).ok()
}

/// Whether this phone is told by Google, so that the window says nothing itself.
pub fn is_on() -> bool {
    page::kept(PUSH).is_some_and(|kept| kept != OFF)
}

/// Whether it is to be reached again, once in the life of the window: Google may have given the phone another name since,
/// and the core may have forgotten it. That asks nobody anything.
pub fn is_due() -> bool {
    static DONE: AtomicBool = AtomicBool::new(false);
    is_on() && java::may() && !DONE.swap(true, Relaxed)
}

/// Whether nobody said yet if they want them from this machine.
pub fn is_open() -> bool {
    static ASKED: AtomicBool = AtomicBool::new(false);
    page::kept(PUSH).is_none() && java::carries() && !ASKED.swap(true, Relaxed)
}

/// Where this phone is reached, or why it is not: `denied` when the person said no.
pub fn wake(key: &str) -> impl Future<Output = Result<Subscription, String>> + use<> {
    let (key, machine) = (key.to_string(), origin());
    async move {
        let may = ALLOWED.waits();
        java::allows();
        if !may.await.unwrap_or(false) {
            // It is not asked for again by itself.
            page::keep_as(PUSH, Some(OFF));
            return Err("denied".into());
        }
        let own = read(page::kept(PUSH)).filter(|own| own.sender == key).or_else(|| Own::new(&key));
        let (own, keys) = own.and_then(|own| Some((own.clone(), own.keys()?))).ok_or("This phone gave no key")?;
        let reached = REACHED.waits();
        java::reaches(&own.sender, &own.name, false);
        let name = select! {
            name = reached => name.ok().flatten(),
            () = tasks::sleep(ANSWERS) => None,
        };
        let name = name.ok_or("Google Play services did not answer")?;
        if origin() != machine {
            return Err("This phone went to another machine".into());
        }
        page::keep_as(PUSH, serde_json::to_string(&own).ok().as_deref());
        Ok(Subscription { endpoint: format!("{SERVICE}{name}"), keys, wanted: Wanted::default() })
    }
}

pub fn sleep() {
    page::keep_as(PUSH, Some(OFF));
}

/// The ones that a phone keeps: that of its machine, and that of the one before while the way back is open.
pub fn all(kept: &std::collections::BTreeMap<String, String>) -> Vec<Own> {
    let all = kept.iter().filter(|(name, _)| super::ways::is_push(name));
    all.filter_map(|(_, value)| read(Some(value.clone()))).collect()
}
