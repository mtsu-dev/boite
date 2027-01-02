//! A frame of the window: where each surface stands. All of them are drawn from the one [`View`] made here, and what a
//! person does in them comes back as orders.

use super::{App, HOME, Machines, Order, Reached, Shown, View, regions::Region};
use crate::{
    activity,
    composer::Composer,
    conversation::Timeline,
    desk::{
        Wish,
        away::{Away, REACHING, RESTART},
        bar, dropping,
        failure::Watch,
        opening::Place,
    },
    home, incidents,
    mochis::first,
    phone, pictures,
    sheet::{Look, Setter, press},
    shown::{film, live},
    sidebar::machines::again,
    tabs,
    theme::{FRAME_GAP, Face, Ground, NAV, RADIUS_LG, TEXT_META, TITLEBAR, Theme},
    titlebar, vault, welcome,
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
        self.guarded(|app| app.think(ctx));
    }

    fn ui(&mut self, ui: &mut Ui, native: &mut eframe::Frame) {
        self.guarded(|app| app.paints(ui, native));
        #[cfg(target_os = "android")]
        crate::browser::page::goes(|| self.leaves(ui.ctx()));
    }

    /// What is seen of a frame before anything is drawn in it, and at the edge of a window that grows: the colour of the
    /// window and not the black of nobody.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    #[cfg(afar)]
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut egui::RawInput) {
        self.adds(ctx, crate::over::left());
        crate::browser::page::hears(input, self.composer.drafts.get(self.shown).map_or("", |written| &written.text));
        input.events.extend(crate::over::keys());
        input.events.extend(crate::browser::pasting::given());
    }

    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut egui::RawInput) {
        if crate::web::holds(ctx) {
            input.events.retain(|event| !crate::web::is_of_page(event));
        }
    }

    /// What is selected is copied after all else of a frame.
    #[cfg(target_os = "android")]
    fn output_hook(&mut self, _: &Context, output: &mut egui::FullOutput) {
        crate::browser::asks(&mut output.platform_output);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.leave_written();
        self.webs.clear();
    }

    /// For what the page itself has to say to it.
    #[cfg(target_arch = "wasm32")]
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

impl App {
    /// What a person does and the core says, whether anything is drawn or not.
    fn think(&mut self, ctx: &Context) {
        let is_hidden = ctx.input(|input| input.viewport().visible() == Some(false));
        self.panel.rest(is_hidden);
        if is_hidden {
            self.composer.cover(&self.link);
            self.rest_beside();
            self.composer.drafts.prepare(&self.link, &self.store, Shown::Nothing);
            self.pages.voice.input.stop();
        }
        self.grant_all(ctx);
        #[cfg(target_os = "android")]
        self.comes_back(ctx);
        while let Ok(news) = self.link.news.try_recv() {
            self.hear(ctx, news);
        }
        self.hear_beside(ctx);
        if is_hidden {
            self.keep_written(ctx);
        }
        self.webs.types(ctx);
        self.follow_group(ctx);
        self.stand_in(ctx);
        self.follow_press();
        #[cfg(target_os = "android")]
        self.is_handed();
        self.look(ctx);
        self.share(ctx);
        // Nothing is drawn then, and that is where the rest of it is written down. A phone draws once more for it.
        #[cfg(target_arch = "wasm32")]
        if crate::browser::page::is_hidden() {
            self.gives(ctx);
        }
    }

    /// Shows the conversations, for the person to open the one that gets what another app gave.
    #[cfg(target_os = "android")]
    fn is_handed(&mut self) {
        if crate::browser::handed(|handed| handed.arrives()) {
            if matches!(self.shown, Shown::Settings(_)) {
                self.leave_pages();
            }
            (self.search, self.looked) = (None, None);
            // On a phone the page of a mochi is over the list.
            if self.sidebar.listed_alone().is_some() && self.sheet.as_ref().is_some_and(|sheet| !sheet.holds()) {
                self.open_sheet(None);
            }
            self.sidebar.goes(phone::Place::Conversations);
        }
    }

