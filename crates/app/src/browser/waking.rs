//! What wakes this device once the page is closed: a card of the settings that only a page has.

use crate::{
    app::Order,
    ask::Ask,
    facts::Fact,
    form::Form,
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
use js_sys::{Promise, Reflect};
use serde::Deserialize;
use wasm_bindgen::{JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    /// What this page lacks for it: `https`, `push`, or nothing.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn lacks() -> String;
    /// Asks the person, then the push service of the browser: where this device is reached, as JSON.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn wake(key: &str) -> Promise;
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn sleep();
}

const TITLE: Text = Text("When Boite is closed", "Quand Boite est fermé");
const ABOUT: Text = Text(
    "When an agent finishes, fails or needs your answer, even while Boite is closed.",
    "Quand un agent termine, échoue ou attend votre réponse, même quand Boite est fermé.",
);
const HTTPS: Text = Text(
    "This connection uses HTTP. Open Boite through HTTPS to enable offline files and notifications.",
    "Cette connexion est en HTTP. Ouvrez Boite en HTTPS pour activer les fichiers hors ligne et les notifications.",
);
const PUSH: Text = Text(
    "This browser does not support push here. On iPhone, add Boite to the Home Screen and open it from its icon.",
    "Ce navigateur ne gère pas les notifications push ici. Sur iPhone, ajoutez Boite à l'écran d'accueil et ouvrez-le depuis son icône.",
);
const ON: Text = Text("Notifications on this device", "Notifications sur cet appareil");
const DENIED: Text = Text(
    "Notifications were not allowed. You can change this in the browser or device settings.",
    "Les notifications ont été refusées. Vous pouvez changer ça dans les réglages du navigateur ou de l'appareil.",
);
const TRY: Text = Text("Send test notification", "Envoyer une notification de test");

pub fn card(form: &mut Form) {
    form.about(form.view.set.words.say(ABOUT));
    let lacks = match lacks().as_str() {
        "" => return learned::<Status>(form, TITLE, turns),
        "https" => HTTPS,
        _ => PUSH,
    };
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    form.card(words.say(TITLE), |form| form.note(words.say(lacks), theme.muted));
}

fn turns(form: &mut Form, now: &Subscribed) {
    let words = form.view.set.words;
    let wanted = wanted(form);
    form.lock(policy::lock(&form.view, &[Rule::NetworkPush]));
    if form.switch(words.say(ON), "", now.subscribed) {
        form.orders.push(if now.subscribed {
            rests()
        } else {
            wakes(now.public_key.clone(), wanted.clone(), words.say(DENIED))
        });
    }
    if !now.subscribed {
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

/// The kinds that the person did not turn off, each as they see it here.
fn wanted(form: &Form) -> Wanted {
    let muted: Vec<Kind> = Vec::deserialize(value(&form.view, "window.notices.muted")).unwrap_or_default();
    let is_on = value(&form.view, "window.notices.on").as_bool().unwrap_or(true);
    let kinds = |of: fn(Kind) -> bool| {
        let sends = |kind: &Kind| is_on && of(*kind) && !muted.contains(&kind.wide());
        Kind::ALL.into_iter().filter(sends).collect()
    };
    Wanted { kinds: Some(kinds(|kind| kind.wide() == kind)), phone_kinds: Some(kinds(|_| true)) }
}

fn again<T>(answer: Result<T, Problem>) -> News {
    let ask = Order::Ask(Ask::learn::<Status>(Empty {}));
    News::or_refused(answer, |_| News::Then(Box::new(ask)))
}

fn wakes(key: String, wanted: Wanted, denied: &'static str) -> Order {
    Order::Ask(Ask::by(Subscribe::NAME, move |link| {
        // Safari lets a page ask only while the finger that asked for it is heard.
        let asked = wake(&key);
        let wanted = wanted.clone();
        link.later(move || async move {
            let given = JsFuture::from(asked).await.map_err(|why| said(&why, denied)).and_then(|given| {
                serde_json::from_str::<Subscription>(&given.as_string().unwrap_or_default())
                    .map_err(|error| error.to_string())
            });
            match given {
                Err(why) => News::Refused(why),
                Ok(given) => {
                    let ask = Ask::of::<Subscribe>(Subscription { wanted, ..given }, again);
                    News::Then(Box::new(Order::Ask(ask)))
                }
            }
        });
    }))
}

fn said(why: &JsValue, denied: &str) -> String {
    let said = Reflect::get(why, &"message".into()).ok().and_then(|said| said.as_string()).unwrap_or_default();
    if said == "denied" { denied.into() } else { said }
}

fn rests() -> Order {
    Order::Ask(Ask::by(Unsubscribe::NAME, |link| {
        sleep();
        link.try_ask::<Unsubscribe>(Empty {}, again);
    }))
}
