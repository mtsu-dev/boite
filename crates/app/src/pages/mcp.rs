//! The servers that give agents more tools: those that are there with how the last test of one went, the form of one,
//! and those that many have.

mod edit;
mod entry;
pub mod signs;
mod told;

use crate::{
    app::Order,
    form::{Form, button, button_wide, sure_button, sure_wide, switch},
    sheet::Look,
    texts::Text,
};
use api::mcp::{List, Listed, Preset, Probe, Save, Scope, Server, ServerParams, Test, Toggle, ToggleParams, Way};
use edit::Edit;
use egui::{Rect, vec2};
pub use entry::typed;

const INTRO: Text = Text(
    "An MCP server gives the agents on this machine new tools, such as reading a folder or a service's data. Add one from the catalog below, or your own.",
    "Un serveur MCP donne de nouveaux outils aux agents de cette machine, comme lire un dossier ou les données d'un service. Ajoutez-en un depuis le catalogue ci-dessous, ou le vôtre.",
);
const INSTALLED: Text = Text("Installed servers", "Serveurs installés");
const EMPTY: Text = Text(
    "No servers installed. Add one from the Server catalog below.",
    "Aucun serveur installé. Ajoutez-en un depuis le Catalogue de serveurs ci-dessous.",
);
const CATALOG: Text = Text("Server catalog", "Catalogue de serveurs");
const ADD_CUSTOM: Text = Text("Add custom server", "Ajouter un serveur personnalisé");
const ADD: Text = Text("Add", "Ajouter");
const DOCS: Text = Text("Documentation", "Documentation");
const EVERYWHERE: Text = Text("All projects", "Tous les projets");
const SOMEWHERE: Text = Text("Projects: {}", "Projets\u{a0}: {}");
const GONE: Text = Text("Unavailable project", "Projet indisponible");
const TEST: Text = Text("Test", "Tester");
const TESTING: Text = Text("Testing", "Test en cours");
const EDIT: Text = Text("Edit", "Modifier");
const REMOVE: Text = Text("Remove", "Supprimer");
const TOOLS: Text = Text("{} tools", "{} outils");
const ONE_TOOL: Text = Text("1 tool", "1 outil");

#[derive(Default)]
pub struct Servers {
    /// The one that the answer of a test is about.
    tested: Option<String>,
    /// The one that is being written.
    edit: Option<Edit>,
    /// What a person registered at one for Boite, until it is sent.
    client: (String, String),
}

impl Servers {
    pub fn show(&mut self, form: &mut Form) {
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        let facts = &form.view.store.facts;
        // The core took what was written.
        if self.edit.as_ref().is_some_and(|edit| edit.sent) && facts.known::<Save>().is_some() {
            self.shut(form);
        }
        let all = match facts.of::<List>() {
            None => return form.card("", |form| form.wait()),
            Some(Err(reason)) => return form.card("", |form| form.note(reason, theme.danger)),
            Some(Ok(all)) => all,
        };
        form.card("", |form| form.note(words.say(INTRO), theme.muted));
        form.card(words.say(INSTALLED), |form| {
            if all.servers.is_empty() {
                form.note(words.say(EMPTY), theme.muted);
            }
            for server in &all.servers {
                form.part(&server.id, true, |form| self.one(form, all, server));
            }
            if form.button("", "", words.say(ADD_CUSTOM), Look::Outline) {
                self.write(form, Edit::default());
            }
        });
        if let Some(edit) = &mut self.edit
            && edit.show(form, all)
        {
            self.shut(form);
        }
        form.card(words.say(CATALOG), |form| all.presets.iter().for_each(|preset| self.preset(form, all, preset)));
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
        // The arguments and the headers may hold a key, so they are said nowhere.
        let (way, target) = match &server.way {
            Way::Stdio { command, .. } => ("stdio", command),
            Way::Http { url, .. } => ("HTTP", url),
        };
        let under = [way, &reach(form, server), target].join(" · ");
        let rect = form.told(&server.name, "", &under, 48.0);
        if switch(form.ui, set, rect.center(), &server.name, server.enabled) {
            let params = ToggleParams { id: server.id.clone(), enabled: !server.enabled };
            form.orders.push(Order::change::<Toggle>(params));
        }
        signs::show(form, server, &mut self.client);
        self.acts(form, server);
        let is_tested = self.tested.as_ref() == Some(&server.id);
        match form.view.store.facts.of::<Test>().filter(|_| is_tested) {
            Some(Ok(probe)) if probe.ok => tools(form, probe),
            Some(Ok(probe)) => form.note(&told::failure(set.words, server, probe), set.theme.danger),
            Some(Err(reason)) => form.note(reason, set.theme.danger),
            None if !is_tested && all.missing.contains(&server.id) => {
                form.note(&told::missing(set.words, server, server.enabled), set.theme.danger);
            }
            None => {}
        }
    }