    fn paints(&mut self, ui: &mut Ui, native: &mut eframe::Frame) {
        let _frame = self.watch.as_ref().map(Watch::frame);
        #[cfg(windows)]
        crate::desk::dragged::paces(native);
        home::name(&mut self.store.projects, self.words);
        let ctx = ui.ctx().clone();
        // The system went from light to dark: what is behind the window goes with it.
        if self.desk.glass.is_late(ctx.theme() == egui::Theme::Dark) {
            self.wear(&ctx);
        }
        let gone = self.desk.glass.draws();
        self.note_glass(gone);
        if self.desk.glass.is_leaving() {
            ctx.request_repaint();
        }
        self.hide_once(&ctx);
        let mut theme = Theme::of(&ctx);
        if self.sidebar.place().is_some() {
            // Nothing stands around the page of a phone.
            theme.frame = theme.background;
        }
        // What the bars of a phone and its keyboard leave.
        #[cfg(target_os = "android")]
        let ui = &mut crate::browser::page::inside(ui, theme.frame);
        let set = Setter { ctx: &ctx, theme: &theme, words: self.words };
        // A tip keeps the lower one, which is that of the context.
        ui.visuals_mut().popup_shadow = set.theme.shadow();
        let mut orders = Vec::new();
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        let view = &View { set: &set, store: &self.store, shown: self.shown, seat: self.hub.seat, machines };
        self.glance.show(view, native, &mut orders);
        if self.glance.is_alone(&ctx) {
            self.tend_limits(&ctx);
            // The system may still show this one before the next: it is the window with nothing in it, and not a hole.
            ui.painter().add(set.theme.ground(&ctx, Ground::Frame, ui.max_rect(), 0));
            for order in orders {
                self.obey(&ctx, order);
            }
            self.keep_written(&ctx);
            return;
        }
        #[cfg(afar)]
        if crate::browser::pairing::is_due(view) {
            #[cfg(target_os = "android")]
            if crate::over::back(&ctx, crate::browser::pairing::may_leave()) {
                crate::browser::pairing::leaves();
            }
            crate::browser::pairing::show(ui, &set, crate::browser::pairing::trouble(view));
            // No pill is here to say that somebody is heard.
            self.composer.cover(&self.link);
            self.rest_beside();
            crate::browser::lights(false);
            crate::over::rest(&ctx, theme.frame);
            self.keep_written(&ctx);
            return;
        }
        bar::ground(ui, self.desk.frame, &mut orders);
        if self.hold.hears(ui) {
            orders.push(Order::Desk(Wish::Quit));
        }
        self.expire(&ctx);
        self.composer.secret.tend(ui, &self.store, self.shown);
        self.late.tend(ui);
        self.keys(ui, &set, &mut orders);
        self.store.look_at(self.shown);
        self.store.unsent = self.composer.drafts.unsent();
        // What waits for a machine that is away shows over the box, but for what has no conversation yet.
        let is_over = self.shown.thread().is_some() && Reached::of(&self.store).is_away();
        let going = (!is_over).then(|| self.composer.drafts.going(self.shown, self.store.open.as_ref()));
        self.store.going = going.unwrap_or_default();
        if is_over || self.composer.drafts.get(self.shown).is_some_and(|written| !written.queued.is_empty()) {
            self.timeline.waits();
        }
        self.store.drafts = self.composer.drafts.entries();
        self.store.people.beside = self.sidebar.kept.contacts;
        self.before_beside();
        self.tours();
        self.sidebar.uses(&ctx);
        self.first_visit(&ctx);
        self.keep_tabs();
        let done = self.sidebar.kept.display.done;
        self.backdrop.tend(&ctx, self.shown, &self.sidebar.kept);
        self.webs.tell(&ctx, &self.sidebar.kept.panel.sites);
        self.dues(&ctx);
        // What takes all of the window is over the box and its pill.
        self.composer.is_under = self.looked.is_some() || self.large.is_some();
        self.lend_voice();
        let said = self.draw(ui, &set, &mut orders);
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        let view = &View { set: &set, store: &self.store, shown: self.shown, seat: self.hub.seat, machines };
        self.composer.aloft(ui, view, &mut orders);
        self.return_voice();
        set.theme.grained(&ctx);
        self.hold.show(&set, said);
        crate::lit::menu(ui, &set);
        #[cfg(afar)]
        crate::browser::pasting::tend(ui, &set);
        dropping::show(&set);
        dropping::take(&ctx, self.shown.has_box(), &mut orders);
        #[cfg(target_os = "android")]
        if orders.iter().any(leads_to_box) {
            crate::browser::handed(|handed| handed.opens());
        }
        bar::over(ui, &set, self.desk.frame, native, &mut orders);
        self.whip.show(ui, &set, &mut orders);
        self.store.whip = self.store.whip.map(|_| self.whip.is_held());
        if self.sidebar.kept.display.done != done {
            self.each(|app| app.list());
        }
        self.store.shells.sweep();
        self.tend_limits(&ctx);
        for order in orders {
            self.watch.iter().for_each(|watch| watch.asked(&order));
            self.obey(&ctx, order);
            ctx.request_repaint();
        }
        #[cfg(target_os = "android")]
        crate::browser::handed(|handed| handed.leads((self.hub.seat, self.shown)));
        self.begin_waiting(&ctx);
        self.composer.keep(&ctx, (&self.link, self.store.connected), self.shown);
        // That may have heard what the core said while the disk was being read.
        self.names_shown();
        if !self.is_beside() {
            self.goes_on(&ctx);
        }
        self.composer.drafts.trouble(self.words).into_iter().for_each(|why| self.store.problems.say(why));
        self.composer.drafts.prepare(&self.link, &self.store, self.shown);
        self.settle_carried(&ctx);
        let zoom = ctx.zoom_factor();
        self.place = ctx.input(|input| Place::now(self.place, input.viewport(), zoom));
        // It is written down once a person goes elsewhere, not all along the way.
        if ctx.input(|input| input.viewport().focused == Some(false)) {
            self.put_down();
        }
        self.sidebar.kept.last = self.place().or(self.sidebar.kept.last.take());
        self.stays();
        // An edge that is pulled is written down where it is left.
        if self.sidebar.kept != self.written && !ctx.input(|input| input.pointer.any_down()) {
            self.remember();
        }
        self.write_again(&ctx);
        // One microphone is open at a time, and none where the person wants no voice.
        if !self.sidebar.kept.voice.enabled || self.pages.voice.input.is_tried() {
            self.composer.cover(&self.link);
            self.rest_beside();
        }
        self.composer.attend(&self.link, &self.store, &self.sidebar.kept, self.shown);
        self.composer.tend(&ctx, &self.link, self.shown);
        if self.hub.handing.is_some() {
            // It waited for the end of a dictation, whether that was written or given up.
            self.hand_on();
            if self.hub.handing.is_none() {
                ctx.request_repaint();
            }
        }
        self.after_beside(&ctx);
        self.store.typed.tend(&ctx).into_iter().for_each(|why| self.store.problems.say(why));
        if let Some(private) = self.left.take() {
            film::leave(&ctx, private.then_some(&*self.folder));
        }
        pictures::sweep(&ctx);
        self.surfs(&ctx, native);
        self.steps(&ctx);
        #[cfg(afar)]
        {
            let is_in = self.sidebar.listed_alone() != Some(true);
            crate::browser::page::is_in(is_in);
            let is_seen = is_in && !self.is_covered(&ctx);
            crate::browser::screen::tend(&self.store, self.shown, is_seen, self.records(&ctx));
        }
        self.composer.stays(&ctx);
        crate::over::rest(&ctx, theme.frame);
    }

