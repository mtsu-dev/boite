//! The servers of the machine that a mochi may use: what each lets it read and write, and its own switch.

use super::Here;
use crate::{
    app::Order,
    facts::Mark,
    form::{Form, button_wide, switch},
    pages::{
        Page,
        mcp::{self, signs, told},
        policy,
    },
    sheet::Look,
    texts::{CONNECTORS, TEST, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    ById,
    mcp::{Connect, ConnectParams, Connector, Connectors, Server, Test, Tool, Way},
    policy::Rule,
};
use std::collections::HashMap;

const HINT: Text = Text(
    "The MCP servers on this machine that {} can use. A change applies from its next message.",
    "Les serveurs MCP de cette machine que {} peut utiliser. Un changement compte à partir de son prochain message.",
);
const LETS: Text = Text("Let {} use {}", "Autoriser {} à utiliser {}");
const READS: Text = Text("Reads", "Lit");
const WRITES: Text = Text("Writes", "Écrit");
const UNTESTED: Text = Text("Test it to see what it can do.", "Testez-le pour voir ce qu'il sait faire.");
const NO_TOOLS: Text = Text("No tools.", "Aucun outil.");
const OFF: Text = Text(
    "Turned off for every conversation. Turn it back on in All connectors.",
    "Désactivé pour toutes les conversations. Réactivez-le dans Tous les connecteurs.",
);
const ALL: Text = Text("All connectors", "Tous les connecteurs");
const EMPTY: Text = Text(
    "No connectors on this machine yet. Add one in All connectors.",
    "Aucun connecteur sur cette machine. Ajoutez-en un dans Tous les connecteurs.",
);
const RUNS: Text = Text("Runs {} on this machine.", "Lance {} sur cette machine.");
const REACHES: Text = Text("Connects to {}.", "Se connecte à {}.");

/// What a person is doing with them.
#[derive(Default)]
pub struct Uses {
    /// The last test of each that was asked from here.
    tests: HashMap<String, Mark>,
    /// What they registered at each for Boite, until it is sent.
    clients: HashMap<String, (String, String)>,
}

#[cfg(target_os = "android")]
impl Uses {
    /// Whether something would be lost with the page.
    pub fn is_written(&self) -> bool {
        self.clients.values().any(|(name, secret)| !name.is_empty() || !secret.is_empty())
    }
}

pub fn show(form: &mut Form, here: &Here, uses: &mut Uses) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let head = form.head(words.say(CONNECTORS));
    let mut right = head.right();
    if form.end(&mut right, head.center().y, (Some(icon::PLUG), words.say(ALL)), Look::Bare).clicked() {
        form.orders.push(Order::Setting(Page::Mcp, None));
    }
    form.card("", |form| {
        form.note(&words.fill(HINT, &here.profile.own.name), theme.muted);
        let is_blocked = policy::forbids(form.view.store, Rule::Mcp);
        if is_blocked {
            form.part("blocked", true, mcp::blocked);
        }
        let all = match form.view.store.facts.of::<Connectors>() {
            None => return form.wait(),
            Some(Err(why)) => return form.note(why, theme.danger),
            Some(Ok(all)) => &all.connectors,
        };
        if all.is_empty() {
            form.note(words.say(EMPTY), theme.muted);
        }
        for one in all {
            form.part(&one.server.id, true, |form| uses.one(form, here, one, is_blocked));
        }
    });
}

