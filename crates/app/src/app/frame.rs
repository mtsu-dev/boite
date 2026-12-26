//! A frame of the window: where each surface stands. All of them are drawn from the one [`View`] made here, and what a
//! person does in them comes back as orders.

use super::{App, Order, Shown, View, regions::Region};
use crate::{
    activity,
    composer::Composer,
    conversation::Timeline,
    desk::{
        Wish,
        away::{Away, RESTART},
        bar, dropping,
        failure::Watch,
    },
    home, incidents, pictures,
    rail::WIDE,
    sheet::{Look, Setter, press},
    theme::{FRAME_GAP, Face, NAV, RADIUS_LG, TEXT_META, TITLEBAR, Theme},
    titlebar, welcome,
};
use egui::{
    Context, Id, Rect, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo,
    accesskit::{Live, Role},
    pos2, vec2,
};

impl eframe::App for App {
    /// Also called while the window is hidden, minimized or behind others: the core goes on speaking, nobody is recorded
    /// who does not see it, and that is when what happens is told elsewhere.
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if ctx.input(|input| input.viewport().visible() == Some(false)) {
            self.composer.cover(&self.link);
            self.pages.voice.input.stop();
        }
        self.grant_all(ctx);
        while let Ok(news) = self.link.news.try_recv() {
            self.hear(ctx, news);
        }
        self.look(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, native: &mut eframe::Frame) {
        let _frame = self.watch.as_ref().map(Watch::frame);
        home::name(&mut self.store.projects, self.words);
        let ctx = ui.ctx().clone();
        self.hide_once(&ctx);
        let set = Setter { ctx: &ctx, theme: &Theme::of(&ctx), words: self.words };
        let mut orders = Vec::new();
        bar::ground(ui, self.desk.frame, &mut orders);
        if self.hold.hears(ui) {
            orders.push(Order::Desk(Wish::Quit));
        }
        self.expire(&ctx);
        self.composer.secret.tend(ui, &self.store, self.shown);
        self.keys(ui, &set, &mut orders);
        self.store.unsent = self.composer.drafts.unsent();
        self.store.drafts = self.composer.drafts.entries();
        self.tours();
        let done = self.sidebar.kept.display.done;
        let said = self.draw(ui, &set, &mut orders);
        self.hold.show(&set, said);
        dropping::show(&set);
        let has_box = matches!(self.shown, Shown::Nothing | Shown::Draft(_) | Shown::Unsent(_) | Shown::Thread(_));
        dropping::take(&ctx, has_box, &mut orders);
        bar::over(ui, &set, self.desk.frame, native, &mut orders);
        if self.sidebar.kept.display.done != done {
            self.list();
        }
        self.store.shells.sweep();
        for order in orders {
            self.watch.iter().for_each(|watch| watch.asked(&order));
            self.obey(&ctx, order);
            ctx.request_repaint();
        }
        self.composer.keep(&ctx, &self.link, self.shown);
        // An edge that is pulled is written down where it is left.
        if self.sidebar.kept != self.written && !ctx.input(|input| input.pointer.any_down()) {
            self.remember();
        }
        self.composer.tend(&ctx, &self.link, self.shown);
        self.store.typed.tend(&ctx).into_iter().for_each(|why| self.store.problems.say(why));
        pictures::sweep(&ctx);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.store.typed.leave();
    }
}

impl App {
    /// What a surface is drawn from, and a command is found with.
    pub(super) fn view<'a>(&'a self, set: &'a Setter) -> View<'a> {
        View { set, store: &self.store, shown: self.shown }
    }

