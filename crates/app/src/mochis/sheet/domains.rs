//! What a mochi that was made of others does, by the one that did it before: a card for each, which a person changes in
//! its place, and the rules that hold for them all.

mod common;

pub use common::common;

use super::{Here, What, new, routines};
use crate::{
    app::Order,
    ask::Ask,
    facts::Mark,
    form::{Field, Form, button, button_wide},
    order::State,
    pages::mcp::typed,
    portraits::{Portrait, Stand},
    sheet::Look,
    texts::{CANCEL, EDIT, MEMORY, ROUTINES, SAVE, Text, WEIGHS},
    theme::{Face, TEXT_META, Theme, icon},
    times::local,
    words::Words,
};
use api::{
    MochiId, Problem as Refusal,
    domains::{Domain, Domains, List, Problem, Save, SaveParams},
    mochis::MochiParams,
    routines::Routine,
};
use egui::{pos2, vec2};

const TITLE: Text = Text("Domains", "Domaines");
const ONE: Text = Text("1 domain, from the merge of {}", "1 domaine, venu du regroupement du {}");
const MANY: Text = Text("{} domains, from the merge of {}", "{} domaines, venus du regroupement du {}");
const ONE_ONCE: Text = Text("1 domain, from a merge", "1 domaine, venu d'un regroupement");
const MANY_ONCE: Text = Text("{} domains, from a merge", "{} domaines, venus d'un regroupement");
const FORMERLY: Text = Text("formerly {}", "ancien {}");
const NAME: Text = Text("Domain name", "Nom du domaine");
const INSTRUCTIONS: Text = Text("Rules of this domain", "Règles de ce domaine");
const RULES: Text = Text("Its brain rules", "Règles de son cerveau");
const RULES_HINT: Text = Text(
    "The AGENTS.md of {}, whole, as the merge kept it.",
    "L'AGENTS.md de {}, entier, tel que le regroupement l'a gardé.",
);
const OPEN_NOTEBOOK: Text = Text("Open the notebook", "Ouvrir le carnet");
const NO_ROUTINE: Text = Text("no routines", "aucune routine");
const CHANGED: Text = Text(
    "Its notebook changed since this card read it, so nothing was written. Reload to see it as it is now.",
    "Son carnet a changé depuis que cette carte l'a lu\u{a0}: rien n'a été écrit. Rechargez pour le voir tel qu'il est.",
);
const BUSY: Text = Text(
    "Its memory is being rewritten (a memory pass, a tidy or a move). Save again once that ends.",
    "Sa mémoire est en cours de réécriture (passe mémoire, rangement ou déplacement). Enregistrez à nouveau quand c'est fini.",
);
const SHAPE: Text = Text(
    "Its notebook no longer has the Role and Instructions sections a merge writes: this card cannot rewrite it.",
    "Son carnet n'a plus les sections Role et Instructions qu'écrit un regroupement\u{a0}: cette carte ne peut pas le réécrire.",
);
const MISSING: Text = Text(
    "Its notebook {} is missing: this card cannot write it.",
    "Son carnet {} est introuvable\u{a0}: cette carte ne peut pas l'écrire.",
);
const CLASH: Text = Text(
    "A field holds a heading of the notebook (\"{}\"). Remove that line.",
    "Un champ contient un titre du carnet («\u{a0}{}\u{a0}»). Retirez cette ligne.",
);
pub const ROLE_HINT: Text = Text(
    "One sentence. Each domain's detail is on its card, no longer in this line.",
    "Une phrase. Le détail de chaque domaine est sur sa carte, plus dans cette ligne.",
);
pub const DISCARDS: Text = Text(
    "Discard your changes? What you typed on a domain's card is lost.",
    "Abandonner vos modifications\u{a0}? Ce que vous avez saisi sur la carte d'un domaine sera perdu.",
);

/// Those that a person is changing.
#[derive(Default)]
pub struct Cards(Vec<Card>);

/// What they wrote of one, and the notebook as it was read.
struct Card {
    read: Domain,
    name: String,
    role: String,
    instructions: String,
    rules: String,
    sent: Option<Mark>,
    /// It is to be read again as soon as the core answers.
    reads: bool,
}

pub fn asks(id: MochiId) -> Ask {
    Ask::about::<List>(id, MochiParams { agent_id: id })
}

/// Whether the mochi in view was made of others.
pub fn is_merged(form: &Form) -> bool {
    form.view.store.facts.known::<List>().is_some_and(|all| !all.domains.is_empty())
}

