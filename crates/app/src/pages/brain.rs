//! The folder of instructions and skills that a person shares with every agent: how to connect one, what is shared of
//! it and with whom, when it is brought up to date, and what is in it. `BrainPage.svelte` shows the same.

mod catalog;
mod links;

use super::worktrees::{Found, choose};
use crate::{
    app::Order,
    ask::Ask,
    facts::{Fact, Mark},
    form::{CONTROL, Field, Form, PAD, button, button_wide, hand, keep},
    sheet::Look,
    store::News,
    texts::{CANCEL, DISCONNECT, SAVE, Text, WORKING_WORD},
    theme::{Face, RADIUS_MD, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::{
    Empty, Method,
    brain::{Config, Configure, Get, Git, LinkSkills, Status, Sync},
};
use egui::{Id, Rect, pos2, vec2};
use std::sync::PoisonError;

pub const CONNECT: Text = Text("Connect your brain", "Connectez votre cerveau");
const CONNECT_HINT: Text = Text(
    "Choose the folder with your instructions and skills: an AGENTS.md at its top, and a skills/<name>/SKILL.md for each skill.",
    "Choisissez le dossier de vos instructions et compétences\u{a0}: un AGENTS.md à sa racine, et un skills/<nom>/SKILL.md par compétence.",
);
const GUIDE: Text = Text("How to set up a brain folder", "Comment préparer un dossier de cerveau");
const GUIDE_PAGE: &str = "https://github.com/mtsu-dev/boite/blob/main/docs/brain.md";
const FOLDER: Text = Text("Brain folder", "Dossier du cerveau");
const FOLDER_HINT: Text = Text("Folder path", "Chemin du dossier");
const BROWSE: Text = Text("Browse", "Parcourir");
const SAVE_FOLDER: Text = Text("Connect folder", "Connecter le dossier");
const CHANGE: Text = Text("Change folder", "Changer de dossier");
const MISSING: Text = Text(
    "This folder does not exist or cannot be read on this machine.",
    "Ce dossier n'existe pas ou n'est pas lisible sur cette machine.",
);
const NOT_WHOLE: Text = Text(
    "Enter the full path of the folder, from the root of the disk.",
    "Saisissez le chemin complet du dossier, depuis la racine du disque.",
);
const SYNC: Text = Text("Synchronize", "Synchroniser");
const DIRTY: Text =
    Text("Commit your changes in Git before syncing.", "Enregistrez vos changements dans Git avant de synchroniser.");
const NO_GIT: Text = Text(
    "This folder is not a Git checkout, so Synchronize is off. Use a Git checkout with an upstream branch to sync between computers.",
    "Ce dossier n'est pas un dépôt Git\u{a0}: Synchroniser reste désactivé. Utilisez un dépôt Git avec une branche distante pour synchroniser entre PC.",
);
const NO_UPSTREAM: Text = Text(
    "Set an upstream branch in Git to enable sync.",
    "Configurez une branche distante dans Git pour activer la synchro.",
);
const LAST: Text = Text("Last synchronized {}", "Dernière synchro {}");
const NEVER: Text = Text("Not synchronized yet", "Pas encore synchronisé");
const SHARE: Text = Text("Share instructions automatically", "Partager les instructions automatiquement");
const SHARE_HINT: Text = Text(
    "Adds instructions and the skill catalog to each turn. Manual /skill commands stay available while the folder is connected.",
    "Ajoute les instructions et le catalogue de compétences à chaque tour. Les commandes /skill restent disponibles tant que le dossier est connecté.",
);
const GLOBAL: Text = Text("Global AGENTS.md", "AGENTS.md global");
const GLOBAL_HINT: Text = Text(
    "Uses this brain in every project, including outside Boite. Existing files are backed up and restored when disabled.",
    "Ce cerveau s'applique à tous les projets, même hors de Boite. Les fichiers existants sont sauvegardés puis restaurés à la désactivation.",
);
const BOITE_GUIDE: Text = Text("Boite guide", "Guide Boite");
const BOITE_GUIDE_HINT: Text = Text(
    "A note after AGENTS.md when an agent session starts: the boite command and the panel. About 300 tokens.",
    "Une note après AGENTS.md au début d'une session d'agent\u{a0}: la commande boite et le panneau. Environ 300 jetons.",
);
const NEEDS_SHARE: Text = Text(
    "Turn on Share instructions automatically to change this.",
    "Activez Partager les instructions automatiquement pour modifier ce réglage.",
);
const PULL: Text = Text("Pull automatically", "Pull automatique");
const AT_START: Text = Text("At startup", "Au démarrage");
const PERIODIC: Text = Text("Periodically", "À intervalle régulier");
const EVERY: Text = Text("Pull interval in minutes", "Intervalle du pull en minutes");
const EVERY_HINT: Text =
    Text("Choose a whole number from 1 to 1440 minutes.", "Un nombre entier entre 1 et 1440 minutes.");
const MINUTES: Text = Text("min", "min");
const DETAILS: Text = Text("Sync details", "Détails de la synchro");
/// How often it is brought up to date once a person wants it from time to time.
const FIRST_EVERY: u32 = 15;

/// What a person has in hand on the page.
#[derive(Clone, Default)]
struct Hand {
    /// The field of the folder is open in the card of the one that is connected.
    edits: bool,
    /// What was asked last, until the core answers, and whether it was about which folder it is.
    sent: Option<(Mark, bool)>,
    /// Why the core did not do it.
    refused: Option<String>,
    /// The same, when it is the folder in the field.
    wrong: Option<Text>,
    /// The folder that was chosen in the window of the system.
    found: Found,
    /// Which part of the folder is shown.
    kind: usize,
}

impl Hand {
    fn send<M: Method<Params: Clone + std::marker::Sync, Answer = Status>>(
        &mut self,
        form: &mut Form,
        params: M::Params,
        moves: bool,
    ) {
        let mark = Mark::next();
        // What it is now comes with the answer: asked for after it, it could be that of before.
        form.orders.push(Order::Ask(Ask::of::<M>(params, move |answer| match answer {
            Ok(status) => News::Handed(mark, true, Box::new(News::Learned(Fact::of::<Get>(Ok(status))))),
            Err(why) => News::Learned(Fact::of::<M>(Err(why)).to(mark)),
        })));
        (self.sent, self.refused, self.wrong) = (Some((mark, moves)), None, None);
    }

    fn configure(&mut self, form: &mut Form, config: Config) {
        self.send::<Configure>(form, config, false);
    }

    /// What became of the last thing that was asked.
    fn hear(&mut self, form: &mut Form) {
        let (Some((mark, moves)), facts) = (self.sent, &form.view.store.facts) else { return };
        if facts.taken(mark) == Some(true) {
            self.sent = None;
            if moves {
                self.edits = false;
                form.forget(form.view.set.words.say(FOLDER));
            }
            return;
        }
        let refused = facts.to::<Configure>(mark).and_then(Result::err);
        let refused = refused.or_else(|| facts.to::<Sync>(mark)?.err());
        let Some(why) = refused.or_else(|| facts.to::<LinkSkills>(mark)?.err()) else { return };
        self.sent = None;
        if moves && why.contains("brain.path") {
            self.wrong = Some(if why.contains("absolute") { NOT_WHOLE } else { MISSING });
        } else {
            self.refused = Some(why.into());
        }
    }
}

pub fn show(form: &mut Form) {
    let (store, danger, id) = (form.view.store, form.view.set.theme.danger, Id::unique("brain"));
    let mut mine: Hand = hand(form.ui.ctx(), store, id);
    mine.hear(form);
    match store.facts.of::<Get>() {
        None => form.card("", |form| form.wait()),
        Some(Err(reason)) => form.card("", |form| form.note(reason, danger)),
        Some(Ok(status)) => {
            if let Some(path) = &status.config.path {
                connected(form, &mut mine, status, path);
            } else {
                form.card("", |form| connects(form, &mut mine, status));
            }
        }
    }
    keep(form.ui.ctx(), store, id, mine);
}

/// The card where there is no folder yet: what one is for, and the field that names it.
fn connects(form: &mut Form, mine: &mut Hand, status: &Status) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let sign = set.icon(icon::BRAIN, 32.0, theme.foreground);
    let title = set.line(words.say(CONNECT), Theme::text(Face::Title, TEXT_TITLE, theme.foreground), form.wide());
    let said = set.text(words.say(CONNECT_HINT), Theme::text(Face::Text, TEXT_META, theme.muted), form.wide());
    let rect = form.room(20.0 + 32.0 + 16.0 + title.size().y + 6.0 + said.size().y + 4.0);
    let at = rect.min + vec2(0.0, 20.0);
    form.ui.painter().galley(at, sign, theme.foreground);
    let at = at + vec2(0.0, 48.0);
    let below = at + vec2(0.0, title.size().y + 6.0);
    form.read(at, title, theme.foreground);
    form.read(below, said, theme.muted);
    let place = form.more(32.0);
    // Its words begin where the others do.
    let mut left = place.left() - 13.0;
    if form.start(&mut left, place.center().y - 2.0, (None, words.say(GUIDE)), Look::Link).clicked() {
        form.orders.push(Order::Visit(GUIDE_PAGE.into()));
    }
    links::help(form, mine, status);
    for why in status.links.iter().filter_map(|link| link.error.as_ref()) {
        form.remark(why, theme.danger);
    }
    folder(form, mine, status);
    says_refusal(form, mine);
}

fn says_refusal(form: &mut Form, mine: &Hand) {
    if let Some(refused) = &mine.refused {
        form.note(refused, form.view.set.theme.danger);
    }
}

/// The field of the folder, and the buttons that connect it or let it go.
fn folder(form: &mut Form, mine: &mut Hand, status: &Status) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let (name, browse) = (words.say(FOLDER), words.say(BROWSE));
    let now = status.config.path.as_deref().unwrap_or_default();
    if let Some(found) = mine.found.lock().unwrap_or_else(PoisonError::into_inner).take() {
        form.put_back(name, found.to_string_lossy().into());
    }
    let (wide, ends) = (324.0, button_wide(set, browse) + 20.0);
    let rect = form.line(name, "", wide + 8.0 + ends);
    // On a phone it has what its button leaves.
    let wide = wide.min(rect.width() - 8.0 - ends);
    let place = Rect::from_min_size(pos2(rect.left(), rect.center().y - CONTROL / 2.0), vec2(wide, CONTROL));
    let look = Field { hint: words.say(FOLDER_HINT), stays: true, ..Field::default() };
    let before = form.held(name).map(str::to_string);
    let mut goes = form.write(place, name, now, look).is_some();
    if form.held(name) != before.as_deref() {
        mine.wrong = None;
    }
    let place = Rect::from_min_max(pos2(place.right() + 8.0, rect.top()), rect.max);
    // The window of the system shows the folders of this computer.
    if !form.view.store.afar && button(form.ui, set, place, (name, browse), Look::Outline) {
        form.orders.push(choose(&mine.found));
    }
    if let Some(wrong) = mine.wrong {
        form.remark(words.say(wrong), theme.danger);
    }
    let path = form.held(name).unwrap_or(now).trim().to_string();
    let rect = form.more(CONTROL + 20.0);
    let middle = rect.top() + CONTROL / 2.0;
    let mut left = rect.left();
    let does = words.say(if now.is_empty() { SAVE_FOLDER } else { SAVE });
    let may = mine.sent.is_none();
    form.part("connect", may && !path.is_empty(), |form| {
        let look = if path.is_empty() { Look::Outline } else { Look::Primary };
        goes |= form.start(&mut left, middle, (None, does), look).clicked();
    });
    if goes && may && !path.is_empty() {
        // A first folder is shared at once.
        let enabled = now.is_empty() || status.config.enabled;
        mine.send::<Configure>(form, Config { path: Some(path), enabled, ..status.config.clone() }, true);
    }
    let lets_go = !now.is_empty() && form.start(&mut left, middle, (None, words.say(DISCONNECT)), Look::Bare).clicked();
    if lets_go && may {
        mine.send::<Configure>(form, Config { path: None, enabled: false, ..status.config.clone() }, true);
    }
}

