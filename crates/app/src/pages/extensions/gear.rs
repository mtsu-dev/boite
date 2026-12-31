//! What is behind the gear of an extension: its settings, what it may reach, and what its card leaves out.

use super::{
    Acts,
    add::{at_commit, refusal},
    brought, card, chips,
    consent::{Consent, bare},
    dialog, head,
    runs::{self, Logins},
    set::Drafts,
    told::{self, Chip},
};
use crate::{
    app::Order,
    facts::Mark,
    form::{Form, button_wide},
    pages::{accounts, versions},
    sheet::Look,
    texts::{CLOSE, EDIT, LOOKS, SETTINGS, Text},
    theme::{Face, TEXT_META, Theme, icon},
    tip,
    words::Words,
};
use api::{
    ById,
    plugins::{Origin, Plugin, Status, Uninstall, Updates},
};
use egui::{Id, Sense, pos2, vec2};

const SETTINGS_ABOUT: Text = Text(
    "The plugin declares these settings in its manifest. Boite draws them the same way for every plugin and keeps the values on this machine.",
    "L'extension déclare ces réglages dans son manifeste. Boite les dessine de la même façon pour toutes et garde les valeurs sur cette machine.",
);
const RIGHTS: Text = Text("Authorizations", "Autorisations");
const RIGHTS_ABOUT: Text = Text(
    "What the plugin's own token can call in Boite. Edit takes one back or gives it again; the plugin gets a new token and its program restarts.",
    "Ce que le jeton de l'extension peut appeler dans Boite. Modifier en retire ou en rend une\u{a0}; l'extension reçoit un nouveau jeton et son programme redémarre.",
);
const OWNER: Text = Text(
    "The owner token: everything this app can do",
    "Le jeton propriétaire\u{a0}: tout ce que cette app peut faire",
);
pub const REACHES: Text = Text("Reaches", "Atteint");
pub const REACHES_NOTHING: Text = Text("Nothing in Boite", "Rien dans Boite");
pub const REACHES_ABOUT: Text = Text(
    "What the plugin's own token can call in Boite. Boite never hands it the owner token, but its program runs as you and can read your files.",
    "Ce que le jeton propre de l'extension peut appeler dans Boite. Boite ne lui donne jamais le jeton du propriétaire, mais son programme tourne sous votre compte et peut lire vos fichiers.",
);
const DEV_ABOUT: Text = Text(
    "Runs from this folder, read again on every use: an edit applies on the next run. Remove it with boite plugin dev --remove {}.",
    "Tourne depuis ce dossier, relu à chaque usage\u{a0}: une modification s'applique au prochain lancement. Retirez-la avec boite plugin dev --remove {}.",
);
const UP_TO_DATE: Text = Text("Up to date · checked {}", "À jour · vérifiée {}");
const FOUND: Text = Text("Found at {}, {} · checked {}", "Trouvée sur {}, {} · vérifiée {}");
const IGNORED: Text = Text("Not offered: {}", "Pas proposée\u{a0}: {}");
const UNREAD: Text = Text(
    "Could not check for updates: {}. Boite tries again later.",
    "Impossible de rechercher les mises à jour\u{a0}: {}. Boite réessaiera plus tard.",
);
const GOES: Text = Text(
    "Deletes the plugin's folder in Boite's data directory. What the program saved elsewhere, such as its saved logins, stays where it is.",
    "Supprime le dossier de l'extension dans le répertoire de données de Boite. Ce que le programme a enregistré ailleurs, ses logins par exemple, reste en place.",
);
const GATEWAY_GOES: Text = Text(
    "Deletes the program in Boite's data directory. Its sign-ins, settings and database stay in {}, ready for the next install.",
    "Supprime le programme du dossier de données de Boite. Ses connexions, ses réglages et sa base restent dans {}, prêts pour la prochaine installation.",
);

const WIDE: f32 = 560.0;

/// The dialog of one extension.
pub struct Gear {
    pub id: String,
    pub logins: Logins,
    drafts: Drafts,
    /// Its uninstall, after which there is nothing left to show.
    leaves: Option<Mark>,
}

/// What the last look at where it comes from found.
fn updates(words: &Words, updates: &Updates, looks: bool) -> String {
    if updates.checking || looks {
        return words.say(LOOKS).into();
    }
    if let Some(error) = &updates.error {
        return words.fill(UNREAD, words.kept(error).trim_end_matches('.'));
    }
    if let Some(next) = &updates.available {
        let place = at_commit(words, &updates.source.at, &next.commit);
        let parts = [bare(&updates.source.url).to_string(), place, words.ago(next.checked_at)];
        return parts.iter().fold(words.say(FOUND).to_string(), |said, part| said.replacen("{}", part, 1));
    }
    let up = updates.checked_at.map(|at| words.fill(UP_TO_DATE, words.ago(at))).unwrap_or_default();
    updates.ignored.as_ref().map_or(up, |reason| words.fill(IGNORED, words.kept(reason)))
}