pub fn show(form: &mut Form, here: &Here, cards: &mut Cards) {
    // A core that has no such list is one whose mochis are read as any other.
    let Some(all) = form.view.store.facts.known::<List>().filter(|all| !all.domains.is_empty()) else { return };
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let head = form.head(words.say(TITLE));
    form.end_words(&mut (head.right() - 20.0), head.center().y, (None, &counted(words, all)), theme.muted);
    form.card("", |form| {
        for domain in &all.domains {
            let routines = here.known.routines.iter();
            let own = |one: &&Routine| domain.entry.routine_ids.contains(&one.id.to_string());
            let routines: Vec<_> = routines.filter(own).collect();
            form.part(&domain.entry.notebook, true, |form| cards.one(form, here, domain, &routines));
        }
    });
}

impl Cards {
    /// Whether something would be lost with the page.
    pub fn is_written(&self) -> bool {
        self.0.iter().any(Card::is_written)
    }

    fn one(&mut self, form: &mut Form, here: &Here, domain: &Domain, routines: &[&Routine]) {
        let at = self.0.iter().position(|card| card.read.entry.notebook == domain.entry.notebook);
        face(form, here.profile.id, domain, routines);
        match at {
            Some(at) => {
                if self.0[at].show(form, here.profile.id, domain, routines) {
                    self.0.remove(at);
                }
            }
            None => {
                let words = form.view.set.words;
                let rect = form.more(44.0);
                let (mut left, middle) = (rect.left() + 30.0, rect.center().y - 4.0);
                if form.start(&mut left, middle, (Some(icon::PENCIL), words.say(EDIT)), Look::Bare).clicked() {
                    self.0.push(Card::of(domain));
                }
                if form.start(&mut left, middle, (Some(icon::BOOK), words.say(OPEN_NOTEBOOK)), Look::Bare).clicked() {
                    form.orders.push(Order::Mochi(Some(What::Brain(here.profile.id))));
                }
            }
        }
    }
}

/// Who did it, what it is called now and what it is for.
fn face(form: &mut Form, id: MochiId, domain: &Domain, routines: &[&Routine]) {
    const INSET: f32 = 40.0;
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let entry = &domain.entry;
    let count = match routines.len() {
        0 => words.say(NO_ROUTINE).into(),
        1 => words.either("1 routine".into(), "1 routine".into()),
        count => format!("{count} routines"),
    };
    let from = words.fill(FORMERLY, &entry.from);
    let about = [from, words.fill(WEIGHS, words.short(domain.characters as u64)), count].join(" · ");
    let problem = domain.problem.as_ref().map(|problem| match problem {
        Problem::Missing => Text("notebook missing", "carnet introuvable"),
        Problem::Shape => Text("notebook rewritten by hand", "carnet réécrit à la main"),
    });
    let wide = form.wide() - INSET;
    let small = |text: &str, ink| set.text(text, Theme::text(Face::Text, TEXT_META, ink), wide);
    let name = set.line(&entry.name, Theme::text(Face::Medium, crate::form::TEXT_HEAD, theme.foreground), wide);
    let mut lines = vec![(name, theme.foreground), (small(&about, theme.muted), theme.muted)];
    lines.extend(problem.map(|problem| (small(words.say(problem), theme.danger), theme.danger)));
    if !domain.role.trim().is_empty() {
        lines.push((small(&domain.role, theme.subtle), theme.subtle));
    }
    let tall: f32 = lines.iter().map(|(line, _)| line.size().y + 2.0).sum();
    let rect = form.room(tall + 20.0);
    // The mochi it was is known where they were merged. Elsewhere its face says enough.
    let id = entry.agent_id.as_ref().and_then(|id| id.parse().ok()).unwrap_or(id);
    let stand = Stand { state: State::Rests, asleep: false, lit: true, round: 13.0 };
    let middle = pos2(rect.left() + 13.0, rect.top() + 32.0);
    let asks = Portrait::of(id, &entry.from, &entry.avatar).show(form.ui, set, middle, stand);
    form.orders.extend(asks.map(Order::Portrait));
    let mut at = rect.min + vec2(INSET, 14.0);
    for (line, ink) in lines {
        let below = line.size().y + 2.0;
        form.read(at, line, ink);
        at.y += below;
    }
}

