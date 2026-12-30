//! Where the worktrees of the projects are, and those there still are: who works in each, what removing it would lose.

use super::table;
use crate::{
    app::Order,
    ask::Ask,
    dialogs,
    facts::Mark,
    form::{Field, Form, button, button_wide, hand, keep},
    runs,
    sheet::Look,
    store::News,
    texts::{FOLDER_HERE, REMOVE, SHOW, Text},
    theme::icon,
};
use api::{
    ProjectId,
    projects::{Project, ProjectParams},
    worktrees::{List, Remove, RemoveParams, Worktree},
};
use egui::{Id, vec2};
use serde_json::json;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

pub(super) const IN_PROJECT: Text = Text("In each project", "Dans chaque projet");
pub(super) const SHARED: Text = Text("One shared folder", "Un dossier commun");
const PATH: Text = Text("Absolute folder path", "Chemin absolu du dossier");
pub const CHOOSE: Text = Text("Choose a folder", "Choisir un dossier");
const THEM: Text = Text("Show worktrees", "Afficher les worktrees");
const NO_PROJECT: Text = Text("No git project on this machine.", "Aucun projet git sur cette machine.");
const EMPTY: Text = Text("No worktree left.", "Plus aucun worktree.");
const SWEEP: Text = Text("Remove the clean ones ({})", "Supprimer les propres ({})");
const DIRTY: Text = Text("uncommitted changes", "modifications non commitées");
const UNMERGED: Text = Text("commits on no other branch", "commits sur aucune autre branche");
const APPLIED: Text = Text(
    "its committed changes match the default branch; nothing was removed",
    "ses changements commités correspondent à la branche par défaut\u{a0}; rien n'a été supprimé",
);
const MISSING: Text = Text("folder gone", "dossier disparu");
const HELD: Text = Text("used by \"{}\"", "utilisé par «\u{a0}{}\u{a0}»");
const AWAY: Text = Text("conversation archived: \"{}\"", "conversation archivée\u{a0}: «\u{a0}{}\u{a0}»");
const HELD_HINT: Text =
    Text("A conversation works here: archive it first", "Une conversation travaille ici\u{a0}: archivez-la d'abord");
const ANYWAY: Text = Text("Remove {} anyway?", "Supprimer {} quand même\u{a0}?");
const LOSES: Text = Text(
    "It has {}. Removing it deletes the folder and its branch, and that work is lost.",
    "Il contient des {}. Le supprimer efface le dossier et sa branche, et ce travail est perdu.",
);

/// What the window of the system says once a folder is chosen in it.
pub type Found = Arc<Mutex<Option<PathBuf>>>;

/// What a person did here since the page opened.
#[derive(Clone, Default)]
struct Hand {
    /// Under what those of each project were asked for, once they are to be seen.
    lists: Option<HashMap<ProjectId, Mark>>,
    /// Those that are being removed.
    goes: Goes,
    /// The one that would lose something, and whose removal is asked about.
    asks: Option<String>,
    /// One folder for all is chosen, which is not said yet.
    shares: bool,
    /// The folder that was chosen in the window of the system.
    found: Found,
}

fn id() -> Id {
    Id::unique("worktrees")
}

/// Where the next ones go.
pub fn place(form: &mut Form, name: &'static str) {
    let words = form.view.set.words;
    let mut mine: Hand = hand(form.ui.ctx(), form.view.store, id());
    let now = table::value(&form.view, "worktreeStorage");
    let is_shared = now["mode"] == "shared";
    let folder = now["directory"].as_str().unwrap_or_default();
    let to = |mode: &str, folder: &str| {
        let folder = Some(folder.trim()).filter(|folder| !folder.is_empty());
        Order::Set("worktreeStorage", json!({ "mode": mode, "directory": folder }))
    };
    let all = [(false, words.say(IN_PROJECT).into()), (true, words.say(SHARED).into())];
    if let Some(shares) = form.pick(name, "", &all, is_shared || mine.shares) {
        mine.shares = shares;
        // One folder needs to be named before it is one.
        if !shares && is_shared || shares && !folder.is_empty() {
            form.orders.push(to(if shares { "shared" } else { "project" }, folder));
        }
    }
    if is_shared || mine.shares {
        let field = Field { wide: 420.0, hint: words.say(PATH), ..Field::default() };
        if let Some(folder) =
            form.field(words.say(FOLDER_HERE), "", folder, field).filter(|folder| !folder.trim().is_empty())
        {
            form.orders.push(to("shared", &folder));
        }
        // The window of the system shows the folders of this computer alone.
        if !form.view.store.afar && form.button(words.say(CHOOSE), "", words.say(CHOOSE), Look::Outline) {
            form.orders.push(choose(&mine.found));
        }
        if let Some(folder) = mine.found.lock().unwrap_or_else(PoisonError::into_inner).take() {
            form.orders.push(to("shared", &folder.to_string_lossy()));
        }
    }
    keep(form.ui.ctx(), form.view.store, id(), mine);
}

