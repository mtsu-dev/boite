//! How another device reaches this machine: on the local network, past the firewall of Windows, by an HTTPS address of
//! Tailscale; and what each says when it cannot.

mod link;

pub use link::{Waits, offers};

use super::{
    Page,
    machines::ADD,
    policy::{is_locked, lock},
    table::value,
};
use crate::{
    app::Order,
    ask::Ask,
    facts::Fact,
    form::{CONTROL, Form, button, button_wide, sure_button, sure_wide},
    sheet::{Look, icon_button},
    store::News,
    texts::{CHECK_AGAIN, Text},
    theme::icon,
};
use api::{
    Empty, Method,
    devices::{
        EnableParams, Firewall, FirewallAllow, FirewallState, FirewallStatus, FirewallTrouble, Network, Tailnet,
        TailnetDisable, TailnetEnable, TailnetProblem, TailnetState, TailnetStatus,
    },
    group::{AddDevice, Machine},
    policy::{self, Rule},
};
use egui::{Rect, UiBuilder, pos2, vec2};
use std::net::Ipv4Addr;

pub const TAILNET: Text = Text("HTTPS through Tailscale", "HTTPS via Tailscale");
const TAILNET_HINT: Text = Text(
    "Tailscale gives this machine an HTTPS address on your tailnet. Boite serves itself there with tailscale serve, and links to add a device use it. A phone needs Tailscale connected to reach it.",
    "Tailscale donne à cette machine une adresse HTTPS sur votre tailnet. Boite s'y sert lui-même avec tailscale serve, et les liens pour ajouter un appareil l'utilisent. Un téléphone doit avoir Tailscale connecté pour l'atteindre.",
);
const MISSING: Text =
    Text("Tailscale is not installed on this machine.", "Tailscale n'est pas installé sur cette machine.");
const STOPPED: Text = Text(
    "Tailscale is installed but not connected. Open Tailscale and connect, then check again.",
    "Tailscale est installé mais pas connecté. Ouvrez Tailscale et connectez-le, puis vérifiez à nouveau.",
);
const SIGNED_OUT: Text = Text(
    "Tailscale is signed out on this machine. Sign in, then check again.",
    "Tailscale est déconnecté de votre compte sur cette machine. Connectez-vous, puis vérifiez à nouveau.",
);
const NO_HTTPS: Text = Text(
    "HTTPS certificates are off for your tailnet. In the Tailscale admin console, DNS page, turn on MagicDNS and HTTPS Certificates, then check again.",
    "Les certificats HTTPS sont désactivés sur votre tailnet. Dans la console d'administration Tailscale, page DNS, activez MagicDNS et HTTPS Certificates, puis vérifiez à nouveau.",
);
const OFF: Text = Text("Ready: this core can be served at {}.", "Prêt\u{a0}: ce cœur peut être servi sur {}.");
const ON: Text = Text("This core is served at {}.", "Ce cœur est servi sur {}.");
const LINKS_USE_IT: Text =
    Text("Links to add a device use this address.", "Les liens pour ajouter un appareil utilisent cette adresse.");
const TAKEN: Text = Text(
    "{} already serves {to}. Boite leaves it alone unless you replace it, and then it stops being reachable there.",
    "{} sert déjà {to}. Boite n'y touche pas, sauf si vous le remplacez\u{a0}: il n'y est alors plus joignable.",
);
const NO_SENSE: Text =
    Text("The tailscale command did not answer as expected.", "La commande tailscale n'a pas répondu comme prévu.");
const DOWNLOAD: Text = Text("Get Tailscale", "Obtenir Tailscale");
const SIGN_IN: Text = Text("Sign in to Tailscale", "Se connecter à Tailscale");
const ADMIN: Text = Text("Open the admin console", "Ouvrir la console d'administration");
const APPROVE: Text = Text("Allow Serve", "Autoriser Serve");
const ENABLE: Text = Text("Enable HTTPS via Tailscale", "Activer l'accès HTTPS via Tailscale");
const DISABLE: Text = Text("Disable", "Désactiver");
const REPLACE: Text = Text("Replace", "Remplacer");

