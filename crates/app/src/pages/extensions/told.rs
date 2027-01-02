//! What is said of an extension: who made it, what it touches, how it does, and what each permission lets it do.

use crate::{
    texts::Text,
    theme::{Theme, icon},
    words::Words,
};
use api::plugins::{
    Adds, AppKind, AppState, AppStatus, GatewayState, GatewayStatus, Origin, Plugin, Status, permissions::Permission,
};
use egui::Color32;

pub const OFF: Text = Text(
    "Off: nothing of it runs and agents no longer see what it adds. Its files, data and settings stay.",
    "Désactivée\u{a0}: rien d'elle ne tourne et les agents ne voient plus ce qu'elle ajoute. Ses fichiers, ses données et ses réglages restent.",
);
const FAILED: Text = Text("Install failed", "L'installation a échoué");
const REJECTED: Text = Text("Refused by Boite", "Refusée par Boite");
pub const INSTALLING: Text = Text("Downloading and checking", "Téléchargement et vérification");
const AVAILABLE: Text = Text("{} available", "{} disponible");
pub const DESKTOP: Text = Text("Desktop app", "Application de bureau");
pub const SERVICE: Text = Text("Service", "Service");
pub const DEV: Text = Text("Dev", "Dev");
pub const GATEWAY: Text = Text("Gateway", "Passerelle");
const CRASHED: Text = Text("Crashed", "Plantée");
const CRASHED_WITH: Text = Text("Crashed with exit code {}", "Plantée avec le code de sortie {}");
const HALTED: Text = Text("Stopped", "Arrêtée");
const HALTED_FOR_GOOD: Text =
    Text("Stopped · starts again only when you start it", "Arrêtée · ne redémarre que si vous la lancez");
const GUIDE: Text = Text("Guide lines", "Lignes de guide");
const INTERFACE: Text = Text("Interface", "Interface");

/// The plugins that Boite ships are described in English by their manifests.
const BOTS: Text = Text(
    "Little robots on your desktop that follow your Boite agents, answer your questions and keep you company while you work.",
    "De petits robots sur votre bureau qui suivent vos agents Boite, répondent à vos questions et vous tiennent compagnie pendant que vous travaillez.",
);
const DOUANE: Text = Text(
    "Local gateway for AI coding subscriptions: pools Claude, Codex, Grok, Copilot and API key accounts behind one OpenAI and Anthropic compatible endpoint, with quota tracking and a dashboard.",
    "Passerelle locale pour les abonnements de code par IA\u{a0}: elle regroupe les comptes Claude, Codex, Grok, Copilot et à clé d'API derrière un seul point d'accès compatible OpenAI et Anthropic, avec le suivi des quotas et un tableau de bord.",
);