    /// Has the cores and the disk have what was written, when no box is drawn.
    fn keep_written(&mut self, ctx: &Context) {
        self.begin_waiting(ctx);
        self.composer.keep(ctx, (&self.link, self.store.connected), Shown::Nothing);
        self.names_shown();
        self.hold_front(ctx);
        self.hub.sides.iter_mut().for_each(|side| side.keep(ctx, &self.folder));
    }

    /// What is written down once a person goes elsewhere.
    pub(super) fn put_down(&mut self) {
        self.sidebar.kept.place = self.place;
        self.sidebar.kept.unsent = self.store.aside.all();
    }

    /// What a surface is drawn from, and a command is found with.
    pub(super) fn view<'a>(&'a self, set: &'a Setter) -> View<'a> {
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        View { set, store: &self.store, shown: self.shown, seat: self.hub.seat, machines }
    }

    /// Draws a list alone, where there is no room for more: that of the settings too.
    fn lists(&mut self, ui: &mut Ui, set: &Setter, place: Option<phone::Place>, orders: &mut Vec<Order>) -> f32 {
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        let view = &View { set, store: &self.store, shown: self.shown, seat: self.hub.seat, machines };
        let all = ui.max_rect();
        let column = Rect::from_min_max(all.min + vec2(phone::AIR, 0.0), all.max - vec2(phone::AIR, 0.0));
        let below = column.with_min_y(all.top() + phone::HEAD);
        let Some(place) = place else {
            self.pages.nav(ui, view, column, orders);
            if orders.iter().any(|order| matches!(order, Order::Setting(..))) {
                self.sidebar.lists(false);
            }
            return self.covers(ui, set, below, orders);
        };
        let column = below.with_max_y(all.bottom() - phone::foot_tall());
        if place == phone::Place::Limits {
            crate::limits::page(ui, view, column, orders);
        } else {
            self.sidebar.show(ui, view, column, orders);
        }
        phone::over_list(ui, view, &mut self.sidebar, place, orders);
        // The foot leads to another list.
        let mut others = Vec::new();
        phone::foot(ui, view, &mut self.sidebar, &mut others);
        let end = self.covers(ui, set, column, orders);
        if orders.iter().any(leads) {
            self.sidebar.lists(false);
        }
        orders.append(&mut others);
        end
    }

