//! A project in the list: what of it is shown, how many of its conversations wait, work, are done or archived, and what
//! can be done with it.

pub mod head;
pub mod signs;

use crate::{
    app::{Order, Shown, View},
    imports, menu,
    naming::Named,
    order::{Card, Row, State},
    pages::{Page, sights::SEEN},
    phrases::Counted,
    portraits,
    sheet::{Setter, spinner},
    sidebar::categories,
    tech,
    texts::{COPY_PATH, NEW_CONVERSATION, REMOVE_IT, RENAME, Text},
    theme::{Face, Theme, icon},
    undo,
};
use api::ProjectId;
use api::projects::{
    Project, ProjectParams, RefreshIcon, Remove, SetAutoArchiveMergedPr, SetAutoRemoveWorktrees, SetWorktreeDefault,
    SwitchParams,
};
use egui::{Id, Pos2, Rect, Ui, Vec2, containers::menu::SubMenu};

pub const ARCHIVE_PROJECT: Text = Text("Archive project", "Archiver le projet");

/// What of a project the list shows.
#[derive(Clone, Copy, Default)]
pub struct Open {
    pub folded: bool,
    /// It stands in a category, or can.
    pub sorted: bool,
    /// A person can take it to another place.
    pub moves: bool,
    /// Those at work are a part of it that folds.
    pub grouped: bool,
    /// How many they are has a line of its own, and stays there once nothing needs the person.
    pub under: bool,
    /// Another machine has one of the same name.
    pub twin: bool,
    pub working: bool,
    pub done: bool,
    pub archived: bool,
}

impl Open {
    /// Whether its head says how many work: only where no row does.
    fn tells_working(self, needs: usize, room: head::Room) -> bool {
        let is_alone = needs == 0 && (self.folded || !self.under);
        (self.grouped || self.folded) && (is_alone || (self.grouped && !self.folded && room.has_working()))
    }
}

/// What was pressed on a head.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    Name,
    Count(Counted),
}

/// How many conversations of a project count for each pill.
pub struct Counts {
    waiting: usize,
    failed: usize,
    pub working: usize,
    pub done: usize,
    pub archived: usize,
}

impl Counts {
    pub fn of(project: &Project, card: &Card, shows_done: bool) -> Self {
        let count = |is: &dyn Fn(&Row) -> bool| card.rows.iter().filter(|row| is(row)).count();
        let done = project.done_threads.unwrap_or_default() as usize;
        Self {
            waiting: count(&|row| row.state == State::Waits),
            failed: count(&|row| row.state == State::Failed && row.needs()),
            working: count(&|row| row.state.is_busy()),
            done: if shows_done { 0 } else { done },
            archived: (project.archived_threads.unwrap_or_default() as usize).saturating_sub(done),
        }
    }

    pub fn needs(&self) -> usize {
        self.waiting + self.failed
    }
}

/// What has the keyboard when it is on this project.
pub fn id(project: ProjectId) -> Id {
    Id::unique(("project", project))
}

pub fn ring(ui: &Ui, theme: &Theme, center: Pos2) {
    spinner(ui, center, 4.75, theme.accent_text);
}

pub fn actions(ui: &mut Ui, view: &View, (project, open): (&Project, Open), orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    // Nothing can begin in a folder that is gone.
    ui.add_enabled_ui(project.missing != Some(true), |ui| {
        if menu::item(ui, set, icon::PLUS, words.say(NEW_CONVERSATION)) {
            orders.push(Order::Show(Shown::Draft(project.id)));
        }
    });
    menu::copies(ui, set, (icon::COPY, words.say(COPY_PATH)), &project.path, orders);
    // Where conversations without a project go has a name and a place of its own.
    let is_own = project.kind.is_none();
    if is_own && menu::item(ui, set, icon::PENCIL_LINE, words.say(RENAME)) {
        orders.push(Order::Name(Named::Project(project.id), project.name.clone()));
    }
    if open.sorted {
        categories::choose(ui, view, project, orders);
    }
    if !is_own {
        return;
    }
    menu::rule(ui, set);
    let more = menu::more(ui, set, icon::GEAR, words.say(MANAGE));
    SubMenu::new().show(ui, &more, |ui| manage(ui, view, project, orders));
}

