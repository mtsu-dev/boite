//! What an agent asks to do, by its act and its object: `Pousser main`, `Lancer npm`. The command itself stays under it.

use crate::{
    runs::file,
    texts::{DENIED, OPEN_IT, Text},
    theme::{Theme, icon},
    tool,
    words::Words,
};
use api::{
    messages::{Decision, Part, Tool},
    permissions::Permission,
    steps::Deed,
};
use egui::Color32;

const ROOT: Text = Text("Run a command as root on this machine", "Lancer une commande en root sur cette machine");
const COMMAND: Text = Text("Run a command", "Lancer une commande");
const RUN: Text = Text("Run {}", "Lancer {}");

/// Words that only set up the command around the act.
const SETUP: [&str; 9] = ["cd", "pushd", "export", "set", "source", ".", "true", "echo", "unset"];
/// Words that run the next one as the command.
const WRAPPERS: [&str; 9] = ["sudo", "time", "nice", "env", "command", "exec", "nohup", "npx", "bunx"];
/// They are said as `npm`.
const MANAGERS: [&str; 5] = ["bun", "pnpm", "yarn", "cargo", "pip"];
/// What git does before the act that another command of the same line is.
const PREPARES: [&str; 6] = ["add", "status", "diff", "log", "fetch", "show"];
/// The folders where a project's own paths start.
const ROOTS: [&str; 12] =
    ["src", "lib", "app", "apps", "packages", "test", "tests", "docs", "scripts", "crates", "assets", "public"];

/// How what was asked for a call ended, the gravest first, and of two alike the one that a script decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    DeniedByScript,
    Denied,
    /// The turn ended before the person said anything.
    Unanswered,
    AllowedByScript,
    Allowed,
}

impl Verdict {
    /// What was decided of a permission, once it was.
    pub fn of(part: &Part) -> Option<Self> {
        let Part::Permission { decision, unanswered, by_script, .. } = part else { return None };
        let is_script = *by_script == Some(true);
        Some(match (*decision)? {
            Decision::Allow if is_script => Self::AllowedByScript,
            Decision::Allow => Self::Allowed,
            Decision::Deny if *unanswered == Some(true) => Self::Unanswered,
            Decision::Deny if is_script => Self::DeniedByScript,
            Decision::Deny => Self::Denied,
        })
    }

    pub const fn is_yes(self) -> bool {
        matches!(self, Self::Allowed | Self::AllowedByScript)
    }

    pub const fn look(self, theme: &Theme) -> (char, Text, Color32) {
        match self {
            Self::Allowed => (icon::ALLOWED, Text("Allowed", "Autorisé"), theme.success),
            Self::AllowedByScript => {
                (icon::ALLOWED, Text("Allowed by a script", "Autorisé par un script"), theme.success)
            }
            Self::Denied => (icon::DENIED, DENIED, theme.danger),
            Self::DeniedByScript => (icon::DENIED, Text("Denied by a script", "Refusé par un script"), theme.danger),
            Self::Unanswered => (icon::SHIELD_ASKS, Text("Not answered", "Sans réponse"), theme.muted),
        }
    }

    /// The same before what it was about.
    pub const fn receipt(self) -> Text {
        match self {
            Self::Allowed => Text("Allowed: {}", "Autorisé\u{a0}: {}"),
            Self::AllowedByScript => Text("Allowed by a script: {}", "Autorisé par un script\u{a0}: {}"),
            Self::Denied => Text("Denied: {}", "Refusé\u{a0}: {}"),
            Self::DeniedByScript => Text("Denied by a script: {}", "Refusé par un script\u{a0}: {}"),
            Self::Unanswered => Text("Not answered: {}", "Sans réponse\u{a0}: {}"),
        }
    }
}

/// What the call of a tool does, when nothing is known of it but its name.
pub fn unnamed(words: &Words, tool: &str) -> String {
    act(words, &Tool { name: tool.into(), ..Tool::default() })
}

/// Whether the call is a command run as root, on BoiteOS.
pub fn is_root(asked: &Permission) -> bool {
    asked.tool_name == "RootCommand"
}

pub fn title(words: &Words, asked: &Permission) -> String {
    let call = Tool { name: asked.tool_name.clone(), input: asked.input.clone(), ..Tool::default() };
    if is_root(asked) { words.say(ROOT).into() } else { act(words, &call) }
}

