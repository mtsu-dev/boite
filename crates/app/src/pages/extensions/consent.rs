//! What an extension asks for, before it is installed or updated, and later when its person thinks again: one line for
//! each permission, ticked until it is unticked. What the core gets is what was ticked here.

use super::{Acts, add::Adding, dialog, head, told};
use crate::{
    app::Order,
    form::Form,
    sheet::{Look, ring},
    texts::{ALLOW, CANCEL, SAVE, Text},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::plugins::{
    GrantsParams, Install, InstallParams, Plugin, Preview, SetGrants, Source, Status, permissions::Permission,
};
use egui::{Id, Rect, Role, Sense, StrokeKind, WidgetInfo, pos2, vec2};
use serde_json::json;

const ASKS: Text = Text("{} wants to access your Boite", "{} veut accéder à votre Boite");
const REACHES: Text = Text("What {} may reach", "Ce que {} peut atteindre");
const NEW: Text = Text("New", "Nouveau");
const PROGRAM: Text = Text("Runs a program on this machine", "Lance un programme sur la machine");
const PROGRAM_ABOUT: Text = Text(
    "It runs with Boite's rights. It cannot be unticked: the plugin does not work without it.",
    "Il tourne avec les droits de Boite. Pas décochable\u{a0}: sans lui l'extension ne marche pas.",
);
const ALL_OF_IT: Text = Text("Reaches all of Boite", "Atteint tout Boite");
const ALL_ABOUT: Text = Text(
    "Its program gets your full access to Boite, not a list of permissions.",
    "Son programme reçoit votre accès complet à Boite, pas une liste de permissions.",
);
const NOTHING: Text = Text("It asks for nothing in Boite.", "Elle ne demande rien dans Boite.");

const WIDE: f32 = 460.0;

/// What a yes is for.
#[derive(PartialEq)]
enum Goal {
    Install,
    /// What was read at an address, under this name.
    Add(String),
    Edit,
}

pub struct Consent {
    id: String,
    name: String,
    goal: Goal,
    source: String,
    /// None for one whose program has all that its person has.
    requested: Option<Vec<Permission>>,
    before: Vec<Permission>,
    chosen: Vec<Permission>,
    /// The version that is there did not ask for them.
    added: Vec<Permission>,
    runs: bool,
    is_seen: bool,
}

fn from(url: &str, commit: &str) -> String {
    format!("{}, commit {}", bare(url), short(commit))
}

/// An address without what every one has.
pub fn bare(url: &str) -> &str {
    url.trim_start_matches("https://")
}

pub fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// What is ticked at first, and what is new: all of it the first time. Afterwards what a person refused stays refused.
fn ticked(
    requested: &[Permission],
    before: Option<(&[Permission], &[Permission])>,
) -> (Vec<Permission>, Vec<Permission>) {
    let Some((asked, granted)) = before else { return (requested.to_vec(), Vec::new()) };
    let added: Vec<_> = requested.iter().copied().filter(|one| !asked.contains(one)).collect();
    let is_ticked = |one: &Permission| granted.contains(one) || added.contains(one);
    (requested.iter().copied().filter(is_ticked).collect(), added)
}

impl Consent {
    fn new(id: &str, name: &str, goal: Goal, requested: Option<Vec<Permission>>, runs: bool) -> Self {
        let chosen = requested.clone().unwrap_or_default();
        let (id, name) = (id.into(), name.into());
        let (source, before, added) = (String::new(), chosen.clone(), Vec::new());
        Self { id, name, goal, source, requested, before, chosen, added, runs, is_seen: false }
    }

    pub fn install(plugin: &Plugin) -> Self {
        let requested = plugin.requested.clone();
        let is_there = plugin.version.is_some();
        let before = plugin.permissions.as_deref().filter(|_| is_there);
        let before = before.map(|asked| (asked, plugin.granted.as_deref().unwrap_or_default()));
        let (chosen, added) = ticked(requested.as_deref().unwrap_or_default(), before);
        let next = plugin.updates.as_ref().and_then(|updates| Some((updates, updates.available.as_ref()?)));
        let source = match (next, &plugin.source) {
            (Some((updates, next)), _) => from(&updates.source.url, &next.commit),
            (None, Some(Source { url, commit, .. })) => from(url, commit),
            (None, None) => String::new(),
        };
        let asks = Self::new(&plugin.id, &plugin.name, Goal::Install, requested, plugin.runs_program);
        Self { source, before: chosen.clone(), chosen, added, ..asks }
    }

    /// What is asked by what was read at an address.
    pub fn add(preview: &Preview) -> Option<Self> {
        let (manifest, goal) = (preview.manifest.as_ref()?, Goal::Add(preview.preview_id.clone()?));
        let requested = (manifest.schema != 1).then(|| manifest.permissions.clone().unwrap_or_default());
        let asks = Self::new(&manifest.id, &manifest.name, goal, requested, manifest.executable.is_some());
        Some(Self { source: from(&preview.source.url, &preview.source.commit), ..asks })
    }

    /// One that is there, when what it reaches is a list.
    pub fn edit(plugin: &Plugin) -> Option<Self> {
        let asked = plugin.permissions.clone().filter(|_| plugin.status == Status::Installed)?;
        let granted = plugin.granted.clone().unwrap_or_else(|| asked.clone());
        let asks = Self::new(&plugin.id, &plugin.name, Goal::Edit, Some(asked), plugin.runs_program);
        Some(Self { before: granted.clone(), chosen: granted, ..asks })
    }

    /// The answer once there is one: what was ticked, or nothing when its person went away from it.
    pub fn show(&mut self, form: &mut Form) -> Option<Option<Vec<Permission>>> {
        let words = form.view.set.words;
        let (mut answer, is_edit) = (None, self.goal == Goal::Edit);
        let stays = dialog(form, (Id::unique("what an extension asks for"), WIDE), |form| {
            let title = words.fill(if is_edit { REACHES } else { ASKS }, &self.name);
            if head(form, (icon::SHIELD_CHECK, &title, &self.source)) {
                return false;
            }
            self.rows(form);
            form.ui.add_space(12.0);
            let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 34.0), Sense::hover()).0;
            let (mut right, middle) = (place.right(), place.center().y);
            let is_same = is_edit
                && self.chosen.len() == self.before.len()
                && self.chosen.iter().all(|one| self.before.contains(one));
            let mut goes = false;
            form.part("goes", !is_same, |form| {
                let does = words.say(if is_edit { SAVE } else { ALLOW });
                let pressed = form.end(&mut right, middle, (None, does), Look::Primary);
                // The second half of a double click on what opened it is no answer.
                goes = pressed.clicked() && !pressed.double_clicked() && !pressed.triple_clicked();
            });
            right -= 4.0;
            let leaves = form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare);
            if !std::mem::replace(&mut self.is_seen, true) {
                leaves.request_focus();
            }
            if goes {
                // In the order in which it asked, which is what the core keeps.
                let all = self.requested.iter().flatten().copied();
                answer = Some(Some(all.filter(|one| self.chosen.contains(one)).collect()));
            }
            !leaves.clicked()
        });
        answer.or((!stays).then_some(None))
    }

    /// A box with a line for each, those that hand over what a person decides last.
    fn rows(&mut self, form: &mut Form) {
        let (theme, words) = (form.view.set.theme, form.view.set.words);
        let ground = form.ui.painter().add(egui::Shape::Noop);
        let top = form.ui.cursor().min;
        if self.requested.is_none() {
            row(form, (icon::KEY, words.say(ALL_OF_IT), words.say(ALL_ABOUT)), (true, false), None, true);
        }
        let mut rows = self.requested.clone().unwrap_or_default();
        rows.sort_by_key(|one| (told::is_danger(*one), *one as u16));
        if self.requested.is_some() && rows.is_empty() && !self.runs {
            form.note(words.say(NOTHING), theme.muted);
        }
        let mut is_first = self.requested.is_some();
        for one in rows {
            let (sign, title, line) = told::permission(one);
            let on = self.chosen.contains(&one);
            let state = (told::is_danger(one), self.added.contains(&one));
            let is_flipped = row(form, (sign, words.say(title), words.say(line)), state, Some(on), is_first);
            is_first = false;
            match (is_flipped, on) {
                (true, true) => self.chosen.retain(|chosen| *chosen != one),
                (true, false) => self.chosen.push(one),
                _ => {}
            }
        }
        if self.runs {
            row(form, (icon::WARNING, words.say(PROGRAM), words.say(PROGRAM_ABOUT)), (true, false), None, is_first);
        }
        let place = Rect::from_min_max(top, pos2(top.x + form.ui.available_width(), form.ui.cursor().top()));
        let edge = egui::epaint::RectShape::stroke(place, RADIUS_MD, Theme::hairline(theme.border), StrokeKind::Inside);
        form.ui.painter().set(ground, edge);
    }

    /// Sends what was allowed for what it was asked.
    pub fn goes(&self, orders: &mut Vec<Order>, granted: Vec<Permission>, acts: &mut Acts, adding: &mut Adding) {
        let names = json!(granted.iter().map(|one| one.name()).collect::<Vec<_>>());
        let (id, grants) = (self.id.clone(), self.requested.is_some().then(|| names.clone()));
        match &self.goal {
            Goal::Install => drop(acts.ask::<Install>(orders, &self.id, InstallParams { id, grants })),
            Goal::Add(preview) => adding.adds(orders, preview, grants),
            Goal::Edit => drop(acts.ask::<SetGrants>(orders, &self.id, GrantsParams { id, grants: names })),
        }
    }
}

