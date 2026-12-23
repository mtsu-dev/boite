//! What the pages beside the conversations, the right panel and the tools of a message say, in the two languages. A text
//! used once stands where it is used, as a `Text`; those of several places are here, in the words of
//! `packages/ui/src/lib/strings`.

use crate::words::Words;

/// The same text in English and in French.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text(pub &'static str, pub &'static str);

impl Words {
    pub const fn say(&self, text: Text) -> &'static str {
        if self.french { text.1 } else { text.0 }
    }

    /// The same with a name or a number in the place of its `{}`.
    pub fn fill(&self, text: Text, with: impl ToString) -> String {
        self.say(text).replace("{}", &with.to_string())
    }
}

pub const ACTIVITY: Text = Text("Activity", "Activité");
pub const SETTINGS: Text = Text("Settings", "Réglages");
pub const CONNECT: Text = Text("Connect a provider", "Connecter un fournisseur");
pub const LEFT: Text = Text("{}% left", "{}\u{a0}% restants");
pub const NONE: Text = Text("", "");

macro_rules! texts {
    ($($name:ident: $english:literal, $french:literal;)*) => {
        impl Words {
            $(pub const fn $name(&self) -> &'static str {
                if self.french { $french } else { $english }
            })*
        }
    };
}

texts! {
    copied: "Copied", "Copié";
    fork_here: "Fork into a new conversation", "Bifurquer dans une nouvelle conversation";
    fork_worktree: "Fork into a new worktree", "Bifurquer dans un nouveau worktree";
    older_messages: "Load earlier messages", "Charger les messages précédents";
    rail_before: "Show earlier messages in the rail", "Afficher les messages précédents dans le rail";
    rail_after: "Show later messages in the rail", "Afficher les messages suivants dans le rail";
    picture_said: "Image sent with the prompt", "Image envoyée avec le message";

    panel: "Panel", "Panneau";
    hide_panel: "Hide the panel", "Masquer le panneau";
    grow_panel: "Expand the panel", "Agrandir le panneau";
    restore_panel: "Restore the panel", "Restaurer le panneau";
    resize_panel: "Resize the panel. Double-click for the default width", "Redimensionner le panneau. Double-clic pour la largeur par défaut";
    launcher: "Open a panel", "Ouvrir un panneau";
    crew_of: "Subagents", "Sous-agents";
    browser: "Browser", "Navigateur";
    changed_files: "Changes", "Modifications";
    explorer: "Files", "Fichiers";
    tasks: "Goal and tasks", "Objectif et tâches";
    messages: "Messages", "Messages";
    council: "Council", "Conseil";
    trace: "Processes", "Processus";

    no_letters: "No message with another agent yet", "Aucun message avec un autre agent pour le moment";
    sent_to: "Sent to", "Envoyé à";
    received_from: "Received from", "Reçu de";
    no_council: "No council in this conversation", "Aucun conseil dans cette conversation";
    close_round: "Close the round", "Clore le tour";
    no_processes: "This conversation started no process.", "Cette conversation n'a lancé aucun processus.";

    no_subagents: "No subagents yet. The agent can hand part of a task to subagents, or run a workflow.", "Aucun sous-agent pour l'instant. L'agent peut confier une partie de la tâche à des sous-agents ou lancer un workflow.";
    at_work: "At work", "En cours";
    no_longer: "No longer running", "Plus en cours";
    stop_all: "Stop all the subagents", "Arrêter tous les sous-agents";
    stop: "Stop", "Arrêter";
    result: "Result", "Résultat";
    pause: "Pause", "Mettre en pause";
    go_on: "Resume", "Reprendre";
    retry: "Retry", "Réessayer";

    goal_and_loop: "Goal and loop", "Objectif et boucle";
    behind: "In the background", "En arrière-plan";
    stop_processes: "Stop the processes of this conversation", "Arrêter les processus de cette conversation";
    watched: "Watched pull requests", "PR surveillées";
    stop_watch: "Stop watching", "Arrêter la surveillance";
    agent_tasks: "Tasks of the agent", "Tâches de l'agent";
    project_tasks: "Tasks of the project", "Tâches du projet";
    no_tasks: "No task in this project", "Aucune tâche sur ce projet";
    add_task: "Add a task", "Ajouter une tâche";
    remove_task: "Delete this task", "Supprimer cette tâche";
    confirm_done: "Confirm that it is done", "Confirmer que c'est fait";
    to_do_again: "Back to do", "Remettre à faire";
    awaits_you: "Waits for you", "Vous attend";
    paused: "Paused", "En pause";
    remove: "Remove", "Retirer";

    this_folder: "Files of the working folder", "Fichiers du répertoire de travail";
    made_here: "Changed in this conversation", "Modifiés dans cette conversation";
    filter_files: "Filter the loaded lines", "Filtrer les lignes chargées";
    empty_folder: "The folder of this conversation is empty", "Le dossier de cette conversation est vide";
    cut_file: "This file was cut at its size limit: what follows is not the whole file.", "Ce fichier a été coupé à sa limite de taille : ce qui suit n'est pas le fichier entier.";
    not_text: "Nothing here reads as text.", "Rien ici ne se lit comme du texte.";
    open_outside: "Open", "Ouvrir";

    clean: "Working copy clean", "Copie de travail propre";
    uncommitted: "Not committed", "Non validé";
    no_changes: "This conversation changed no file yet", "Cette conversation n'a encore modifié aucun fichier";
    source: "Show the source", "Afficher le Markdown";
    rendered: "Show it rendered", "Afficher le rendu";
    failing: "Failing", "En échec";

    no_browser: "The agent has no browser open", "L'agent n'a pas de navigateur ouvert";
    address: "Address of the page", "Adresse de la page";
    reload: "Reload", "Recharger";
    untitled: "Untitled page", "Page sans titre";

    running: "running", "en cours";
}