/// The sign of a permission, what it is called, and what it lets an extension do.
pub const fn permission(one: Permission) -> (char, Text, Text) {
    let (name, what) = match one {
        Permission::ThreadsRead => (
            Text("Read your conversations", "Lire vos conversations"),
            Text(
                "Titles, messages, state, and the projects they sit in.",
                "Titres, messages, état, et les projets où elles se trouvent.",
            ),
        ),
        Permission::ThreadsWrite => (
            Text("Manage your conversations", "Gérer vos conversations"),
            Text(
                "Create, archive, rename, start a turn. It spends your agents' quota.",
                "Créer, archiver, renommer, lancer un tour. Cela consomme le quota de vos agents.",
            ),
        ),
        Permission::ProjectsRead => (
            Text("See your projects", "Voir vos projets"),
            Text("Icons, file lists and the skill menu.", "Icônes, listes de fichiers et menu des compétences."),
        ),
        Permission::ProjectsWrite => (
            Text("Manage your projects", "Gérer vos projets"),
            Text("Add, rename or archive a project.", "Ajouter, renommer ou archiver un projet."),
        ),
        Permission::TodosRead => (
            Text("Read your project todos", "Lire les tâches de vos projets"),
            Text("The todos of every project.", "Les tâches de chaque projet."),
        ),
        Permission::TodosWrite => (
            Text("Change your project todos", "Modifier les tâches de vos projets"),
            Text("Add, edit, check off and remove todos.", "Ajouter, modifier, cocher et retirer des tâches."),
        ),
        Permission::AgentsRead => (
            Text("See your agents", "Voir vos agents"),
            Text("Mochis, delegated work and workflows.", "Mochis, travail délégué et workflows."),
        ),
        Permission::AgentsWrite => (
            Text("Direct your agents", "Diriger vos agents"),
            Text(
                "Wake a mochi, write to a child, stop their work.",
                "Réveiller un mochi, écrire à un enfant, arrêter leur travail.",
            ),
        ),
        Permission::FilesRead => (
            Text("Read your files", "Lire vos fichiers"),
            Text(
                "Any file of your projects, their changes and this machine's folders.",
                "Tout fichier de vos projets, leurs modifications et les dossiers de cette machine.",
            ),
        ),
        Permission::QuestionsWrite => (
            Text("Answer for you", "Répondre à votre place"),
            Text(
                "Approves the tools and answers the questions agents ask you.",
                "Approuve les outils et répond aux questions que les agents vous posent.",
            ),
        ),
        Permission::ScreensRead => (
            Text("See your screens", "Voir vos écrans"),
            Text(
                "What an agent's browser, an emulator or a window shows.",
                "Ce que montrent le navigateur d'un agent, un émulateur ou une fenêtre.",
            ),
        ),
        Permission::ScreensWrite => (
            Text("Use your screens", "Utiliser vos écrans"),
            Text("Taps, types and opens there.", "Y toucher, taper et ouvrir."),
        ),
        Permission::StatusRead => (
            Text("Read this machine's state", "Lire l'état de cette machine"),
            Text("Load, usage, quotas, agents and settings.", "Charge, consommation, quotas, agents et réglages."),
        ),
        Permission::Reveal => (
            Text("Show a conversation", "Afficher une conversation"),
            Text(
                "Brings a conversation or a mochi to the front in the app.",
                "Met une conversation ou un mochi au premier plan dans l'application.",
            ),
        ),
        Permission::Interface => (
            Text("Change Boite's interface", "Modifier l'interface de Boite"),
            Text(
                "Its code runs in the app: it can do anything you do.",
                "Son code tourne dans l'application\u{a0}: il peut faire tout ce que vous faites.",
            ),
        ),
    };
    (sign(one), name, what)
}

const fn sign(one: Permission) -> char {
    match one {
        Permission::ThreadsRead => icon::MESSAGES,
        Permission::ThreadsWrite => icon::MESSAGE_PLUS,
        Permission::ProjectsRead => icon::FOLDER,
        Permission::ProjectsWrite => icon::FOLDER_PLUS,
        Permission::TodosRead => icon::LIST_TODO,
        Permission::TodosWrite => icon::SQUARE_CHECK,
        Permission::AgentsRead => icon::BOT,
        Permission::AgentsWrite => icon::BOT_MESSAGE,
        Permission::FilesRead => icon::CODE,
        Permission::QuestionsWrite => icon::ASKS,
        Permission::ScreensRead => icon::MONITOR,
        Permission::ScreensWrite => icon::CLICK,
        Permission::StatusRead => icon::GAUGE,
        Permission::Reveal => icon::APP_WINDOW,
        Permission::Interface => icon::PAINTBRUSH,
    }
}

/// Whether it hands an extension what its person decides.
pub const fn is_danger(one: Permission) -> bool {
    matches!(one, Permission::ThreadsWrite | Permission::QuestionsWrite | Permission::Interface)
}

/// Whether something of it is on the disk.
pub fn has_files(plugin: &Plugin) -> bool {
    plugin.origin == Origin::Url || plugin.version.is_some()
}

/// Whether what it runs stands for more than a list of permissions.
pub fn has_all(plugin: &Plugin) -> bool {
    plugin.permissions.is_none() && (!plugin.commands.is_empty() || plugin.app.is_some() || plugin.gateway.is_some())
}

