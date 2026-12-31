//! The outside agents that may talk to a mochi: where each reaches it, the key it says, which is shown once, and where
//! Boite calls it back.

use super::Here;
use crate::{
    app::Order,
    facts::{Fact, Facts, Mark},
    form::{Field, Form},
    sheet::Look,
    store::News,
    texts::{self, CLEAR, COPY, NAME, REMOTE_ACCESS, REMOVE, SAVE, TOGGLE, Text},
    theme::icon,
    words::Words,
};
use api::{
    core::Overheard,
    remote::{Access, AccessParams, Draft, Outcome, Remove, Rotate, Save, SaveParams, Try, Went},
};

const MOST: usize = 8;
const HINT: Text = Text(
    "An outside agent, such as a hosted bot, talks to this mochi over MCP with its own token. Boite can call the agent back by webhook when a reply is ready.",
    "Un agent extérieur, comme un bot hébergé, parle à ce mochi par MCP avec son propre jeton. Boite peut rappeler cet agent par webhook quand une réponse est prête.",
);
const ADD: Text = Text("Add remote access", "Ajouter un accès à distance");
const ADD_HINT: Text =
    Text("What the mochi calls this outside agent.", "Le nom que le mochi donne à cet agent extérieur.");
const FULL: Text = Text("A mochi has {} remote accesses at most.", "Un mochi a {} accès à distance au plus.");
const ADDRESS: Text = Text("MCP server address", "Adresse du serveur MCP");
const PATH_HINT: Text = Text(
    "Boite has no public address yet: set Public HTTPS address in Settings, Phone app, or add this path to the HTTPS address of your reverse proxy.",
    "Boite n'a pas encore d'adresse publique\u{a0}: renseignez Adresse HTTPS publique dans Réglages, Application mobile, ou ajoutez ce chemin à l'adresse HTTPS de votre proxy inverse.",
);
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
const ON_REPLY: Text = Text("Notify when a reply is ready", "Prévenir quand une réponse est prête");
const TEST: Text = Text("Test notice", "Tester la notification");
const NEEDS_URL: Text = Text("Save a notify URL first.", "Enregistrez d'abord une URL de notification.");
const ROTATES: Text = Text(
    "The old token stops working at once. Paste the new one in the outside agent's connector.",
    "L'ancien jeton cesse aussitôt de fonctionner. Collez le nouveau dans le connecteur de l'agent extérieur.",
);
const REMOVES: Text = Text(
    "The outside agent can no longer reach this mochi. Its requests and replies are deleted.",
    "L'agent extérieur ne peut plus joindre ce mochi. Ses demandes et réponses sont effacées.",
);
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
    form.card(words.say(REMOTE_ACCESS), |form| {
        form.note(words.say(HINT), theme.muted);
        for access in &all {
            form.part(access.id, true, |form| one(form, access));
        }
        if let Some(Err(problem)) = facts.of::<Rotate>() {
            form.note(problem, theme.danger);
        }
        if all.len() >= MOST {
            return form.note(&words.fill(FULL, MOST), theme.muted);
        }
        let look = Field { hint: words.say(ADD_HINT), wide: 380.0, ..Field::default() };
        let link = form.view.store.link;
        form.part("add", link != Some(Overheard::Anywhere), |form| {
            let Some(name) = form.sends(words.say(ADD), "", "", look, words.say(texts::ADD)) else { return };
            let agent_id = here.profile.id;
            let value = Draft { agent_id, name, enabled: true, notify_url: None, notify_header: None, on_reply: true };
            let (mark, params) =
                (form.entrust(words.say(ADD)), SaveParams { id: None, expected_revision: None, value });
            // The answer has its key, which shows until it is hidden.
            form.orders.push(Order::hands::<Save>(mark, params, |made| News::Learned(Fact::of::<Save>(Ok(made)))));
        });
        form.overheard(link, false);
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
        crate::form::switch(form.ui, form.view.set, rect.center(), &words.fill(TOGGLE, &access.name), access.enabled);
    form.orders.extend(flips.then(|| save(Mark::next(), Draft { enabled: !access.enabled, ..same.clone() })));
    let public = form.view.store.settings.get("publicUrl").and_then(|url| url.as_str()).filter(|url| !url.is_empty());
    let address = public.map(|url| format!("{}{}", url.trim_end_matches('/'), access.endpoint_path));
    if address.is_none() {
        form.about(words.say(PATH_HINT));
    }
    let (name, address) =
        (if address.is_some() { ADDRESS } else { PATH }, address.unwrap_or(access.endpoint_path.clone()));
    if form.does(words.say(name), &address, words.say(COPY)) {
        form.orders.push(Order::Copy(address));
    }
    if let Some(token) = token(&form.view.store.facts, access) {
        once(form, token);
    }
    let look = Field { wide: 380.0, ..Field::default() };
    let name = form.sends(words.say(NAME), words.say(ADD_HINT), &access.name, look, words.say(SAVE));
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        let mark = form.entrust(words.say(NAME));
        form.orders.push(save(mark, Draft { name, ..same.clone() }));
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
    acts(form, access);
}

/// What can be done with it, under what is said of it.
fn acts(form: &mut Form, access: &Access) {
    let words = form.view.set.words;
    for (does, what) in [(ROTATE, ROTATES), (REMOVE, REMOVES)] {
        if form.is_asked(("", words.say(does))) {
            form.remark(words.say(what), form.view.set.theme.foreground);
        }
    }
    let params = AccessParams { access_id: access.id };
    let rect = form.more(44.0);
    let (mut left, middle) = (rect.left() - 10.0, rect.center().y);
    form.part("test", access.notify.url.is_some(), |form| {
        let tests = form.start(&mut left, middle, (Some(icon::PLAY), words.say(TEST)), Look::Bare);
        if tests.on_disabled_hover_text(words.say(NEEDS_URL)).clicked() {
            form.orders.push(Order::tell::<Try>(params));
        }
    });
    if form.start_secret(&mut left, middle, icon::AGAIN, ("", words.say(ROTATE))) {
        form.orders.push(Order::learn::<Rotate>(params));
    }
    if form.start_sure(&mut left, middle, icon::TRASH, ("", words.say(REMOVE))) {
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
    form.overheard(form.view.store.link, true);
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
    let (link, mut typed) = (form.view.store.link, false);
    form.part("header", link != Some(Overheard::Anywhere), |form| {
        if let Some(header) = form.sends(words.say(HEADER), words.say(HEADER_HINT), "", look, words.say(SAVE)) {
            let mark = form.entrust(words.say(HEADER));
            form.orders.push(save(mark, Draft { notify_header: Some(Some(header)), ..same.clone() }));
        }
        typed = form.held(words.say(HEADER)).is_some_and(|header| !header.is_empty());
    });
    form.overheard(link, typed);
    if access.notify.has_header && form.sure("", words.say(CLEAR)) {
        form.orders.push(save(Mark::next(), Draft { notify_header: Some(None), ..same.clone() }));
    }
    if form.switch(words.say(ON_REPLY), "", access.notify.on_reply) {
        form.orders.push(save(Mark::next(), Draft { on_reply: !access.notify.on_reply, ..same.clone() }));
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
        format!("{} {state}{status} · {}", words.say(name), words.due(of.at))
    };
    const CALL: [Text; 3] = [Text("answered", "répondu"), Text("refused", "refusé"), Text("failed", "échoué")];
    const NOTICE: [Text; 3] = [Text("delivered", "remise"), Text("refused", "refusée"), Text("failed", "échouée")];
    let call = access.last_call.as_ref().map(|call| said(Text("Last call:", "Dernier appel\u{a0}:"), call, CALL));
    let notice = access.last_notice.as_ref();
    let notice = notice.map(|one| said(Text("Last notice:", "Dernière notification\u{a0}:"), one, NOTICE));
    call.or_else(|| Some(words.say(NO_CALL).into())).into_iter().chain(notice).collect::<Vec<_>>().join(", ")
}
