//! What stands in the place of the box where nothing can be sent: the conversation is over, or its folder is gone.

use crate::{
    app::{Order, View},
    docked::{self, Notice, Way},
    menu,
    mochis::head,
    moving,
    sheet::Look,
    store::News,
    texts::{CHECK_AGAIN, REOPEN, RESTORE, Text},
    theme::icon,
    undo,
    words::Words,
};
use api::{
    mochis::Standing,
    projects::{Project, ProjectKind},
    threads::{Archive, Thread},
    worktrees::{FolderAction, RecoverFolder, RecoverParams, RemovedBecause, WorktreeRemoved},
};
use egui::{Rect, ScrollArea, Ui};
use serde_json::json;

const DONE: Text = Text("This conversation is done", "Cette conversation est terminée");
const ARCHIVED: Text = Text("This conversation is archived", "Cette conversation est archivée");
const MOCHI: Text = Text(
    "This mochi is archived. Its conversation stays here to read.",
    "Ce mochi est archivé. Sa conversation reste ici, en lecture.",
);
const DONE_CLEAN: Text = Text(
    "This conversation is done and its folder was cleaned up.",
    "Cette conversation est terminée et son dossier a été nettoyé.",
);

const CLEANED: Text =
    Text("This conversation's folder was cleaned up", "Le dossier de cette conversation a été nettoyé");
const MERGED: Text = Text(
    "Boite removed this conversation's worktree {}, after #{n} was merged.",
    "Boite a supprimé le worktree de cette conversation {}, après la fusion de #{n}.",
);
const CLEAN: Text = Text(
    "Boite removed this conversation's worktree {}: every commit in it was already on another branch.",
    "Boite a supprimé le worktree de cette conversation {}\u{a0}: chacun de ses commits était déjà sur une autre branche.",
);
const BRANCH_GONE: Text = Text("Branch {} was deleted.", "La branche {} a été supprimée.");
const BRANCH_KEPT: Text = Text("Branch {} is still there.", "La branche {} existe toujours.");

const GONE: Text = Text("This conversation's folder is gone", "Le dossier de cette conversation a disparu");
const NOTHING_RUNS: Text = Text(
    "Nothing runs here until it works in a folder again.",
    "Rien ne s'exécute ici tant qu'il ne travaille pas de nouveau dans un dossier.",
);
const LOOKED: Text = Text(
    "Boite looked for {} and did not find it: it was deleted, moved or renamed.",
    "Boite a cherché {} sans le trouver\u{a0}: il a été supprimé, déplacé ou renommé.",
);
const STILL: Text = Text("Still not found.", "Toujours introuvable.");
const OF_PARENT: Text = Text("Its parent conversation can bring it back.", "Sa conversation parente peut le rétablir.");
const LAST_PLACE: Text = Text("Last location: {}", "Dernier emplacement\u{a0}: {}");
const CHOOSE: Text = Text("Choose another folder", "Choisir un autre dossier");
const CHOOSE_MEANS: Text = Text(
    "Choose another folder: works in a project folder that exists, with the files already there.",
    "Choisir un autre dossier\u{a0}: travaille dans un dossier de projet existant, avec les fichiers qui y sont déjà.",
);
const NEW: Text = Text("Continue in a fresh worktree", "Continuer dans un nouveau worktree");
const NEW_MEANS: Text = Text("Continue in a fresh worktree: {}", "Continuer dans un nouveau worktree\u{a0}: {}");
const COPY: Text = Text(
    "a new copy of {} from git; only committed work comes back.",
    "une nouvelle copie de {} depuis git\u{a0}; seul le travail commité revient.",
);
const COPY_DEFAULT: Text = Text(
    "a new copy of the project's default branch from git; only committed work comes back.",
    "une nouvelle copie de la branche par défaut du projet depuis git\u{a0}; seul le travail commité revient.",
);
const NO_GIT: Text = Text(
    "The project folder is not a git repository, so Boite cannot make a worktree there.",
    "Le dossier du projet n'est pas un dépôt git\u{a0}: Boite ne peut pas y créer de worktree.",
);
const PROJECT_TOO: Text = Text("The project folder is gone too.", "Le dossier du projet a disparu lui aussi.");
const NOT_BACK: Text = Text(
    "Files that only lived in the missing folder do not come back by themselves: put the folder back, then Check again.",
    "Les fichiers qui n'étaient que dans le dossier disparu ne reviennent pas seuls\u{a0}: remettez le dossier en place, puis Vérifier à nouveau.",
);
const NO_PROJECT: Text =
    Text("No project with a folder on this machine", "Aucun projet avec un dossier sur cette machine");