impl Gear {
    pub fn new(orders: &mut Vec<Order>, plugin: &Plugin) -> Self {
        let mut logins = Logins::default();
        if plugin.enabled && plugin.status == Status::Installed && !plugin.pools.is_empty() {
            logins.ask(orders, &plugin.id, false);
        }
        Self { id: plugin.id.clone(), logins, drafts: Drafts::default(), leaves: None }
    }

    /// Draws it. Says whether it stays.
    pub fn show(
        &mut self,
        form: &mut Form,
        plugin: &Plugin,
        (acts, looks): (&mut Acts, &mut Acts),
        consent: &mut Option<Consent>,
    ) -> bool {
        let facts = &form.view.store.facts;
        match self.leaves.and_then(|mark| facts.to::<Uninstall>(mark)) {
            Some(Ok(_)) => return false,
            Some(Err(_)) => self.leaves = None,
            None => {}
        }
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        let may = !acts.is_busy(&plugin.id);
        dialog(form, (Id::unique("what is behind a gear"), WIDE), |form| {
            let author = told::author(plugin).map(|author| words.fill(card::BY, author));
            let under: Vec<_> = [Some(card::version(plugin)), author].into_iter().flatten().collect();
            if head(form, (icon::PUZZLE, &plugin.name, under.join(" · ").trim_matches([' ', '·']))) {
                return false;
            }
            form.bare(|form| {
                let about = told::about(words, plugin);
                if !about.is_empty() {
                    form.remark(about, theme.muted);
                }
                if let Some(refused) = acts.refusal(&plugin.id) {
                    form.remark(refused, theme.danger);
                }
            });
            if !plugin.settings.is_empty() {
                form.part("settings", may && told::has_files(plugin), |form| {
                    form.bare(|form| {
                        title(form, SETTINGS);
                        self.drafts.show(form, plugin);
                    });
                });
            }
            form.bare(|form| rights(form, plugin, may, consent));
            form.ui.add_space(8.0);
            form.bare(|form| {
                source(form, plugin);
                self.updates(form, plugin, (looks, may));
                if told::has_files(plugin) && !plugin.enabled {
                    form.remark(words.say(told::OFF), theme.muted);
                }
                if let Some(adds) = plugin.adds.as_ref().filter(|_| plugin.status == Status::Installed) {
                    brought(form, adds);
                }
                if let Some(error) = &plugin.error {
                    form.remark(&words.kept(error), theme.danger);
                }
                if let Some(rejected) = &plugin.rejected {
                    refusal(form, rejected, None);
                }
            });
            if plugin.status == Status::Installed && plugin.enabled {
                form.part("runs", may, |form| {
                    form.bare(|form| {
                        runs::show(form, plugin, acts);
                        if !plugin.pools.is_empty() {
                            runs::pools(form, plugin, &mut self.logins, acts);
                        }
                    });
                });
            }
            self.foot(form, plugin, acts, may)
        })
    }

    fn updates(&self, form: &mut Form, plugin: &Plugin, (looks, may): (&mut Acts, bool)) {
        let Some(known) = &plugin.updates else { return };
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        let is_looking = known.checking || looks.is_busy(&plugin.id);
        let said = updates(words, known, is_looking);
        if !said.is_empty() {
            form.remark(&said, theme.muted);
        }
        if let Some(refused) = looks.refusal(&plugin.id) {
            form.remark(refused, theme.danger);
        }
        if plugin.status == Status::Installing {
            return;
        }
        let place = form.more(40.0);
        form.part("looks", may && !is_looking, |form| {
            let what = (Some(icon::REFRESH), words.say(versions::LOOK));
            if form.start(&mut (place.left() - 10.0), place.top() + 16.0, what, Look::Bare).clicked() {
                let params = api::plugins::CheckParams { id: Some(plugin.id.clone()) };
                looks.ask::<api::plugins::CheckUpdates>(form.orders, &plugin.id, params);
            }
        });
    }