impl Uses {
    fn one(&mut self, form: &mut Form, here: &Here, connector: &Connector, is_blocked: bool) {
        let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
        let Connector { server, on, tools } = connector;
        form.part("may", !is_blocked && server.enabled, |form| {
            form.sign(mcp::sign(&server.id));
            let rect = form.told(&server.name, "", &about(words, server), 48.0);
            let name = words.say(LETS).replacen("{}", &here.profile.own.name, 1).replacen("{}", &server.name, 1);
            if switch(form.ui, set, rect.center(), &name, *on) {
                let (id, agent_id) = (server.id.clone(), here.profile.id.to_string());
                form.orders.push(Order::change::<Connect>(ConnectParams { id, agent_id, enabled: !on }));
            }
        });
        signs::show(form, server, self.clients.entry(server.id.clone()).or_default());
        match tools.as_deref() {
            None => self.untested(form, server, is_blocked),
            Some([]) => form.remark(words.say(NO_TOOLS), theme.muted),
            Some(tools) => {
                // One that does not say that it only reads may write.
                let (reads, writes): (Vec<_>, Vec<_>) = tools.iter().partition(|tool| tool.read_only);
                able(form, words.say(READS), &reads);
                able(form, words.say(WRITES), &writes);
            }
        }
        let test = self.tests.get(&server.id).and_then(|test| form.view.store.facts.to::<Test>(*test));
        match test {
            Some(Ok(probe)) if !probe.ok => form.remark(&told::failure(words, server, probe), theme.danger),
            Some(Err(why)) => form.remark(why, theme.danger),
            Some(Ok(_)) | None => {}
        }
        if !server.enabled {
            form.remark(words.say(OFF), theme.muted);
        }
    }

    /// Its test keeps the list of its tools, for every mochi.
    fn untested(&mut self, form: &mut Form, server: &Server, is_blocked: bool) {
        let words = form.view.set.words;
        let test = self.tests.get(&server.id);
        let goes = test.is_some_and(|test| form.view.store.facts.to::<Test>(*test).is_none());
        form.part("test", !is_blocked && !goes, |form| {
            let does = words.say(if goes { mcp::TESTING } else { TEST });
            let rect = form.more(36.0);
            let said = Theme::text(Face::Text, TEXT_META, form.view.set.theme.muted);
            let said = form.view.set.line(words.say(UNTESTED), said, rect.width() - button_wide(form.view.set, does));
            let (mut left, middle) = (rect.left() + said.size().x + 8.0, rect.center().y);
            form.read(rect.left_center() - egui::vec2(0.0, said.size().y / 2.0), said, form.view.set.theme.muted);
            if form.start(&mut left, middle, (Some(icon::PLAY), does), Look::Bare).clicked() {
                let test = Mark::next();
                self.tests.insert(server.id.clone(), test);
                form.orders.push(Order::learn_to::<Test>(test, ById { id: server.id.clone() }));
            }
        });
    }
}

/// How many of its tools do this, and their names, all of them under the pointer.
fn able(form: &mut Form, does: &str, tools: &[&Tool]) {
    if tools.is_empty() {
        return;
    }
    let (set, theme) = (form.view.set, form.view.set.theme);
    let names = tools.iter().map(|tool| &*tool.name).collect::<Vec<_>>().join(", ");
    let head = set.line(format!("{does} {}", tools.len()), Theme::text(Face::Medium, TEXT_META, theme.subtle), 200.0);
    let rect = form.more(head.size().y + 6.0);
    let after = (head.size().x + 10.0).max(72.0);
    form.read(rect.min, head, theme.subtle);
    let said = set.line(&names, Theme::text(Face::Text, TEXT_META, theme.muted), rect.width() - after);
    let place = rect.with_min_x(rect.left() + after);
    let read = form.ui.interact(place, form.ui.scope_id().with(("able", does)), egui::Sense::hover());
    read.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &names));
    form.ui.painter().galley(place.min, said, theme.muted);
    read.on_hover_text(names);
}

/// What it is for, or else where it runs. Never its arguments, nor all of its address: a key may be there.
fn about(words: &Words, server: &Server) -> String {
    if let Some(known) = told::preset(&server.id) {
        return words.say(known).into();
    }
    match &server.way {
        Way::Stdio { command, .. } => words.fill(RUNS, command.rsplit(['/', '\\']).next().unwrap_or_default()),
        Way::Http { url, .. } => words.fill(REACHES, host(url)),
    }
}

fn host(address: &str) -> &str {
    let after = address.split_once("://").map_or(address, |(_, after)| after);
    let host = after.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit('@').next().unwrap_or_default()
}

#[test]
fn an_address_says_only_its_host() {
    for (address, said) in [
        ("https://mcp.example.com/v1?key=secret", "mcp.example.com"),
        ("http://me:secret@127.0.0.1:8080", "127.0.0.1:8080"),
        ("https://example.com?key=secret", "example.com"),
    ] {
        assert_eq!(host(address), said);
    }
}
