//! The projects without a conversation, and those that were archived: a card each, which begins a conversation.

use crate::{
    app::{Order, Seat, Shown, View},
    card::{
        self, ARCHIVE_PROJECT, Counts, Open, Pressed, REMOVE, REMOVED, actions,
        head::Room,
        signs::{gone, is_renamed, rename, signs},
    },
    menu,
    motion::light,
    naming::Naming,
    phrases::Counted,
    sheet::{Look, meta, press},
    texts::{ACTIONS_OF, COPY_PATH, REMOVE_IT, RESTORE, Text},
    theme::{FRAME_GAP, Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_TITLE, Theme, icon},
    undo,
};
use api::{
    ProjectId,
    projects::{Archive, ArchiveParams, Project, ProjectParams, Remove},
};
use egui::{Color32, Id, Popup, Rect, Sense, Ui, pos2, vec2};

const NEW_IN: Text = Text("New conversation in {}", "Nouvelle conversation dans {}");
const BACK_AND_NEW: Text = Text("Restore {} and start a conversation", "Restaurer {} et démarrer une conversation");
const RESTORE_IT: Text = Text("Restore {}", "Restaurer {}");
/// The air inside a card, and the height of its line.
const PAD: f32 = 4.0;
const LINE: f32 = 38.0;
/// The room of the two buttons at its end, which its counts leave free.
const BUTTONS: f32 = 64.0;

/// The order of their names. The name of the machine settles a tie.
pub(super) fn by_name(view: &View, (seat, project): (Seat, ProjectId)) -> (String, String) {
    let project = view.machines.store(seat).and_then(|store| store.project(project));
    (project.map(|project| project.name.to_lowercase()).unwrap_or_default(), view.machines.name(seat).into())
}

/// The head of a project without a conversation. What was done or archived there is under it, once its count is pressed.
pub(super) fn head(
    ui: &mut Ui,
    view: &View,
    project: &Project,
    (place, counts, open): (Rect, &Counts, Open),
    naming: &mut Option<Naming>,
    orders: &mut Vec<Order>,
) -> Option<Pressed> {
    let (set, words, id) = (view.set, view.set.words, card::id(project.id));
    if is_renamed(project, naming) {
        let left =
            signs(ui, view, (project, open, Room(place.width() + 8.0)), pos2(place.left() + 5.0, place.center().y));
        rename(ui, set, place.with_min_x(left), naming, orders);
        return None;
    }
    let near = is_near(ui, id, place, ["away", "more"]);
    let lit = light(ui.ctx(), id.with("near"), near);
    if lit > 0.0 {
        ui.painter().rect_filled(place, RADIUS_SM, set.theme.hover.gamma_multiply(lit));
    }
    let pressed = press(ui, id, place, &project.name, Look::Drawn, set.theme);
    menu::beside(ui, &pressed, |ui| actions(ui, view, (project, open), orders));
    let is_gone = project.missing == Some(true);
    if is_gone {
        // No conversation can start in a folder that is gone: the menu has what can still be done.
        menu::under(&pressed, |ui| actions(ui, view, (project, open), orders));
    } else if pressed.clicked() {
        orders.push(Order::Show(Shown::Draft(project.id)));
    }
    let mut asked = None;
    let mut right = place.right() - BUTTONS;
    for (what, count, on) in
        [(Counted::Archived, counts.archived, open.archived), (Counted::Done, counts.done, open.done)]
    {
        if count > 0 {
            let (left, clicked) = counter(ui, view, project, (what, count, on), pos2(right, place.center().y));
            asked = asked.or(clicked.then_some(Pressed::Count(what)));
            right = left - 2.0;
        }
    }
    name(ui, view, project, (place.with_max_x(right), open), set.theme.foreground);
    let said =
        if is_gone { project.path.clone() } else { format!("{}\n{}", words.fill(NEW_IN, &project.name), project.path) };
    pressed.on_hover_text(said);
    if near {
        let at = pos2(place.right() - 17.0, place.center().y);
        if project.kind.is_none() {
            let away = menu::slight(
                ui,
                set,
                id.with("away"),
                at - vec2(30.0, 0.0),
                (icon::ARCHIVE, 13.0),
                words.say(ARCHIVE_PROJECT),
            );
            if away.clicked() {
                orders.push(undo::archive_project(words, project));
            }
        }
        let more =
            menu::slight(ui, set, id.with("more"), at, (icon::MORE, 13.0), &words.fill(ACTIONS_OF, &project.name));
        menu::about(&more, &project.name, |ui| actions(ui, view, (project, open), orders));
    }
    asked
}

