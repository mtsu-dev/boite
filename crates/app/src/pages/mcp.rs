//! The servers that give agents more tools: those that are there with how the last test of one went, the form of one,
//! and those that many have.

mod edit;
mod entry;
pub mod signs;
pub mod told;

use super::policy;
use crate::{
    app::Order,
    facts::Mark,
    form::{Form, PAD, TEXT_HEAD, button_wide, switch},
    sheet::{Look, icon_button},
    texts::{ADD, ALL_PROJECTS, CANCEL, EDIT, REMOVE, TEST, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    ById,
    mcp::{List, Listed, Preset, Probe, Save, Scope, Server, Test, Toggle, ToggleParams, Way},
    policy::Rule,
};
use edit::Edit;
use egui::{Rect, StrokeKind, pos2, vec2};
pub use entry::typed;
use std::collections::HashMap;

const INTRO: Text = Text(
    "An MCP server gives the agents on this machine new tools, such as reading a folder or a service's data. Add one from the catalog below, or your own.",
    "Un serveur MCP donne de nouveaux outils aux agents de cette machine, comme lire un dossier ou les données d'un service. Ajoutez-en un depuis le catalogue ci-dessous, ou le vôtre.",
);
pub const INSTALLED: Text = Text("Installed servers", "Serveurs installés");
const EMPTY: Text = Text(
    "No servers installed. Add one from the Server catalog below.",
    "Aucun serveur installé. Ajoutez-en un depuis le Catalogue de serveurs ci-dessous.",
);
pub const CATALOG: Text = Text("Server catalog", "Catalogue de serveurs");
const ADD_CUSTOM: Text = Text("Add custom server", "Ajouter un serveur personnalisé");
const DOCS: Text = Text("Documentation", "Documentation");
const SOMEWHERE: Text = Text("Projects: {}", "Projets\u{a0}: {}");
const GONE: Text = Text("Unavailable project", "Projet indisponible");
pub const TESTING: Text = Text("Testing", "Test en cours");
const BLOCKED: Text = Text(
    "This machine's policy blocks managed MCP connections and tests.",
    "La politique de cette machine bloque les connexions et les tests des serveurs MCP gérés.",
);
const TOOLS: Text = Text("{} tools", "{} outils");
const ONE_TOOL: Text = Text("1 tool", "1 outil");

/// A card of the catalog is no narrower.
const NARROWEST: f32 = 260.0;

#[derive(Default)]
pub struct Servers {
    /// The last test of each.
    tests: HashMap<String, Mark>,
    /// The one that is being written.
    edit: Option<Edit>,
    /// What a person registered at each for Boite, until it is sent.
    clients: HashMap<String, (String, String)>,
    /// Of when all of this is: it goes with the page, as the answers do.
    age: u64,
}

impl Servers {
    pub fn show(&mut self, form: &mut Form) {
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        let facts = &form.view.store.facts;
        if self.age != facts.age {
            *self = Self { age: facts.age, ..Self::default() };
            form.written.clear();
        }
        // The core took what was written.
        if self.edit.as_ref().is_some_and(|edit| edit.sent) && facts.known::<Save>().is_some() {
            let saved = facts.known::<Save>().filter(|_| self.edit.as_ref().is_some_and(Edit::is_new));
            self.shut(form);
            // One that cannot work says so without a press.
            if let Some(saved) = saved.filter(|saved| saved.enabled && !signs::has(saved)) {
                self.test(form, saved);
            }
        }
        let all = match facts.of::<List>() {
            None => return form.card("", |form| form.wait()),
            Some(Err(reason)) => return form.card("", |form| form.note(reason, theme.danger)),
            Some(Ok(all)) => all,
        };
        // From the edge of the cards, as wide as they are.
        let intro = Theme::text(Face::Text, TEXT_META, theme.subtle);
        let intro = form.view.set.text(words.say(INTRO), intro, form.ui.available_width());
        let rect = form.more(intro.size().y + 14.0);
        form.read(rect.min - vec2(PAD, 0.0), intro, theme.subtle);
        if policy::forbids(form.view.store, Rule::Mcp) {
            form.card("", blocked);
        }
        let goal = form.goal.take();
        form.card("", |form| {
            form.goal = goal;
            let head = form.heading(words.say(INSTALLED));
            let (mut right, middle) = (head.right() + 10.0, head.center().y);
            if form.end(&mut right, middle, (Some(icon::PLUS), words.say(ADD_CUSTOM)), Look::Bare).clicked() {
                self.write(form, Edit::default());
            }
            if all.servers.is_empty() {
                form.note(words.say(EMPTY), theme.muted);
            }
            for server in &all.servers {
                form.part(&server.id, true, |form| self.one(form, all, server));
            }
        });
        if let Some(edit) = &mut self.edit
            && edit.show(form, all)
        {
            self.shut(form);
        }
        form.card("", |form| {
            form.goal = goal;
            form.heading(words.say(CATALOG));
            form.nearer(12.0, |form| {
                form.framed();
                form.cells(all.presets.len(), (NARROWEST, 3, false), |form, nth| {
                    self.preset(form, all, &all.presets[nth]);
                });
            });
        });
    }

    /// What was typed in one form is not to be in another: it may be a key.
    fn shut(&mut self, form: &mut Form) {
        self.edit = None;
        form.written.clear();
        form.orders.push(Order::Unlearn(|facts| facts.forget::<Save>()));
    }

    fn write(&mut self, form: &mut Form, edit: Edit) {
        self.shut(form);
        self.edit = Some(edit);
    }

    fn one(&mut self, form: &mut Form, all: &Listed, server: &Server) {
        let set = form.view.set;
        let rect = form.room(74.0);
        let tile = Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(36.0, 36.0));
        form.ui.painter().rect_filled(tile, RADIUS_SM, set.theme.surface_2);
        let sign = set.icon(sign(&server.id), 18.0, set.theme.subtle);
        form.ui.painter().galley(tile.center() - sign.size() / 2.0, sign, set.theme.subtle);
        Self::names(form, server, rect.with_min_x(tile.right() + 10.0).with_max_x(rect.right() - 64.0));
        if switch(form.ui, set, rect.right_center() - vec2(24.0, 0.0), &server.name, server.enabled) {
            let params = ToggleParams { id: server.id.clone(), enabled: !server.enabled };
            form.orders.push(Order::change::<Toggle>(params));
        }
        signs::show(form, server, self.clients.entry(server.id.clone()).or_default());
        self.acts(form, server);
        let test = self.tests.get(&server.id);
        match test.and_then(|test| form.view.store.facts.to::<Test>(*test)) {
            Some(Ok(probe)) if probe.ok => tools(form, probe),
            Some(Ok(probe)) => form.note(&told::failure(set.words, server, probe), set.theme.danger),
            Some(Err(reason)) => form.note(reason, set.theme.danger),
            None if test.is_none() && all.missing.contains(&server.id) => {
                form.note(&told::missing(set.words, server, server.enabled), set.theme.danger);
            }
            None => {}
        }
    }

    /// What it is called, how it is reached and by whom, and what it is.
    fn names(form: &Form, server: &Server, place: Rect) {
        let (set, theme) = (form.view.set, form.view.set.theme);
        // The arguments and the headers may hold a key, so they are said nowhere.
        let (way, target) = match &server.way {
            Way::Stdio { command, .. } => ("stdio", command),
            Way::Http { url, .. } => ("HTTP", url),
        };
        let name = set.line(&server.name, Theme::text(Face::Medium, TEXT_HEAD, theme.foreground), place.width());
        let small = |text: &str, face| set.line(text, Theme::text(face, TEXT_META, theme.subtle), place.width() - 80.0);
        let (way, scope, target) =
            (small(way, Face::Text), small(&reach(form, server), Face::Text), small(target, Face::Mono));
        let tall = name.size().y + way.size().y + target.size().y + 4.0;
        let mut at = pos2(place.left(), place.center().y - tall / 2.0);
        let below = name.size().y + 1.0;
        form.read(at, name, theme.foreground);
        at.y += below;
        let chip = Rect::from_min_size(at, way.size() + vec2(12.0, 1.0));
        form.ui.painter().rect(chip, RADIUS_SM, theme.surface_2, Theme::hairline(theme.border), StrokeKind::Inside);
        form.read(at + vec2(6.0, 0.0), way, theme.subtle);
        form.read(pos2(chip.right() + 8.0, at.y), scope, theme.subtle);
        at.y += chip.height() + 2.0;
        form.read(at, target, theme.subtle);
    }

    /// Asks for a test. The answer of one that was given up is of a mark that nobody reads.
    fn test(&mut self, form: &mut Form, server: &Server) {
        let test = Mark::next();
        self.tests.insert(server.id.clone(), test);
        form.orders.push(Order::learn_to::<Test>(test, ById { id: server.id.clone() }));
    }

    /// Test, edit and remove, under the server.
    fn acts(&mut self, form: &mut Form, server: &Server) {
        let words = form.view.set.words;
        let facts = &form.view.store.facts;
        let is_tested = self.tests.get(&server.id).is_some_and(|test| facts.to::<Test>(*test).is_none());
        let rect = form.more(44.0);
        let (mut left, middle) = (rect.left() + 36.0, rect.center().y - 4.0);
        let test = if is_tested { (None, words.say(TESTING)) } else { (Some(icon::PLAY), words.say(TEST)) };
        if form.start(&mut left, middle, test, Look::Bare).clicked() && !is_tested {
            self.test(form, server);
        }
        if is_tested && form.start(&mut left, middle, (Some(icon::CLOSE), words.say(CANCEL)), Look::Bare).clicked() {
            self.tests.remove(&server.id);
        }
        if form.start(&mut left, middle, (Some(icon::PENCIL), words.say(EDIT)), Look::Bare).clicked() {
            self.write(form, Edit::of(server));
        }
        if form.start_sure(&mut left, middle, icon::TRASH, (&server.id, words.say(REMOVE))) {
            form.orders.push(Order::change::<api::mcp::Remove>(ById { id: server.id.clone() }));
        }
    }

    /// One that many have, with what it needs on this machine.
    fn preset(&mut self, form: &mut Form, all: &Listed, preset: &Preset) {
        let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
        let small = |text: &str, wide| set.text(text, Theme::text(Face::Text, TEXT_META, theme.subtle), wide);
        let button_wide = button_wide(set, words.say(ADD));
        let wide = form.wide() + 20.0 - 28.0 - button_wide - 8.0;
        let name = set.line(&preset.name, Theme::text(Face::Title, TEXT_BODY, theme.foreground), wide);
        let about = small(told::about(words, preset), wide);
        let needs = told::needs(words, preset).map(|needs| small(&needs, wide));
        let tall = name.size().y + about.size().y + needs.as_ref().map_or(0.0, |needs| needs.size().y + 4.0);
        let rect = form.room((tall + 22.0).max(80.0)).expand2(vec2(10.0, 0.0));
        let sign = set.icon(sign(&preset.id), 18.0, theme.subtle);
        let mut at = rect.min + vec2(0.0, 11.0);
        form.ui.painter().galley(at + vec2(0.0, 1.0), sign, theme.subtle);
        at.x += 28.0;
        for (text, ink, after) in
            [(Some(name), theme.foreground, 0.0), (Some(about), theme.subtle, 4.0), (needs, theme.subtle, 0.0)]
        {
            let Some(text) = text else { continue };
            let below = text.size().y + after;
            form.read(at, text, ink);
            at.y += below;
        }
        let (mut right, middle) = (rect.right() + 4.0, rect.top() + 24.0);
        if form.end(&mut right, middle, (Some(icon::PLUS), words.say(ADD)), Look::Bare).clicked() {
            self.write(form, Edit::from(preset, all));
        }
        let docs = pos2(rect.right() - 8.0, middle + 32.0);
        let name = format!("{} {}", words.say(DOCS), preset.name);
        if icon_button(form.ui, set, docs, icon::OUT, 14.0, &name, true) {
            form.orders.push(Order::Visit(preset.docs_url.clone()));
        }
    }
}