/// The cards of the folder that is connected.
fn connected(form: &mut Form, mine: &mut Hand, status: &Status, path: &str) {
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|name| !name.is_empty());
    form.card(name.unwrap_or(path), |form| {
        head(form, mine, status, path);
        if mine.edits {
            folder(form, mine, status);
        }
        state(form, status);
        says_refusal(form, mine);
        shares(form, mine, status);
    });
    if status.config.auto_pull.is_some() || status.git.as_ref().is_some_and(|git| git.upstream.is_some()) {
        form.card(form.view.set.words.say(PULL), |form| pulls(form, mine, &status.config));
    }
    catalog::show(form, mine, status);
    if let Some(git) = &status.git {
        details(form, git);
    }
}

/// Where the folder is, and what brings it up to date.
fn head(form: &mut Form, mine: &mut Hand, status: &Status, path: &str) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let rect = form.room(68.0);
    let middle = rect.center().y + 4.0;
    let mark = Rect::from_center_size(pos2(rect.left() + 22.0, middle), vec2(44.0, 44.0));
    form.ui.painter().rect_filled(mark, RADIUS_MD, theme.surface_2);
    let sign = set.icon(icon::BRAIN, 24.0, theme.foreground);
    form.ui.painter().galley(mark.center() - sign.size() / 2.0, sign, theme.foreground);
    let (mut right, busy) = (rect.right(), mine.sent.is_some());
    let may = !busy && status.git.as_ref().is_some_and(|git| git.upstream.is_some() && !git.dirty);
    form.part("sync", may, |form| {
        let does = words.say(if busy { WORKING_WORD } else { SYNC });
        if form.end(&mut right, middle, (Some(icon::REFRESH), does), Look::Primary).clicked() {
            mine.send::<Sync>(form, Empty {}, false);
        }
    });
    let does = words.say(if mine.edits { CANCEL } else { CHANGE });
    if form.end(&mut right, middle, (None, does), Look::Bare).clicked() {
        mine.edits = !mine.edits;
        form.forget(words.say(FOLDER));
        if mine.edits {
            form.take(words.say(FOLDER));
        }
    }
    let left = mark.right() + 14.0;
    let said = set.line(path, Theme::text(Face::Mono, TEXT_META, theme.muted), right - left - 8.0);
    form.read(pos2(left, middle - said.size().y / 2.0), said, theme.muted);
}