/// How Boite treats a project, and the ways to have it out of the list.
fn manage(ui: &mut Ui, view: &View, project: &Project, orders: &mut Vec<Order>) {
    let (set, words, project_id) = (view.set, view.set.words, project.id);
    for (mark, name, up) in [(icon::ARROW_UP, UP, true), (icon::ARROW_DOWN, DOWN, false)] {
        if menu::item(ui, set, mark, words.say(name)) {
            orders.push(Order::Shift(project_id, up));
        }
    }
    menu::rule(ui, set);
    imports::item(ui, view, project, orders);
    if project.repository {
        let fresh = project.worktree_default == Some(true);
        if menu::choice(ui, set, fresh, words.say(IN_WORKTREES), None) {
            orders.push(Order::tell::<SetWorktreeDefault>(SwitchParams { project_id, enabled: !fresh }));
        }
        after_work(ui, set, project, orders);
    }
    if menu::item(ui, set, icon::MONITOR, words.say(SEEN)) {
        orders.push(Order::Setting(Page::Machines, Some(SEEN.0)));
    }
    if project.missing != Some(true) && menu::item(ui, set, icon::REFRESH, words.say(REFRESH_ICON)) {
        orders.push(Order::tell::<RefreshIcon>(ProjectParams { project_id }));
    }
    menu::rule(ui, set);
    if menu::item(ui, set, icon::ARCHIVE, words.say(ARCHIVE_PROJECT)) {
        orders.push(undo::archive_project(words, project));
    }
    // Its conversations stop, so it is asked for twice.
    let remove = menu::grave(ui, set, words.say(REMOVE), (Some(words.say(REMOVED)), false));
    SubMenu::new().show(ui, &remove, |ui| {
        if menu::item(ui, set, icon::TRASH, &words.fill(REMOVE_IT, &project.name)) {
            orders.push(Order::tell::<Remove>(ProjectParams { project_id }));
        }
    });
}

/// What Boite does with a conversation of the project that is over: after a merge, and with its worktree.
pub fn after_work(ui: &mut Ui, set: &Setter, project: &Project, orders: &mut Vec<Order>) {
    let switch = |on: bool| SwitchParams { project_id: project.id, enabled: !on };
    let asks = project.auto_archive_merged_pr != Some(false);
    if menu::choice(ui, set, asks, set.words.say(ASKS), None) {
        orders.push(Order::tell::<SetAutoArchiveMergedPr>(switch(asks)));
    }
    let cleans = project.auto_remove_worktrees != Some(false);
    if menu::choice(ui, set, cleans, set.words.say(CLEANS), None) {
        orders.push(Order::tell::<SetAutoRemoveWorktrees>(switch(cleans)));
    }
}

const REFRESH_ICON: Text = Text("Refresh icon", "Rafraîchir l'icône");
const MANAGE: Text = Text("Manage project", "Gérer le projet");
const UP: Text = Text("Move project up", "Monter le projet");
const DOWN: Text = Text("Move project down", "Descendre le projet");
const IN_WORKTREES: Text = Text("Worktree by default", "Worktree par défaut");
const ASKS: Text = Text("Ask to finish after merge", "Proposer de terminer après merge");
const CLEANS: Text = Text("Remove settled worktrees", "Supprimer les worktrees terminés");
pub const REMOVE: Text = Text("Remove from Boite", "Retirer de Boite");
pub const REMOVED: Text =
    Text("Its conversations stop. The files stay.", "Ses conversations s'arrêtent. Les fichiers restent.");

/// The logo of a project, or its letter.
pub fn tile(ui: &Ui, set: &Setter, project: &Project, center: Pos2) {
    sized(ui, set, project, center, 18.0);
}

/// The same, as wide as that.
pub fn sized(ui: &Ui, set: &Setter, project: &Project, center: Pos2, wide: f32) {
    let place = Rect::from_center_size(center, Vec2::splat(wide));
    if portraits::show_logo(ui, project, place) || tech::show(ui, set.theme, project, place) {
        return;
    }
    ui.painter().rect_filled(place, 5, set.theme.surface_3);
    let letter: String = project.name.chars().take(1).flat_map(char::to_uppercase).collect();
    let letter = set.line(letter, Theme::text(Face::Text, wide - 5.0, set.theme.muted), f32::INFINITY);
    ui.painter().galley(center - letter.size() / 2.0, letter, set.theme.muted);
}
