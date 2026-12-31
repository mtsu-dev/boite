//! What a phone is told by once Boite is closed: Google Play services, which has one connection for all of its apps and
//! wakes the one that a notification is for. It takes those of a core as it takes them for a page of a browser: nothing
//! has an account there, and what it brings is sealed.

use super::{java, origin, page, sealed::Own, ways::PUSH};
use crate::{tasks, texts::Text};
use api::push::{Subscription, Wanted};
use std::{
    mem,
    sync::{
        Mutex,
        atomic::{
            AtomicBool, AtomicUsize,
            Ordering::{Relaxed, SeqCst},
        },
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

const UNANSWERED: Text = Text(
    "The question was not answered. If none comes, allow notifications in the settings of the phone.",
    "La question est restée sans réponse. Si aucune ne vient, autorisez les notifications dans les réglages du téléphone.",
);
const NO_KEY: Text = Text("This phone gave no key.", "Ce téléphone n'a pas donné de clé.");
const SILENT: Text = Text("Google Play services did not answer.", "Les services Google Play n'ont pas répondu.");
const ELSEWHERE: Text = Text("This phone went to another machine.", "Ce téléphone est passé à une autre machine.");
const ENDS: Text =
    Text("Notifications were turned off meanwhile.", "Les notifications ont été désactivées entre-temps.");

/// What Java says later, to who asked last, and what for.
struct Later<T>(Mutex<Option<(String, Sender<T>)>>);

impl<T> Later<T> {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn waits(&self, of: &str) -> Receiver<T> {
        let (gives, given) = channel();
        if let Ok(mut waits) = self.0.lock() {
            *waits = Some((of.into(), gives));
        }
        given
    }

    /// Nothing when it is over without a word. One that comes too late is not for who asks for another since.
    fn came(&self, of: &str, what: Option<T>) {
        let waits = self.0.lock().ok().and_then(|mut waits| waits.take_if(|(asked, _)| asked == of));
        if let Some(((_, waits), what)) = waits.zip(what) {
            let _ = waits.send(what);
        }
    }
}

static ALLOWED: Later<bool> = Later::new();
static REACHED: Later<String> = Later::new();
/// Whether this phone was reached since the window opened.
static DONE: AtomicBool = AtomicBool::new(false);
/// Whether the core has where this phone is reached, as far as it said.
static HEARD: AtomicBool = AtomicBool::new(true);
/// How many have it reached at this moment, for a person who may be asked as the window returns.
static RUNS: AtomicUsize = AtomicUsize::new(0);
/// How many times the person turned it off.
static ENDED: AtomicUsize = AtomicUsize::new(0);

/// Hears whether the person lets this app show notifications, or that they were not asked to the end.
pub fn allowed(is: Option<bool>) {
    ALLOWED.came("", is);
}

/// Hears what Google calls this phone for the one with this name, or that there is nothing.
pub fn reached(name: &str, given: Option<String>) {
    REACHED.came(name, given);
}

/// Hears whether the core has where this phone is reached.
pub fn is_heard(is: bool) {
    HEARD.store(is, Relaxed);
}

pub fn lacks() -> String {
    if java::carries() { String::new() } else { "push".into() }
}

fn read(kept: Option<String>) -> Option<Own> {
    serde_json::from_str(&kept?).ok()
}

/// Whether this phone is to be told by Google. That asks nobody anything.
pub fn is_kept() -> bool {
    page::kept(PUSH).is_some_and(|kept| kept != OFF) && java::may()
}

/// Whether it is, so that the window says nothing itself.
pub fn is_on() -> bool {
    HEARD.load(Relaxed) && page::kept(PUSH).is_some_and(|kept| kept != OFF)
}

/// Whether it is to be reached again: once in the life of the window, since Google may have given the phone another name,
/// and whenever the core forgot it.
pub fn is_due() -> bool {
    !DONE.load(Relaxed) || !HEARD.load(Relaxed)
}

/// Whether nothing has it reached at this moment.
pub fn is_idle() -> bool {
    RUNS.load(Relaxed) == 0
}

/// The machine that the person was asked for since the window opened.
static ASKED: Mutex<Option<String>> = Mutex::new(None);

/// Whether nobody said yet if they want them from this machine.
pub fn is_open() -> bool {
    let machine = Some(origin());
    page::kept(PUSH).is_none()
        && is_idle()
        && java::carries()
        && ASKED.lock().is_ok_and(|mut asked| mem::replace(&mut *asked, machine.clone()) != machine)
}

/// It was not done, and nobody said no: the next message tries again.
pub fn tries_again() {
    ASKED.lock().iter_mut().for_each(|asked| **asked = None);
}

fn fails(why: Text) -> String {
    tries_again();
    page::words().say(why).into()
}

/// While this is there, nothing else has it reached by itself.
struct Runs;

impl Drop for Runs {
    fn drop(&mut self) {
        RUNS.fetch_sub(1, Relaxed);
    }
}

/// Where this phone is reached, or why it is not: `denied` when the person said no.
pub fn wake(key: &str) -> impl Future<Output = Result<Subscription, String>> + use<> {
    let (key, machine, ended) = (key.to_string(), origin(), ENDED.load(Relaxed));
    RUNS.fetch_add(1, Relaxed);
    let runs = Runs;
    async move {
        let _runs = runs;
        let may = ALLOWED.waits("");
        java::allows();
        match may.await {
            Ok(true) => {}
            Ok(false) => {
                // It is not asked for again by itself.
                page::keep_as(PUSH, Some(OFF));
                return Err("denied".into());
            }
            // Another message does not ask it again.
            Err(_) => return Err(page::words().say(UNANSWERED).into()),
        }
        let kept = read(page::kept(PUSH)).filter(|own| own.sender == key);
        let is_new = kept.is_none();
        let own = kept.or_else(|| Own::new(&key));
        let own = own.and_then(|own| Some((own.clone(), own.keys()?)));
        let (own, keys) = own.ok_or_else(|| fails(NO_KEY))?;
        let reached = REACHED.waits(&own.name);
        java::reaches(&own.sender, &own.name, false);
        let name = select! {
            name = reached => name.ok(),
            () = tasks::sleep(ANSWERS) => None,
        };
        let left = match &name {
            None => Some(SILENT),
            _ if origin() != machine => Some(ELSEWHERE),
            _ if ENDED.load(Relaxed) != ended => Some(ENDS),
            _ => None,
        };
        let (Some(name), None) = (name, left) else {
            // They may have given the name all the same, and nobody sends to it.
            if is_new {
                java::reaches(&own.sender, &own.name, true);
            }
            return Err(fails(left.unwrap_or(SILENT)));
        };
        DONE.store(true, Relaxed);
        page::keep_as(PUSH, serde_json::to_string(&own).ok().as_deref());
        // Turned off in that very instant, it stays off whichever of the two was written last.
        if ENDED.load(SeqCst) != ended {
            page::keep_as(PUSH, Some(OFF));
            java::reaches(&own.sender, &own.name, true);
            return Err(fails(ENDS));
        }
        Ok(Subscription { endpoint: format!("{SERVICE}{name}"), keys, wanted: Wanted::default() })
    }
}

pub fn sleep() {
    ENDED.fetch_add(1, SeqCst);
    page::keep_as(PUSH, Some(OFF));
}

/// The ones that a phone keeps: that of its machine, and that of the one before while the way back is open.
pub fn all(kept: &std::collections::BTreeMap<String, String>) -> Vec<Own> {
    let all = kept.iter().filter(|(name, _)| super::ways::is_push(name));
    all.filter_map(|(_, value)| read(Some(value.clone()))).collect()
}