/// Texts that hold a count or a name.
impl Words {
    pub fn close_tab(&self, name: &str) -> String {
        self.either(format!("Close {name}"), format!("Fermer {name}"))
    }

    pub fn open_card(&self, name: &str, key: Option<&str>) -> String {
        match key {
            Some(key) => {
                self.either(format!("Open {name}, or press {key}"), format!("Ouvrir {name}, ou appuyer sur {key}"))
            }
            None => self.either(format!("Open {name}"), format!("Ouvrir {name}")),
        }
    }

    pub fn answer_in(&self, title: &str) -> String {
        self.either(format!("Open {title} to answer"), format!("Ouvrir {title} pour répondre"))
    }

    /// How the checks of a pull request go.
    pub fn checks_of(&self, total: usize, running: usize, failed: usize) -> String {
        let said =
            [(total, "checks"), (running, self.running()), (failed, if self.french { "en échec" } else { "failing" })];
        let said = said.into_iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{count} {what}"));
        said.collect::<Vec<_>>().join(", ")
    }

    pub fn conflict(&self, base: &str) -> String {
        self.either(format!("Conflicts with {base}"), format!("En conflit avec {base}"))
    }

    pub fn iterations(&self, count: u32) -> String {
        let plural = if count > 1 { "s" } else { "" };
        self.either(format!("{count} iteration{plural}"), format!("{count} itération{plural}"))
    }

    pub fn ahead(&self, ahead: u32, behind: u32) -> String {
        let said = [
            (ahead, if self.french { "en avance" } else { "ahead" }),
            (behind, if self.french { "en retard" } else { "behind" }),
        ];
        let said = said.into_iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{count} {what}"));
        said.collect::<Vec<_>>().join(", ")
    }
}

impl Words {
    /// A count in few signs: `950`, `12.3K`, `1.2M`.
    pub fn short(&self, count: u64) -> String {
        let (value, unit) = match count {
            ..1_000 => return count.to_string(),
            1_000..999_950 => (count as f64 / 1e3, self.either("K".to_string(), " k".into())),
            _ => (count as f64 / 1e6, self.either("M".to_string(), " M".into())),
        };
        let value = format!("{value:.1}");
        let value = value.strip_suffix(".0").unwrap_or(&value);
        if self.french { value.replace('.', ",") + &unit } else { value.to_string() + &unit }
    }

    pub fn set_to(&self, what: &str, value: &str) -> String {
        self.either(format!("{what}: {value}"), format!("{what} : {value}"))
    }

    pub fn go_to_message(&self, number: usize, said: &str) -> String {
        self.either(format!("Go to message {number}: {said}"), format!("Aller au message {number} : {said}"))
    }

    pub fn messages_between(&self, count: usize) -> String {
        self.either(format!("Browse {count} messages"), format!("Parcourir {count} messages"))
    }

    /// What a turn used: what went in, what came out, and what the provider remembered.
    pub fn used(&self, usage: &api::turns::Usage) -> [String; 3] {
        let [read, wrote, kept, keeps] =
            [usage.input_tokens, usage.output_tokens, usage.cache_read_tokens, usage.cache_write_tokens]
                .map(|count| self.short(count));
        [
            self.either(format!("{read} input tokens"), format!("{read} jetons en entrée")),
            self.either(format!("{wrote} output tokens"), format!("{wrote} jetons en sortie")),
            self.either(
                format!("{kept} read from the cache, {keeps} written to it"),
                format!("{kept} lus depuis le cache, {keeps} écrits dedans"),
            ),
        ]
    }

    pub fn cost(&self, dollars: f64) -> String {
        let dollars = format!("{dollars:.2}");
        self.either(format!("${dollars} at API prices"), format!("{} $ au prix de l'API", dollars.replace('.', ",")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_count_is_said_in_few_signs() {
        let said = |count| (Words::of("en").short(count), Words::of("fr").short(count));
        assert_eq!(said(950), ("950".into(), "950".into()));
        assert_eq!(said(12_340), ("12.3K".into(), "12,3 k".into()));
        assert_eq!(said(200_000), ("200K".into(), "200 k".into()));
        assert_eq!(said(1_250_000), ("1.2M".into(), "1,2 M".into()));
    }
}
