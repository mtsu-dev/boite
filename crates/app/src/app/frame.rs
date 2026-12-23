//! A frame of the window: where each surface stands. All of them are drawn from the one [`View`] made here, and what a
//! person does in them comes back as orders.

use super::{App, Order, Shown, View};
use crate::{
    activity,
    composer::Composer,
    conversation::Timeline,
    home,
    pictures::{self, Picture},
    rail::WIDE,
    sheet::{Setter, icon_button},
    texts::Text,
    theme::{COLUMN, FRAME_GAP, Face, RADIUS_LG, SIDEBAR, TEXT_META, TITLEBAR, Theme, icon},
    titlebar,
};
use egui::{
    Id, Rect, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo,
    accesskit::{Live, Role},
    pos2, vec2,
};

const LOOKING: Text = Text("Looking for Boite", "Recherche de Boite");
const DISMISS: Text = Text("Dismiss", "Fermer");

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        while let Ok(news) = self.link.news.try_recv() {
            self.hear(ui.ctx(), news);
        }
        let ctx = ui.ctx().clone();
        let set = Setter { ctx: &ctx, theme: Theme::of(&ctx), words: self.words };
        let mut orders = Vec::new();
        self.keys(ui, &set, &mut orders);
        self.store.unsent = self.composer.drafts.unsent();
        let done = self.sidebar.kept.display.done;
        if self.draw(ui, &set, &mut orders) {
            self.remember();
        }
        if self.sidebar.kept.display.done != done {
            self.list();
        }
        self.store.shells.sweep();
        for order in orders {
            self.obey(&ctx, order);
            ctx.request_repaint();
        }
        self.composer.keep(&ctx, &self.link, self.shown);
        pictures::sweep(&ctx);
    }
}

impl App {
    /// What a surface is drawn from, and a command is found with.
    pub(super) fn view<'a>(&'a self, set: &'a Setter) -> View<'a> {
        View { set, store: &self.store, shown: self.shown }
    }

    /// Says whether something was changed that is kept for the next time.
    fn draw(&mut self, ui: &mut Ui, set: &Setter, orders: &mut Vec<Order>) -> bool {
        // Made of the parts it reads: each surface changes one of the others.
        let view = &View { set, store: &self.store, shown: self.shown };
        let kept = &self.sidebar.kept;
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0, set.theme.frame);
        let left = if kept.hidden { FRAME_GAP } else { SIDEBAR + FRAME_GAP };
        let page = Rect::from_min_max(pos2(left, TITLEBAR), all.max - vec2(FRAME_GAP, FRAME_GAP));
        let mut place = self.panel.place(set.ctx, &kept.panel, view.shown.thread(), page);
        // One that was put away has no shell.
        let shells = view.thread().filter(|thread| !thread.archived).map(|thread| thread.id);
        let (page, foot, drawer) = self.drawer.place(set.ctx, &kept.shells, shells, place.page);
        (place.page, place.laid) = (page, place.laid.with_max_y(foot));
        ui.painter().rect_filled(page, RADIUS_LG, set.theme.background);
        ui.painter().rect_stroke(page, RADIUS_LG, Theme::hairline(set.theme.frame_edge), StrokeKind::Inside);