/// One that was archived, a step quieter until the pointer is on it.
pub(super) fn archived(ui: &mut Ui, view: &View, (seat, project): (Seat, ProjectId), orders: &mut Vec<Order>) {
    let card = ui.allocate_response(vec2(ui.available_width(), LINE + 2.0 * PAD + FRAME_GAP), Sense::hover()).rect;
    let card = card.with_max_y(card.bottom() - FRAME_GAP);
    if !ui.is_rect_visible(card) {
        return;
    }
    ui.painter().rect_filled(card, RADIUS_LG, view.set.theme.card);
    view.on(seat, orders, |view, orders| {
        view.store
            .project(project)
            .into_iter()
            .for_each(|project| shelved(ui, view, project, card.shrink(PAD), orders));
    });
}

fn shelved(ui: &mut Ui, view: &View, project: &Project, place: Rect, orders: &mut Vec<Order>) {
    let (set, words, id) = (view.set, view.set.words, Id::unique(("shelf", project.id)));
    let near = is_near(ui, id, place, ["back", "more"]);
    let lit = light(ui.ctx(), id.with("near"), near);
    if lit > 0.0 {
        ui.painter().rect_filled(place, RADIUS_SM, set.theme.hover.gamma_multiply(lit));
    }
    let pressed = press(ui, id, place, &project.name, Look::Drawn, set.theme);
    menu::beside(ui, &pressed, |ui| choices(ui, view, project, orders));
    if pressed.clicked() {
        orders.push(restored(project.id));
        if project.missing != Some(true) {
            orders.push(Order::Show(Shown::Draft(project.id)));
        }
    }
    let ink = set.theme.muted.lerp_to_gamma(set.theme.foreground, lit);
    let open = Open::default();
    ui.set_opacity(egui::lerp(0.55..=1.0, lit));
    let left = signs(ui, view, (project, open, Room(place.width() + 8.0)), pos2(place.left() + 5.0, place.center().y));
    ui.set_opacity(1.0);
    title(ui, view, project, (place.with_max_x(place.right() - BUTTONS), left, open), ink);
    pressed.on_hover_text(format!("{}\n{}", words.fill(BACK_AND_NEW, &project.name), project.path));
    if near {
        let at = pos2(place.right() - 17.0, place.center().y);
        let said = words.fill(RESTORE_IT, &project.name);
        if menu::slight(ui, set, id.with("back"), at - vec2(30.0, 0.0), (icon::AGAIN, 13.0), &said).clicked() {
            orders.push(restored(project.id));
        }
        let more =
            menu::slight(ui, set, id.with("more"), at, (icon::MORE, 13.0), &words.fill(ACTIONS_OF, &project.name));
        menu::about(&more, &project.name, |ui| choices(ui, view, project, orders));
    }
}

/// Whether the pointer or the keyboard is on it or on one of its buttons.
fn is_near(ui: &Ui, id: Id, place: Rect, buttons: [&str; 2]) -> bool {
    let own = [id, id.with(buttons[0]), id.with(buttons[1])];
    ui.rect_contains_pointer(place)
        || ui.memory(|memory| memory.focused()).is_some_and(|focused| own.contains(&focused))
        || Popup::is_id_open(ui.ctx(), id.with("more").with("popup"))
}

