//! An extension from an address: what is written there, and what was read of it before anything is downloaded.

use super::{
    chips,
    consent::{Consent, bare, short},
    detail, labelled,
    told::{self, Chip, Tone},
};
use crate::{
    app::Order,
    ask::Ask,
    facts::{Fact, Mark},
    form::{Field, Form, TEXT_HEAD},
    pages::policy,
    sheet::Look,
    store::News,
    texts::{CANCEL, INSTALL_IT, PREVIEW, SOURCE, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    Problem,
    plugins::{Add, AddParams, Adds, Inspect, InspectParams, Manifest, Origin, Plugin, Preview, Rejected},
    policy::Rule,
};
use egui::{Key, Rect, pos2, vec2};
use serde_json::Value;

pub const ADD: Text = Text("Add from a git URL", "Ajouter depuis une URL git");
const ADD_ABOUT: Text = Text(
    "A git repository with a boite-plugin.json at its root: its https URL, any page of it, or owner/repo for GitHub. A page of a tag or branch picks that ref. Boite shows what it would download before installing anything.",
    "Un dépôt git avec un boite-plugin.json à sa racine\u{a0}: son URL https, n'importe quelle page du dépôt, ou owner/repo pour GitHub. La page d'un tag ou d'une branche choisit cette ref. Boite montre ce qu'il téléchargerait avant d'installer quoi que ce soit.",
);
const URL: Text = Text("Repository URL", "URL du dépôt");
const URL_HINT: &str = "https://github.com/owner/repo";
const AT: Text = Text("Branch, tag or commit", "Branche, tag ou commit");
const AT_HINT: Text = Text("Default branch", "Branche par défaut");
const INSPECTING: Text = Text("Reading", "Lecture en cours");
const NO_ADDRESS: Text = Text(
    "Enter the https address of a Git repository, or owner/repo for one on GitHub.",
    "Saisissez l'adresse https d'un dépôt Git, ou owner/repo pour un dépôt GitHub.",
);
const UNREACHABLE: Text = Text(
    "Boite could not read this repository. Check the address, and that the repository is public.",
    "Boite n'a pas pu lire ce dépôt. Vérifiez l'adresse, et que le dépôt est public.",
);
const TOO_LONG: Text = Text(
    "The repository took too long to answer. Try again in a moment.",
    "Le dépôt a mis trop de temps à répondre. Réessayez dans un instant.",
);
const NO_GIT: Text = Text(
    "Adding a plugin from an address needs Git on this machine. Install Git, then try again.",
    "Ajouter une extension depuis une adresse demande Git sur cette machine. Installez Git, puis réessayez.",
);
const AT_COMMIT: Text = Text("{} at {}", "{} au commit {}");
const REPLACES: Text = Text("Replaces", "Remplace");
const DOWNLOADS: Text = Text("Downloads", "Télécharge");
const RUNS: Text = Text("Runs", "Exécute");
const APP_ALL: Text = Text(
    "Opens a window of its own and gets full access to Boite through the owner token: it can read and drive every conversation, like this app.",
    "Ouvre sa propre fenêtre et obtient un accès complet à Boite grâce au jeton du propriétaire\u{a0}: elle peut lire et piloter chaque conversation, comme cette application.",
);
const APP_LISTED: Text = Text(
    "Opens a window of its own. It reaches Boite only through what the plugin may reach, listed here.",
    "Ouvre sa propre fenêtre. Elle n'atteint Boite qu'à travers ce que l'extension peut atteindre, listé ici.",
);
const GATEWAY_ABOUT: Text = Text(
    "Runs in the background on this machine, on a loopback port, with no access to Boite. The subscription proxy can point at it.",
    "Tourne en arrière-plan sur cette machine, sur un port local, sans accès à Boite. Le proxy d'abonnements peut pointer dessus.",
);
const TRUST: Text = Text(
    "This program runs as you on the machine hosting your core. Its permissions limit what it asks Boite, not what it reads or runs there, Boite's own files included. Install it only if you trust whoever publishes it.",
    "Ce programme tourne sous votre compte sur la machine qui héberge votre cœur. Ses permissions limitent ce qu'il demande à Boite, pas ce qu'il lit ou lance sur cette machine, fichiers de Boite compris. Ne l'installez que si vous faites confiance à qui le publie.",
);
const TRUST_TEXT: Text = Text(
    "This plugin runs no program. Its skills, guide lines and slash commands are text your agents read: install it only if you agree with what it tells them.",
    "Cette extension ne lance aucun programme. Ses compétences, lignes de guide et commandes slash sont du texte que vos agents lisent\u{a0}: ne l'installez que si vous êtes d'accord avec ce qu'elle leur dit.",
);
const REFUSED: Text = Text("Boite refused this plugin", "Boite a refusé cette extension");
const FILE: Text = Text("File", "Fichier");
const FIELD: Text = Text("Field", "Champ");
const EXPECTED: Text = Text("Expected", "Attendu");
const IS_RECOMMENDED: Text = Text(
    "{} is in the recommended plugins: install it with Install on its card below.",
    "{} fait partie des extensions recommandées\u{a0}: installez-la avec Installer sur sa carte ci-dessous.",
);
const NO_MANIFEST: Text = Text(
    "This repository has no boite-plugin.json at its root, so it is not a Boite plugin.",
    "Ce dépôt n'a pas de boite-plugin.json à sa racine\u{a0}: ce n'est pas une extension Boite.",
);

#[derive(Default)]
pub struct Adding {
    pub is_open: bool,
    /// It takes the keyboard as it opens.
    begins: bool,
    /// The button that opens it takes it back.
    pub ends: bool,
    /// What is written, which stays when the form is shut.
    written: (String, String),
    /// The address that was read last.
    asked: Option<Mark>,
    adds: Option<Mark>,
    refused: Option<String>,
}

/// Why a repository could not be read, in what its person can do about it.
fn reworded(words: &Words, mut problem: Problem) -> Problem {
    let of = |key: &str| problem.data.as_ref().and_then(|data| data.get(key)).and_then(Value::as_str);
    let text = match (of("field"), of("reason")) {
        (Some("url"), _) => NO_ADDRESS,
        (_, Some("unreachable")) => UNREACHABLE,
        (_, Some("timeout")) => TOO_LONG,
        (_, Some("gitMissing")) => NO_GIT,
        _ => return problem,
    };
    problem.message = words.say(text).into();
    problem
}

impl Adding {
    pub fn flip(&mut self) {
        let is_open = !self.is_open;
        let written = std::mem::take(&mut self.written);
        *self = Self { is_open, begins: is_open, ends: !is_open, written, ..Self::default() };
    }

    /// Opens on this one, and reads it.
    pub fn previews(&mut self, form: &mut Form, wanted: InspectParams) {
        [URL, AT].into_iter().for_each(|name| form.forget(form.view.set.words.say(name)));
        *self = Self { is_open: true, written: (wanted.url, wanted.at.unwrap_or_default()), ..Self::default() };
        self.look(form);
    }

    /// Hears what became of what was allowed. Says whether it is in the list now.
    pub fn settle(&mut self, form: &mut Form) -> bool {
        let Some(answer) = self.adds.and_then(|mark| form.view.store.facts.to::<Add>(mark)) else { return false };
        (self.adds, self.asked) = (None, None);
        self.refused = answer.as_ref().err().map(|reason| reason.to_string());
        if answer.is_ok() {
            let words = form.view.set.words;
            [URL, AT].into_iter().for_each(|name| form.forget(words.say(name)));
            self.written = Default::default();
        }
        answer.is_ok()
    }

    /// Draws the form with what was found. Gives what has to be allowed before it is installed.
    pub fn show(&mut self, form: &mut Form, all: &[Plugin]) -> Option<Consent> {
        let words = form.view.set.words;
        let lock = policy::lock(&form.view, &[Rule::PluginsInstall]);
        let (may, mut consent) = (lock.is_none(), None);
        form.about(words.say(ADD_ABOUT));
        form.lock(lock);
        let facts = &form.view.store.facts;
        let found = self.asked.and_then(|asked| facts.to::<Inspect>(asked));
        form.card(words.say(ADD), |form| {
            form.part("address", may, |form| self.address(form, found.is_none()));
            match (&self.refused, found) {
                (Some(reason), _) => form.remark(reason, form.view.set.theme.danger),
                (None, Some(Err(reason))) => form.remark(reason, form.view.set.theme.danger),
                (None, Some(Ok(preview))) => {
                    let leaves;
                    (consent, leaves) = found_there(form, preview, all, (may, self.adds.is_some()));
                    if leaves {
                        self.asked = None;
                    }
                }
                (None, None) => {}
            }
            form.ui.add_space(8.0);
        });
        consent
    }

    fn address(&mut self, form: &mut Form, waits: bool) {
        let words = form.view.set.words;
        let [url, at] = [URL, AT].map(|name| words.say(name));
        let is_in = form.has(url) || form.has(at);
        let [enter, escape] =
            [Key::Enter, Key::Escape].map(|key| is_in && form.ui.input(|input| input.key_pressed(key)));
        let waits = waits && self.asked.is_some();
        let does = words.say(if waits { INSPECTING } else { PREVIEW });
        let room = form.room(60.0);
        let (mut right, middle) = (room.right(), room.center().y + 2.0);
        let mut goes = enter;
        form.part("inspect", !self.written.0.trim().is_empty() && !waits, |form| {
            goes |= form.end(&mut right, middle, (None, does), Look::Outline).clicked();
        });
        let place = Rect::from_x_y_ranges(room.left()..=right - 4.0, middle - 18.0..=middle + 18.0);
        let first = place.with_max_x(place.right() - 168.0);
        let field = |hint| Field { hint, stays: true, ..Field::default() };
        form.write(first, url, &self.written.0, field(URL_HINT));
        form.write(place.with_min_x(first.right() + 8.0), at, &self.written.1, field(words.say(AT_HINT)));
        // What is shown is of the address it was read at.
        for (name, kept) in [(url, &mut self.written.0), (at, &mut self.written.1)] {
            if let Some(now) = form.held(name).filter(|now| *now != &**kept) {
                *kept = now.into();
                (self.asked, self.refused) = (None, None);
            }
        }
        if std::mem::take(&mut self.begins) {
            form.take(url);
        }
        if escape {
            self.flip();
        } else if goes && !waits && !self.written.0.trim().is_empty() {
            self.look(form);
        }
    }

    fn look(&mut self, form: &mut Form) {
        let (words, mark) = (form.view.set.words, Mark::next());
        let [url, at] = [&self.written.0, &self.written.1].map(|text| text.trim().to_string());
        let params = InspectParams { url, at: Some(at).filter(|at| !at.is_empty()) };
        (self.asked, self.refused) = (Some(mark), None);
        form.orders.push(Order::Ask(Ask::of::<Inspect>(params, move |answer| {
            News::Learned(Fact::of::<Inspect>(answer.map_err(|problem| reworded(words, problem))).to(mark))
        })));
    }

    /// Installs what was shown, once it was allowed.
    pub fn adds(&mut self, orders: &mut Vec<Order>, preview: &str, grants: Option<Value>) {
        let mark = Mark::next();
        self.adds = Some(mark);
        orders.push(Order::learn_to::<Add>(mark, AddParams { preview_id: preview.into(), grants }));
    }
}

/// Of the texts that have two places to fill.
pub fn at_commit(words: &Words, at: &str, commit: &str) -> String {
    words.say(AT_COMMIT).replacen("{}", at, 1).replacen("{}", short(commit), 1)
}

fn provider(form: &Form, id: &str) -> String {
    form.view.store.provider(id).map_or(id.into(), |provider| provider.name.clone())
}

/// What was read. Gives what it asks for once its person wants it, and whether they put it away.
fn found_there(
    form: &mut Form,
    preview: &Preview,
    all: &[Plugin],
    (may, goes): (bool, bool),
) -> (Option<Consent>, bool) {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    if let Some(manifest) = &preview.manifest {
        who(form, manifest);
    }
    if let Some(rejected) = &preview.rejected {
        refusal(form, rejected, plain(words, rejected, preview.manifest.as_ref(), all));
    }
    let source = &preview.source;
    let said = format!("{}\n{}", bare(&source.url), at_commit(words, &source.at, &source.commit));
    detail(form, words.say(SOURCE), &said, Face::Text);
    if let Some(version) = &preview.replaces {
        detail(form, words.say(REPLACES), &format!("v{version}"), Face::Text);
    }
    let manifest = preview.manifest.as_ref().filter(|_| preview.rejected.is_none());
    if let Some(manifest) = manifest {
        brings(form, preview, manifest);
        let is_text = manifest.schema == 2 && manifest.executable.is_none();
        form.remark(words.say(if is_text { TRUST_TEXT } else { TRUST }), theme.foreground);
    }
    let place = form.more(40.0);
    let (mut right, middle) = (place.right(), place.center().y);
    let mut consent = None;
    if let Some(manifest) = manifest {
        let does = words.fill(INSTALL_IT, &manifest.name);
        form.part("add", may && !goes, |form| {
            if form.end(&mut right, middle, (Some(icon::DOWNLOAD), &does), Look::Primary).clicked() {
                consent = Consent::add(preview);
            }
        });
    }
    let leaves = form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked();
    (consent, leaves)
}

fn who(form: &mut Form, manifest: &Manifest) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let wide = form.wide() - 44.0;
    let name = set.line(&*manifest.name, Theme::text(Face::Title, TEXT_HEAD, theme.foreground), wide - 90.0);
    let version = format!("v{}", manifest.version);
    let version = set.line(version, Theme::text(Face::Mono, TEXT_META - 1.0, theme.muted), 80.0);
    let about = set.text(&*manifest.description, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let tall = (name.size().y + about.size().y + 2.0).max(32.0);
    let place = form.more(tall + 14.0);
    let tile = Rect::from_min_size(place.min, vec2(32.0, 32.0));
    form.ui.painter().rect_filled(tile, RADIUS_MD, theme.active);
    let sign = set.icon(icon::PUZZLE, 16.0, theme.muted);
    form.ui.painter().galley(tile.center() - sign.size() / 2.0, sign, theme.muted);
    let at = pos2(tile.right() + 12.0, place.top());
    let (after, below) = (vec2(name.size().x + 6.0, 3.0), vec2(0.0, name.size().y + 2.0));
    form.read(at, name, theme.foreground);
    form.read(at + after, version, theme.muted);
    form.read(at + below, about, theme.muted);
}

/// What it downloads and runs, what it adds and what it reaches.
fn brings(form: &mut Form, preview: &Preview, manifest: &Manifest) {
    let words = form.view.set.words;
    let provides = &manifest.provides;
    if let Some(artifact) = &preview.artifact {
        detail(form, words.say(DOWNLOADS), &artifact.url, Face::Mono);
        detail(form, "SHA-256", &artifact.sha256, Face::Mono);
        detail(form, words.say(RUNS), &preview.commands.join("\n"), Face::Mono);
        if let Some(pools) = &provides.account_pools {
            let names: Vec<_> = pools.providers.iter().map(|id| provider(form, id)).collect();
            detail(form, words.say(super::runs::POOLS), &names.join(", "), Face::Text);
        }
        if provides.desktop_app.is_some() {
            let about = if manifest.schema == 2 { APP_LISTED } else { APP_ALL };
            detail(form, words.say(told::DESKTOP), words.say(about), Face::Text);
        }
        if provides.gateway.is_some() {
            detail(form, words.say(told::GATEWAY), words.say(GATEWAY_ABOUT), Face::Text);
        }
    }
    if manifest.schema != 2 {
        return;
    }
    let names = |all: &mut dyn Iterator<Item = &String>| all.cloned().collect();
    let adds = Adds {
        commands: names(&mut provides.commands.iter().flatten().map(|one| &one.name)),
        skills: names(&mut provides.skills.iter().flatten().map(|one| &one.name)),
        slash_commands: names(&mut provides.slash_commands.iter().flatten().map(|one| &one.name)),
        prompt: provides.prompt.is_some(),
        ui: provides.ui.is_some(),
    };
    super::brought(form, &adds);
    let reaches: Vec<_> = manifest.permissions.iter().flatten().map(|one| Chip::of(words, *one)).collect();
    if !reaches.is_empty() || manifest.executable.is_some() {
        labelled(form, super::gear::REACHES, super::gear::REACHES_ABOUT);
        let nothing = Chip { said: words.say(super::gear::REACHES_NOTHING).into(), tone: Tone::Plain, of: "" };
        chips(form, if reaches.is_empty() { std::slice::from_ref(&nothing) } else { &reaches });
    }
}

/// A refusal that a person can do something about, in one sentence.
fn plain(words: &Words, rejected: &Rejected, manifest: Option<&Manifest>, all: &[Plugin]) -> Option<String> {
    let is_it = |plugin: &&Plugin| {
        plugin.origin == Origin::Recommended && manifest.is_some_and(|manifest| manifest.id == plugin.id)
    };
    let offered = all.iter().find(is_it).filter(|_| rejected.field == "id");
    let none = (rejected.field == "(file)" && manifest.is_none()).then(|| words.say(NO_MANIFEST).into());
    offered.map(|plugin| words.fill(IS_RECOMMENDED, &plugin.name)).or(none)
}

/// Why its manifest is not taken: a sentence, or what its author has to mend.
pub fn refusal(form: &mut Form, rejected: &Rejected, plain: Option<String>) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let place = form.more(28.0);
    let sign = set.icon(icon::SHIELD_ALERT, 15.0, theme.danger);
    form.ui.painter().galley(place.min + vec2(0.0, 1.0), sign, theme.danger);
    let title = Theme::text(Face::Medium, TEXT_META, theme.danger);
    form.read(place.min + vec2(22.0, 0.0), set.line(set.words.say(REFUSED), title, place.width() - 22.0), theme.danger);
    if let Some(plain) = plain {
        return form.remark(&plain, theme.foreground);
    }
    detail(form, set.words.say(FILE), &rejected.file, Face::Mono);
    detail(form, set.words.say(FIELD), &rejected.field, Face::Mono);
    detail(form, set.words.say(EXPECTED), &rejected.expected, Face::Text);
}
