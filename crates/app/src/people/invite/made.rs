//! The link that was made: until when it is good, what it opened, and whether the other one can reach this machine.

use crate::{
    app::Order,
    form::Form,
    sheet::Look,
    texts::{COPY, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::contacts::{Funnel, FunnelStatus, Invitation, Share, State, Via};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use egui::pos2;
use serde_json::Value;

pub const JOIN_LABEL: Text = Text("Invitation link", "Lien d'invitation");
const EXPIRES: Text = Text("Works once, until {}", "Valable une fois, jusqu'à {}");
const SHARE_MADE: Text = Text("Tailscale share created", "Partage Tailscale créé");
const BY_HAND: Text = Text("Share this machine by hand", "Partagez cette machine à la main");
const WAIT: Text = Text("Wait before sending the link.", "Attendez avant d'envoyer le lien.");
/// What a link begins with, which is said in no language.
const PREFIX: &str = "boite://contact#";
const MACHINES: &str = "https://login.tailscale.com/admin/machines";

/// The link, until when it is good, and what it opened.
pub fn link(form: &mut Form, state: &State, made: &Invitation) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let rect = form.room(58.0);
    let mut right = rect.right();
    if form.end(&mut right, rect.center().y, (Some(icon::COPY), words.say(COPY)), Look::Outline).clicked() {
        form.orders.push(Order::Copy(made.link.clone()));
    }
    let name = set.line(words.say(JOIN_LABEL), Theme::text(Face::Medium, TEXT_META, theme.foreground), 200.0);
    let text = set.line(&*made.link, Theme::text(Face::Mono, TEXT_META, theme.muted), right - rect.left() - 8.0);
    let top = rect.center().y - (name.size().y + text.size().y) / 2.0;
    let under = top + name.size().y;
    form.read(pos2(rect.left(), top), name, theme.foreground);
    form.read(pos2(rect.left(), under), text, theme.muted);
    form.remark(&words.fill(EXPIRES, words.moment(made.expires_at)), theme.muted);
    match (&made.share, made.via) {
        (Share::Created { url }, _) => {
            form.sign(icon::CIRCLE_CHECK);
            if form.button(words.say(SHARE_MADE), "", words.say(crate::texts::OPEN), Look::Bare) {
                form.ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
        (Share::Manual { reason }, _) => {
            form.sign(icon::ALERT);
            if form.button(words.say(BY_HAND), reason, words.say(super::super::tailscale::CONSOLE), Look::Bare) {
                form.ui.ctx().open_url(egui::OpenUrl::new_tab(MACHINES));
            }
        }
        (Share::None, Via::Internet) => form.remark(words.say(Text("Reachable over the internet through Tailscale Funnel while a contact or an invitation needs it", "Joignable par internet via Tailscale Funnel, tant qu'un contact ou une invitation en a besoin")), theme.muted),
        (Share::None, Via::Lan) => form.remark(words.say(Text("Reachable on this local network only, while this invitation or a contact from it needs it", "Joignable sur ce réseau local uniquement, tant que cette invitation ou un contact venu d'elle en a besoin")), theme.muted),
        (Share::None, Via::Tailnet) => form.remark(words.say(Text("No share: for someone already on your Tailscale", "Sans partage\u{a0}: pour quelqu'un déjà sur votre Tailscale")), theme.muted),
    }
    if let Some(funnel) = state.funnel.as_ref().filter(|_| made.via == Via::Internet) {
        reach(form, funnel, made);
    }
}

/// Whether a request from the internet gets here yet.
fn reach(form: &mut Form, funnel: &Funnel, made: &Invitation) {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    let address = read(&made.link).and_then(|link| Some(link.get("u")?.as_str()?.to_string()));
    let (waits, said) = match funnel.status {
        _ if address.is_some_and(|address| address != funnel.url) => (
            true,
            Text(
                "Funnel moved to another port since this link was made, so it no longer reaches this machine. Make a new invitation.",
                "Funnel a changé de port depuis la création de ce lien, qui ne permet donc plus d'atteindre cette machine. Créez une nouvelle invitation.",
            ),
        ),
        FunnelStatus::Ready => (
            false,
            Text(
                "The internet reaches this machine: the link is ready to send",
                "Cette machine est joignable par internet\u{a0}: le lien est prêt à être envoyé",
            ),
        ),
        FunnelStatus::Unknown => (
            false,
            Text(
                "Public DNS did not answer this machine, so Boite cannot tell yet whether the internet reaches it",
                "Le DNS public n'a pas répondu à cette machine. Boite ne peut donc pas encore déterminer si elle est joignable par internet",
            ),
        ),
        FunnelStatus::Checking if funnel.repaired => (
            false,
            Text(
                "Boite turned Funnel off and on again so that Tailscale publishes this machine's address, and is checking again",
                "Boite a désactivé puis réactivé Funnel pour que Tailscale publie l'adresse de cette machine, et vérifie à nouveau",
            ),
        ),
        FunnelStatus::Checking => (
            false,
            Text(
                "Checking that the internet reaches this machine",
                "Vérification de l'accès à cette machine par internet",
            ),
        ),
        FunnelStatus::Unreachable => (
            true,
            Text(
                "This machine's address is on the internet, but requests do not reach Boite. Check that Tailscale is running here.",
                "L'adresse de cette machine est publiée sur internet, mais les requêtes n'atteignent pas Boite. Vérifiez que Tailscale est en cours d'exécution ici.",
            ),
        ),
        FunnelStatus::Unpublished if funnel.repaired => (
            true,
            Text(
                "Tailscale still has not put this machine's address on the internet, even after Funnel was turned off and on again. Restart Tailscale on this machine, then make a new invitation.",
                "Tailscale n'a toujours pas publié l'adresse de cette machine sur internet, même après la désactivation puis la réactivation de Funnel. Redémarrez Tailscale sur cette machine, puis créez une nouvelle invitation.",
            ),
        ),
        FunnelStatus::Unpublished => (
            true,
            Text(
                "Tailscale has not put this machine's address on the internet yet, which usually takes a few minutes. Boite checks every 30 seconds and turns Funnel off and on again after 10 minutes.",
                "Tailscale n'a pas encore publié l'adresse de cette machine sur internet. Cela prend généralement quelques minutes. Boite vérifie toutes les 30 secondes et désactive puis réactive Funnel au bout de 10 minutes.",
            ),
        ),
    };
    match waits {
        true => form.remark(&format!("{} {}", words.say(WAIT), words.say(said)), theme.foreground),
        false => form.remark(words.say(said), theme.muted),
    }
}

/// What a link says, as it is written in it. The core checks each word of it.
pub fn read(link: &str) -> Option<Value> {
    let written = link.trim().strip_prefix(PREFIX).filter(|_| link.len() <= 8192)?;
    serde_json::from_slice(&BASE64.decode(written).ok()?).ok()
}