const READY: Text = Text("Reachable on this network at {}.", "Joignable sur ce réseau à {}.");
const PRIVATE: Text = Text("Private to this machine", "Réservé à cette machine");
const POLICY: Text = Text(
    "Your organization's policy keeps this machine off the local network.",
    "La politique de votre organisation tient cette machine hors du réseau local.",
);
const WALL: Text = Text("Windows Firewall", "Pare-feu Windows");
const CLOSED: Text = Text(
    "Windows Firewall keeps Boite closed on this private network, so a phone on it cannot reach this machine.",
    "Le pare-feu Windows garde Boite fermé sur ce réseau privé\u{a0}: un téléphone dessus ne peut pas joindre cette machine.",
);
const PUBLIC: Text = Text(
    "This network is public: Windows keeps Boite closed on it. Mark it private in Windows settings to reach this machine from it.",
    "Ce réseau est public\u{a0}: Windows y garde Boite fermé. Marquez-le comme privé dans les paramètres de Windows pour joindre cette machine depuis ce réseau.",
);
const AT_WORK: Text = Text(
    "This is a work network: Windows keeps Boite closed on it. Its administrator decides what gets through.",
    "C'est un réseau d'entreprise\u{a0}: Windows y garde Boite fermé. Son administrateur décide de ce qui passe.",
);
const UNREADABLE: Text = Text(
    "Windows Firewall could not be read. If a phone cannot connect, allow boite-core.exe there.",
    "Le pare-feu Windows n'a pas pu être lu. Si un téléphone ne se connecte pas, autorisez-y boite-core.exe.",
);
const ALLOW: Text = Text("Allow on private networks", "Autoriser sur les réseaux privés");
const CANCELLED: Text = Text(
    "Nothing changed: Windows needs an administrator to accept its prompt.",
    "Rien n'a changé\u{a0}: Windows a besoin qu'un administrateur accepte sa demande.",
);
const REFUSED: Text = Text(
    "Windows refused the change. Allow boite-core.exe in Windows Firewall settings.",
    "Windows a refusé la modification. Autorisez boite-core.exe dans les paramètres du pare-feu Windows.",
);

const TAILSCALE: &str = "https://tailscale.com/download";

/// A button of a line. What cannot be taken back asks once more.
struct Act {
    does: Text,
    look: Look,
    is_grave: bool,
    /// Somebody else decides of it.
    is_locked: bool,
    orders: Vec<Order>,
}

impl Act {
    fn new(does: Text, look: Look, orders: Vec<Order>) -> Self {
        Self { does, look, is_grave: false, is_locked: false, orders }
    }

    fn grave(does: Text, orders: Vec<Order>) -> Self {
        Self { does, look: Look::Bare, is_grave: true, is_locked: false, orders }
    }
}

/// The card of Tailscale, and that of a firewall that stands in the way of the local network.
pub fn show(form: &mut Form) {
    let words = form.view.set.words;
    form.lock(lock(&form.view, &[Rule::NetworkTailscaleServe]));
    form.card(words.say(TAILNET), |form| match form.view.store.facts.of::<TailnetStatus>() {
        None => form.wait(),
        Some(Err(reason)) => {
            form.note(reason, form.view.set.theme.danger);
            acts(form, ("", "", ""), Vec::new(), true);
        }
        Some(Ok(tailnet)) => served(form, tailnet),
    });
    if value(&form.view, "listenOnLan") == true
        && let Some(firewall) = closed(form)
    {
        form.card(words.say(WALL), |form| wall(form, firewall));
    }
}

