//! The pages of a person's own browser: what they do to one, and what one does.

use super::{App, Shown};
use crate::{
    pages::browser::{FIRST, profiles, usual},
    panel::{Brought, Surface, Wish},
    sheet::Setter,
    store::News,
    texts::Text,
    theme::Theme,
    web::{self, Deed, Event, PRIVATE, Site, Way, ground, points::TOO_MANY},
};
use api::references::PreviewReference;
use egui::{Context, FocusDirection, Popup};
use std::sync::Arc;

const KEPT: Text = Text(
    "What this browser profile kept could not be erased: {}",
    "Ce que ce profil de navigateur gardait n'a pas pu être effacé\u{a0}: {}",
);
const ADDED: Text = Text("Element added to your message.", "Élément ajouté à votre message.");

impl App {
    /// Has the system draw the pages of this frame, over the rest.
    pub(super) fn surfs(&mut self, ctx: &Context, native: &eframe::Frame) {
        self.tidy();
        let is_named = |page: &str| !matches!(web::profile(page), FIRST | PRIVATE);
        let has_named = self.sidebar.kept.panel.sites.iter().any(|site| is_named(&site.id));
        // The pages are of this computer, and so are their profiles, whichever machine is in front. Until its settings are
        // there, nobody knows which are gone.
        let own = Some(self.own()).filter(|own| has_named && own.has_settings()).map(profiles);
        let layout = &mut self.sidebar.kept.panel;
        if let Some(all) = own {
            layout.leave(|page| is_named(page) && !all.iter().any(|one| one.id.0 == web::profile(page)));
        }
        self.webs.lists(ctx, &Setter { ctx, theme: &Theme::of(ctx), words: self.words });
        let news = Arc::new(self.link.newsman());
        self.webs.tend(ctx, native, &layout.sites, move |page, event| news(News::Web(page, event)));
        // One that closed or went out of sight just now may have had it.
        #[cfg(windows)]
        if crate::desk::focus::keep(native) {
            let what = ("window", "shell.window.keyboard");
            crate::desk::diary::note(
                &self.folder,
                what,
                "no window had the keyboard: this one has it again",
                serde_json::json!({}),
            );
        }
    }

    /// Has an address that an agent shows open in a page of its own, where there are such pages.
    pub(super) fn brought(&mut self, mut brought: Brought) -> Brought {
        let shows = web::draws() && brought.surface == Surface::Browser;
        if let Some(url) = brought.at.take_if(|_| shows) {
            let site = Site::new(usual(self.own()), url);
            brought.surface = site.surface();
            self.sidebar.kept.panel.sites.push(site);
        }
        brought
    }

    /// Does what a person wants of a page.
    pub(super) fn surf(&mut self, page: &str, deed: Deed) -> Option<()> {
        self.webs.does(page, &deed);
        let layout = &mut self.sidebar.kept.panel;
        match deed {
            Deed::Tab(profile, url) => {
                let thread = layout.thread_of(page).or(self.shown.thread())?;
                layout.visit(thread, Site::new(&profile, url));
            }
            Deed::Go(url) => layout.site(page)?.url = url,
            Deed::Zoom(by) => layout.site(page)?.zoom = by,
            Deed::Step(_) | Deed::Reload | Deed::Enter | Deed::Run(_) | Deed::Pick | Deed::Erase => {}
        }
        Some(())
    }

    /// Hears what a page did.
    pub(super) fn surfed(&mut self, ctx: &Context, page: &str, event: &Event) -> Option<()> {
        if let Event::Erased(why) = event {
            let why = self.webs.erased(page, why.as_deref())?;
            self.store.problems.say(self.words.fill(KEPT, why));
            return Some(());
        }
        if page.starts_with(web::OURS) {
            return self.lives(ctx, page, event);
        }
        if let Some(one) = self.webs.hear(page, event, self.sidebar.kept.panel.site(page)?) {
            self.point(ctx, page, one)?;
        }
        if let Event::Window(url) = event {
            self.surf(page, Deed::Tab(web::profile(page).into(), url.clone()))?;
        }
        Self::minds(ctx, page, event);
        Some(())
    }

    /// Names what the person pointed at in the message they write.
    fn point(&mut self, ctx: &Context, page: &str, one: PreviewReference) -> Option<()> {
        let shown = Shown::Thread(self.sidebar.kept.panel.thread_of(page)?);
        let is_in = self.composer.point(ctx, shown, one);
        self.webs.note(page, if is_in { ADDED } else { TOO_MANY });
        if is_in && self.panel.over {
            self.grant(Wish::Toggle)?;
        }
        Some(())
    }

    /// Takes the keyboard that a page gives back, or leaves it to one.
    pub(super) fn minds(ctx: &Context, page: &str, event: &Event) {
        match event {
            Event::Leaves(way) => ctx.memory_mut(|memory| {
                memory.request_focus(ground(page));
                match way {
                    Way::Out => {}
                    Way::Before => memory.move_focus(FocusDirection::Previous),
                    Way::After => memory.move_focus(FocusDirection::Next),
                }
            }),
            Event::Holds(true) => {
                // A press in a page is none of ours, which closes what is open over it.
                Popup::close_all(ctx);
                // What was held here would go on hearing the keys on a system that leaves the window its own.
                ctx.memory_mut(|memory| {
                    if let Some(held) = memory.focused().filter(|held| *held != ground(page)) {
                        memory.surrender_focus(held);
                    }
                });
            }
            _ => {}
        }
    }

    /// A new page has a tab of its own, with the sign-ins that the person chose for new ones.
    pub(super) fn anew(&mut self, wish: Wish) -> Wish {
        match wish {
            Wish::Show(Surface::Site(page)) | Wish::Key(Surface::Site(page)) if page.is_empty() => {
                let site = Site::new(usual(self.own()), String::new());
                let surface = site.surface();
                self.sidebar.kept.panel.sites.push(site);
                Wish::Show(surface)
            }
            wish => wish,
        }
    }
}