fn act(words: &Words, call: &Tool) -> String {
    let subject = tool::subject(call);
    if let Some(line) = tool::command(call) {
        return command(words, line);
    }
    match (Deed::named(&call.name), subject) {
        (Some(Deed::Command), _) => words.say(COMMAND).into(),
        (Some(Deed::Edit), Some(path)) => words.fill(Text("Edit {}", "Modifier {}"), short(path)),
        (Some(Deed::Edit), None) => words.say(Text("Change files", "Modifier des fichiers")).into(),
        (Some(Deed::Agent), _) => words.say(Text("Start a helper agent", "Lancer un agent auxiliaire")).into(),
        (Some(Deed::Read), Some(path)) => words.fill(Text("Read {}", "Lire {}"), file(path)),
        (Some(Deed::Search), Some(what)) => {
            words.fill(Text("Search the files for {}", "Chercher {} dans les fichiers"), what)
        }
        (Some(Deed::Web), Some(url)) if url.starts_with("http") => words.fill(OPEN_IT, host(url)),
        (Some(Deed::Web), Some(what)) => words.fill(Text("Search the web for {}", "Chercher {} sur le web"), what),
        _ => words.fill(Text("Use the {} tool", "Utiliser l'outil {}"), &call.name),
    }
}

/// A path as its project names it: from a folder of sources, or its last three parts.
fn short(path: &str) -> String {
    let parts: Vec<_> = path.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    let from = parts.iter().position(|part| ROOTS.contains(part)).filter(|from| parts.len() - from <= 4);
    parts[from.unwrap_or(parts.len().saturating_sub(3))..].join("/")
}

fn host(url: &str) -> &str {
    url.split("://").nth(1).and_then(|rest| rest.split(['/', '?', '#']).next()).unwrap_or(url)
}

fn command(words: &Words, line: &str) -> String {
    let is_setting = |word: &&str| word.split_once('=').is_some_and(|(name, _)| !name.contains(['-', '/']));
    // What is between quotes may be cut in the middle: it is never the first command, which names the act.
    let acts = line.split(['\n', ';', '|', '&']).map(|act| {
        let act = act.split_whitespace().map(|word| word.trim_matches(['"', '\'']));
        act.skip_while(|word| is_setting(word) || WRAPPERS.contains(word)).collect::<Vec<_>>()
    });
    let acts: Vec<_> = acts.filter(|act| act.first().is_some_and(|first| !SETUP.contains(first))).collect();
    let prepares = |act: &&Vec<&str>| act[0] == "git" && verb(act).first().is_some_and(|verb| PREPARES.contains(verb));
    let act = acts.iter().find(|act| !prepares(act)).or_else(|| acts.last());
    act.map_or_else(|| words.say(COMMAND).into(), |act| said(words, act))
}

/// What a git command does and to what, past `-C <folder>` and `-c <setting>`.
fn verb<'a>(act: &[&'a str]) -> Vec<&'a str> {
    let mut rest = act[1..].iter().copied().peekable();
    while let Some(flag) = rest.next_if(|word| word.starts_with('-')) {
        if flag == "-C" || flag == "-c" {
            rest.next();
        }
    }
    rest.collect()
}

