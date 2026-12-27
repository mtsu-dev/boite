//! The two ways a contact begins. A link this machine makes, once the person said where the other one is: nothing is
//! shared nor published without their yes. And the link that somebody sent them.

mod made;

pub use made::{JOIN_LABEL, read};

use super::{
    Hand,
    join::{self, Try},
};
use crate::{
    app::Order,
    facts::Mark,
    form::{CONTROL, Form, TEXT_HEAD},
    pages::policy,
    sheet::{Look, press, spinner},
    texts::{RETURN, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    Empty,
    contacts::{CancelInvites, Invite, InviteParams, LanBlock, State},
    policy::Rule,
};
use egui::{pos2, vec2};

const INVITE: Text = Text("Invite someone", "Inviter quelqu'un");
const INVITE_TIP: Text = Text(
    "A one-time link, valid 24 hours. Whoever holds it can join, so send it like a password.",
    "Un lien à usage unique, valable 24 heures. Quiconque le détient peut se joindre\u{a0}: envoyez-le comme un mot de passe.",
);
const BEGIN: Text = Text("Invite", "Inviter");
const BEGIN_TIP: Text = Text(
    "Makes a one-time link. Boite asks where the person is first, and shares or publishes nothing without your yes.",
    "Crée un lien à usage unique. Boite demande d'abord où est la personne, et ne partage ni ne publie rien sans votre accord.",
);
const WHERE: Text = Text("Where is the person?", "Où est la personne\u{a0}?");
const RECOMMENDED: Text = Text("Recommended", "Recommandé");
const TAILNET: Text = Text("Already on my Tailscale", "Déjà sur mon Tailscale");
const TAILNET_ABOUT: Text = Text(
    "Private: the link alone. Nothing is shared or published.",
    "Privé\u{a0}: le lien seul. Rien n'est partagé ni publié.",
);
const LAN: Text = Text("On the same Wi-Fi or wired network", "Sur le même Wi-Fi ou réseau filaire");
const LAN_ABOUT: Text = Text(
    "Private, without Tailscale: the link reaches this machine on this local network only, encrypted. You both need this version of Boite and stay on that network to talk.",
    "Privé, sans Tailscale\u{a0}: le lien joint cette machine sur ce réseau local uniquement, chiffré. Il vous faut tous deux cette version de Boite, et rester sur ce réseau pour échanger.",
);
const ELSEWHERE: Text = Text("Elsewhere", "Ailleurs");
const ELSEWHERE_ABOUT: Text =
    Text("On another tailnet, or without Tailscale.", "Sur un autre tailnet, ou sans Tailscale.");
const NO_TAILNET: Text = Text("This machine is not on Tailscale.", "Cette machine n'est pas sur Tailscale.");
const WHO: Text = Text("Who has Tailscale?", "Qui a Tailscale\u{a0}?");
const NEITHER: Text = Text(
    "Neither of you has Tailscale: invite them on the same Wi-Fi or wired network, or install Tailscale on one machine first.",
    "Aucun de vous deux n'a Tailscale\u{a0}: invitez la personne sur le même Wi-Fi ou réseau filaire, ou installez d'abord Tailscale sur une machine.",
);
const DOWNLOAD: Text = Text("Download Tailscale", "Télécharger Tailscale");
const THEY_INVITE: Text = Text(
    "They invite you: ask them to choose Invite, then Elsewhere, then Only me, and paste the link they send under Join a contact.",
    "C'est la personne qui vous invite\u{a0}: demandez-lui de choisir Inviter, puis Ailleurs, puis Moi seulement, et collez le lien qu'elle envoie sous Rejoindre un contact.",
);
const SELF_HOSTED: Text = Text(
    "Your tailnet is not on tailscale.com, so it can neither share this machine nor open Funnel. For someone on another network, they invite you.",
    "Votre tailnet n'est pas sur tailscale.com\u{a0}: il ne peut ni partager cette machine ni ouvrir Funnel. Pour quelqu'un sur un autre réseau, c'est elle qui vous invite.",
);
const OLD: Text = Text(
    "This Boite is too old to invite someone on another network: update it first.",
    "Cette Boite est trop ancienne pour inviter quelqu'un sur un autre réseau\u{a0}: mettez-la à jour d'abord.",
);
const OPEN: Text = Text("Open invitations: {}", "Invitations valides\u{a0}: {}");
const CANCEL_THEM: Text = Text("Cancel them", "Les annuler");
const CANCEL_TIP: Text = Text(
    "Every link not used yet stops working, a leaked one included. Contacts already joined stay. A Tailscale share a link carried stays too: remove it in the Tailscale admin console.",
    "Tous les liens inutilisés cessent de fonctionner, y compris ceux qui ont fuité. Les contacts déjà ajoutés restent. Un partage Tailscale associé à un lien reste lui aussi actif\u{a0}: supprimez-le dans la console d'administration de Tailscale.",
);
const TAILSCALE: &str = "https://tailscale.com/download";

/// How far the person is in what an invitation asks them.
#[derive(Clone, Default)]
pub struct Guide {
    step: Step,
    who: Option<Who>,
    /// Their yes to a share of this machine, or to its address on the internet.
    agrees: bool,
    /// The invitation that is being made.
    making: Option<(InviteParams, Mark)>,
    made: Option<Mark>,
    /// The one that was refused, until another is asked for.
    refused: Option<Mark>,
    pub join: Option<Try>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Step {
    #[default]
    Shut,
    Where,
    Who,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Who {
    Both,
    Me,
    Them,
}

pub fn show(form: &mut Form, state: &State, hand: &mut Hand) {
    let words = form.view.set.words;
    let lock = policy::lock(&form.view, &[Rule::NetworkContacts]);
    let guide = &mut hand.guide;
    heard(form, guide);
    form.lock(lock.clone());
    form.explain([("", words.say(INVITE_TIP))]);
    form.part("invite", lock.is_none(), |form| {
        let look = if guide.step == Step::Shut { Look::Primary } else { Look::Outline };
        if form.button(words.say(INVITE), words.say(BEGIN_TIP), words.say(BEGIN), look) {
            *guide = Guide {
                step: if guide.step == Step::Shut { Step::Where } else { Step::Shut },
                who: None,
                agrees: false,
                ..guide.clone()
            };
        }
    });
    if state.invitations > 0 {
        form.about(words.say(CANCEL_TIP));
        if form.sure(&words.fill(OPEN, state.invitations), words.say(CANCEL_THEM)) {
            guide.made = None;
            form.orders.push(Order::tell::<CancelInvites>(Empty {}));
        }
    }
    form.part("guide", lock.is_none() && guide.making.is_none(), |form| match guide.step {
        Step::Shut => {}
        Step::Where => place(form, state, guide),
        Step::Who => who(form, state, guide),
    });
    if let Some(reason) = guide.refused.and_then(|mark| form.view.store.facts.to::<Invite>(mark)?.err()) {
        refused(form, reason);
    }
    let made = guide.made.and_then(|mark| form.view.store.facts.to::<Invite>(mark)?.ok());
    if let Some(made) = made {
        form.part("made", true, |form| made::link(form, state, made));
    }
    form.lock(lock.clone());
    form.part("join", lock.is_none(), |form| join::show(form, state, hand));
}

/// Why no link was made, in the words of the person when all it needs is Tailscale.
fn refused(form: &mut Form, reason: &str) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let reason = reason.trim_start_matches("contacts.invite: ");
    let (said, needs) = if reason.starts_with("this machine is not on a tailnet") {
        (
            words.say(Text(
                "This machine is not on a Tailscale network. Connect it to Tailscale, then invite again.",
                "Cette machine n'est pas sur un réseau Tailscale. Connectez-la à Tailscale, puis invitez à nouveau.",
            )),
            true,
        )
    } else if reason.starts_with("the tailscale command was not found") {
        (words.say(Text("Tailscale is not installed on this machine. Install it and connect, then invite again.", "Tailscale n'est pas installé sur cette machine. Installez-le et connectez-vous, puis invitez à nouveau.")), true)
    } else if reason.starts_with("Tailscale gave this machine no name") {
        (words.say(Text("Tailscale gave this machine no name. Turn MagicDNS on for your tailnet, then invite again.", "Tailscale n'a donné aucun nom à cette machine. Activez MagicDNS pour votre tailnet, puis invitez à nouveau.")), false)
    } else {
        (reason, false)
    };
    form.remark(said, theme.danger);
    if needs && form.button(words.say(DOWNLOAD), "", words.say(crate::texts::OPEN), Look::Bare) {
        form.ui.ctx().open_url(egui::OpenUrl::new_tab(TAILSCALE));
    }
}

/// What became of the invitation that was asked for: its link is copied as soon as it is there.
fn heard(form: &Form, guide: &mut Guide) {
    let Some((_, mark)) = guide.making else { return };
    match form.view.store.facts.to::<Invite>(mark) {
        Some(Ok(made)) => {
            form.ui.ctx().copy_text(made.link.clone());
            (guide.making, guide.made, guide.step, guide.agrees) = (None, Some(mark), Step::Shut, false);
        }
        Some(Err(_)) => (guide.making, guide.refused) = (None, Some(mark)),
        None => {}
    }
}

fn makes(form: &mut Form, guide: &mut Guide, params: InviteParams) {
    let mark = Mark::next();
    (guide.making, guide.refused) = (Some((params, mark)), None);
    form.orders.push(Order::learn_to::<Invite>(mark, params));
}

/// A choice as wide as the card: its name, and what it means under it.
fn option(form: &mut Form, sign: char, (name, about): (&str, &str), (may, on): (bool, bool)) -> bool {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let ink = if may { theme.foreground } else { theme.faint };
    let wide = form.wide() - 36.0;
    let title = set.text(name, Theme::text(Face::Medium, TEXT_HEAD, ink), wide);
    let under = set.text(about, Theme::text(Face::Text, TEXT_META, theme.subtle), wide);
    let tall = title.size().y + under.size().y + 2.0;
    let rect = form.room(tall + 24.0);
    let mut pressed = false;
    form.part(("option", name), may, |form| {
        let id = form.ui.scope_id().with("press");
        let button = press(form.ui, id, rect.expand2(vec2(12.0, -3.0)), name, Look::Bare, theme);
        form.ui.ctx().accesskit_node_builder(button.id, |node| {
            node.set_description(about);
            if on {
                node.set_toggled(egui::accesskit::Toggled::True);
            }
        });
        pressed = button.clicked();
    });
    let sign =
        set.icon(if on { icon::CIRCLE_CHECK } else { sign }, 18.0, if on { theme.accent_text } else { theme.muted });
    let top = rect.center().y - tall / 2.0;
    form.ui.painter().galley(pos2(rect.left(), rect.center().y - sign.size().y / 2.0), sign, theme.muted);
    let below = top + title.size().y + 2.0;
    form.ui.painter().galley(pos2(rect.left() + 36.0, top), title, ink);
    form.ui.painter().galley(pos2(rect.left() + 36.0, below), under, theme.subtle);
    pressed
}

/// Where the other person is.
fn place(form: &mut Form, state: &State, guide: &mut Guide) {
    let words = form.view.set.words;
    let on_tailnet = state.tailscale.fqdn.is_some();
    form.note(words.say(WHERE), form.view.set.theme.foreground);
    let about = words.say(if on_tailnet { TAILNET_ABOUT } else { NO_TAILNET });
    let about = if on_tailnet { format!("{}. {about}", words.say(RECOMMENDED)) } else { about.into() };
    if option(form, icon::LINK, (words.say(TAILNET), &about), (on_tailnet, false)) {
        makes(form, guide, InviteParams { share: Some(false), ..InviteParams::default() });
    }
    let about = words.say(match state.lan.blocked {
        None => LAN_ABOUT,
        Some(LanBlock::Policy) => Text("Your administrator keeps this machine off the local network.", "Votre administrateur tient cette machine hors du réseau local."),
        Some(LanBlock::Bound) => Text("This Boite answers only on the address it was started on.", "Cette Boite ne répond que sur l'adresse avec laquelle elle a été lancée."),
        Some(LanBlock::Firewall) => Text("Windows keeps the local network closed to Boite: allow Boite on private networks, or mark this network as private in Windows settings.", "Windows ferme le réseau local à Boite\u{a0}: autorisez Boite sur les réseaux privés, ou marquez ce réseau comme privé dans les paramètres de Windows."),
        Some(LanBlock::None) => Text("This machine is on no home or office network (Wi-Fi or Ethernet) now.", "Cette machine n'est sur aucun réseau de maison ou de bureau (Wi-Fi ou Ethernet) pour le moment."),
    });
    if option(form, icon::SERVER, (words.say(LAN), about), (state.lan.blocked.is_none(), false)) {
        makes(form, guide, InviteParams { share: Some(false), lan: true, ..InviteParams::default() });
    }
    if option(form, icon::GLOBE, (words.say(ELSEWHERE), words.say(ELSEWHERE_ABOUT)), (true, false)) {
        guide.step = Step::Who;
    }
    waits(form, guide);
}

/// An invitation takes seconds to be made: Tailscale answers when it can.
fn waits(form: &mut Form, guide: &Guide) {
    if guide.making.is_some() {
        let rect = form.more(CONTROL);
        spinner(form.ui, rect.center(), 6.0, form.view.set.theme.accent_text);
    }
}

/// For somebody elsewhere: the one who has Tailscale invites.
fn who(form: &mut Form, state: &State, guide: &mut Guide) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let on_tailnet = state.tailscale.fqdn.is_some();
    let rect = form.room(CONTROL + 12.0);
    let mut left = rect.left() - 10.0;
    if form.start(&mut left, rect.center().y, (Some(icon::ARROW_LEFT), words.say(RETURN)), Look::Bare).clicked() {
        (guide.step, guide.who, guide.agrees) = (Step::Where, None, false);
    }
    let asks = form.view.set.line(words.say(WHO), Theme::text(Face::Medium, TEXT_META, theme.foreground), 400.0);
    form.read(pos2(left + 8.0, rect.center().y - asks.size().y / 2.0), asks, theme.foreground);
    let all = [
        (
            Who::Both,
            Text("We both do", "Tous les deux"),
            Text("They have their own tailscale.com tailnet.", "La personne a son propre tailnet tailscale.com."),
        ),
        (Who::Me, Text("Only me", "Moi seulement"), Text("They have no Tailscale.", "La personne n'a pas Tailscale.")),
        (
            Who::Them,
            Text("Only them", "La personne seulement"),
            Text(
                "This machine has no Tailscale, or its tailnet is not on tailscale.com.",
                "Cette machine n'a pas Tailscale, ou son tailnet n'est pas sur tailscale.com.",
            ),
        ),
    ];
    for (one, name, about) in all {
        let may = one == Who::Them || on_tailnet;
        let about = words.say(if may { about } else { NO_TAILNET });
        if option(form, icon::PERSON, (words.say(name), about), (may, guide.who == Some(one))) {
            (guide.who, guide.agrees) = (Some(one), false);
        }
    }
    let is_ours = state.tailscale.fqdn.as_ref().is_some_and(|name| !name.ends_with(".ts.net"));
    match guide.who {
        None => {
            form.note(words.say(NEITHER), theme.muted);
            if !on_tailnet && form.button(words.say(DOWNLOAD), "", words.say(crate::texts::OPEN), Look::Bare) {
                form.ui.ctx().open_url(egui::OpenUrl::new_tab(TAILSCALE));
            }
        }
        Some(Who::Them) => form.note(words.say(THEY_INVITE), theme.foreground),
        Some(_) if is_ours => form.note(words.say(SELF_HOSTED), theme.foreground),
        Some(Who::Me) if !state.internet => form.note(words.say(OLD), theme.foreground),
        Some(one) => consent(form, guide, one == Who::Both),
    }
    waits(form, guide);
}

fn consent(form: &mut Form, guide: &mut Guide, shares: bool) {
    let words = form.view.set.words;
    let (asks, does, tip) = match shares {
        true => (
            Text(
                "Share this machine with their tailnet through Tailscale. Which of its ports they can reach depends on your tailnet policy; you can remove the share in the Tailscale admin console at any time.",
                "Partager cette machine avec son tailnet via Tailscale. Les ports qu'elle peut atteindre dépendent de la politique de votre tailnet\u{a0}; vous pouvez retirer le partage à tout moment dans la console d'administration de Tailscale.",
            ),
            Text("Share and copy the link", "Partager et copier le lien"),
            Text(
                "On their own tailscale.com tailnet: the link also shares this machine with them.",
                "Sur son propre tailnet tailscale.com\u{a0}: le lien lui partage aussi cette machine.",
            ),
        ),
        false => (
            Text(
                "Publish Boite's contact routes on the internet with Tailscale Funnel. Nothing else of this machine is published, and Boite turns Funnel off once no contact or invitation needs it.",
                "Publier les routes de contact de Boite sur internet avec Tailscale Funnel. Rien d'autre de cette machine n'est publié, et Boite coupe Funnel dès qu'aucun contact ni aucune invitation n'en a besoin.",
            ),
            Text("Publish and copy the link", "Publier et copier le lien"),
            Text(
                "Headscale, another network or no Tailscale: the link reaches this machine over the internet through Tailscale Funnel, on Boite's contact routes only.",
                "Headscale, un autre réseau ou pas de Tailscale\u{a0}: le lien joint cette machine par internet via Tailscale Funnel, sur les seules routes de contact de Boite.",
            ),
        ),
    };
    guide.agrees ^= form.switch(words.say(asks), "", guide.agrees);
    let rect = form.more(CONTROL + 12.0);
    let mut left = rect.left();
    form.part("agreed", guide.agrees, |form| {
        let makes_it = form.start(&mut left, rect.top() + 18.0, (None, words.say(does)), Look::Primary);
        if makes_it.on_hover_text(words.say(tip)).clicked() {
            let share = shares.then_some(true);
            makes(form, guide, InviteParams { share, internet: !shares, lan: false });
        }
    });
}