/// Draws it at the foot of the column, when there is no box. Says how tall it is.
pub fn show(ui: &Ui, view: &View, column: Rect, orders: &mut Vec<Order>) -> Option<f32> {
    let thread = view.thread()?;
    if let Some(tall) = moving::instead(ui, view, thread, column, orders) {
        return Some(tall);
    }
    if let Some(here) = view.mochi().filter(|here| here.profile.own.status == Standing::Archived) {
        let notice = Notice {
            sign: (icon::ARCHIVE, view.set.theme.muted),
            title: view.set.words.say(MOCHI),
            info: None,
            lines: &[],
            ways: &[Way::new(view.set.words.say(RESTORE), Look::Primary)],
        };
        let (tall, pressed) = docked::show(ui, view, &notice, column);
        orders.extend(pressed[0].clicked().then(|| head::put(&here, json!({ "status": "active" }))));
        return Some(tall);
    }
    if thread.archived {
        return Some(over(ui, view, thread, column, orders));
    }
    let trouble = Trouble::of(thread, thread.project_id.and_then(|id| view.store.project(id)))?;
    Some(trouble.show(ui, view, thread, column, orders))
}

fn over(ui: &Ui, view: &View, thread: &Thread, column: Rect, orders: &mut Vec<Order>) -> f32 {
    let words = view.set.words;
    let removed = thread.worktree_removed.as_ref();
    let title = match (thread.done_at, removed) {
        (None, _) => ARCHIVED,
        (Some(_), None) => DONE,
        (Some(_), Some(_)) => DONE_CLEAN,
    };
    let info = removed.map(|removed| why(words, removed));
    let notice = Notice {
        sign: (icon::ARCHIVE, view.set.theme.muted),
        title: words.say(title),
        info: info.as_deref(),
        lines: &[],
        ways: &[Way::new(words.say(REOPEN), Look::Primary)],
    };
    let (tall, pressed) = docked::show(ui, view, &notice, column);
    if pressed[0].clicked() {
        orders.push(Order::tell::<Archive>(undo::restored(thread.id)));
    }
    tall
}

/// When and why Boite removed a worktree, and what became of its branch.
fn why(words: &Words, removed: &WorktreeRemoved) -> String {
    let when = words.past(removed.removed_at);
    let mut said = match (&removed.pull_request, removed.reason) {
        (Some(pull), RemovedBecause::PrMerged) => words.fill(MERGED, when).replace("{n}", &pull.number.to_string()),
        _ => words.fill(CLEAN, when),
    };
    if let Some(branch) = &removed.branch {
        said += " ";
        said += &words.fill(if removed.branch_deleted { BRANCH_GONE } else { BRANCH_KEPT }, branch);
    }
    said
}

/// Why a conversation has nowhere to work.
struct Trouble<'a> {
    path: &'a str,
    /// Boite removed its worktree once the work was settled.
    removed: Option<&'a WorktreeRemoved>,
    is_cleaned: bool,
    /// The folder of the project is gone too.
    project_too: bool,
    /// The project can give it a new worktree.
    worktree: bool,
}

impl<'a> Trouble<'a> {
    fn of(thread: &'a Thread, project: Option<&'a Project>) -> Option<Self> {
        let project_too = project.is_some_and(|project| project.missing == Some(true));
        let (gone, removed) = (thread.folder_gone.as_ref(), thread.worktree_removed.as_ref());
        let path = gone.map(|gone| &gone.path).or(removed.map(|removed| &removed.path));
        let path =
            path.or(project.filter(|_| project_too && thread.agent_session_id.is_none()).map(|own| &own.path))?;
        let has_git = project.is_none_or(|own| own.repository && own.kind != Some(ProjectKind::Drafts));
        let worktree = !project_too && gone.map_or(has_git, |gone| gone.worktree);
        Some(Self { path, removed, is_cleaned: removed.is_some() && gone.is_none(), project_too, worktree })
    }

