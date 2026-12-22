//! The list of conversations, in a card for each project.

use crate::{
    app::{Order, Shown},
    sheet::{Look, Setter, icon_button, meta, press, spinner},
    store::{Store, busy, spoken},
    theme::{FRAME_GAP, Face, RADIUS_LG, RADIUS_MD, ROW, SIDEBAR, TEXT_BODY, TEXT_TITLE, TITLEBAR, Theme, icon},
    words::span,
};
use api::{
    ProjectId, ThreadId, Time,
    projects::Project,
    threads::{Thread, ThreadStatus},
};
use egui::{Color32, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use std::collections::HashSet;

/// The conversations of a project at rest that are listed until a person asks for the others.
const LISTED: usize = 10;

#[derive(Default)]
pub struct Sidebar {
    pub hidden: bool,
    folded: HashSet<ProjectId>,
    whole: HashSet<ProjectId>,
}

impl Sidebar {
    /// The conversations from the top of the list to its foot, without those of a folded card.
    pub fn rows(&self, store: &Store) -> Vec<ThreadId> {
        let open = cards(store).into_iter().filter(|(project, _)| !self.folded.contains(&project.id));
        open.flat_map(|(_, threads)| threads).map(|thread| thread.id).collect()
    }

    pub fn show(&mut self, ui: &mut Ui, set: &Setter, store: &Store, shown: Shown, orders: &mut Vec<Order>) {
        let list = Rect::from_min_max(pos2(0.0, TITLEBAR), pos2(SIDEBAR, ui.max_rect().bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(list).id_salt("sidebar"), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.add_space(3.0);
                for (project, threads) in cards(store) {
                    self.card(ui, set, project, &threads, shown, orders);
                    ui.add_space(FRAME_GAP);
                }
            });
        });
    }

    fn card(
        &mut self,
        ui: &mut Ui,
        set: &Setter,
        project: &Project,
        threads: &[&Thread],
        shown: Shown,
        orders: &mut Vec<Order>,
    ) {
        let theme = set.theme;
        let folded = self.folded.contains(&project.id);
        let all = self.whole.contains(&project.id);
        let listed = |(place, thread): &(usize, &&Thread)| {
            all || *place < LISTED || busy(thread) || shown == Shown::Thread(thread.id)
        };
        let rows: Vec<&Thread> = match folded {
            true => Vec::new(),
            false => threads.iter().enumerate().filter(listed).map(|(_, thread)| *thread).collect(),
        };
        let more = if folded { 0 } else { threads.len() - rows.len() };
        let lines = 1 + rows.len() + usize::from(more > 0);
        let (space, _) = ui.allocate_exact_size(vec2(SIDEBAR, lines as f32 * ROW + 8.0), Sense::hover());
        if !ui.is_rect_visible(space) {
            return;
        }
        let card = Rect::from_min_max(pos2(FRAME_GAP, space.top()), space.max);
        ui.painter().rect_filled(card, RADIUS_LG, theme.card);
        let row = |line: usize| {
            let top = card.top() + 4.0 + line as f32 * ROW;
            Rect::from_min_size(pos2(card.left() + 4.0, top), vec2(card.width() - 8.0, ROW))
        };
        if head(ui, set, project, threads, row(0), folded, orders) {
            toggle(&mut self.folded, project.id);
        }
        for (line, thread) in rows.iter().enumerate() {
            let rect = row(line + 1);
            if ui.is_rect_visible(rect) && conversation(ui, set, thread, rect, shown) {
                orders.push(Order::Show(Shown::Thread(thread.id)));
            }
        }
        if more > 0 {
            let rect = row(lines - 1);
            let name = set.words.more(more);
            if press(ui, ui.scope_id().with((project.id, "more")), rect, &name, Look::Bare, theme).clicked() {
                toggle(&mut self.whole, project.id);
            }
            let name = meta(set, name, theme.muted);
            ui.painter().galley(pos2(card.left() + 35.0, rect.center().y - name.size().y / 2.0), name, theme.muted);
        }
    }
}

/// Each project with its conversations, the newest project first.
fn cards(store: &Store) -> Vec<(&Project, Vec<&Thread>)> {
    let mut projects: Vec<_> = store.projects.iter().filter(|project| project.archived != Some(true)).collect();
    projects.sort_by_key(|project| std::cmp::Reverse(project.created_at.0));
    let listed = |thread: &&Thread| !thread.archived && thread.parent_thread_id.is_none();
    let threads = |id| store.threads.iter().filter(listed).filter(|thread| thread.project_id == Some(id)).collect();
    projects.into_iter().map(|project| (project, threads(project.id))).collect()
}