    /// Test, edit and remove, under the server. Its id tells them from those of another: its name may change under a click.
    fn acts(&mut self, form: &mut Form, server: &Server) {
        let (set, words) = (form.view.set, form.view.set.words);
        // One at a time: the answer of a test does not say which server it is about.
        let is_busy = self.tested.is_some() && form.view.store.facts.of::<Test>().is_none();
        let test = if is_busy && self.tested.as_ref() == Some(&server.id) { TESTING } else { TEST };
        let last = sure_wide(form.ui, set, (&server.id, words.say(REMOVE)));
        let sizes = [button_wide(set, words.say(test)), button_wide(set, words.say(EDIT)), last];
        let mut place = form.line("", "", sizes.iter().sum::<f32>() + 16.0);
        let mut next = |wide: f32| {
            let one = Rect::from_min_size(place.min, vec2(wide, place.height()));
            place.min.x += wide + 8.0;
            one
        };
        let (first, second, third) = (next(sizes[0]), next(sizes[1]), next(sizes[2]));
        if button(form.ui, set, first, (&server.id, words.say(test)), Look::Bare) && !is_busy {
            self.tested = Some(server.id.clone());
            form.orders.push(Order::Unlearn(|facts| facts.forget::<Test>()));
            form.orders.push(Order::learn::<Test>(ServerParams { id: server.id.clone() }));
        }
        if button(form.ui, set, second, (&server.id, words.say(EDIT)), Look::Bare) {
            self.write(form, Edit::of(server));
        }
        if sure_button(form.ui, set, third, (&server.id, words.say(REMOVE))) {
            form.orders.push(Order::change::<api::mcp::Remove>(ServerParams { id: server.id.clone() }));
        }
    }

    /// One that many have, with what it needs on this machine.
    fn preset(&mut self, form: &mut Form, all: &Listed, preset: &Preset) {
        let (set, words) = (form.view.set, form.view.set.words);
        let under = [Some(told::about(words, preset)), told::needs(words, preset)];
        let under = under.into_iter().flatten().collect::<Vec<_>>().join(" ");
        let sizes = [button_wide(set, words.say(DOCS)), button_wide(set, words.say(ADD))];
        let place = form.told(&preset.name, "", &under, sizes[0] + sizes[1] + 8.0);
        let (docs, add) = place.split_left_right_at_x(place.left() + sizes[0] + 4.0);
        if button(form.ui, set, docs.with_max_x(docs.right() - 4.0), (&preset.name, words.say(DOCS)), Look::Bare) {
            form.orders.push(Order::Visit(preset.docs_url.clone()));
        }
        if button(form.ui, set, add.with_min_x(add.left() + 4.0), (&preset.name, words.say(ADD)), Look::Outline) {
            self.write(form, Edit::from(preset, all));
        }
    }
}

/// The projects that have a server.
fn reach(form: &Form, server: &Server) -> String {
    let (words, store) = (form.view.set.words, form.view.store);
    if server.scope == Scope::Global {
        return words.say(EVERYWHERE).into();
    }
    let name = |id| store.project(id).map_or(words.say(GONE), |project| &project.name);
    let names: Vec<_> = server.project_ids.iter().map(|id| name(*id)).collect();
    words.fill(SOMEWHERE, names.join(", "))
}

fn tools(form: &mut Form, probe: &Probe) {
    let words = form.view.set.words;
    let count = if probe.tools.len() == 1 { words.say(ONE_TOOL).into() } else { words.fill(TOOLS, probe.tools.len()) };
    let names: Vec<_> = probe.tools.iter().map(|tool| &*tool.name).collect();
    form.told(&format!("{count} · {} ms", probe.latency_ms), "", &names.join(", "), 0.0);
}