/// The policy of the machine lets none be used.
pub fn blocked(form: &mut Form) {
    form.lock(policy::lock(&form.view, &[Rule::Mcp]));
    form.told(form.view.set.words.say(BLOCKED), "", "", 0.0);
}

/// What a server is about, by its name in the catalog, which one that was added keeps.
pub fn sign(id: &str) -> char {
    match id.trim_end_matches(|letter: char| letter.is_ascii_digit() || letter == '-') {
        "filesystem" => icon::FOLDER,
        "github" => icon::BRANCH,
        "context" | "context7" => icon::BOOK,
        "postgresql" => icon::DATABASE,
        "playwright" => icon::TELESCOPE,
        "fetch" => icon::CLOUD,
        "linear" => icon::LIST_CHECKS,
        "notion" => icon::FILE_TEXT,
        "sentry" => icon::BUG,
        "gmail" => icon::MAIL,
        "stripe" => icon::CREDIT_CARD,
        "supabase" => icon::LAYERS,
        _ => icon::PLUG,
    }
}

/// The projects that have a server.
fn reach(form: &Form, server: &Server) -> String {
    let (words, store) = (form.view.set.words, form.view.store);
    if server.scope == Scope::Global {
        return words.say(ALL_PROJECTS).into();
    }
    let name = |id| store.project(id).map_or(words.say(GONE), |project| &project.name);
    let names: Vec<_> = server.project_ids.iter().map(|id| name(*id)).collect();
    words.fill(SOMEWHERE, names.join(", "))
}

fn tools(form: &mut Form, probe: &Probe) {
    let words = form.view.set.words;
    let count = if probe.tools.len() == 1 { words.say(ONE_TOOL).into() } else { words.fill(TOOLS, probe.tools.len()) };
    if form.unfold(&format!("{count} · {} ms", probe.latency_ms)) {
        for tool in &probe.tools {
            form.told(&tool.name, "", tool.description.as_deref().unwrap_or_default(), 0.0);
        }
    }
}