impl Card {
    fn of(domain: &Domain) -> Self {
        Self {
            name: domain.entry.name.clone(),
            role: domain.role.clone(),
            instructions: domain.instructions.clone(),
            rules: domain.rules.clone().unwrap_or_default(),
            read: domain.clone(),
            sent: None,
            reads: false,
        }
    }

    fn is_written(&self) -> bool {
        let read = &self.read;
        [&self.name, &self.role, &self.instructions] != [&read.entry.name, &read.role, &read.instructions]
            || read.rules.as_ref().is_some_and(|rules| *rules != self.rules)
    }

    /// Says whether it is over, once the core took it or the person let go of it.
    fn show(&mut self, form: &mut Form, id: MochiId, now: &Domain, routines: &[&Routine]) -> bool {
        let words = form.view.set.words;
        let fields = [NAME, new::ROLE, INSTRUCTIONS, RULES].map(|name| words.say(name));
        let facts = &form.view.store.facts;
        let answer = self.sent.and_then(|sent| facts.to::<Save>(sent));
        if matches!(answer, Some(Ok(_))) {
            forget(form);
            return true;
        }
        if self.reads && now.revision != self.read.revision {
            forget(form);
            *self = Self::of(now);
        }
        let goes = self.sent.is_some() && answer.is_none();
        form.part("fields", !goes, |form| {
            typed(form, fields[0], "", &mut self.name, Field { wide: 380.0, ..Field::default() });
            if self.read.role.contains('\n') {
                prose(form, fields[1], "", &mut self.role);
            } else {
                typed(form, fields[1], "", &mut self.role, Field { wide: 380.0, ..Field::default() });
            }
            prose(form, fields[2], "", &mut self.instructions);
            if self.read.rules.is_some() {
                prose(form, fields[3], &words.fill(RULES_HINT, &self.read.entry.from), &mut self.rules);
            }
        });
        let entry = &now.entry;
        let size = words.short(now.characters as u64);
        let notebook = match entry.parts.len() {
            0 => words
                .either(format!("notebook {} · {size}", entry.notebook), format!("carnet {} · {size}", entry.notebook)),
            more => words.either(
                format!("notebook {} in {} parts · {size}", entry.notebook, more + 1),
                format!("carnet {} en {} parties · {size}", entry.notebook, more + 1),
            ),
        };
        form.told(words.say(MEMORY), "", &notebook, 0.0);
        led(form, routines);
        // What changed there while it was written here is said before it is sent, too.
        let is_old = !goes && now.revision != self.read.revision;
        let refusal = self.sent.and_then(|sent| form.view.store.facts.refusal::<Save>(sent));
        let refusal = refusal.map(|refusal| why(words, refusal, entry));
        let (said, reloads) = match (self.clash(), refusal) {
            _ if is_old => (Some(words.say(CHANGED).into()), true),
            (Some(line), _) => (Some(words.fill(CLASH, line)), false),
            (None, Some((said, reloads))) => (Some(said), reloads),
            (None, None) => (None, false),
        };
        said.iter().for_each(|said: &String| form.remark(said, form.view.set.theme.danger));
        self.ends(form, id, (goes, reloads))
    }

    /// What ends it. Says whether the person let go of it.
    fn ends(&mut self, form: &mut Form, id: MochiId, (goes, reloads): (bool, bool)) -> bool {
        let words = form.view.set.words;
        let set = form.view.set;
        let does = [words.say(SAVE), words.say(CANCEL)];
        let rect = form.more(56.0);
        let mut left = rect.left();
        let mut place = |name: &str| {
            let wide = button_wide(set, name);
            let place = egui::Rect::from_min_size(pos2(left, rect.top() + 8.0), vec2(wide, 36.0));
            left += wide + 8.0;
            place
        };
        let (saves, cancels) = (place(does[0]), place(does[1]));
        let may = !goes && !reloads && !self.name.trim().is_empty() && self.clash().is_none();
        let mut ui = form.ui.new_child(egui::UiBuilder::new().max_rect(saves).id_salt("saves"));
        if !may {
            ui.disable();
        }
        if button(&ui, set, saves, ("", does[0]), Look::Primary) {
            let mark = Mark::next();
            (self.sent, self.reads) = (Some(mark), false);
            form.orders.push(Order::learn_to::<Save>(mark, self.params(id)));
        }
        if reloads && !self.reads {
            let mut after = left;
            if form.start_sure(
                &mut after,
                saves.center().y,
                icon::REFRESH,
                ("", words.say(Text("Reload", "Recharger"))),
            ) {
                (self.reads, self.sent) = (true, None);
                form.orders.push(Order::Ask(asks(id)));
            }
        }
        let leaves = button(form.ui, set, cancels, ("", does[1]), Look::Bare);
        if leaves {
            forget(form);
        }
        leaves
    }