/// A newer version than the one that is there.
pub fn newer(plugin: &Plugin) -> Option<&str> {
    let is_there = plugin.status == Status::Installed;
    plugin.available_version.as_deref().filter(|newer| is_there && plugin.version.as_deref() != Some(newer))
}

/// Who publishes it: the owner of its repository, or the name of its site.
pub fn author(plugin: &Plugin) -> Option<String> {
    let address = plugin.source.as_ref().map(|source| &*source.url).or(plugin.homepage.as_deref())?;
    let mut parts = address.split_once("://")?.1.split('/').filter(|part| !part.is_empty());
    let host = parts.next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let is_shared = ["github.com", "gitlab.com", "codeberg.org"].contains(&host);
    Some(parts.next().filter(|_| is_shared).unwrap_or(host).into())
}

pub fn about<'a>(words: &Words, plugin: &'a Plugin) -> &'a str {
    match (plugin.origin, &*plugin.id) {
        (Origin::Recommended, "bots") => words.say(BOTS),
        (Origin::Recommended, "douane") => words.say(DOUANE),
        _ => &plugin.description,
    }
}

/// How much a word on a ground of its own weighs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Plain,
    Accent,
    Danger,
}

/// A few words of what an extension touches.
pub struct Chip {
    pub said: String,
    pub tone: Tone,
    /// As its manifest writes it.
    pub of: &'static str,
}

impl Chip {
    fn new(said: &str, tone: Tone) -> Self {
        Self { said: said.into(), tone, of: "" }
    }

    pub fn of(words: &Words, one: Permission) -> Self {
        let tone = if is_danger(one) { Tone::Danger } else { Tone::Plain };
        Self { said: words.say(permission(one).1).into(), tone, of: one.name() }
    }
}

/// Those of a card, the most telling first.
pub fn chips(words: &Words, plugin: &Plugin) -> Vec<Chip> {
    let mut chips = Vec::new();
    let mut add = |is: bool, text: Text, tone| chips.extend(is.then(|| Chip::new(words.say(text), tone)));
    let is_offered = plugin.origin == Origin::Recommended && plugin.version.is_none();
    add(is_offered, Text("Recommended", "Recommandée"), Tone::Accent);
    add(plugin.origin == Origin::Dev, DEV, Tone::Accent);
    let reaches = plugin.granted.as_ref().or(plugin.permissions.as_ref());
    chips.extend(reaches.into_iter().flatten().map(|one| Chip::of(words, *one)));
    let mut add = |is: bool, text: Text| chips.extend(is.then(|| Chip::new(words.say(text), Tone::Plain)));
    add(!plugin.pools.is_empty(), Text("Accounts", "Comptes"));
    if let Some(app) = &plugin.app {
        add(true, kind(app));
    }
    add(plugin.gateway.is_some(), GATEWAY);
    let runs = !plugin.commands.is_empty();
    let is_said = plugin.app.is_some() || plugin.gateway.is_some() || !plugin.pools.is_empty();
    add(runs && !is_said, Text("Program", "Programme"));
    let is_text = !runs && plugin.permissions.is_some() && plugin.adds.is_some();
    add(is_text && plugin.status == Status::Installed, Text("Text only", "Texte seul"));
    chips
}

/// The one line that a card has for how it does, and what is behind its `i`.
pub struct Stands {
    pub said: String,
    pub ink: Color32,
    pub why: String,
}

