//! What the window can do, as the search names it: also by the words people have for it, and first what is named so.

use crate::{
    app::{Order, Shown, View},
    chords::{self, Command},
    incidents,
    palette::Line,
    phone,
    spelling::{answers, rank},
    texts::{ALL_PROJECTS, COMMANDS, Text},
    theme::icon,
};
use std::cmp::Reverse;

pub const RUNS: Text = Text("Run command", "Exécuter");
/// The words that find it do not count as much as its name.
const LESS: i32 = 5;

/// What it is called here when the page of the keys has another name for it: a list of things to do says what each does.
fn name(command: &Command, view: &View) -> Text {
    let pinned = view.thread().is_some_and(|thread| thread.pinned);
    match command.id {
        "pin" if pinned => Text("Unpin this conversation", "Désépingler cette conversation"),
        "pin" => Text("Pin this conversation", "Épingler cette conversation"),
        "changes" => Text("Show the changes", "Afficher les modifications"),
        "files" => Text("Show the files", "Afficher les fichiers"),
        "browser" => Text("Show the browser", "Afficher le navigateur"),
        "tasks" => Text("Show the tasks", "Afficher les tâches"),
        "trace" => Text("Show the processes", "Afficher les processus"),
        _ => command.name,
    }
}

/// What else people call it.
fn known_as(id: &str) -> Option<Text> {
    let known = match id {
        "new-thread" => Text("draft start", "brouillon démarrer conversation"),
        "add-project" => Text("folder open", "dossier ouvrir"),
        "import-session" => Text("transcript history resume", "transcription historique reprendre"),
        "pin" => Text("favourite top", "favori haut"),
        "rename" => Text("title", "titre nom"),
        "retitle" => Text("title agent name regenerate", "titre agent nom régénérer"),
        "find" => Text("search text", "rechercher texte"),
        "copy-answer" => Text("clipboard reply response", "presse-papiers réponse copier"),
        "export-thread" => {
            Text("download markdown html transcript save", "télécharger markdown html transcription enregistrer")
        }
        "sidebar" => Text("toggle", "basculer"),
        "panel" => Text("toggle right browser surface", "basculer droite navigateur surface"),
        "subagents" => Text(
            "subagent agent team workflow steps graph plan run",
            "sous-agent agent équipe workflow étapes graphe plan",
        ),
        "changes" => Text("git diff working tree", "git diff arbre de travail"),
        "files" => Text("tree directory explorer", "arborescence dossier explorateur"),
        "browser" => Text("web page site", "web page site"),
        "tasks" => Text("todo goal loop", "todo objectif boucle"),
        "trace" => Text("trace load programs", "trace charge programmes"),
        "terminal" => Text("shell console powershell cmd bash toggle", "shell console powershell cmd bash"),
        "stash" => Text("composer later draft", "plus tard brouillon"),
        "send-and-draft" => Text("composer submit", "message"),
        "settings" => Text("preferences options", "paramètres préférences options configuration"),
        "appearance" => Text("theme material buttons toolbar", "thème matériau boutons barre d'outils"),
        "keyboard" => Text("keys hotkey chord wheel", "touches molette"),
        "composer-attach" => Text("upload image picture", "pièce jointe image envoyer"),
        "focus-composer" => Text("chatbox composer input type write focus", "saisie écrire focus"),
        "region-next" | "region-previous" => Text("pane focus move f6", "panneau focus déplacer f6"),
        "thread-next" | "thread-previous" => Text("thread move", "fil"),
        "waiting-next" | "waiting-previous" => {
            Text("permission question request answer pending", "permission question demande réponse attente")
        }
        "project-next" | "project-previous" => Text("folder move", "dossier"),
        "task-manager" => Text(
            "cpu gpu ram memory disk storage network processes usage",
            "cpu gpu ram mémoire disque stockage réseau processus utilisation",
        ),
        "archived" => Text("restore unarchive old hidden", "archive restaurer désarchiver anciens masqués"),
        "reopen-thread" => Text("undo closed restore unarchive", "annuler fermé restaurer désarchiver"),
        "providers" => Text("login install", "connexion installer"),
        "pair" => Text("phone link", "téléphone lier"),
        "tour" => Text("onboarding guide intro", "découverte guide visite présentation introduction"),
        "archive" => Text("close remove", "fermer retirer"),
        "theme-dark" | "theme-light" | "theme-system" => Text("appearance colour color", "apparence couleur"),
        _ => return None,
    };
    Some(known)
}

/// With the keys that do the same, in their own order until something is written, and then the closest first.
pub fn commands<'a>(view: &View<'a>, written: &str, here: bool) -> Vec<Line<'a>> {
    let words = view.set.words;
    let worth = |name: Text, also: Option<Text>| {
        if written.is_empty() {
            return Some(0);
        }
        // In either language: people know some of them by the other one.
        let known = [(name, 0)].into_iter().chain(also.map(|also| (also, LESS)));
        let all: Vec<_> = known.flat_map(|(text, less)| [(text.0, less), (text.1, less)]).collect();
        let said: Vec<_> = all.iter().map(|(said, _)| *said).collect();
        answers(&said.join(" "), written).then(|| rank(&all, written).unwrap_or_default())
    };
    let line =
        |mark, name| Line { group: words.say(COMMANDS), goes: RUNS, mark, title: words.say(name), ..Line::default() };
    let offered = chords::ALL.iter().chain(chords::KEYLESS).filter(|command| here || !command.here);
    // On a phone the list is a page of its own: there is nothing to show or hide.
    let is_phone = phone::is_on(view.set.ctx);
    let offered = offered
        .filter(|command| !["palette", chords::WHEEL].contains(&command.id) && !(is_phone && command.id == "sidebar"));
    let mut found: Vec<_> = offered
        .filter_map(|command| {
            let name = name(command, view);
            let worth = worth(name, known_as(command.id))?;
            let last = view.store.chords.label(command.id, words.french).unwrap_or_default();
            Some((
                Reverse(worth),
                Line { last, keys: true, order: Order::Run(command.id.into()), ..line(command.mark, name) },
            ))
        })
        .collect();
    let page = incidents::INCIDENTS;
    if incidents::is_on(view.store)
        && let Some(worth) = worth(page, Some(ALL_PROJECTS))
    {
        let order = Order::Show(Shown::Incidents);
        found.push((Reverse(worth), Line { beside: words.say(ALL_PROJECTS), order, ..line(icon::ALERT, page) }));
    }
    found.sort_by_key(|(worth, _)| *worth);
    found.into_iter().map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_for_a_command_that_is_there() {
        let ids: Vec<_> = chords::ALL.iter().chain(chords::KEYLESS).map(|command| command.id).collect();
        for id in ["trace", "task-manager", "archived", "providers", "composer-attach", "reopen-thread", "pair"] {
            assert!(ids.contains(&id), "{id} is no command");
            assert!(known_as(id).is_some(), "{id} has other words");
        }
    }
}
