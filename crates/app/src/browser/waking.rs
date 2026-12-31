//! What wakes this device once the window is closed: a card of the settings that a phone and a browser have.

use super::push::{self, NONE};
use crate::{
    app::{HOME, Order},
    ask::Ask,
    facts::Fact,
    form::Form,
    kept,
    pages::{others::learned, policy, table::value},
    sheet::Look,
    store::News,
    texts::{self, Text},
};
use api::{
    Empty, Method, Problem,
    policy::Rule,
    push::{Kind, Kinds, Status, Subscribe, Subscribed, Subscription, Test, Unsubscribe, Wanted},
};
use serde::Deserialize;
use std::sync::Mutex;

const TITLE: Text = Text("When Boite is closed", "Quand Boite est fermé");
const ABOUT: Text = Text(
    "When an agent finishes, fails or needs your answer, even while Boite is closed.",
    "Quand un agent termine, échoue ou attend votre réponse, même quand Boite est fermé.",
);
const HTTPS: Text = Text(
    "This connection uses HTTP. Open Boite through HTTPS to enable offline files and notifications.",
    "Cette connexion est en HTTP. Ouvrez Boite en HTTPS pour activer les fichiers hors ligne et les notifications.",
);
const ELSEWHERE: Text = Text(
    "Notifications of this device come through {}. Choose it at the top of this page to change that.",
    "Les notifications de cet appareil passent par {}. Choisissez-le en haut de cette page pour changer ça.",
);
const ON: Text = Text("Notifications on this device", "Notifications sur cet appareil");
const DENIED: Text = Text(
    "Notifications were not allowed. You can change this in the browser or device settings.",
    "Les notifications ont été refusées. Vous pouvez changer ça dans les réglages du navigateur ou de l'appareil.",
);
const TRY: Text = Text("Send test notification", "Envoyer une notification de test");

pub fn card(form: &mut Form) {
    form.about(form.view.set.words.say(ABOUT));
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let lacks = match push::lacks().as_str() {
        "" => return learned::<Status>(form, TITLE, turns),
        "https" => words.say(HTTPS),
        _ => words.say(NONE),
    };
    form.card(words.say(TITLE), |form| form.note(lacks, theme.muted));
}

fn turns(form: &mut Form, now: &Subscribed) {
    let words = form.view.set.words;
    // It is the machine that this device is of which reaches it, for all of them. Another one may still do so since before.
    if form.view.seat != HOME {
        if !now.subscribed {
            let said = words.fill(ELSEWHERE, form.view.machines.called(HOME));
            form.note(&said, form.view.set.theme.muted);
        } else if form.switch(words.say(ON), "", true) {
            form.orders.push(Order::Ask(Ask::of::<Unsubscribe>(Empty {}, again)));
        }
        return;
    }
    let wanted = wanted(&kept::Notices::deserialize(value(&form.view, "window.notices")).unwrap_or_default());
    form.lock(policy::lock(&form.view, &[Rule::NetworkPush]));
    // The person can take back in the settings of the phone what they allowed here.
    #[cfg(target_os = "android")]
    let on = now.subscribed && push::is_kept();
    #[cfg(not(target_os = "android"))]
    let on = now.subscribed;
    if form.switch(words.say(ON), "", on) {
        form.orders.push(if on { rests() } else { wakes(now.public_key.clone(), Some(words.say(DENIED))) });
    }
    if !on {
        return;
    }
    if form.button(words.say(TRY), "", words.say(texts::TEST), Look::Outline) {
        form.orders.push(Order::Ask(Ask::of::<Test>(Empty {}, |answer| News::or_refused(answer, |_| News::Done))));
    }
    // The kinds above were changed here since the core heard of them.
    if now.wanted.phone_kinds != wanted.phone_kinds {
        form.orders.push(Order::Ask(Ask::by(Kinds::NAME, {
            let now = Subscribed { wanted: wanted.clone(), ..now.clone() };
            move |link| {
                link.try_ask::<Kinds>(wanted.clone(), |answer| News::or_refused(answer, |_| News::Done));
                link.tells()(News::Learned(Fact::of::<Status>(Ok(now.clone()))));
            }
        })));
    }
}

/// The last ones that were looked at. A phone may be long to reach, and the person change them meanwhile.
static WANTED: Mutex<Option<Wanted>> = Mutex::new(None);

fn last() -> Wanted {
    WANTED.lock().ok().and_then(|last| last.clone()).unwrap_or_default()
}

/// The kinds that the person did not turn off, each as they see it here.
pub fn wanted(notices: &kept::Notices) -> Wanted {
    let kinds = |of: fn(Kind) -> bool| {
        let sends = |kind: &Kind| of(*kind) && notices.has(kind.wide());
        Kind::ALL.into_iter().filter(sends).collect()
    };
    let wanted = Wanted { kinds: Some(kinds(|kind| kind.wide() == kind)), phone_kinds: Some(kinds(|_| true)) };
    WANTED.lock().iter_mut().for_each(|last| **last = Some(wanted.clone()));
    wanted
}

fn again<T>(answer: Result<T, Problem>) -> News {
    let ask = Order::Ask(Ask::learn::<Status>(Empty {}));
    News::or_refused(answer, |_| News::Then(Box::new(ask)))
}

/// Nothing is said of why it is not done without the words for a person who said no: they did not ask for it.
fn wakes(key: String, denied: Option<&'static str>) -> Order {
    Order::Ask(Ask::by(Subscribe::NAME, move |link| {
        let asked = push::wake(&key);
        link.later(move || async move {
            match (asked.await, denied) {
                (Err(_), None) => News::Done,
                (Err(why), Some(denied)) => News::Refused(if why == "denied" { denied.into() } else { why }),
                (Ok(given), _) => {
                    let ask = Ask::of::<Subscribe>(Subscription { wanted: last(), ..given }, move |answer| {
                        #[cfg(target_os = "android")]
                        push::is_heard(answer.is_ok());
                        if answer.is_err() && denied.is_none() { News::Done } else { again(answer) }
                    });
                    News::Then(Box::new(Order::Ask(ask)))
                }
            }
        });
    }))
}

/// Has the machine that this phone is of reach it if it may, without a press for that. The person is asked once. That
/// machine hears of the kinds that were changed while it was away.
#[cfg(target_os = "android")]
pub fn by_itself(notices: &kept::Notices, may: bool, first: bool) -> Order {
    wanted(notices);
    Order::Ask(Ask::of::<Status>(Empty {}, move |answer| match answer {
        Ok(now) => {
            push::is_heard(now.subscribed);
            if may && push::is_idle() && (first || push::is_kept() && push::is_due()) {
                News::Then(Box::new(wakes(now.public_key, None)))
            } else if now.subscribed && now.wanted.phone_kinds != last().phone_kinds {
                News::Then(Box::new(Order::Ask(Ask::of::<Kinds>(last(), |_| News::Done))))
            } else {
                News::Done
            }
        }
        Err(_) => {
            if first {
                push::tries_again();
            }
            News::Done
        }
    }))
}

fn rests() -> Order {
    Order::Ask(Ask::by(Unsubscribe::NAME, |link| {
        push::sleep();
        link.try_ask::<Unsubscribe>(Empty {}, again);
    }))
}