    /// Draws all of it, and says where what stands at the top of the page ends.
    fn draw(&mut self, ui: &mut Ui, set: &Setter, orders: &mut Vec<Order>) -> f32 {
        // Made of the parts it reads: each surface changes one of the others.
        let view = &View { set, store: &self.store, shown: self.shown };
        let kept = &self.sidebar.kept;
        let side = kept.side();
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0, set.theme.frame);
        // The settings have their list, whether that of the conversations shows or not.
        let settles = matches!(view.shown, Shown::Settings(_));
        let left = match (settles, kept.hidden) {
            (true, _) => NAV + FRAME_GAP,
            (false, true) => FRAME_GAP,
            (false, false) => side + FRAME_GAP,
        };
        let mut page = Rect::from_min_max(pos2(left, TITLEBAR), all.max - vec2(FRAME_GAP, FRAME_GAP));
        let tour = self.welcome.is_some().then(|| welcome::place(all, &mut page));
        let mut place = self.panel.place(set.ctx, &kept.panel, view.shown.thread(), page);
        // One that was put away has no shell.
        let shells = view.thread().filter(|thread| !thread.archived).map(|thread| thread.id);
        let (page, foot, drawer) = self.drawer.place(set.ctx, &kept.shells, shells, place.page);
        (place.page, place.laid) = (page, place.laid.with_max_y(foot));
        self.regions.clear();
        ui.painter().rect_filled(page, RADIUS_LG, set.theme.background);
        ui.painter().rect_stroke(page, RADIUS_LG, Theme::hairline(set.theme.frame_edge), StrokeKind::Inside);

        if settles {
            let above = if bar::room(set.ctx)[0] > 0.0 { TITLEBAR } else { 6.0 };
            let column = Rect::from_min_max(pos2(FRAME_GAP, above), pos2(NAV, all.bottom() - FRAME_GAP));
            self.pages.nav(ui, view, column, orders);
        } else if !kept.hidden {
            let ways = (!self.past.is_empty(), !self.future.is_empty());
            titlebar::tools(ui, view, &mut self.sidebar, ways, orders);
            let column = Rect::from_min_max(pos2(FRAME_GAP, TITLEBAR), pos2(side, all.bottom() - FRAME_GAP));
            self.regions.push((Region::List, column));
            self.sidebar.show(ui, view, column, orders);
            self.sidebar.edge(ui, view, column);
        }
        if !settles {
            titlebar::place(ui, view, &mut self.sidebar, page, orders);
        }
        match view.shown {
            _ if let Some(sheet) = &mut self.sheet => sheet.show(ui, view, page, orders),
            // Whether there is a project is not known yet.
            Shown::Nothing if !view.store.listed => {}
            Shown::Nothing | Shown::Draft(_) | Shown::Unsent(_) => {
                self.regions.push((Region::Box, page));
                home::show(ui, view, page, &mut self.composer, orders);
            }
            Shown::Thread(_) if place.covers() => {}
            Shown::Thread(_) => {
                let head = self.forked.show(ui, view, place.laid, orders);
                let laid = place.laid.with_min_y(place.laid.top() + head);
                let room = UiBuilder::new().max_rect(laid).id_salt("conversation");
                ui.scope_builder(room, |ui| {
                    ui.set_clip_rect(page);
                    conversation(ui, view, laid, (&mut self.timeline, &mut self.composer), orders);
                });
                let (find, timeline) = (&mut self.find, &mut self.timeline);
                find.take_if(|find| !find.show(ui, view, laid, timeline, orders));
                let (said, below) = place.laid.split_top_bottom_at_y(self.composer.top);
                self.regions.extend([(Region::Said, said), (Region::Box, below)]);
                place.leave(self.composer.top);
            }
            Shown::Activity => activity::show(ui, view, page, self.sidebar.listed(ui, view.store), orders),
            Shown::Incidents => incidents::show(ui, view, page, orders),
            Shown::Settings(on) => self.pages.show(ui, view, page, on, orders),
        }
        let kept = &mut self.sidebar.kept;
        if let Some(drawer) = drawer {
            self.drawer.show(ui, view, &mut kept.shells, drawer, orders);
        }
        self.regions.extend(place.ground().map(|ground| (Region::Panel, ground)));
        self.panel.show(ui, view, &self.link, &mut kept.panel, &place, orders);