    fn params(&self, agent_id: MochiId) -> SaveParams {
        SaveParams {
            agent_id,
            notebook: self.read.entry.notebook.clone(),
            expected_revision: self.read.revision.clone(),
            name: self.name.trim().into(),
            role: self.role.clone(),
            instructions: self.instructions.clone(),
            rules: self.read.rules.is_some().then(|| self.rules.clone()),
        }
    }

    /// A line that the notebook would take for one of its headings.
    fn clash(&self) -> Option<&str> {
        let is_end = |line: &&str| ["## Brain rules", "## Memory"].contains(line);
        let role = self.role.lines().map(str::trim_end).find(|line| *line == "## Instructions" || is_end(line));
        let rules = if self.read.rules.is_some() { &*self.rules } else { "" };
        role.or_else(|| self.instructions.lines().chain(rules.lines()).map(str::trim_end).find(is_end))
    }
}

/// Lets go of what is in the fields of a card, where they are drawn.
fn forget(form: &mut Form) {
    let words = form.view.set.words;
    form.part("fields", true, |form| {
        [NAME, new::ROLE, INSTRUCTIONS, RULES].iter().for_each(|name| form.forget(words.say(*name)));
    });
}

/// Its routines, each of which leads to its line further on the page.
fn led(form: &mut Form, routines: &[&Routine]) {
    let (set, words) = (form.view.set, form.view.set.words);
    let none = if routines.is_empty() { words.say(NO_ROUTINE) } else { "" };
    form.told(words.say(ROUTINES), "", none, 0.0);
    if routines.is_empty() {
        return;
    }
    form.inset(|form| {
        for routine in routines {
            let called = routines::title(words, routine);
            let name = words.either(format!("Show the routine {called}"), format!("Voir la routine {called}"));
            let wide = button_wide(set, called).min(form.ui.available_width());
            let place = form.ui.allocate_exact_size(vec2(wide, 32.0), egui::Sense::hover()).0;
            let id = form.ui.scope_id().with(("routine", routine.id));
            let pressed = crate::sheet::press(form.ui, id, place, &name, Look::Bare, set.theme);
            let said = set.line(called, Theme::text(Face::Text, TEXT_META, set.theme.accent_text), wide - 16.0);
            form.ui.painter().galley(place.center() - said.size() / 2.0, said, set.theme.accent_text);
            if pressed.clicked() {
                routines::go_to(form, routine.id);
            }
        }
    });
}

/// The text of a page of a card.
fn prose(form: &mut Form, name: &str, about: &str, text: &mut String) {
    let written = form.prose(name, about, text, "");
    if let Some(now) = written.or_else(|| form.held(name).map(Into::into)) {
        *text = now;
    }
}

/// What a refusal says to a person, and whether to read the notebook again is the way out.
fn why(words: &Words, refusal: &Refusal, entry: &api::domains::Entry) -> (String, bool) {
    let data = refusal.data.clone().unwrap_or_default();
    let count = |field: &str| words.grouped(data[field].as_u64().unwrap_or_default());
    match data["reason"].as_str() {
        Some("changed") => (words.say(CHANGED).into(), true),
        Some("busy") => (words.say(BUSY).into(), false),
        Some("missing") => (words.fill(MISSING, &entry.notebook), true),
        Some("shape") => (words.say(SHAPE).into(), true),
        Some("full") => {
            let (long, max) = (count("characters"), count("max"));
            let said = words.either(
                format!("Too long: {long} characters for the {max} its notebook holds. Shorten a field."),
                format!(
                    "Trop long\u{a0}: {long} caractères pour les {max} que tient son carnet. Raccourcissez un champ."
                ),
            );
            (said, false)
        }
        _ => (words.kept(&refusal.message), false),
    }
}

/// How many there are, and since when.
fn counted(words: &Words, all: &Domains) -> String {
    let count = all.domains.len();
    match all.at.map(|at| words.date(local(at))) {
        Some(day) if count == 1 => words.fill(ONE, day),
        Some(day) => words.say(MANY).replacen("{}", &count.to_string(), 1).replacen("{}", &day.to_string(), 1),
        None if count == 1 => words.say(ONE_ONCE).into(),
        None => words.fill(MANY_ONCE, count),
    }
}
