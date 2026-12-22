//! The sign-in of a server that has one: its page opens in the browser, and Boite keeps what comes of it.

use crate::{
    app::Order,
    form::{Field, Form, button, button_wide},
    sheet::Look,
    texts::Text,
};
use api::mcp::{
    Client, Complete, CompleteParams, Disconnect, Server, ServerParams, SignIn, SignInState, Start, StartParams, Way,
};

const NOT_YET: Text = Text("Not connected", "Pas encore connecté");
const HINT: Text = Text(
    "You sign in on a separate page: the mochi never sees your password.",
    "Vous vous connectez dans une page à part\u{a0}: le mochi ne voit jamais votre mot de passe.",
);
const CONNECT: Text = Text("Connect", "Connecter");
const STARTING: Text = Text("Opening the sign-in", "Ouverture de la connexion");
const PENDING: Text =
    Text("Finish signing in on the page that opened.", "Terminez la connexion dans la page qui s'est ouverte.");
const OPEN: Text = Text("Open the sign-in page", "Ouvrir la page de connexion");
const PASTE: Text = Text(
    "On another device? Paste the localhost address the sign-in page ends on",
    "Sur un autre appareil\u{a0}? Collez l'adresse localhost où la page de connexion s'arrête",
);
const CONNECTED: Text = Text("Connected", "Connecté");
const DISCONNECT: Text = Text("Disconnect", "Déconnecter");
const RECONNECT: Text = Text("Reconnect", "Reconnecter");
const EXPIRED: Text = Text(
    "The sign-in expired or was withdrawn. Reconnect to use this server again.",
    "La connexion a expiré ou a été retirée. Reconnectez-la pour utiliser de nouveau ce serveur.",
);
const SCOPE: Text = Text(
    "The server asked for more access than this sign-in grants. Reconnect to allow it.",
    "Le serveur demande plus d'accès que cette connexion n'en donne. Reconnectez-la pour l'autoriser.",
);
const NEEDS_CLIENT: Text = Text(
    "{} does not let Boite register itself. Create an OAuth app in its settings with this redirect address, then enter the app's client ID.",
    "{} ne laisse pas Boite s'inscrire seul. Créez une application OAuth dans ses réglages avec cette adresse de retour, puis saisissez son identifiant client.",
);
const REDIRECT: Text = Text("Redirect address", "Adresse de retour");
const CLIENT_ID: Text = Text("Client ID", "Identifiant client");
const CLIENT_SECRET: Text = Text("Client secret", "Secret client");
const COPY: Text = Text("Copy", "Copier");
const CANCEL: Text = Text("Cancel", "Annuler");

/// Whether a server has one.
pub const fn has(server: &Server) -> bool {
    matches!(server.way, Way::Http { oauth: Some(_), .. })
}

/// Nothing until the core said where it stands. `client` is what the person registered there for Boite.
pub fn show(form: &mut Form, server: &Server, client: &mut (String, String)) {
    let (set, words) = (form.view.set, form.view.set.words);
    let known = form.view.store.signs.iter().find(|sign| sign.id == server.id);
    let Some(sign) = known.filter(|_| has(server)) else { return };
    match sign.state {
        SignInState::Connected => {
            if form.does(words.say(CONNECTED), "", words.say(DISCONNECT)) {
                form.orders.push(end(server));
            }
            if sign.insufficient_scope == Some(true)
                && form.button(words.say(SCOPE), "", words.say(RECONNECT), Look::Outline)
            {
                form.orders.push(begin(server, None));
            }
        }
        SignInState::Pending => pending(form, server, sign),
        SignInState::Disconnected if sign.needs_client == Some(true) => registered(form, server, sign, client),
        SignInState::Disconnected => {
            let rect = form.told(words.say(NOT_YET), "", words.say(HINT), button_wide(set, words.say(CONNECT)));
            if button(form.ui, set, rect, (&server.name, words.say(CONNECT)), Look::Primary) {
                form.orders.push(begin(server, None));
            }
        }
        SignInState::Reconnect => {
            if form.button(words.say(EXPIRED), "", words.say(RECONNECT), Look::Primary) {
                form.orders.push(begin(server, None));
            }
        }
    }
    sign.error.iter().for_each(|problem| form.note(problem, set.theme.danger));
}

/// The page is open: the way back to it, and where its last address goes when it is on another device.
fn pending(form: &mut Form, server: &Server, sign: &SignIn) {
    let words = form.view.set.words;
    match &sign.url {
        Some(url) => {
            if form.button(words.say(PENDING), "", words.say(OPEN), Look::Primary) {
                form.orders.push(Order::Visit(url.clone()));
            }
        }
        None => form.note(words.say(STARTING), form.view.set.theme.muted),
    }
    if sign.redirect_uri.is_some() {
        let look = Field { wide: 380.0, hint: "http://localhost", secret: true, ..Field::default() };
        if let Some(callback) = form.field(words.say(PASTE), "", "", look).filter(|text| !text.trim().is_empty()) {
            let params = CompleteParams { id: server.id.clone(), callback: callback.trim().into() };
            form.orders.push(Order::sign::<Complete>(params));
        }
    }
    if form.button("", "", words.say(CANCEL), Look::Outline) {
        form.orders.push(end(server));
    }
}

/// The person registers Boite there first.
fn registered(form: &mut Form, server: &Server, sign: &SignIn, (id, secret): &mut (String, String)) {
    let words = form.view.set.words;
    form.note(&words.fill(NEEDS_CLIENT, &server.name), form.view.set.theme.muted);
    if let Some(address) = &sign.redirect_uri
        && form.does(words.say(REDIRECT), address, words.say(COPY))
    {
        form.orders.push(Order::Copy(address.clone()));
    }
    let look = Field { wide: 380.0, ..Field::default() };
    super::entry::typed(form, words.say(CLIENT_ID), "", id, look);
    super::entry::typed(form, words.say(CLIENT_SECRET), "", secret, Field { secret: true, ..look });
    let is_ready = !id.trim().is_empty() && (sign.needs_secret != Some(true) || !secret.is_empty());
    if form.button("", "", words.say(CONNECT), Look::Primary) && is_ready {
        let secret = std::mem::take(secret);
        let client =
            Client { id: std::mem::take(id).trim().into(), secret: Some(secret).filter(|text| !text.is_empty()) };
        form.written.clear();
        form.orders.push(begin(server, Some(client)));
    }
}

fn begin(server: &Server, client: Option<Client>) -> Order {
    Order::sign::<Start>(StartParams { id: server.id.clone(), client })
}

fn end(server: &Server) -> Order {
    Order::sign::<Disconnect>(ServerParams { id: server.id.clone() })
}
