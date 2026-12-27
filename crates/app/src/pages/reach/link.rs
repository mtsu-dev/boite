//! What a link that lets a device in needs to lead further than it does, and that it is made again once that is there.

use super::{Act, acts, allow, closed, is_near, page, refused, turn};
use crate::{
    app::Order,
    form::Form,
    pages::{
        policy::{is_locked, lock},
        table::value,
    },
    sheet::Look,
    texts::Text,
};
use api::{
    devices::{FirewallState, TailnetEnable, TailnetState, TailnetStatus},
    group::{AddDevice, Machine},
    policy::Rule,
    settings,
};

const ONLY_HERE: Text = Text(
    "This link only works on this computer: Boite does not listen on the local network yet.",
    "Ce lien ne fonctionne que sur cet ordinateur\u{a0}: Boite n'écoute pas encore le réseau local.",
);
const LISTEN: Text = Text("Make it reachable on the local network", "Rendre accessible sur le réseau local");
const SHORT: Text = Text("HTTPS via Tailscale", "HTTPS via Tailscale");
const NAMES_IT: Text = Text(
    "With HTTPS through Tailscale, the link names this machine: {}. The Boite app on a phone opens it.",
    "Avec le HTTPS de Tailscale, le lien nomme cette machine\u{a0}: {}. L'appli Boite d'un téléphone l'ouvre.",
);

/// What is on its way, that a link shown now is to be made again for.
#[derive(Clone, Copy, PartialEq)]
enum Awaited {
    Lan,
    Tailnet,
}

/// What a link that is shown waits for, and why the last of it did not come.
#[derive(Default)]
pub struct Waits {
    awaited: Option<Awaited>,
    refused: Option<String>,
}

/// What makes a link lead further than it does: the local network for one that stays here, an address in HTTPS for one
/// that a phone would not trust. Says whether a phone can open the link as it is.
pub fn offers(form: &mut Form, url: &str, waits: &mut Waits) -> bool {
    if is_near(url) {
        near(form, waits);
        return false;
    }
    let words = form.view.set.words;
    let is_locked = is_locked(&form.view, Rule::NetworkTailscaleServe);
    match form.view.store.facts.of::<TailnetStatus>() {
        None if waits.awaited == Some(Awaited::Tailnet) => form.wait(),
        Some(Ok(tailnet)) if url.starts_with("http://") && tailnet.state == TailnetState::Off && !is_locked => {
            let named = words.fill(NAMES_IT, tailnet.url.as_deref().unwrap_or_default());
            let mut all = vec![Act::new(SHORT, Look::Outline, turn(false).into())];
            all.extend(page(tailnet).map(|(does, url)| Act::new(does, Look::Outline, vec![Order::Visit(url)])));
            let before = form.orders.len();
            acts(form, ("", &named, ""), all, false);
            if form.orders[before..].iter().any(|order| matches!(order, Order::Unlearn(_))) {
                waits.awaited = Some(Awaited::Tailnet);
            }
            refused(form, tailnet);
        }
        _ => {}
    }
    true
}

/// A link that leads nowhere else, and what opens this machine to its network.
fn near(form: &mut Form, waits: &mut Waits) {
    let words = form.view.set.words;
    let held = lock(&form.view, &[Rule::NetworkLan]);
    let is_asked = waits.awaited == Some(Awaited::Lan) || value(&form.view, "listenOnLan") == true;
    let act = (!is_asked).then(|| {
        let mut orders = Vec::from(Order::sets("listenOnLan", true.into()));
        orders.extend(closed(form).filter(|firewall| firewall.state != FirewallState::Public).map(|_| allow()));
        Act { is_locked: held.is_some(), ..Act::new(LISTEN, Look::Primary, orders) }
    });
    let before = form.orders.len();
    acts(form, ("", words.say(ONLY_HERE), ""), act.into_iter().collect(), false);
    if form.orders.len() > before {
        *waits = Waits { awaited: Some(Awaited::Lan), refused: None };
    }
    let theme = form.view.set.theme;
    held.into_iter().for_each(|held| form.note(&held, theme.muted));
    waits.refused.iter().for_each(|refused| form.note(refused, theme.danger));
}

impl Waits {
    /// Whether what the link waits for is there, which is said once. What did not come and will not is no longer
    /// waited for.
    pub fn came(&mut self, form: &Form, own: Option<&Machine>) -> bool {
        let Some(awaited) = self.awaited else { return false };
        let facts = &form.view.store.facts;
        // A link that ended waits for nothing: another one is made only by the person.
        let came = facts.known::<AddDevice>().and_then(|_| match awaited {
            Awaited::Lan => {
                self.refused = facts.of::<settings::Set>().and_then(Result::err).map(Into::into);
                let is_there = own.is_some_and(|one| one.addresses.iter().any(|address| !is_near(address)));
                self.refused.is_none().then_some(is_there)
            }
            Awaited::Tailnet => facts.ended::<TailnetEnable>().map_or(Some(false), |is_on| is_on.then_some(true)),
        });
        if came != Some(false) {
            self.awaited = None;
        }
        came == Some(true)
    }
}