        let before = kept.clone();
        if !before.hidden {
            let ways = (!self.past.is_empty(), !self.future.is_empty());
            titlebar::tools(ui, view, &mut self.sidebar, ways, orders);
            let column = Rect::from_min_max(pos2(FRAME_GAP, TITLEBAR), pos2(SIDEBAR, all.bottom() - FRAME_GAP));
            match view.shown {
                Shown::Settings(_) => self.pages.nav(ui, view, column, orders),
                _ => self.sidebar.show(ui, view, column, orders),
            }
        }
        titlebar::place(ui, view, &mut self.sidebar, page, orders);
        let mut changed = self.sidebar.kept != before;
        match view.shown {
            _ if let Some(sheet) = &mut self.sheet => sheet.show(ui, view, page, orders),
            // Whether there is a project is not known yet.
            Shown::Nothing if !view.store.listed => {}
            Shown::Nothing | Shown::Draft(_) => home::show(ui, view, page, &mut self.composer, orders),
            Shown::Thread(_) if place.covers() => {}
            Shown::Thread(_) => {
                let room = UiBuilder::new().max_rect(place.laid).id_salt("conversation");
                ui.scope_builder(room, |ui| {
                    ui.set_clip_rect(page);
                    conversation(ui, view, place.laid, (&mut self.timeline, &mut self.composer), orders);
                });
                place.leave(self.composer.top);
            }
            Shown::Activity => activity::show(ui, view, page, self.sidebar.listed(ui, view.store), orders),
            Shown::Settings(on) => self.pages.show(ui, view, page, on, orders),
        }
        let kept = &mut self.sidebar.kept;
        changed |= drawer.is_some_and(|drawer| self.drawer.show(ui, view, &mut kept.shells, drawer, orders));
        changed |= self.panel.show(ui, view, &self.link, &mut kept.panel, &place, orders);

        // What covers all of the window.
        self.folders.take_if(|folders| !folders.show(ui, set, orders));
        self.search.take_if(|search| !search.show(ui, view, orders));
        self.looked.take_if(|(picture, name)| !look(ui, *picture, name, orders));
        problem(ui, view, page, orders);
        changed
    }
}

/// What was said, over the box where the person answers.
fn conversation(
    ui: &mut Ui,
    view: &View,
    mut page: Rect,
    (timeline, composer): (&mut Timeline, &mut Composer),
    orders: &mut Vec<Order>,
) {
    let score = timeline.score.as_mut().filter(|score| score.open);
    let team = view.store.open.as_ref().and_then(|open| open.team.as_ref());
    if let Some((score, team)) = score.zip(team.filter(|team| !team.members.is_empty())) {
        let (above, foot) = page.split_top_bottom_at_y(page.bottom() - score.tall(team, page));
        score.show(ui, view.set, team, foot, orders);
        page = above;
    }
    // The rail of the prompts has its room beside it, however narrow the page is.
    let width = (page.width() - 2.0 * WIDE - 2.0).min(COLUMN);
    let foot = Rect::from_min_max(
        pos2(page.center().x - width / 2.0, page.top()),
        pos2(page.center().x + width / 2.0, page.bottom() - 17.0),
    );
    let above = pos2(page.right() - 1.0, foot.bottom() - composer.height);
    let place = Rect::from_min_max(page.min + vec2(1.0, 1.0), above);
    ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("timeline"), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(place));
        timeline.show(ui, view.set, view.store, orders);
    });
    composer.show(ui, view, foot, orders);
}

/// A picture shown large. Says whether it stays.
fn look(ui: &mut Ui, picture: Picture, name: &str, orders: &mut Vec<Order>) -> bool {
    let (stays, asks) = picture.look(ui, name);
    orders.extend(asks.then_some(Order::Fetch(picture)));
    stays
}

/// What went wrong, until it is dismissed.
fn problem(ui: &Ui, view: &View, page: Rect, orders: &mut Vec<Order>) {
    let (set, store) = (view.set, view.store);
    let lost = (!store.connected).then_some(set.words.say(LOOKING));
    let Some(said) = store.problem.as_deref().or(lost) else {
        return;
    };
    let galley = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.foreground), page.width() - 120.0);
    let size = galley.size() + vec2(58.0, 16.0);
    let rect = Rect::from_center_size(pos2(page.center().x, page.top() + 30.0), size);
    let told = ui.interact(rect, Id::unique("problem"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Assertive));
    ui.painter().rect(rect, RADIUS_LG, set.theme.surface_2, Theme::hairline(set.theme.edge), StrokeKind::Inside);
    ui.painter().galley(rect.min + vec2(16.0, 8.0), galley, set.theme.foreground);
    if store.problem.is_some() {
        let close = pos2(rect.right() - 20.0, rect.center().y);
        if icon_button(ui, set, close, icon::CLOSE, 14.0, set.words.say(DISMISS), true) {
            orders.push(Order::Dismiss);
        }
    }
}