/// Where Tailscale stands, and the way out of it.
fn served(form: &mut Form, tailnet: &Tailnet) {
    let words = form.view.set.words;
    let url = tailnet.url.as_deref().unwrap_or_default();
    let said = match tailnet.state {
        TailnetState::Missing => words.say(MISSING).into(),
        TailnetState::Stopped => words.say(STOPPED).into(),
        TailnetState::NeedsLogin => words.say(SIGNED_OUT).into(),
        TailnetState::HttpsDisabled => words.say(NO_HTTPS).into(),
        TailnetState::Off => words.fill(OFF, url),
        TailnetState::On => words.fill(ON, url),
        TailnetState::Conflict => {
            let to = tailnet.served_target.as_deref().unwrap_or_default();
            words.fill(TAKEN, url).replace("{to}", to)
        }
        // Why, when that is known: a line under it would say the same thing twice.
        TailnetState::Error => {
            words.say(tailnet.detail.filter(|why| *why != TailnetProblem::Unknown).map_or(NO_SENSE, why)).into()
        }
    };
    let is_locked = is_locked(&form.view, Rule::NetworkTailscaleServe);
    let mut all = Vec::new();
    match tailnet.state {
        TailnetState::Off => all.push(Act { is_locked, ..Act::new(ENABLE, Look::Primary, turn(false).into()) }),
        TailnetState::Conflict => all.push(Act { is_locked, ..Act::grave(REPLACE, turn(true).into()) }),
        TailnetState::On => {
            let link = vec![Order::Setting(Page::Machines, None), Order::learn::<AddDevice>(Empty {})];
            all.push(Act::new(ADD, Look::Primary, link));
            all.push(Act::grave(DISABLE, vec![Order::Ask(ask::<TailnetDisable>(Empty {}))]));
        }
        _ => {}
    }
    all.extend(page(tailnet).map(|(does, url)| Act::new(does, Look::Outline, vec![Order::Visit(url)])));
    let under = if tailnet.public_url_matches { words.say(LINKS_USE_IT) } else { "" };
    acts(form, (&said, words.say(TAILNET_HINT), under), all, true);
    refused(form, tailnet);
}

/// Why Tailscale did not do what was asked.
fn refused(form: &mut Form, tailnet: &Tailnet) {
    if let Some(problem) = tailnet.detail.filter(|_| tailnet.state != TailnetState::Error) {
        form.note(form.view.set.words.say(why(problem)), form.view.set.theme.danger);
    }
}

const fn why(problem: TailnetProblem) -> Text {
    match problem {
        TailnetProblem::PermissionDenied => Text(
            "Tailscale refused the change. On Linux, run sudo tailscale set --operator=$USER once, then try again.",
            "Tailscale a refusé la modification. Sous Linux, lancez une fois sudo tailscale set --operator=$USER, puis réessayez.",
        ),
        TailnetProblem::ServeConsent => Text(
            "Your tailnet has not allowed Serve yet. Open the link, approve it, then try again.",
            "Votre tailnet n'autorise pas encore Serve. Ouvrez le lien, approuvez, puis réessayez.",
        ),
        TailnetProblem::NotLoggedIn => Text(
            "Tailscale is signed out. Sign in, then try again.",
            "Tailscale est déconnecté. Connectez-vous, puis réessayez.",
        ),
        TailnetProblem::Timeout => {
            Text("Tailscale did not answer in time. Try again.", "Tailscale n'a pas répondu à temps. Réessayez.")
        }
        TailnetProblem::Unknown => Text(
            "Tailscale refused the change. Run tailscale serve status on this machine to see why.",
            "Tailscale a refusé la modification. Lancez tailscale serve status sur cette machine pour savoir pourquoi.",
        ),
    }
}

/// The page where a person can fix it.
fn page(tailnet: &Tailnet) -> Option<(Text, String)> {
    let does = match tailnet.state {
        TailnetState::Missing => return Some((DOWNLOAD, TAILSCALE.into())),
        _ if tailnet.detail == Some(TailnetProblem::ServeConsent) => APPROVE,
        TailnetState::NeedsLogin => SIGN_IN,
        TailnetState::HttpsDisabled => ADMIN,
        _ => return None,
    };
    Some((does, tailnet.action_url.clone()?))
}

/// Serves this core on the tailnet. What it stands at is not known until Tailscale answers.
fn turn(replace: bool) -> [Order; 2] {
    let forgets = Order::Unlearn(|facts| {
        facts.forget::<TailnetStatus>();
        facts.forget::<TailnetEnable>();
    });
    [forgets, Order::Ask(ask::<TailnetEnable>(EnableParams { replace }))]
}

/// Each step says where Tailscale stands after it.
fn ask<M: Method<Params: Clone + Sync, Answer = Tailnet>>(params: M::Params) -> Ask {
    Ask::of::<M>(params, |answer| {
        let is_on = answer.as_ref().is_ok_and(|tailnet| tailnet.state == TailnetState::On);
        News::Learned(Fact::of::<TailnetStatus>(answer).ends::<M>(is_on))
    })
}

