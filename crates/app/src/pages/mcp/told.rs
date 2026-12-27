//! What is said of a server: what it is for, what it needs, and why a test of it failed.

use crate::{texts::Text, words::Words};
use api::mcp::{Failure, Field, Preset, Probe, Server, Target, Way};

const NODE: Text = Text("Needs Node.js (npx) on this machine.", "Nécessite Node.js (npx) sur cette machine.");
const UV: Text = Text("Needs uv (uvx) on this machine.", "Nécessite uv (uvx) sur cette machine.");
const FAILED: Text = Text("The test failed.", "Le test a échoué.");

/// What one that many have is for. One that was added keeps its name in the catalog, with a number when it is not the first.
pub fn preset(id: &str) -> Option<Text> {
    let of = |id: &str| {
        Some(match id {
            "filesystem" => Text(
                "Read and edit files inside a directory you choose.",
                "Lire et modifier les fichiers d'un dossier de votre choix.",
            ),
            "github" => Text(
                "Work with issues, pull requests, and repositories.",
                "Travailler avec les tickets, les pull requests et les dépôts.",
            ),
            "context7" => Text(
                "Look up current library documentation and examples.",
                "Consulter la documentation et les exemples à jour des bibliothèques.",
            ),
            "postgresql" => Text(
                "Inspect schemas and query a PostgreSQL database.",
                "Inspecter les schémas et interroger une base PostgreSQL.",
            ),
            "playwright" => Text(
                "Navigate websites in a headless browser.",
                "Naviguer sur des sites avec un navigateur sans fenêtre.",
            ),
            "fetch" => Text("Fetch web pages and read their content as text.", "Récupérer le texte des pages web."),
            "linear" => Text(
                "Read and manage issues and projects in Linear.",
                "Consulter et gérer les tickets et projets Linear.",
            ),
            "notion" => Text(
                "Search and update pages in a Notion workspace.",
                "Rechercher et modifier des pages dans un espace Notion.",
            ),
            "sentry" => Text(
                "Investigate errors and find related Sentry events.",
                "Examiner les erreurs et retrouver les événements Sentry associés.",
            ),
            "stripe" => Text(
                "Look up payments, customers, and subscriptions in Stripe.",
                "Consulter les paiements, les clients et les abonnements Stripe.",
            ),
            "supabase" => Text(
                "Manage Supabase projects, databases, and edge functions.",
                "Gérer les projets, les bases de données et les fonctions Supabase.",
            ),
            "gmail" => Text(
                "Search and read mail in Gmail, read-only.",
                "Rechercher et lire les mails dans Gmail, en lecture seule.",
            ),
            _ => return None,
        })
    };
    let first = id.rsplit_once('-').filter(|(_, count)| count.bytes().all(|sign| sign.is_ascii_digit()));
    of(id).or_else(|| of(first?.0))
}

/// The core says it in English. A server that it added since is said so.
pub fn about<'a>(words: &Words, one: &'a Preset) -> &'a str {
    preset(&one.id).map_or(&one.description, |known| words.say(known))
}

/// What a field of it asks for.
pub fn field(words: &Words, preset: &Preset, field: &Field) -> &'static str {
    words.say(match (&*preset.id, field.target) {
        (_, Target::Arg) => Text("Root directory", "Dossier racine"),
        ("github", _) => Text("Personal access token", "Jeton d'accès personnel"),
        ("postgresql", _) => Text("Database connection URL", "URL de connexion à la base"),
        ("context7", _) => Text("API key", "Clé API"),
        _ => Text("Bearer token", "Jeton Bearer"),
    })
}

/// What an empty field says, when something goes in front of what is pasted there.
pub fn pasted(words: &Words, prefix: &str) -> String {
    words.fill(Text("Paste token ({} added)", "Collez le jeton ({} ajouté)"), prefix.trim())
}

pub fn needs(words: &Words, preset: &Preset) -> Option<String> {
    match &preset.way {
        Way::Stdio { command, .. } if command == "npx" => Some(words.say(NODE).into()),
        Way::Stdio { command, .. } if command == "uvx" => Some(words.say(UV).into()),
        Way::Stdio { .. } | Way::Http { .. } => None,
    }
}

/// Its program is not on this machine.
pub fn missing(words: &Words, server: &Server, is_on: bool) -> String {
    let Way::Stdio { command, .. } = &server.way else {
        return words.say(FAILED).into();
    };
    let name = &server.name;
    if command.starts_with("http://") || command.starts_with("https://") {
        return words.either(
            format!("{name} cannot start: {command} is an address, not a program. Edit the server and choose HTTP as its Transport."),
            format!("{name} ne peut pas démarrer\u{a0}: {command} est une adresse, pas un programme. Modifiez le serveur et choisissez HTTP comme Transport."),
        );
    }
    let line = if is_on {
        words.either(
            format!("{name} cannot start: {command} is not installed on this machine. Install it, or edit the server to use another command. The server stays saved."),
            format!("{name} ne peut pas démarrer\u{a0}: {command} n'est pas installé sur cette machine. Installez-le, ou modifiez le serveur pour utiliser une autre commande. Le serveur reste enregistré."),
        )
    } else {
        words.either(
            format!("{name} is saved switched off: {command} is not installed on this machine. Install it, then switch the server on."),
            format!("{name} est enregistré désactivé\u{a0}: {command} n'est pas installé sur cette machine. Installez-le, puis activez le serveur."),
        )
    };
    let program = match &**command {
        "npx" => "Node.js",
        "uvx" => "uv",
        _ => return line,
    };
    let from = words.say(Text("comes with", "est fourni avec"));
    format!("{line} {command} {from} {program}.")
}

pub fn failure(words: &Words, server: &Server, probe: &Probe) -> String {
    let said = match probe.failure {
        Some(Failure::CommandMissing) => return missing(words, server, true),
        Some(Failure::Timeout) => Text(
            "{} did not answer in time. Check that it is running and that its address is right.",
            "{} n'a pas répondu à temps. Vérifiez qu'il tourne et que son adresse est juste.",
        ),
        Some(Failure::Exited) => Text(
            "{} stopped before it answered: the command may not be an MCP server, or it needs other arguments. Check its command, then test it again.",
            "{} s'est arrêté avant de répondre\u{a0}: la commande n'est peut-être pas un serveur MCP, ou il lui faut d'autres arguments. Vérifiez sa commande, puis testez-le à nouveau.",
        ),
        Some(Failure::SignIn) => Text(
            "{} is not signed in. Select Connect or Reconnect on this server, finish on the sign-in page, then test again.",
            "{} n'est pas connecté. Choisissez Connecter ou Reconnecter sur ce serveur, terminez sur la page de connexion, puis relancez le test.",
        ),
        Some(Failure::Unreachable) => Text(
            "{} could not be reached: nothing answers at its address, or the host name is unknown. Check its Server URL and that the server is running.",
            "{} est injoignable\u{a0}: rien ne répond à son adresse, ou le nom d'hôte est inconnu. Vérifiez son URL du serveur et que le serveur tourne.",
        ),
        Some(Failure::HttpStatus) => {
            let status = probe.status.unwrap_or_default();
            return words.either(
                format!("{} answered with HTTP error {status}. Check that its Server URL is the server's MCP address and that its credentials are right.", server.name),
                format!("{} a répondu par l'erreur HTTP {status}. Vérifiez que son URL du serveur est bien l'adresse MCP du serveur et que ses identifiants sont justes.", server.name),
            );
        }
        None => {
            return probe.error.as_ref().map_or_else(|| words.say(FAILED).into(), |why| words.kept(why));
        }
    };
    words.fill(said, &server.name)
}