/// Whether it is up to date, or what keeps it from being so.
fn state(form: &mut Form, status: &Status) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let (said, ink) = match &status.git {
        Some(git) if git.dirty => (words.say(DIRTY).into(), theme.live),
        None => (words.say(NO_GIT).into(), theme.muted),
        Some(git) if git.upstream.is_none() => (words.say(NO_UPSTREAM).into(), theme.muted),
        Some(git) if git.ahead > 0 || git.behind > 0 => (counts(form, git), theme.muted),
        Some(_) => {
            let last = status.last_sync.map(|last| words.fill(LAST, words.moment(last)));
            (last.unwrap_or_else(|| words.say(NEVER).into()), theme.muted)
        }
    };
    form.remark(&said, ink);
}

fn counts(form: &Form, git: &Git) -> String {
    let (ahead, behind) = (git.ahead, git.behind);
    form.view
        .set
        .words
        .either(format!("{ahead} to send, {behind} to receive"), format!("{ahead} à envoyer, {behind} à recevoir"))
}

/// What agents are told of it, in Boite and outside.
fn shares(form: &mut Form, mine: &mut Hand, status: &Status) {
    let (words, now, may) = (form.view.set.words, &status.config, mine.sent.is_none());
    form.part("share", may, |form| {
        form.about(words.say(SHARE_HINT));
        if form.switch(words.say(SHARE), "", now.enabled) {
            mine.configure(form, Config { enabled: !now.enabled, ..now.clone() });
        }
    });
    let under = if now.enabled { "" } else { words.say(NEEDS_SHARE) };
    form.part("global", may && now.enabled, |form| {
        let is_on = now.global_instructions == Some(true);
        form.about(words.say(GLOBAL_HINT));
        if form.switch(words.say(GLOBAL), under, is_on) {
            mine.configure(form, Config { global_instructions: Some(!is_on), ..now.clone() });
        }
    });
    links::help(form, mine, status);
    links::show(form, status);
    links::skills(form, mine, status);
    form.part("guide", may && now.enabled, |form| {
        let is_on = now.boite_guide != Some(false);
        form.about(words.say(BOITE_GUIDE_HINT));
        if form.switch(words.say(BOITE_GUIDE), under, is_on) {
            mine.configure(form, Config { boite_guide: Some(!is_on), ..now.clone() });
        }
    });
}

