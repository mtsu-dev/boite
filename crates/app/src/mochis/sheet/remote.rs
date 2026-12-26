//! The outside agents that may talk to a mochi: where each reaches it, the key it says, which is shown once, and where
//! Boite calls it back.

use super::Here;
use crate::{
    app::Order,
    facts::{Fact, Facts, Mark},
    form::{Field, Form},
    sheet::Look,
    store::News,
    texts::{self, COPY, REMOVE, SAVE, Text},
    words::Words,
};
use api::remote::{Access, AccessParams, Draft, Outcome, Remove, Rotate, Save, SaveParams, Try, Went};

const MOST: usize = 8;
const TITLE: Text = Text("Remote access", "Accès à distance");
const HINT: Text = Text(
    "An outside agent, such as a hosted bot, talks to this mochi over MCP with its own token. Boite can call the agent back by webhook when a reply is ready.",
    "Un agent extérieur, comme un bot hébergé, parle à ce mochi par MCP avec son propre jeton. Boite peut rappeler cet agent par webhook quand une réponse est prête.",
);
const ADD: Text = Text("Add remote access", "Ajouter un accès à distance");
const ADD_HINT: Text =
    Text("What the mochi calls this outside agent.", "Le nom que le mochi donne à cet agent extérieur.");
const ON: Text = Text("Enable or disable {}", "Activer ou désactiver {}");
const PATH: Text = Text("MCP path on this mochi's machine", "Chemin MCP sur la machine de ce mochi");
const TOKEN: Text = Text("Token", "Jeton");
const TOKEN_HINT: Text = Text(
    "Copy this token now: Boite shows it once. In the outside agent's MCP connector, add the header Authorization: Bearer followed by the token.",
    "Copiez ce jeton maintenant\u{a0}: Boite ne l'affiche qu'une fois. Dans le connecteur MCP de l'agent extérieur, ajoutez l'en-tête Authorization: Bearer suivi du jeton.",
);
const HIDE: Text = Text("Hide token", "Masquer le jeton");
const URL: Text = Text("Notify URL", "URL de notification");
const URL_HINT: Text = Text(
    "The outside agent's webhook address, in HTTPS. Leave it empty for no notice.",
    "L'adresse webhook de l'agent extérieur, en HTTPS. Laissez vide pour ne rien envoyer.",
);
const HEADER: Text = Text("Notify header", "En-tête de notification");
const HEADER_HINT: Text = Text(
    "One header line as the outside service shows it, such as Authorization: Bearer abc.",
    "Une ligne d'en-tête telle que le service extérieur l'affiche, par exemple Authorization: Bearer abc.",
);
const KNOWN: Text = Text("Set", "Défini");
const CLEAR: Text = Text("Clear", "Effacer");
const ON_REPLY: Text = Text("Notify when a reply is ready", "Prévenir quand une réponse est prête");
const TEST: Text = Text("Test notice", "Tester la notification");
const ROTATE: Text = Text("Rotate token", "Renouveler le jeton");
const NO_CALL: Text = Text("No call yet", "Aucun appel pour l'instant");

pub fn show(form: &mut Form, here: &Here) {
    let (words, facts) = (form.view.set.words, &form.view.store.facts);
    let theme = form.view.set.theme;
    // An experiment, that is off at first.
    if form.view.store.settings.get("remoteAccess") != Some(&true.into()) {
        return;
    }
    let own = |access: &&Access| access.agent_id == here.profile.id;
    let all: Vec<_> = here.known.remote_accesses.iter().filter(own).collect();
    form.card(words.say(TITLE), |form| {
        form.note(words.say(HINT), theme.muted);
        for access in &all {
            form.part(access.id, true, |form| one(form, access));
        }
        if let Some(Err(problem)) = facts.of::<Rotate>() {
            form.note(problem, theme.danger);
        }
        if all.len() >= MOST {
            return;
        }
        let look = Field { hint: words.say(ADD_HINT), wide: 380.0, ..Field::default() };
        if let Some(name) = form.sends(words.say(ADD), "", "", look, words.say(texts::ADD)) {
            let agent_id = here.profile.id;
            let value = Draft { agent_id, name, enabled: true, notify_url: None, notify_header: None, on_reply: true };
            let (mark, params) =
                (form.entrust(words.say(ADD)), SaveParams { id: None, expected_revision: None, value });
            // The answer has its key, which shows until it is hidden.
            form.orders.push(Order::hands::<Save>(mark, params, |made| News::Learned(Fact::of::<Save>(Ok(made)))));
        }
    });
}

/// The key of one that was just made, or made again. It is nowhere else.
fn token<'a>(facts: &'a Facts, access: &Access) -> Option<&'a str> {
    let made =
        facts.known::<Save>().filter(|saved| saved.access.id == access.id).and_then(|saved| saved.token.as_deref());
    let again = facts.known::<Rotate>().filter(|rotated| rotated.access.id == access.id).map(|rotated| &*rotated.token);
    again.or(made)
}