/// The name of a project, which folds its card. Says whether it was pressed.
fn head(
    ui: &Ui,
    set: &Setter,
    project: &Project,
    threads: &[&Thread],
    rect: Rect,
    folded: bool,
    orders: &mut Vec<Order>,
) -> bool {
    let (theme, middle) = (set.theme, rect.center().y);
    let pressed = press(ui, ui.scope_id().with(project.id), rect, &project.name, Look::Bare, theme);
    let tile = Rect::from_center_size(pos2(rect.left() + 14.0, middle), Vec2::splat(18.0));
    ui.painter().rect_filled(tile, 5, theme.surface_3);
    let letter: String = project.name.chars().take(1).flat_map(char::to_uppercase).collect();
    let letter = meta(set, letter, theme.muted);
    ui.painter().galley(tile.center() - letter.size() / 2.0, letter, theme.muted);
    let name = Theme::text(Face::Title, TEXT_TITLE, theme.foreground);
    let name = set.line(&project.name, name, rect.width() - 130.0);
    let right = rect.left() + 31.0 + name.size().x;
    ui.painter().galley(pos2(rect.left() + 31.0, middle - name.size().y / 2.0), name, theme.foreground);
    let chevron = set.icon(if folded { icon::CHEVRON_RIGHT } else { icon::CHEVRON_DOWN }, 16.0, theme.muted);
    ui.painter().galley(pos2(right + 8.0, middle - 8.0) - vec2(0.0, 4.0), chevron, theme.muted);

    if ui.rect_contains_pointer(rect) {
        let plus = pos2(rect.right() - 20.0, middle);
        let name = format!("{}: {}", set.words.new_conversation, project.name);
        if icon_button(ui, set, plus, icon::PLUS, 14.0, &name, true) {
            orders.push(Order::Show(Shown::Draft(project.id)));
            return false;
        }
    }
    // How many need the person: those that wait, and the failures nobody saw.
    let waiting = threads.iter().filter(|thread| thread.status == ThreadStatus::Waiting).count();
    let failed = threads.iter().filter(|thread| thread.status == ThreadStatus::Error && thread.unread).count();
    if waiting + failed > 0 {
        let (status, color) = match waiting {
            0 => (ThreadStatus::Error, theme.danger),
            _ => (ThreadStatus::Waiting, theme.live),
        };
        let count = (waiting + failed).to_string();
        let count = set.line(count, Theme::text(Face::Title, 13.5, color), f32::INFINITY);
        let left = rect.right() - 40.0 - count.size().x;
        ui.painter().galley(pos2(left, middle - count.size().y / 2.0), count, color);
        signal(ui, set, status, pos2(left - 9.0, middle));
    }
    pressed.clicked()
}

/// A conversation: who works in it, its name, and how it stands.
fn conversation(ui: &Ui, set: &Setter, thread: &Thread, rect: Rect, shown: Shown) -> bool {
    let (theme, middle) = (set.theme, rect.center().y);
    if shown == Shown::Thread(thread.id) {
        ui.painter().rect_filled(rect, RADIUS_MD, theme.active);
    }
    let pressed = press(ui, ui.scope_id().with(thread.id), rect, &thread.title, Look::Bare, theme);
    let initial: String = thread.provider_id.chars().take(1).flat_map(char::to_uppercase).collect();
    let initial = set.line(initial, Theme::text(Face::Title, 10.0, theme.muted), f32::INFINITY);
    ui.painter().galley(pos2(rect.left() + 14.0, middle) - initial.size() / 2.0, initial, theme.muted);

    let (state, color) = match thread.status {
        ThreadStatus::Waiting => (set.words.needs_you.to_string(), theme.live),
        ThreadStatus::Error => (set.words.failed.to_string(), theme.danger),
        ThreadStatus::Running | ThreadStatus::Queued => {
            (span(thread.running_since.unwrap_or(thread.updated_at), Time::now()), theme.accent)
        }
        ThreadStatus::Idle if thread.unread => (set.words.done.to_string(), theme.success),
        ThreadStatus::Idle => (set.words.ago(spoken(thread)), theme.muted),
    };
    let state = meta(set, state, color);
    let mut right = rect.right() - 11.0 - state.size().x;
    ui.painter().galley(pos2(right, middle - state.size().y / 2.0), state, color);
    if !matches!(thread.status, ThreadStatus::Idle) {
        right -= if thread.status == ThreadStatus::Waiting { 8.0 } else { 10.0 };
        signal(ui, set, thread.status, pos2(right, middle));
        right -= 8.0;
    }
    let left = rect.left() + 31.0;
    let title = Theme::text(Face::Text, TEXT_BODY, theme.foreground);
    let title = set.line(&thread.title, title, right - 10.0 - left);
    ui.painter().galley(pos2(left, middle - title.size().y / 2.0), title, theme.foreground);
    pressed.clicked()
}

/// The small mark of a state.
fn signal(ui: &Ui, set: &Setter, status: ThreadStatus, center: Pos2) {
    let theme = set.theme;
    match status {
        ThreadStatus::Waiting => drop(ui.painter().circle_filled(center, 4.0, theme.live)),
        ThreadStatus::Error => {
            ui.painter().circle_filled(center, 6.0, theme.danger);
            let mark = set.line("!", Theme::text(Face::Title, 10.0, Color32::WHITE), f32::INFINITY);
            ui.painter().galley(center - mark.size() / 2.0, mark, Color32::WHITE);
        }
        ThreadStatus::Running | ThreadStatus::Queued => spinner(ui, center, 4.2, theme.accent),
        ThreadStatus::Idle => {}
    }
}

fn toggle(set: &mut HashSet<ProjectId>, id: ProjectId) {
    if !set.remove(&id) {
        set.insert(id);
    }
}