fn name(ui: &Ui, view: &View, project: &Project, (place, open): (Rect, Open), ink: Color32) {
    let left = signs(ui, view, (project, open, Room(place.width() + 8.0)), pos2(place.left() + 5.0, place.center().y));
    title(ui, view, project, (place, left, open), ink);
}

/// Its name from `left`, then its machine when another one has a project of that name.
fn title(ui: &Ui, view: &View, project: &Project, (place, left, open): (Rect, f32, Open), ink: Color32) {
    let (set, theme, middle) = (view.set, view.set.theme, place.center().y);
    let is_gone = project.missing == Some(true);
    let host = open.twin.then(|| meta(set, view.machines.name(view.seat), theme.muted));
    let beside = host.as_ref().map_or(0.0, |host| host.size().x + 8.0) + if is_gone { 21.0 } else { 0.0 };
    let mut format = Theme::text(Face::Title, TEXT_TITLE, if is_gone { theme.subtle } else { ink });
    if is_gone {
        format.strikethrough = Theme::hairline(theme.subtle);
    }
    let name = set.line(&project.name, format, (place.right() - left - beside).max(20.0));
    let mut end = left + name.size().x + 8.0;
    ui.painter().galley(pos2(left, middle - name.size().y / 2.0), name, ink);
    if let Some(host) = host {
        let wide = host.size().x;
        ui.painter().galley(pos2(end, middle - host.size().y / 2.0), host, theme.muted);
        end += wide + 8.0;
    }
    if is_gone {
        gone(ui, set, card::id(project.id), pos2(end, middle));
    }
}

/// How many were done or archived there. It ends at `right`; says where it begins, and whether it was pressed.
fn counter(
    ui: &Ui,
    view: &View,
    project: &Project,
    (what, count, on): (Counted, usize, bool),
    right: egui::Pos2,
) -> (f32, bool) {
    let (set, theme) = (view.set, view.set.theme);
    let ink = if on { theme.foreground } else { theme.muted };
    let number = meta(set, count.to_string(), ink);
    let wide = (28.0 + number.size().x).max(30.0);
    let place = Rect::from_min_max(right - vec2(wide, 13.0), right + vec2(0.0, 13.0));
    if on {
        ui.painter().rect_filled(place, RADIUS_MD, theme.active);
    }
    let said = set.words.counted(&project.name, count, what);
    let pressed = press(ui, Id::unique((what as u8, project.id)), place, &said, Look::Bare, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(on));
    let (sign, own) = if what == Counted::Done { (icon::CHECKS, theme.success) } else { (icon::ARCHIVE, ink) };
    let sign = set.icon(sign, 12.0, own);
    ui.painter().galley(pos2(place.left() + 6.0, right.y - sign.size().y / 2.0), sign, own);
    ui.painter().galley(pos2(place.left() + 22.0, right.y - number.size().y / 2.0), number, ink);
    (place.left(), pressed.on_hover_text(said).clicked())
}

fn restored(project_id: ProjectId) -> Order {
    Order::tell::<Archive>(ArchiveParams { project_id, archived: Some(false) })
}

fn choices(ui: &mut Ui, view: &View, project: &Project, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    if menu::item(ui, set, icon::AGAIN, words.say(RESTORE)) {
        orders.push(restored(project.id));
    }
    menu::copies(ui, set, (icon::COPY, words.say(COPY_PATH)), &project.path, orders);
    let remove = menu::grave(ui, set, words.say(REMOVE), (Some(words.say(REMOVED)), false));
    menu::further(ui, set, &remove, |ui| {
        if menu::item(ui, set, icon::TRASH, &words.fill(REMOVE_IT, &project.name)) {
            orders.push(Order::tell::<Remove>(ProjectParams { project_id: project.id }));
        }
    });
}
