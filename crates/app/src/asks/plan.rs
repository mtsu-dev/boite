//! What a mochi would set up to wake on mails, as the card it waits on says it.

use crate::{texts::Text, words::Words};
use api::mails::{Client, Filter, Plan};

const TITLE: Text = Text("Set up a Mail trigger", "Installer un déclencheur Mail");
const CREATES: Text = Text(
    "In your Google account: a Google Cloud project with the Gmail and Gmail MCP APIs on, and a Web OAuth client for an AI agent in Personal mode, made in Boite's browser under Google's terms",
    "Dans votre compte Google\u{a0}: un projet Google Cloud avec les API Gmail et Gmail MCP activées, et un client OAuth de type «\u{a0}Application Web\u{a0}» pour un agent IA en mode Personnel. Le tout est créé dans le navigateur de Boite, selon les conditions de Google",
);
const EXISTING: Text = Text(
    "The Google OAuth client the Gmail connector already holds: nothing new in your Google account",
    "Le client OAuth Google que le connecteur Gmail utilise déjà\u{a0}: rien de nouveau dans votre compte Google",
);
const SCOPE: Text = Text(
    "Gmail in MCP Servers, off for your conversations; read-only (gmail.readonly): no sending, no deleting, no labels",
    "Gmail dans Serveurs MCP, désactivé pour vos conversations. Accès en lecture seule (gmail.readonly)\u{a0}: pas d'envoi, de suppression ni de modification des libellés",
);
const SCOPE_OF: Text = Text(
    "Your Gmail connector \"{}\", read-only (gmail.readonly): no sending, no deleting, no labels",
    "Votre connecteur Gmail «\u{a0}{}\u{a0}», en lecture seule (gmail.readonly)\u{a0}: pas d'envoi, de suppression ni de modification des libellés",
);
const CONNECTED: Text = Text(
    "Mailbox: the Google account it is signed in to, already connected",
    "Boîte\u{a0}: le compte Google déjà relié au connecteur Gmail",
);
const PICKED: Text = Text(
    "Mailbox: the Google account you pick on Google's page, from the card that follows",
    "Boîte\u{a0}: le compte Google que vous choisirez sur la page de Google, depuis la carte suivante",
);
const TRIGGER: Text = Text(
    "Mail trigger \"{}\": {filter}, at most one wake every {cooldown}",
    "Déclencheur Mail «\u{a0}{}\u{a0}»\u{a0}: {filter}, au plus un réveil toutes les {cooldown}",
);
const ALL: Text = Text(
    "every mail but spam, trash, drafts and what the mailbox sends",
    "tous les mails sauf spam, corbeille, brouillons et ce que la boîte envoie",
);
const NO_BULK: Text = Text(
    "every mail but Gmail's Promotions, spam, trash, drafts and what the mailbox sends",
    "tous les mails sauf ceux de l'onglet Promotions de Gmail, les spams, les mails à la corbeille, les brouillons et les mails envoyés depuis cette boîte",
);
const PROMPT: Text =
    Text("Its prompt ({} characters): \"{text}\"", "Sa consigne ({} caractères)\u{a0}: «\u{a0}{text}\u{a0}»");
const SORTED: Text = Text(
    "Sorting by {}: each mail is read alone first; in doubt or on failure, it wakes the mochi. Mails set aside are listed and told at its next wake; sorts count in its budget",
    "Tri par {}\u{a0}: chaque mail est lu seul d'abord\u{a0}; dans le doute ou en cas d'échec, il réveille le mochi. Les mails écartés sont listés et lui sont dits au réveil suivant\u{a0}; le tri compte dans son budget",
);
const UNSORTED: Text = Text("No sorting: each mail wakes the mochi", "Sans tri\u{a0}: chaque mail réveille le mochi");
const NOT_DONE: Text = Text(
    "Nothing else in your Google account; no mail sent, deleted or changed",
    "Rien d'autre dans votre compte Google\u{a0}; aucun mail envoyé, supprimé ni modifié",
);

/// Its title, what goes, and what it leaves undone.
pub fn told(words: &Words, plan: &Plan) -> (String, Vec<String>, String) {
    let trigger = &plan.trigger;
    let of = plan.connector.as_ref();
    let filter = match trigger.filter {
        Filter::All => ALL,
        Filter::NoBulk => NO_BULK,
    };
    let wakes = words.fill(TRIGGER, excerpt(&trigger.name, 60));
    let wakes = wakes.replace("{filter}", words.say(filter)).replace("{cooldown}", &pace(trigger.cooldown_seconds));
    let letters = trigger.prompt.encode_utf16().count();
    let lines = vec![
        words.say(if plan.client == Client::Create { CREATES } else { EXISTING }).into(),
        of.map_or(words.say(SCOPE).into(), |of| words.fill(SCOPE_OF, excerpt(&of.name, 60))),
        words.say(if of.is_some_and(|of| of.connected) { CONNECTED } else { PICKED }).into(),
        wakes,
        words.fill(PROMPT, letters).replace("{text}", &excerpt(&trigger.prompt, 140)),
        trigger.triage.as_ref().map_or(words.say(UNSORTED).into(), |sorter| {
            words.fill(SORTED, excerpt(plan.triage_name.as_ref().unwrap_or(&sorter.model), 30))
        }),
    ];
    (words.say(TITLE).into(), lines, words.say(NOT_DONE).into())
}

fn pace(seconds: u32) -> String {
    match seconds {
        _ if seconds.is_multiple_of(3600) => format!("{} h", seconds / 3600),
        _ if seconds.is_multiple_of(60) => format!("{} min", seconds / 60),
        _ => format!("{seconds} s"),
    }
}

/// So many letters on one line, cut at a word when it must be cut.
fn excerpt(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let cut: String = line.chars().take(most - 3).collect();
    let end = cut.rfind(' ').filter(|space| *space > cut.len() / 2).unwrap_or(cut.len());
    format!("{}...", &cut[..end])
}