        if let Some(place) = tour {
            self.regions.push((Region::Tour, place));
            if self.welcome.take_if(|tour| !tour.show(ui, view, place, orders)).is_some() {
                kept.toured = welcome::TOUR;
            }
        }

        let covered = ui.memory(|memory| memory.top_modal_layer().is_some());
        let free = !covered && !self.toasts.any && tour.is_none() && self.sheet.is_none() && !place.covers();
        if !kept.hushed {
            let corner = pos2(place.laid.right() - 16.0, self.composer.top - 8.0);
            kept.hushed = self.census.show(ui, view, (corner, free), orders);
        }

        // What covers all of the window.
        self.folders.take_if(|folders| !folders.show(ui, set, orders));
        self.imports.take_if(|imports| !imports.show(ui, view, orders));
        self.sidebar.later.take_if(|later| !later.show(ui, view, orders));
        self.sidebar.leaving.take_if(|leaving| !leaving.show(ui, set, orders));
        self.search.take_if(|search| !search.show(ui, view, orders));
        self.looked.take_if(|viewer| !viewer.show(ui, set, orders));
        self.sure.take_if(|sure| !sure.show(ui, set, orders));
        // The cards of the corner go under what says that the core is away.
        let said = away(ui, view, page, orders).map_or(0.0, |place| place.bottom());
        self.toasts.show(ui, view, (self.offered.as_ref().map(|(offer, ..)| offer), said), orders);
        said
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
    let width = (page.width() - 2.0 * WIDE - 2.0).min(Theme::column(ui.ctx()));
    let foot = Rect::from_min_max(
        pos2(page.center().x - width / 2.0, page.top()),
        pos2(page.center().x + width / 2.0, page.bottom() - 17.0),
    );
    let above = pos2(page.right() - 1.0, foot.bottom() - composer.height);
    let place = Rect::from_min_max(page.min + vec2(1.0, 1.0), above);
    ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("timeline"), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(place));
        if view.store.open.is_none() {
            timeline.wait(ui, view.set, view.shown);
        }
        timeline.show(ui, view.set, view.store, orders);
    });
    composer.away = timeline.away;
    composer.show(ui, view, foot, orders);
}

/// Why there is no core, or that it says nothing. Says where.
fn away(ui: &Ui, view: &View, page: Rect, orders: &mut Vec<Order>) -> Option<Rect> {
    let (set, store) = (view.set, view.store);
    if store.connected && store.away == Away::Looking {
        return None;
    }
    let said = store.away.say(set.words);
    let restarts = store.away == Away::Silent(true);
    let ink = Theme::text(Face::Text, TEXT_META, set.theme.foreground);
    let does = set.line(set.words.say(RESTART), ink.clone(), f32::INFINITY);
    let beside = if restarts { does.size().x + 36.0 } else { 16.0 };
    let galley = set.text(&*said, ink, (page.width() - 120.0).min(720.0));
    let size = galley.size() + vec2(16.0 + beside, 16.0);
    let rect = Rect::from_center_size(pos2(page.center().x, page.top() + 14.0 + size.y / 2.0), size);
    let told = ui.interact(rect, Id::unique("away"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &*said));
    ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Assertive));
    ui.painter().rect(rect, RADIUS_LG, set.theme.surface_2, Theme::hairline(set.theme.edge), StrokeKind::Inside);
    ui.painter().galley(rect.min + vec2(16.0, 8.0), galley, set.theme.foreground);
    if restarts {
        let place = Rect::from_min_max(pos2(rect.right() - beside + 4.0, rect.top() + 4.0), rect.max - vec2(4.0, 4.0));
        let pressed = press(ui, Id::unique("restart"), place, set.words.say(RESTART), Look::Outline, set.theme);
        ui.painter().galley(place.center() - does.size() / 2.0, does, set.theme.foreground);
        if pressed.clicked() {
            orders.push(Order::Desk(Wish::Restart));
        }
    }
    Some(rect)
}