    /// The way out, and that of the extension itself.
    fn foot(&mut self, form: &mut Form, plugin: &Plugin, acts: &mut Acts, may: bool) -> bool {
        let (set, words) = (form.view.set, form.view.set.words);
        form.ui.add_space(8.0);
        let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 34.0), Sense::hover()).0;
        let (mut left, middle) = (place.left() - 10.0, place.center().y);
        let (mut right, mut under) = (place.right(), middle);
        // One of a folder is not ours to delete.
        let is_ours = told::has_files(plugin) && plugin.origin != Origin::Dev;
        if is_ours && plugin.status != Status::Installing {
            let name = words.say(accounts::UNINSTALL);
            // The way out goes under it before it asks: nothing moves under a second press.
            if left + form.sure_room(name) + tip::ROOM > right - button_wide(set, words.say(CLOSE)) {
                let next = form.ui.allocate_exact_size(place.size(), Sense::hover()).0;
                (right, under) = (next.right(), next.center().y);
            }
            form.part("leaves", may, |form| {
                if form.start_sure(&mut left, middle, icon::TRASH, (&plugin.name, name)) {
                    let id = plugin.id.clone();
                    self.leaves = Some(acts.ask::<Uninstall>(form.orders, &plugin.id, ById { id }));
                }
                let about = plugin.gateway.as_ref().map(|gateway| words.fill(GATEWAY_GOES, &gateway.data_dir));
                let about = about.unwrap_or_else(|| words.say(GOES).into());
                tip::show(form.ui, set, pos2(left - 6.0, middle), name, &[("", &about)]);
            });
        }
        !form.end(&mut right, under, (None, words.say(CLOSE)), Look::Outline).clicked()
    }
}

/// The name of what comes next in a dialog.
pub fn title(form: &mut Form, name: Text) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let place = form.more(30.0);
    let said =
        form.view.set.line(words.say(name), Theme::text(Face::Title, TEXT_META, theme.foreground), place.width());
    let (at, after) = (place.min + vec2(0.0, 6.0), said.size() * vec2(1.0, 0.5));
    form.read(at, said, theme.foreground);
    if name == SETTINGS {
        let about = [("", words.say(SETTINGS_ABOUT))];
        tip::show(form.ui, form.view.set, at + after, words.say(name), &about);
    }
}

/// What it reaches, and the way to take some of it back.
fn rights(form: &mut Form, plugin: &Plugin, may: bool, consent: &mut Option<Consent>) {
    let words = form.view.set.words;
    form.about(words.say(RIGHTS_ABOUT));
    if told::has_all(plugin) {
        form.line(words.say(RIGHTS), words.say(OWNER), 0.0);
        return;
    }
    let Some(asked) = &plugin.permissions else { return };
    let granted = plugin.granted.as_ref().unwrap_or(asked);
    let about = if granted.is_empty() { words.say(REACHES_NOTHING) } else { "" };
    let edits = Consent::edit(plugin);
    form.part("rights", true, |form| {
        if edits.is_none() || !may {
            form.line(words.say(RIGHTS), about, 0.0);
        } else if form.button(words.say(RIGHTS), about, words.say(EDIT), Look::Outline) {
            *consent = edits;
        }
    });
    let granted: Vec<_> = granted.iter().map(|one| Chip::of(words, *one)).collect();
    chips(form, &granted);
}

/// Where it comes from.
fn source(form: &mut Form, plugin: &Plugin) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let address = plugin.source.as_ref().map(|source| &source.url).or(plugin.homepage.as_ref());
    if let Some(address) = address {
        let place = form.more(34.0);
        let (mut left, middle) = (place.left() - 10.0, place.center().y);
        let what = (Some(icon::OUT), bare(address));
        if form.start_in(&mut left, (middle, place.width() - 30.0), what, Look::Bare).clicked() {
            form.orders.push(Order::Visit(plugin.homepage.as_ref().unwrap_or(address).clone()));
        }
        if let Some(source) = &plugin.source {
            let at = at_commit(words, &source.at, &source.commit);
            let look = Theme::text(Face::Mono, TEXT_META, theme.muted);
            let whole = set.line(at.as_str(), look.clone(), f32::INFINITY);
            if whole.size().x <= place.right() - left {
                form.read(pos2(left, middle - whole.size().y / 2.0), whole, theme.muted);
            } else {
                let under = form.more(28.0);
                form.read(under.min, set.line(at, look, under.width()), theme.muted);
            }
        }
    }
    if let Some(folder) = plugin.dev_path.as_ref().filter(|_| plugin.origin == Origin::Dev) {
        let place = form.more(28.0);
        let said = set.line(folder, Theme::text(Face::Mono, TEXT_META, theme.muted), place.width() - tip::ROOM);
        let after = said.size() * vec2(1.0, 0.5);
        form.read(place.min, said, theme.muted);
        let about = words.fill(DEV_ABOUT, &plugin.id);
        tip::show(form.ui, set, place.min + after, words.say(told::DEV), &[("", &about)]);
    }
}