/// Has the person choose a folder in the window their system has for it.
pub fn choose(found: &Found) -> Order {
    let found = found.clone();
    Order::Ask(Ask::by("choose a folder", move |link| {
        let (found, chosen) = (found.clone(), dialogs::folder());
        link.later(move || async move {
            let folder = chosen.await;
            *found.lock().unwrap_or_else(PoisonError::into_inner) = folder;
            News::Done
        });
    }))
}

/// Those there are, once a person asks to see them: git takes a while to say it of each.
pub fn list(form: &mut Form) {
    let (words, store) = (form.view.set.words, form.view.store);
    let mut mine: Hand = hand(form.ui.ctx(), store, id());
    let projects = store.projects.iter().filter(|project| project.kind.is_none() && project.repository);
    let ask = |id: ProjectId, mark: Mark| Order::learn_to::<List>(mark, ProjectParams { project_id: id });
    if let Some(lists) = &mut mine.lists {
        // What was removed is gone from the list once the core says so.
        let mut again = Vec::new();
        mine.goes.retain(|_, going| {
            let goes = store.facts.taken(going.mark).is_none();
            again.extend((!goes).then_some(going.project));
            goes
        });
        again.retain(|project| mine.goes.values().all(|going| going.project != *project));
        again.dedup();
        let marks = again.iter().filter_map(|project| Some((*project, *lists.get(project)?)));
        form.orders.extend(marks.map(|(project, mark)| ask(project, mark)));
        let projects: Vec<_> = projects.collect();
        if projects.is_empty() {
            form.note(words.say(NO_PROJECT), form.view.set.theme.muted);
        }
        for one in projects {
            let mark = *lists.entry(one.id).or_insert_with(|| {
                let mark = Mark::next();
                form.orders.push(ask(one.id, mark));
                mark
            });
            form.part(one.id, true, |form| project(form, one, mark, &mut mine.goes, &mut mine.asks));
        }
        form.orders.extend(asked(&mut mine.goes));
    } else if form.button(words.say(THEM), "", words.say(SHOW), Look::Outline) {
        mine.lists = Some(HashMap::new());
    }
    keep(form.ui.ctx(), store, id(), mine);
}

type Goes = HashMap<String, Going>;

/// One that is being removed.
#[derive(Clone)]
struct Going {
    project: ProjectId,
    mark: Mark,
    /// What the core was not asked yet.
    ask: Option<RemoveParams>,
}

/// Has the core remove them. It refuses one that holds another, so that one waits until the other is gone.
fn asked(goes: &mut Goes) -> Vec<Order> {
    let all: Vec<_> = goes.keys().cloned().collect();
    let free = goes.iter_mut().filter(|(path, _)| {
        let is_inside = |other: &String| other != *path && Path::new(other).starts_with(path);
        !all.iter().any(is_inside)
    });
    let asks = free.filter_map(|(_, going)| Some((going.mark, going.ask.take()?)));
    asks.map(|(mark, params)| Order::hands::<Remove>(mark, params, |_| News::Done)).collect()
}

fn project(form: &mut Form, of: &Project, mark: Mark, goes: &mut Goes, asks: &mut Option<String>) {
    let (set, words) = (form.view.set, form.view.set.words);
    let all = match form.view.store.facts.to::<List>(mark) {
        None => {
            form.told(&of.name, "", "", 0.0);
            return form.wait();
        }
        Some(Err(why)) => {
            form.told(&of.name, "", "", 0.0);
            return form.note(why, set.theme.danger);
        }
        Some(Ok(all)) => all,
    };
    let clean: Vec<_> = all.iter().filter(|one| is_clean(one) && !goes.contains_key(&one.path)).collect();
    if clean.is_empty() {
        form.told(&of.name, "", if all.is_empty() { words.say(EMPTY) } else { "" }, 0.0);
    } else if form.button(&of.name, "", &words.fill(SWEEP, clean.len()), Look::Outline) {
        clean.iter().for_each(|one| remove(of.id, one, goes));
    }
    for one in all {
        form.part(&one.path, !goes.contains_key(&one.path), |form| line(form, of.id, one, goes, asks));
    }
}