/// A permission with its box, or something that has none. The whole line is pressed. Says whether it was.
fn row(
    form: &mut Form,
    (sign, title, line): (char, &str, &str),
    (danger, is_new): (bool, bool),
    on: Option<bool>,
    is_first: bool,
) -> bool {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let width = form.ui.available_width();
    let wide = width - 24.0 - 38.0 - 34.0;
    let title_ink = if danger { theme.danger } else { theme.foreground };
    let new = is_new
        .then(|| set.line(set.words.say(NEW), Theme::text(Face::Medium, TEXT_META - 1.0, theme.accent_text), 90.0));
    let after = new.as_ref().map_or(0.0, |new| new.size().x + 18.0);
    let said = set.text(title, Theme::text(Face::Title, TEXT_META, title_ink), wide - after);
    let under = set.text(line, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let tall = said.size().y + under.size().y + 1.0;
    let place = form.ui.allocate_exact_size(vec2(width, tall + 20.0), Sense::hover()).0;
    let id = form.ui.scope_id().with(("asked", title));
    let pressed = form.ui.interact(place, id, if on.is_some() { Sense::click() } else { Sense::hover() });
    let name = if is_new { format!("{title} ({})", set.words.say(NEW)) } else { title.into() };
    pressed.widget_info(|| match on {
        Some(on) => WidgetInfo::selected(Role::CheckBox, true, on, &name),
        None => WidgetInfo::labeled(Role::Label, true, format!("{title}. {line}")),
    });
    form.ui.ctx().accesskit_node_builder(id, |node| node.set_description(line));
    if on.is_some() && pressed.hovered() {
        form.ui.painter().rect_filled(place.shrink(1.0), RADIUS_MD, theme.hover);
        form.ui.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if !is_first {
        form.ui.painter().hline(place.x_range(), place.top(), Theme::hairline(theme.border));
    }
    let tile = Rect::from_min_size(pos2(place.left() + 12.0, place.center().y - 14.0), vec2(28.0, 28.0));
    let (ground, ink) =
        if danger { (theme.danger.gamma_multiply(0.1), theme.danger) } else { (theme.surface_3, theme.muted) };
    form.ui.painter().rect_filled(tile, RADIUS_MD, ground);
    let sign = set.icon(sign, 16.0, ink);
    form.ui.painter().galley(tile.center() - sign.size() / 2.0, sign, ink);
    let at = pos2(tile.right() + 10.0, place.top() + 10.0);
    let (beside, below) = (said.size().x + 6.0, said.size().y + 1.0);
    form.ui.painter().galley(at, said, title_ink);
    form.ui.painter().galley(at + vec2(0.0, below), under, theme.muted);
    if let Some(new) = new {
        let ground = Rect::from_min_size(at + vec2(beside, 0.0), new.size() + vec2(10.0, 1.0));
        form.ui.painter().rect_filled(ground, RADIUS_SM, theme.accent_soft);
        form.ui.painter().galley(ground.min + vec2(5.0, 0.0), new, theme.accent_text);
    }
    if let Some(on) = on {
        tick(form, Rect::from_center_size(pos2(place.right() - 22.0, place.center().y), vec2(16.0, 16.0)), on);
    }
    if pressed.has_focus() {
        ring(form.ui, place.shrink(1.0), theme);
    }
    pressed.clicked()
}

fn tick(form: &Form, place: Rect, on: bool) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let (fill, edge) = if on { (theme.accent, theme.accent) } else { (theme.surface_2, theme.switch_rim) };
    form.ui.painter().rect(place, 4, fill, Theme::hairline(edge), StrokeKind::Inside);
    if on {
        let mark = set.icon(icon::CHECK, 12.0, theme.accent_ink);
        form.ui.painter().galley(place.center() - mark.size() / 2.0, mark, theme.accent_ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Permission::{AgentsRead, ProjectsRead, ThreadsRead, ThreadsWrite};

    #[test]
    fn what_was_refused_is_not_ticked_again_and_what_is_new_says_so() {
        let asked = [ThreadsRead, ThreadsWrite, AgentsRead];
        assert_eq!(ticked(&asked, None), (asked.to_vec(), Vec::new()), "all of it the first time");
        let before = (&[ThreadsRead, ThreadsWrite, ProjectsRead][..], &[ThreadsRead, ProjectsRead][..]);
        assert_eq!(ticked(&asked, Some(before)), (vec![ThreadsRead, AgentsRead], vec![AgentsRead]));
    }
}