    /// Draws all of it, and says where what stands at the top of the page ends.
    fn draw(&mut self, ui: &mut Ui, set: &Setter, orders: &mut Vec<Order>) -> f32 {
        // Made of the parts it reads: each surface changes one of the others.
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        let view = &View { set, store: &self.store, shown: self.shown, seat: self.hub.seat, machines };
        let all = ui.max_rect();
        // The settings have their list, whether that of the conversations shows or not.
        let settles = matches!(view.shown, Shown::Settings(_));
        let alone = {
            let tour = self.welcome.as_mut().map(|tour| &mut tour.leaves);
            self.sidebar.fits(view, all.size(), (tour, self.sheet.is_some()), orders)
        };
        let side = self.sidebar.side();
        ui.painter().add(set.theme.ground(set.ctx, Ground::Frame, all, 0));
        let hidden = self.sidebar.is_away(machines);
        self.regions.clear();
        // A page of a mochi has no room beside another on a phone: it covers whatever was there, the lists too.
        if let Some(sheet) = self.sheet.as_mut().filter(|_| alone) {
            sheet.show(ui, view, all, orders);
            return self.covers(ui, set, all, orders);
        }
        if let Some(place) = self.sidebar.place().filter(|_| !hidden) {
            return self.lists(ui, set, (!settles).then_some(place), orders);
        }
        let left = match (settles, hidden) {
            _ if alone => 0.0,
            (true, _) => NAV + FRAME_GAP,
            (false, true) => FRAME_GAP,
            (false, false) => side + FRAME_GAP,
        };
        let mut page = Rect::from_min_max(pos2(left, TITLEBAR), all.max - vec2(FRAME_GAP, FRAME_GAP));
        if alone {
            page = all.with_min_y(all.top() + phone::HEAD);
        }
        // It is one of the lists there.
        if alone && view.shown == Shown::Activity {
            page.max.y -= phone::foot_tall();
            phone::foot(ui, view, &mut self.sidebar, orders);
        }
        let people = (alone || self.welcome.is_none()) && crate::people::is_beside(view, page.width());
        if people {
            page.max.x = all.right() - crate::people::BESIDE - FRAME_GAP;
            let place = Rect::from_min_max(pos2(page.right() + FRAME_GAP, TITLEBAR), pos2(all.right(), page.bottom()));
            crate::people::beside(ui, view, place, orders);
        }
        let tour = (self.welcome.is_some() && !alone).then(|| welcome::place(all, &mut page));
        let mut place = self.panel.place(set.ctx, &mut self.sidebar.kept.panel, view.shown.thread(), page);
        // One that was put away has no shell.
        let shells = view.thread().filter(|thread| !thread.archived).map(|thread| thread.id);
        let (page, foot, drawer) = self.drawer.place(set.ctx, &self.sidebar.kept.shells, shells, place.page);
        (place.page, place.laid) = (page, place.laid.with_max_y(foot));
        if !alone {
            ui.painter().add(set.theme.ground(set.ctx, Ground::Page, page, RADIUS_LG));
            ui.painter().rect_stroke(page, RADIUS_LG, Theme::hairline(set.theme.frame_edge), StrokeKind::Inside);
        }
        if alone {
            if view.shown == Shown::Activity {
                phone::over_list(ui, view, &mut self.sidebar, phone::Place::Activity, orders);
            } else {
                phone::over_page(ui, view, &mut self.sidebar, orders);
            }
        } else if settles {
            let above = if bar::room(set.ctx)[0] > 0.0 { TITLEBAR } else { 6.0 };
            let column = Rect::from_min_max(pos2(FRAME_GAP, above), pos2(NAV, all.bottom() - FRAME_GAP));
            self.pages.nav(ui, view, column, orders);
        } else if !hidden {
            let ways = (!self.past.is_empty(), !self.future.is_empty());
            titlebar::tools(ui, view, &mut self.sidebar, ways, orders);
            let column = Rect::from_min_max(pos2(FRAME_GAP, TITLEBAR), pos2(side, all.bottom() - FRAME_GAP));
            self.regions.push((Region::List, column));
            self.sidebar.show(ui, view, column, orders);
            self.sidebar.edge(ui, view, column);
        }
        if !settles && !alone {
            titlebar::place(ui, view, &mut self.sidebar, page, orders);
        }
        match view.shown {
            _ if let Some(sheet) = &mut self.sheet => sheet.show(ui, view, page, orders),
            // Which project it opens on is not known yet.
            Shown::Nothing if !view.store.is_told() => {}
            Shown::Nothing | Shown::Draft(_) | Shown::Unsent(_) => {
                self.regions.push((Region::Box, page));
                let page = page.with_min_y(page.top() + tabs::show(ui, view, page, orders));
                if view.store.going.is_empty() {
                    home::show(ui, view, page, (&mut self.composer, &mut self.backdrop), orders);
                } else {
                    conversation(ui, view, page, (&mut self.timeline, &mut self.composer), orders);
                }
            }
            Shown::Thread(thread) if let Some(cover) = place.covers() => {
                let cover = cover.with_max_y(cover.bottom() - self.sidebar.kept.panel.foot(thread));
                self.composer.covered(ui, view, cover, orders);
            }
            Shown::Thread(_) => {
                if view.thread().is_none_or(tabs::can) {
                    place.laid.min.y += tabs::show(ui, view, place.laid, orders);
                }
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
            Shown::Activity => activity::show(ui, view, page, self.sidebar.listed(ui, view), orders),
            Shown::Incidents => incidents::show(ui, view, page, orders),
            Shown::People => crate::people::show(ui, view, page, orders),
            Shown::Settings(on) => self.pages.show(ui, view, page, on, orders),
        }
        // It is of no use where no box was drawn, and nobody asks for it later.
        self.composer.enters = false;
        let kept = &mut self.sidebar.kept;
        // Under a panel that has all of the window, no finger and no reader of the screen finds it.
        let is_under = |drawer: Rect| place.ground().is_some_and(|panel| panel.contains_rect(drawer));
        if let Some(drawer) = drawer.filter(|(ground, _)| !is_under(*ground)) {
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
        let free =
            !covered && !self.toasts.any && self.welcome.is_none() && self.sheet.is_none() && place.covers().is_none();
        if !kept.hushed {
            let corner = pos2(place.laid.right() - 16.0, self.composer.top - 8.0);
            kept.hushed = self.census.show(ui, view, (corner, free), orders);
        }

        self.covers(ui, set, page, orders)
    }

    /// Draws what covers all of the window, and says where what stands at the top of this page ends.
    fn covers(&mut self, ui: &mut Ui, set: &Setter, page: Rect, orders: &mut Vec<Order>) -> f32 {
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        let view = &View { set, store: &self.store, shown: self.shown, seat: self.hub.seat, machines };
        let asked = view.on(self.asks, orders, |view, orders| {
            self.folders.take_if(|folders| !folders.show(ui, view, orders));
            self.imports.take_if(|imports| !imports.show(ui, view, orders));
            self.merging.take_if(|merging| !merging.show(ui, view, orders));
            self.afresh.take_if(|afresh| !afresh.show(ui, view, orders));
            self.sidebar.later.take_if(|later| !later.show(ui, view, orders));
            self.sidebar.leaving.take_if(|leaving| !leaving.show(ui, set, orders));
        });
        if phone::is_on(ui.ctx()) && self.welcome.take_if(|tour| !tour.over(ui, view, orders)).is_some() {
            self.sidebar.kept.toured = welcome::TOUR;
        }
        // The machine left.
        if asked.is_none() {
            self.asks = HOME;
            (self.folders, self.imports, self.merging, self.afresh) = Default::default();
            (self.sidebar.later, self.sidebar.leaving) = Default::default();
        }
        self.sidebar.asks(ui, view, orders);
        self.search.take_if(|search| !search.show(ui, view, orders));
        self.looked.take_if(|viewer| !viewer.show(ui, set, orders));
        self.large.take_if(|which| !live::large(ui, view, *which, orders));
        crate::people::over(ui, view, orders);
        self.sure.take_if(|sure| !sure.show(ui, set, orders));
        // The cards of the corner go under what says that the core is away.
        let is_said = self.is_told_away(view);
        let said = if is_said { None } else { away(ui, view, page, orders) };
        let said = said.map_or(0.0, |place| place.bottom());
        self.toasts.show(ui, view, (self.offered.as_ref().map(|(offer, ..)| offer), said), orders);
        said
    }

    /// Whether a phone says already, on the box or in its list, that the machine in front is offline.
    fn is_told_away(&self, view: &View) -> bool {
        let Some(listed) = self.sidebar.listed_alone() else { return false };
        let is_free = self.sheet.is_none() && self.sidebar.kept.panel.over(view.shown).is_none();
        let is_told = if listed {
            view.machines.is_several() && self.sidebar.place() == Some(phone::Place::Conversations)
        } else {
            view.shown.has_box() && is_free
        };
        is_told && view.machines.reached(view.machines.front) == Reached::Offline
    }
}

/// What was said, over the box where the person answers.
fn conversation(
    ui: &mut Ui,
    view: &View,
    page: Rect,
    (timeline, composer): (&mut Timeline, &mut Composer),
    orders: &mut Vec<Order>,
) {
    // In a narrow page it goes further on both sides than what is said.
    let air = if phone::is_on(ui.ctx()) { phone::BOX } else { vec2(21.0, 17.0) };
    let width = (page.width() - 2.0 * air.x).min(Theme::column(ui.ctx()));
    let foot = Rect::from_min_max(
        pos2(page.center().x - width / 2.0, page.top()),
        pos2(page.center().x + width / 2.0, page.bottom() - air.y),
    );
    let above = pos2(page.right() - 1.0, foot.bottom() - composer.height);
    let place = Rect::from_min_max(page.min + vec2(1.0, 1.0), above);
    ui.scope_builder(UiBuilder::new().max_rect(place).scope_id(Id::unique("timeline")), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(place));
        if view.shown.thread().is_none() || view.store.open.is_none() {
            return timeline.wait(ui, view.set, view.store, view.shown, orders);
        }
        timeline.show(ui, view.set, view.store, orders);
    });
    first::show(ui, view, place, orders);
    (composer.away, composer.told) = (timeline.away, timeline.crew);
    composer.show(ui, view, foot, orders);
}