fn line(form: &mut Form, project: ProjectId, one: &Worktree, goes: &mut Goes, asks: &mut Option<String>) {
    let (set, words) = (form.view.set, form.view.set.words);
    let name = one.branch.as_deref().unwrap_or_else(|| runs::file(&one.path));
    let flags = flags(one).map(|(text, title)| words.fill(text, title)).collect::<Vec<_>>().join(" · ");
    let does = words.say(REMOVE);
    let rect = form.told(name, "", &flags, button_wide(set, does));
    let said = rect.with_min_x(form.ui.max_rect().left()).with_max_x(rect.left());
    let id = form.ui.scope_id().with("path");
    form.ui.interact(said, id, egui::Sense::hover()).on_hover_text(&one.path);
    if is_held(one) {
        let mark = set.icon(icon::LOCK, 16.0, set.theme.muted);
        let place = egui::Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), mark.size());
        form.ui.painter().galley(place.min, mark, set.theme.muted);
        let held = form.ui.interact(place.expand(8.0), form.ui.scope_id().with("held"), egui::Sense::hover());
        held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.say(HELD_HINT)));
        held.on_hover_text(words.say(HELD_HINT));
        return;
    }
    let loses = one.dirty || one.unmerged;
    if button(form.ui, set, rect, (name, does), Look::Bare) {
        if loses {
            *asks = asks.take().is_none_or(|path| path != one.path).then(|| one.path.clone());
        } else {
            remove(project, one, goes);
        }
    }
    if loses && asks.as_deref() == Some(&*one.path) {
        let what = [(one.dirty, DIRTY), (one.unmerged, UNMERGED)];
        let what: Vec<_> = what.iter().filter(|(is, _)| *is).map(|(_, text)| words.say(*text)).collect();
        form.remark(&words.fill(LOSES, what.join(", ")), set.theme.foreground);
        if form.button(&words.fill(ANYWAY, name), "", does, Look::Outline) {
            *asks = None;
            remove(project, one, goes);
        }
    }
}

fn remove(project_id: ProjectId, one: &Worktree, goes: &mut Goes) {
    let params = RemoveParams { project_id, path: one.path.clone(), force: one.dirty || one.unmerged };
    goes.insert(one.path.clone(), Going { project: project_id, mark: Mark::next(), ask: Some(params) });
}

/// A conversation works there that is not over.
fn is_held(one: &Worktree) -> bool {
    one.thread_id.is_some() && !one.thread_archived
}

/// Nobody works there and nothing would be lost. One whose folder is gone only leaves the books of git.
fn is_clean(one: &Worktree) -> bool {
    !is_held(one) && !one.dirty && !one.unmerged
}

fn flags(one: &Worktree) -> impl Iterator<Item = (Text, &str)> {
    let title = one.thread_title.as_deref();
    [
        one.missing.then_some((MISSING, "")),
        one.dirty.then_some((DIRTY, "")),
        one.unmerged.then_some((UNMERGED, "")),
        one.applied.then_some((APPLIED, "")),
        title.map(|title| (if one.thread_archived { AWAY } else { HELD }, title)),
    ]
    .into_iter()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn only_what_would_lose_nothing_is_swept() {
        let one = |change: Value| -> Worktree {
            let mut all = json!({
                "path": "/w/a", "branch": "a", "dirty": false, "unmerged": false, "applied": false, "missing": false,
                "threadId": null, "threadTitle": null, "threadArchived": false,
            });
            change.as_object().into_iter().flatten().for_each(|(name, value)| all[name] = value.clone());
            serde_json::from_value(all).expect("a worktree")
        };
        let thread = "thr_k3v9x2m7q4w8b1n6c5z0";
        assert!(is_clean(&one(json!({}))) && is_clean(&one(json!({ "missing": true, "applied": true }))));
        assert!(!is_clean(&one(json!({ "dirty": true }))) && !is_clean(&one(json!({ "unmerged": true }))));
        assert!(!is_clean(&one(json!({ "threadId": thread }))));
        assert!(is_clean(&one(json!({ "threadId": thread, "threadArchived": true }))));
    }

    #[test]
    fn one_that_holds_another_goes_after_it() {
        let mut goes = Goes::new();
        for path in ["/w/outer", "/w/outer-more", "/w/outer/cache/inner"] {
            let project = ProjectId::new();
            let params = RemoveParams { project_id: project, path: path.into(), force: false };
            goes.insert(path.into(), Going { project, mark: Mark::next(), ask: Some(params) });
        }
        assert_eq!(asked(&mut goes).len(), 2);
        assert_eq!(asked(&mut goes).len(), 0, "the outer one waits, and nothing is asked twice");
        assert!(goes["/w/outer"].ask.is_some());
        goes.remove("/w/outer/cache/inner");
        assert_eq!(asked(&mut goes).len(), 1);
        assert!(goes["/w/outer"].ask.is_none());
    }
}