    fn show(&self, ui: &Ui, view: &View, thread: &Thread, column: Rect, orders: &mut Vec<Order>) -> f32 {
        let (words, theme) = (view.set.words, view.set.theme);
        let mut info = words.fill(LOOKED, self.path);
        if let Some(removed) = self.removed {
            info = if self.is_cleaned { why(words, removed) } else { format!("{info} {}", why(words, removed)) };
        }
        let is_sub = thread.parent_thread_id.is_some();
        let place = words.fill(LAST_PLACE, self.path);
        let copy = match (self.project_too, self.worktree, &thread.branch) {
            (true, ..) => words.say(PROJECT_TOO).into(),
            (_, false, _) => words.say(NO_GIT).into(),
            (_, _, Some(branch)) => words.fill(COPY, branch),
            (_, _, None) => words.say(COPY_DEFAULT).into(),
        };
        let lines = if is_sub {
            vec![words.say(OF_PARENT).into(), place]
        } else {
            let means = [words.say(CHOOSE_MEANS).into(), words.fill(NEW_MEANS, &copy), words.say(NOT_BACK).into()];
            [words.say(NOTHING_RUNS).into(), place].into_iter().chain(means).collect()
        };
        let (first, second) =
            if self.worktree { (Look::Outline, Look::Primary) } else { (Look::Primary, Look::Outline) };
        let ways = [
            Way::new(words.say(CHECK_AGAIN), Look::Outline),
            Way::new(words.say(CHOOSE), first),
            Way { hint: &copy, off: !self.worktree, ..Way::new(words.say(NEW), second) },
        ];
        let notice = Notice {
            sign: (icon::FOLDER, if self.is_cleaned { theme.muted } else { theme.danger }),
            title: words.say(if self.is_cleaned { CLEANED } else { GONE }),
            info: Some(&info),
            lines: &lines,
            ways: if is_sub { &[] } else { &ways },
        };
        let (tall, pressed) = docked::show(ui, view, &notice, column);
        let [check, choose, new] = &pressed[..] else { return tall };
        let recover = |action, project_id| {
            Order::ask::<RecoverFolder>(RecoverParams { thread_id: thread.id, action, project_id }, move |row| {
                let is_gone = row.read().is_ok_and(|row| row.folder_gone.is_some());
                match action == FolderAction::Check && is_gone {
                    true => News::Then(Order::Say(STILL).into()),
                    false => News::Done,
                }
            })
        };
        if check.clicked() {
            orders.push(recover(FolderAction::Check, None));
        }
        if self.worktree && new.clicked() {
            orders.push(recover(FolderAction::Worktree, None));
        }
        menu::under(choose, |ui| {
            let mut projects = view.store.projects.iter().filter(|own| own.missing != Some(true)).peekable();
            if projects.peek().is_none() {
                menu::head(ui, view.set, words.say(NO_PROJECT));
            }
            ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for project in projects {
                    if menu::item(ui, view.set, icon::FOLDER, &project.name) {
                        orders.push(recover(FolderAction::Folder, Some(project.id)));
                    }
                }
            });
        });
        tall
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{Time, worktrees::MergedIn};

    #[test]
    fn a_folder_that_went_says_why() {
        let removed = WorktreeRemoved {
            path: "/work/reports".into(),
            branch: Some("feat/totals".into()),
            branch_deleted: true,
            reason: RemovedBecause::PrMerged,
            pull_request: Some(MergedIn { number: 12, url: String::new() }),
            removed_at: Time(Time::now().0 - 3 * 3_600_000),
        };
        let said = why(Words::of("en"), &removed);
        assert!(said.contains("after #12 was merged. Branch feat/totals was deleted."), "{said}");
        let kept = WorktreeRemoved { branch_deleted: false, reason: RemovedBecause::Clean, ..removed };
        let said = why(Words::of("fr"), &kept);
        assert!(said.ends_with("autre branche. La branche feat/totals existe toujours."), "{said}");
    }
}