/// Whether this goes to what a phone shows in the place of its list.
fn leads(order: &Order) -> bool {
    match order {
        Order::Show(_) | Order::Read(..) | Order::Draft(crate::drafts::Wish::Open(_)) => true,
        Order::On(_, order) => leads(order),
        _ => false,
    }
}

/// Whether this goes to a conversation, one that begins too.
#[cfg(target_os = "android")]
fn leads_to_box(order: &Order) -> bool {
    match order {
        Order::Show(shown) => shown.has_box(),
        Order::On(_, order) => leads_to_box(order),
        order => leads(order),
    }
}

/// Why there is no core, or that it says nothing. Says where.
fn away(ui: &Ui, view: &View, page: Rect, orders: &mut Vec<Order>) -> Option<Rect> {
    let (set, store) = (view.set, view.store);
    if store.connected && store.away == Away::Looking {
        return None;
    }
    let all = view.machines;
    // The way to another machine begins at this computer: what holds both up is said of it.
    let own = all.store(HOME).filter(|own| !own.connected && !store.connected && own.away != Away::Looking);
    let store = own.unwrap_or(store);
    let name = all.called(all.front);
    // Where the core in front can be away as any other, it is said of it in the same way.
    let is_far = all.front != HOME || vault::OWN.is_some();
    let said = match store.away {
        Away::Looking if is_far && !all.name(all.front).is_empty() => set.words.fill(REACHING, name),
        Away::Off if let Some(at) = store.copied.at => set.words.copied(name, at),
        _ => store.away.say(set.words, name),
    };
    // This computer goes on by itself, or has to be sure. Another one is tried again.
    let does = match all.reached(all.front).remedy() {
        _ if store.away == Away::Silent(true) => Some((RESTART, Order::Desk(Wish::Restart))),
        Some(remedy) if is_far => Some((remedy, again(all.front))),
        _ => None,
    };
    let ink = Theme::text(Face::Text, TEXT_META, set.theme.foreground);
    let does = does.map(|(does, order)| (set.line(set.words.say(does), ink.clone(), f32::INFINITY), order));
    let beside = does.as_ref().map_or(16.0, |(does, _)| does.size().x + 36.0);
    let galley = set.text(&*said, ink, (page.width() - 120.0).min(720.0));
    let size = galley.size() + vec2(16.0 + beside, 16.0);
    let rect = Rect::from_center_size(pos2(page.center().x, page.top() + 14.0 + size.y / 2.0), size);
    let told = ui.interact(rect, Id::unique("away"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &*said));
    ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Assertive));
    ui.painter().rect(
        rect,
        RADIUS_LG,
        set.theme.overlay(),
        Theme::hairline(set.theme.overlay().blend(set.theme.edge)),
        StrokeKind::Inside,
    );
    ui.painter().galley(rect.min + vec2(16.0, 8.0), galley, set.theme.foreground);
    if let Some((does, order)) = does {
        let place = Rect::from_min_max(pos2(rect.right() - beside + 4.0, rect.top() + 4.0), rect.max - vec2(4.0, 4.0));
        let pressed = press(ui, Id::unique("restart"), place, does.text(), Look::Outline, set.theme);
        ui.painter().galley(place.center() - does.size() / 2.0, does, set.theme.foreground);
        if pressed.clicked() {
            orders.push(order);
        }
    }
    Some(rect)
}