fn one(form: &mut Form, access: &Access) {
    let words = form.view.set.words;
    let same = Draft {
        agent_id: access.agent_id,
        name: access.name.clone(),
        enabled: access.enabled,
        notify_url: access.notify.url.clone(),
        notify_header: None,
        on_reply: access.notify.on_reply,
    };
    let save = |mark: Mark, value: Draft| {
        let params = SaveParams { id: Some(access.id), expected_revision: Some(access.revision), value };
        Order::hands::<Save>(mark, params, |_| News::Done)
    };
    let rect = form.told(&access.name, "", &went(words, access), 48.0);
    let flips =
        crate::form::switch(form.ui, form.view.set, rect.center(), &words.fill(ON, &access.name), access.enabled);
    form.orders.extend(flips.then(|| save(Mark::next(), Draft { enabled: !access.enabled, ..same.clone() })));
    if form.button(&access.endpoint_path, words.say(PATH), words.say(COPY), Look::Bare) {
        form.orders.push(Order::Copy(access.endpoint_path.clone()));
    }
    if let Some(token) = token(&form.view.store.facts, access) {
        once(form, token);
    }
    let url = access.notify.url.as_deref().unwrap_or_default();
    let look = Field { wide: 380.0, hint: "https://", ..Field::default() };
    if let Some(url) = form.sends(words.say(URL), words.say(URL_HINT), url, look, words.say(SAVE)) {
        let (mark, notify_url) = (form.entrust(words.say(URL)), Some(url).filter(|url| !url.is_empty()));
        form.orders.push(save(mark, Draft { notify_url, ..same.clone() }));
    }
    if access.notify.url.is_some() {
        notice(form, access, &same, save);
    }
    let params = AccessParams { access_id: access.id };
    if form.sure("", words.say(ROTATE)) {
        form.orders.push(Order::learn::<Rotate>(params));
    }
    if form.sure("", words.say(REMOVE)) {
        form.orders.push(Order::tell::<Remove>(params));
    }
}

/// Its key, until the person hides it.
fn once(form: &mut Form, token: &str) {
    let words = form.view.set.words;
    form.note(words.say(TOKEN_HINT), form.view.set.theme.foreground);
    if form.button(token, words.say(TOKEN), words.say(COPY), Look::Primary) {
        form.orders.push(Order::Copy(token.to_string()));
    }
    if form.button("", "", words.say(HIDE), Look::Bare) {
        form.orders.push(Order::Unlearn(|facts| {
            facts.forget::<Save>();
            facts.forget::<Rotate>();
        }));
    }
}

/// How Boite calls the outside agent back.
fn notice(form: &mut Form, access: &Access, same: &Draft, save: impl Fn(Mark, Draft) -> Order) {
    let words = form.view.set.words;
    let hint = if access.notify.has_header { words.say(KNOWN) } else { "" };
    let look = Field { wide: 380.0, hint, secret: true, ..Field::default() };
    if let Some(header) = form.sends(words.say(HEADER), words.say(HEADER_HINT), "", look, words.say(SAVE)) {
        let mark = form.entrust(words.say(HEADER));
        form.orders.push(save(mark, Draft { notify_header: Some(Some(header)), ..same.clone() }));
    }
    if access.notify.has_header && form.sure("", words.say(CLEAR)) {
        form.orders.push(save(Mark::next(), Draft { notify_header: Some(None), ..same.clone() }));
    }
    if form.switch(words.say(ON_REPLY), "", access.notify.on_reply) {
        form.orders.push(save(Mark::next(), Draft { on_reply: !access.notify.on_reply, ..same.clone() }));
    }
    if form.button("", "", words.say(TEST), Look::Outline) {
        form.orders.push(Order::tell::<Try>(AccessParams { access_id: access.id }));
    }
}

/// How the last call and the last notice went.
fn went(words: &Words, access: &Access) -> String {
    let said = |name: Text, of: &Outcome, [ok, refused, failed]: [Text; 3]| {
        let state = words.say(match of.outcome {
            Went::Ok => ok,
            Went::Refused => refused,
            Went::Failed => failed,
        });
        let status = of.status.map(|status| format!(" (HTTP {status})")).unwrap_or_default();
        format!("{} {state}{status} · {}", words.say(name), words.moment(of.at))
    };
    const CALL: [Text; 3] = [Text("answered", "répondu"), Text("refused", "refusé"), Text("failed", "échoué")];
    const NOTICE: [Text; 3] = [Text("delivered", "remise"), Text("refused", "refusée"), Text("failed", "échouée")];
    let call = access.last_call.as_ref().map(|call| said(Text("Last call:", "Dernier appel\u{a0}:"), call, CALL));
    let notice = access.last_notice.as_ref();
    let notice = notice.map(|one| said(Text("Last notice:", "Dernière notification\u{a0}:"), one, NOTICE));
    call.or_else(|| Some(words.say(NO_CALL).into())).into_iter().chain(notice).collect::<Vec<_>>().join(", ")
}