pub fn stands(words: &Words, theme: &Theme, plugin: &Plugin) -> Option<Stands> {
    let of = |said: String, ink, why: Option<&str>| Some(Stands { said, ink, why: why.unwrap_or_default().into() });
    let kept = |error: &Option<String>| error.as_deref().map(|error| words.kept(error));
    match plugin.status {
        Status::Installing => {
            let way = words.share(plugin.progress);
            let way = words.either(format!("{way}%"), format!("{way}\u{a0}%"));
            return of(format!("{} · {way}", words.say(INSTALLING)), theme.accent_text, None);
        }
        Status::Rejected => {
            let why = plugin.rejected.as_ref().map(|rejected| &*rejected.message);
            return of(words.say(REJECTED).into(), theme.danger, why);
        }
        Status::Error => return of(words.say(FAILED).into(), theme.danger, kept(&plugin.error).as_deref()),
        Status::NotInstalled | Status::Installed => {}
    }
    if has_files(plugin) && !plugin.enabled {
        return of(words.say(Text("Off", "Désactivée")).into(), theme.muted, Some(words.say(OFF)));
    }
    let fell = |what: Text, error: &Option<String>| {
        of(format!("{} · {}", words.say(what), words.say(CRASHED)), theme.danger, kept(error).as_deref())
    };
    match (&plugin.app, &plugin.gateway) {
        (Some(app), _) if app.status == AppStatus::Crashed => return fell(kind(app), &app.error),
        (_, Some(gateway)) if gateway.status == GatewayStatus::Crashed => return fell(GATEWAY, &gateway.error),
        _ => {}
    }
    newer(plugin).and_then(|newer| of(words.fill(AVAILABLE, format!("v{newer}")), theme.success, None))
}

pub const fn kind(app: &AppState) -> Text {
    match app.kind {
        AppKind::Desktop => DESKTOP,
        AppKind::Service => SERVICE,
    }
}

/// How the program of an extension does.
pub fn app(words: &Words, theme: &Theme, app: &AppState) -> (String, Color32) {
    match app.status {
        AppStatus::Running => (words.say(Text("Running", "En marche")).into(), theme.success),
        AppStatus::Starting => (words.say(Text("Starting again", "Redémarrage")).into(), theme.accent_text),
        AppStatus::Crashed => {
            (app.exit_code.map_or(words.say(CRASHED).into(), |code| words.fill(CRASHED_WITH, code)), theme.danger)
        }
        AppStatus::Unavailable => (words.say(Text("Unavailable", "Indisponible")).into(), theme.danger),
        AppStatus::Stopped => (halted(words, app.enabled || app.autostart), theme.faint),
    }
}

pub fn gateway(words: &Words, theme: &Theme, gateway: &GatewayState) -> (String, Color32) {
    match gateway.status {
        GatewayStatus::Running => {
            let (version, port) = (gateway.version.as_deref().unwrap_or_default(), gateway.port);
            let said =
                words.either(format!("{version} on 127.0.0.1:{port}"), format!("{version} sur 127.0.0.1:{port}"));
            (said.trim().into(), theme.success)
        }
        GatewayStatus::Starting => (words.say(Text("Starting", "Démarrage")).into(), theme.accent_text),
        GatewayStatus::Updating => (words.say(Text("Updating", "Mise à jour")).into(), theme.accent_text),
        GatewayStatus::Crashed => (words.say(CRASHED).into(), theme.danger),
        GatewayStatus::Stopped => (halted(words, gateway.enabled || gateway.autostart), theme.faint),
    }
}

fn halted(words: &Words, comes_back: bool) -> String {
    words.say(if comes_back { HALTED } else { HALTED_FOR_GOOD }).into()
}

/// What it adds, as agents and people call it.
pub fn adds(words: &Words, adds: &Adds) -> Vec<String> {
    let commands = adds.commands.iter().map(|name| format!("boite {name}"));
    let slashes = adds.slash_commands.iter().map(|name| format!("/{name}"));
    let mut all: Vec<_> = commands.chain(slashes).chain(adds.skills.iter().cloned()).collect();
    all.extend(adds.prompt.then(|| words.say(GUIDE).into()));
    all.extend(adds.ui.then(|| words.say(INTERFACE).into()));
    all
}

/// Which of them a page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    On,
    Off,
}

pub fn meets(plugin: &Plugin, sought: &str, filter: Filter) -> bool {
    // One that was refused is neither on nor off.
    let runs = has_files(plugin) && plugin.status != Status::Rejected;
    let is_kept = match filter {
        Filter::All => true,
        Filter::On => runs && plugin.enabled,
        Filter::Off => runs && !plugin.enabled,
    };
    let author = author(plugin).unwrap_or_default();
    let all = [&*plugin.name, &plugin.id, &plugin.description, &author].join(" ").to_lowercase();
    is_kept && sought.to_lowercase().split_whitespace().all(|word| all.contains(word))
}