/// A line whose end has these buttons, and maybe the sign that looks again.
fn acts(form: &mut Form, (name, about, under): (&str, &str, &str), all: Vec<Act>, again: bool) {
    let (set, words) = (form.view.set, form.view.set.words);
    let wide = |form: &Form, act: &Act| match act.is_grave {
        true => sure_wide(form.ui, set, (words.say(TAILNET), words.say(act.does))),
        false => button_wide(set, words.say(act.does)),
    };
    let sizes: Vec<_> = all.iter().map(|act| wide(form, act)).collect();
    let whole = sizes.iter().map(|size| size + 8.0).sum::<f32>() + if again { CONTROL } else { -8.0 };
    let place = form.told(name, about, under, whole);
    let mut left = place.left();
    for (act, size) in all.into_iter().zip(sizes) {
        let rect = Rect::from_min_max(pos2(left, place.top()), pos2(left + size, place.bottom()));
        let what = (words.say(TAILNET), words.say(act.does));
        let held = act.is_locked.then(|| form.ui.new_child(UiBuilder::new().max_rect(rect).disabled()));
        let ui = held.as_ref().unwrap_or(&*form.ui);
        let pressed = match act.is_grave {
            true => sure_button(ui, set, rect, what),
            false => button(ui, set, rect, what, act.look),
        };
        if pressed {
            form.orders.extend(act.orders);
        }
        left += size + 8.0;
    }
    let at = place.right_center() - vec2(CONTROL / 2.0, 0.0);
    if again && icon_button(form.ui, set, at, icon::REFRESH, 16.0, words.say(CHECK_AGAIN), true) {
        form.orders.push(Order::learn::<TailnetStatus>(Empty {}));
    }
}

/// The firewall, when it keeps Boite closed.
fn closed<'a>(form: &Form<'a>) -> Option<&'a Firewall> {
    let firewall = form.view.store.facts.known::<FirewallStatus>()?;
    (!matches!(firewall.state, FirewallState::Unsupported | FirewallState::Ready)).then_some(firewall)
}

/// What Windows keeps closed, and what opens it when a person can.
fn wall(form: &mut Form, firewall: &Firewall) {
    let words = form.view.set.words;
    let said = match firewall.state {
        FirewallState::Public if firewall.networks.contains(&Network::Public) => PUBLIC,
        FirewallState::Public => AT_WORK,
        FirewallState::Error => UNREADABLE,
        _ => CLOSED,
    };
    let may = matches!(firewall.state, FirewallState::Unset | FirewallState::Blocked);
    let all = may.then(|| Act::new(ALLOW, Look::Primary, vec![allow()]));
    acts(form, ("", words.say(said), ""), all.into_iter().collect(), false);
    if let Some(trouble) = firewall.detail {
        let said = if trouble == FirewallTrouble::Cancelled { CANCELLED } else { REFUSED };
        form.note(words.say(said), form.view.set.theme.danger);
    }
}

fn allow() -> Order {
    let news = |answer| News::Learned(Fact::of::<FirewallStatus>(answer));
    Order::Ask(Ask::of::<FirewallAllow>(Empty {}, news))
}

/// Where this machine is on the network of the house, if it is there.
fn at_home(one: &Machine) -> Option<&str> {
    one.addresses.iter().find_map(|address| {
        let host = address.strip_prefix("http://")?.trim_end_matches('/');
        host.split(':').next()?.parse::<Ipv4Addr>().ok()?.is_private().then_some(host)
    })
}

fn is_near(address: &str) -> bool {
    ["//127.", "//localhost", "//[::1]"].iter().any(|host| address.contains(host))
}

/// How this machine is reached, in a few words: where, or why not. The firewall says it at length, under it.
pub fn own(form: &Form, one: &Machine) -> Option<String> {
    let words = form.view.set.words;
    let forbids = |policy: &policy::Policy| {
        policy.locked.iter().any(|rule| matches!(rule, Rule::NetworkLan | Rule::NetworkGroups))
    };
    if let Some(address) = at_home(one) {
        return Some(words.fill(READY, address));
    }
    if form.view.store.facts.known::<policy::Get>().is_some_and(forbids) {
        return Some(words.say(POLICY).into());
    }
    let alone = one.addresses.iter().all(|address| is_near(address));
    (alone && closed(form).is_none()).then(|| words.say(PRIVATE).into())
}

/// What stands between this machine and its network, under its line.
pub fn own_wall(form: &mut Form, one: &Machine) {
    if at_home(one).is_none()
        && let Some(firewall) = closed(form)
    {
        wall(form, firewall);
    }
}