/// When the core brings it up to date by itself.
fn pulls(form: &mut Form, mine: &mut Hand, now: &Config) {
    let words = form.view.set.words;
    let pull = now.auto_pull.unwrap_or_default();
    let mut next = pull;
    form.part("pull", mine.sent.is_none(), |form| {
        if form.switch(words.say(AT_START), "", pull.on_startup) {
            next.on_startup = !pull.on_startup;
        }
        if form.switch(words.say(PERIODIC), "", pull.interval_minutes > 0) {
            next.interval_minutes = if pull.interval_minutes > 0 { 0 } else { FIRST_EVERY };
        }
        if pull.interval_minutes > 0 {
            let look = Field { wide: 78.0, unit: words.say(MINUTES), ..Field::default() };
            let written = form.field(words.say(EVERY), "", &pull.interval_minutes.to_string(), look);
            if let Some(written) = written {
                match written.trim().parse().ok().filter(|minutes| (1..=1440).contains(minutes)) {
                    // The press that left the field may have been on the switch over it.
                    Some(minutes) if next.interval_minutes == pull.interval_minutes => next.interval_minutes = minutes,
                    Some(_) => {}
                    None => mine.refused = Some(words.say(EVERY_HINT).into()),
                }
            }
        }
    });
    if next != pull {
        mine.configure(form, Config { auto_pull: Some(next), ..now.clone() });
    }
}

/// The branch of the folder and the one it follows, for who wants to know.
fn details(form: &mut Form, git: &Git) {
    let words = form.view.set.words;
    form.bare(|form| {
        if form.unfold(words.say(DETAILS)) {
            let branch = git.branch.as_deref().unwrap_or("HEAD");
            let to = git.upstream.as_ref().map_or_else(|| branch.into(), |upstream| format!("{branch} → {upstream}"));
            form.fact(&to, &counts(form, git));
        }
    });
    form.ui.add_space(PAD);
}