/// What the first words of a command do, and how it is said: `*` is any word, `{}` the file or the folder that comes
/// next, `{last}` the last word. The first that fits is taken, `|` stands between two of them.
const ACTS: [(&str, Text); 24] = [
    ("gh pr create", Text("Open a pull request", "Ouvrir une pull request")),
    ("gh pr merge", Text("Merge the pull request", "Fusionner la pull request")),
    ("npm test|npm run test", Text("Run the tests", "Lancer les tests")),
    ("npm build|npm run build", Text("Build the project", "Construire le projet")),
    ("npm run", Text("Run {last}", "Lancer {last}")),
    ("npm install|npm add", Text("Install {last}", "Installer {last}")),
    ("npm install", Text("Install the dependencies", "Installer les dépendances")),
    ("rm|rmdir|git rm", Text("Delete {}", "Supprimer {}")),
    ("mkdir|touch", Text("Create {}", "Créer {}")),
    ("mv", Text("Move {}", "Déplacer {}")),
    ("cp", Text("Copy {}", "Copier {}")),
    ("git push *", Text("Push {last}", "Pousser {last}")),
    ("git push", Text("Push the branch", "Pousser la branche")),
    ("git commit", Text("Commit the changes", "Valider les changements")),
    ("git checkout|git switch", Text("Switch to {last}", "Passer sur {last}")),
    ("git pull", Text("Pull the latest changes", "Récupérer les derniers changements")),
    ("git merge", Text("Merge {last}", "Fusionner {last}")),
    ("git rebase", Text("Rebase onto {last}", "Rebaser sur {last}")),
    ("git reset", Text("Reset the branch to {last}", "Ramener la branche à {last}")),
    ("git reset", Text("Reset the branch", "Réinitialiser la branche")),
    ("git clone", Text("Clone {}", "Cloner {}")),
    ("git add", Text("Stage the changes", "Indexer les changements")),
    ("git tag", Text("Tag {last}", "Étiqueter {last}")),
    ("git stash", Text("Stash the changes", "Mettre les changements de côté")),
];

fn said(words: &Words, act: &[&str]) -> String {
    let program = file(act[0]);
    let rest = if program == "git" { verb(act) } else { act[1..].to_vec() };
    // Flags and redirections say how, not what.
    let plain = |word: &&str| !word.starts_with('-') && !word.contains(['<', '>']) && *word != "/dev/null";
    let rest: Vec<_> = rest.into_iter().filter(plain).collect();
    if let ("curl" | "wget", Some(url)) = (program, rest.iter().find(|word| word.starts_with("http"))) {
        return words.fill(Text("Download from {}", "Télécharger depuis {}"), host(url));
    }
    let known = if MANAGERS.contains(&program) { "npm" } else { program };
    let whole: Vec<_> = [known].into_iter().chain(rest.iter().copied()).collect();
    let mut acts = ACTS.iter().flat_map(|(begins, text)| begins.split('|').map(move |begins| (begins, text)));
    let said = acts.find_map(|(begins, text)| {
        let begins: Vec<_> = begins.split(' ').collect();
        let fits = begins.len() <= whole.len() && begins.iter().zip(&whole).all(|(is, word)| *is == "*" || is == word);
        let (text, next) = (words.say(*text), whole.get(begins.len()).filter(|_| fits));
        match next {
            _ if !fits => None,
            Some(next) => {
                let last = whole.last()?.trim_start_matches('+').trim_start_matches("HEAD:");
                Some(text.replace("{last}", last).replace("{}", file(next).trim_end_matches(".git")))
            }
            None => (!text.contains('{')).then(|| text.into()),
        }
    });
    said.unwrap_or_else(|| {
        words.fill(RUN, if program == "git" { act[..act.len().min(2)].join(" ") } else { program.into() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_said_by_its_act() {
        let words = &Words::of("fr");
        for (line, says) in [
            ("npm run dev", "Lancer dev"),
            ("cd web && npm install", "Installer les dépendances"),
            ("npm install leaflet", "Installer leaflet"),
            ("git add . && git commit -m 'a b'", "Valider les changements"),
            ("git -C /tmp push origin HEAD:main", "Pousser main"),
            ("CI=1 sudo rm -rf ./dist 2> /dev/null", "Supprimer dist"),
            ("curl -s https://example.org/a.json", "Télécharger depuis example.org"),
            ("echo", "Lancer une commande"),
            ("/usr/bin/make all", "Lancer make"),
        ] {
            assert_eq!(command(words, line), says, "{line}");
        }
    }

    /// The line of a run says the gravest of its answers, as in a browser.
    #[test]
    fn a_run_tells_what_a_script_decided_of_it() {
        for (by_script, by_person) in
            [(Verdict::DeniedByScript, Verdict::Denied), (Verdict::AllowedByScript, Verdict::Allowed)]
        {
            assert!(by_script < by_person);
        }
        assert!(Verdict::Denied < Verdict::AllowedByScript);
    }

    #[test]
    fn a_path_starts_where_its_project_does() {
        assert_eq!(short("/home/ada/velos/src/map/pins.ts"), "src/map/pins.ts");
        assert_eq!(short("/a/b/c/d/notes.md"), "c/d/notes.md");
    }
}
