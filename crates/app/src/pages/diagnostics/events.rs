//! What a problem of the log is, in one sentence, by the event that the machine wrote down.

use crate::{app::View, texts::Text};
use api::logs::{Origin, Trouble};

/// An event that this build has no sentence for says where it comes from, and its own line is under it.
pub fn said(view: &View, one: &Trouble) -> String {
    let find = |all: &[(&str, Text)]| all.iter().find(|(event, _)| *event == one.event).map(|(_, text)| *text);
    let words = view.set.words;
    if let Some((provider, text)) = one.provider_id.as_deref().zip(find(OF_PROVIDER)) {
        return words.fill(text, view.store.agent(provider));
    }
    let unknown = match one.origin {
        Origin::Core => CORE,
        Origin::Shell => SHELL,
        Origin::Ui => WINDOW,
    };
    words.say(find(EVENTS).unwrap_or(unknown)).into()
}

const CORE: Text =
    Text("Something went wrong in Boite on this machine.", "Un problème est survenu dans Boite sur cette machine.");
const SHELL: Text =
    Text("Something went wrong in the desktop app.", "Un problème est survenu dans l'application de bureau.");
const WINDOW: Text = Text("Something went wrong in the interface.", "Un problème est survenu dans l'interface.");

#[rustfmt::skip]
const EVENTS: &[(&str, Text)] = &[
    ("account.status", Text("An account is no longer signed in, or its sign-in stopped working.", "Un compte n'est plus connecté, ou sa connexion ne fonctionne plus.")),
    ("account.auth-rejected", Text("A provider refused an account's sign-in.", "Un fournisseur a refusé la connexion d'un compte.")),
    ("account.login.failed", Text("A sign-in did not finish.", "Une connexion n'a pas abouti.")),
    ("account.fallback", Text("A turn moved to another account of the same provider.", "Un tour est passé sur un autre compte du même fournisseur.")),
    ("connection.closed", Text("A connection to this machine closed unexpectedly.", "Une connexion à cette machine s'est fermée de façon inattendue.")),
    ("connection.hello-refused", Text("A device or app was refused when it connected.", "Un appareil ou une app a été refusé à la connexion.")),
    ("brain.sync-failed", Text("The brain folder could not be synced.", "Le dossier du cerveau n'a pas pu être synchronisé.")),
    ("browser.start-failed", Text("The agent browser did not start.", "Le navigateur des agents n'a pas démarré.")),
    ("browser.tab-crashed", Text("A tab of the agent browser crashed.", "Un onglet du navigateur des agents a planté.")),
    ("browser.command-stalled", Text("The agent browser stopped answering a command.", "Le navigateur des agents ne répond plus à une commande.")),
    ("core.stall", Text("This machine's Boite was busy and answered late.", "Boite était occupé sur cette machine et a répondu en retard.")),
    ("delegation.spawn-failed", Text("A subagent could not be started.", "Un sous-agent n'a pas pu être lancé.")),
    ("driver.process.spawn-failed", Text("An agent program could not be started.", "Le programme d'un agent n'a pas pu être lancé.")),
    ("git.failed", Text("A Git command failed.", "Une commande Git a échoué.")),
    ("git.timeout", Text("A Git command took too long and was stopped.", "Une commande Git a pris trop de temps et a été arrêtée.")),
    ("memory.killed", Text("A process was stopped for using too much memory.", "Un processus a été arrêté parce qu'il utilisait trop de mémoire.")),
    ("memory.throttled", Text("Work was slowed down to keep memory in check.", "Le travail a été ralenti pour contenir la mémoire.")),
    ("provider.rejected", Text("A provider file could not be loaded.", "Un fichier de fournisseur n'a pas pu être chargé.")),
    ("provider.version-failed", Text("The version of an agent program could not be read.", "La version du programme d'un agent n'a pas pu être lue.")),
    ("push.failed", Text("A notification could not be sent to a device.", "Une notification n'a pas pu être envoyée à un appareil.")),
    ("quota.read-failed", Text("An account's usage limits could not be read.", "Les limites d'utilisation d'un compte n'ont pas pu être lues.")),
    ("rpc.failed", Text("A request to this machine failed.", "Une requête vers cette machine a échoué.")),
    ("rpc.slow", Text("A request to this machine took a long time.", "Une requête vers cette machine a pris beaucoup de temps.")),
    ("skills.write-failed", Text("A skill could not be written to an agent's folder.", "Une compétence n'a pas pu être écrite dans le dossier d'un agent.")),
    ("startup.listen-failed", Text("Boite could not open its port at startup.", "Boite n'a pas pu ouvrir son port au démarrage.")),
    ("turn.failed.stderr", Text("An agent stopped with an error.", "Un agent s'est arrêté sur une erreur.")),
    ("turn.settlement.abandoned", Text("A finished turn could not be recorded completely.", "Un tour terminé n'a pas pu être enregistré en entier.")),
    ("ui.error", Text("The interface hit an error.", "L'interface a rencontré une erreur.")),
    ("ui.frozen", Text("The interface stopped responding for a moment.", "L'interface a cessé de répondre un moment.")),
    ("ui.reconnected", Text("The interface lost its connection to this machine for a while.", "L'interface a perdu un moment sa connexion à cette machine.")),
    ("ui.unhandled-rejection", Text("A background task of the interface failed.", "Une tâche de fond de l'interface a échoué.")),
];

/// The same where the line names a provider.
#[rustfmt::skip]
const OF_PROVIDER: &[(&str, Text)] = &[
    ("account.status", Text("A {} account is no longer signed in, or its sign-in stopped working.", "Un compte {} n'est plus connecté, ou sa connexion ne fonctionne plus.")),
    ("account.auth-rejected", Text("{} refused an account's sign-in.", "{} a refusé la connexion d'un compte.")),
    ("account.login.failed", Text("A {} sign-in did not finish.", "Une connexion à {} n'a pas abouti.")),
    ("quota.read-failed", Text("The usage limits of a {} account could not be read.", "Les limites d'utilisation d'un compte {} n'ont pas pu être lues.")),
];
