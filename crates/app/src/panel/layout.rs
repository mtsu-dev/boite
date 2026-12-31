//! What is open in the panel of each conversation, and how a person changes it.

use super::{Film, LEAST, Surface, WIDE};
use crate::{app::Shown, diff::Ways, store::Store, web::Site};
use api::ThreadId;
use serde::{Deserialize, Serialize};

/// Of how many conversations the tabs are remembered.
const MOST: usize = 100;
/// The widest it is with the desk of a mochi alone in it.
const DESK: f32 = 380.0;

/// How the panel was left: how wide, and with which tabs in each conversation, the last one shown at the end.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub(super) wide: f32,
    /// The width that two clicks on its edge replaced: the next two bring it back.
    pub(super) before: Option<f32>,
    /// The width it had from before this window was looked at once.
    pub(super) weighed: bool,
    pub(super) of: Vec<(ThreadId, Tabs)>,
    pub ways: Ways,
    /// The pages of the person's own browser that have a tab.
    #[serde(serialize_with = "crate::web::public")]
    pub sites: Vec<Site>,
    /// How the videos of the browser are made.
    pub film: Film,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tabs {
    pub open: bool,
    pub surfaces: Vec<Surface>,
    /// The one in front. After the last one, the launcher.
    pub at: usize,
    /// Those that were in front since the window opened, the last one at the end.
    #[serde(skip)]
    pub used: Vec<Surface>,
    /// Where to look in the one in front.
    #[serde(skip)]
    pub aim: Option<String>,
    /// The last one that came behind it, and where to look there.
    #[serde(skip)]
    pub later: Option<(Surface, Option<String>)>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            wide: WIDE,
            before: None,
            weighed: false,
            of: Vec::new(),
            ways: Ways::default(),
            film: Film::default(),
            sites: Vec::new(),
        }
    }
}

impl Layout {
    /// What a step back does on a phone, where the panel covers the conversation: a file goes back to what was there
    /// before it.
    pub fn over(&self, shown: Shown) -> Option<Wish> {
        let thread = shown.thread().filter(|thread| self.is_open(*thread))?;
        let is_file = matches!(self.tabs(thread).and_then(Tabs::front), Some(Surface::File(_)));
        Some(if is_file { Wish::Shut } else { Wish::Toggle })
    }

    pub fn tabs(&self, thread: ThreadId) -> Option<&Tabs> {
        self.of.iter().find(|(of, _)| *of == thread).map(|(_, tabs)| tabs)
    }

    /// How much higher the pill of a dictation stands over what is in front: a council has a field at its foot.
    pub fn foot(&self, thread: ThreadId) -> f32 {
        if self.tabs(thread).and_then(Tabs::front) == Some(&Surface::Council) { 48.0 } else { 0.0 }
    }

    /// How wide it wants to be. What a mochi does and is, alone there, is a column beside its conversation.
    pub(super) fn wide(&self, thread: ThreadId) -> f32 {
        let is_alone = self
            .tabs(thread)
            .is_some_and(|tabs| !tabs.surfaces.is_empty() && tabs.surfaces.iter().all(Surface::is_desk));
        if is_alone { self.wide.min(DESK) } else { self.wide }
    }

    /// The usual width, and from there the one it replaced.
    pub(super) fn turn(&mut self) {
        let other = if self.wide == WIDE { self.before.take() } else { self.before.replace(self.wide).and(None) };
        self.wide = other.unwrap_or(WIDE);
    }

    /// A width a person pulled it to.
    pub(super) fn pulled(&mut self, wide: f32) {
        self.wide = wide.round().max(LEAST);
        if self.wide != WIDE {
            self.before = None;
        }
    }

    /// One that was left with more of the page than the conversation opens at its usual width, once: it is what the
    /// first window it opens in is for. Two clicks on its edge bring the other back, and what is pulled later is kept.
    pub(super) fn weigh(&mut self, page: f32) {
        if !std::mem::replace(&mut self.weighed, true) && self.wide > WIDE && self.wide > page / 2.0 {
            self.turn();
        }
    }

    pub fn is_open(&self, thread: ThreadId) -> bool {
        self.tabs(thread).is_some_and(|tabs| tabs.open)
    }

    /// Whether it is shut with nothing in it.
    pub fn is_bare(&self, thread: ThreadId) -> bool {
        self.tabs(thread).is_none_or(|tabs| !tabs.open && tabs.surfaces.is_empty())
    }

    pub fn shows(&self, thread: ThreadId, surface: &Surface) -> bool {
        self.tabs(thread).is_some_and(|tabs| tabs.open && tabs.front() == Some(surface))
    }

    pub(super) fn change(&mut self, thread: ThreadId, wish: Wish) {
        let known = self.of.iter().position(|(of, _)| *of == thread).map(|at| self.of.remove(at));
        let (_, mut tabs) = known.unwrap_or_else(|| (thread, Tabs::default()));
        // What is pressed in what is in front leaves the person there.
        if !matches!(wish, Wish::Flip(_)) {
            tabs.aim = None;
        }
        tabs.change(wish);
        self.of.push((thread, tabs));
        self.of.drain(..self.of.len().saturating_sub(MOST));
        let of = &self.of;
        self.sites.retain(|site| of.iter().any(|(_, tabs)| tabs.has(&site.id)));
    }

    /// The conversation that has this page in a tab.
    pub fn thread_of(&self, page: &str) -> Option<ThreadId> {
        self.of.iter().find(|(_, tabs)| tabs.has(page)).map(|(thread, _)| *thread)
    }

    /// What is kept of a page, as long as it has a tab.
    pub fn site(&mut self, page: &str) -> Option<&mut Site> {
        let at = self.sites.iter().position(|site| site.id == page).or_else(|| {
            self.thread_of(page)?;
            self.sites.push(Site { id: page.into(), ..Site::default() });
            Some(self.sites.len() - 1)
        })?;
        self.sites.get_mut(at)
    }

    /// Opens a page in a tab of its own, in front.
    pub fn visit(&mut self, thread: ThreadId, site: Site) {
        let surface = site.surface();
        self.sites.push(site);
        self.change(thread, Wish::Show(surface));
    }

    /// Closes the pages that have the sign-ins of a profile that is gone.
    pub fn leave(&mut self, is_gone: impl Fn(&str) -> bool) {
        let gone: Vec<_> = self.sites.iter().filter(|site| is_gone(&site.id)).map(Site::surface).collect();
        self.close(|_, one| gone.contains(one));
        self.sites.retain(|site| !is_gone(&site.id));
    }

    /// Closes the tabs that have nothing to show any more.
    pub fn close(&mut self, is_gone: impl Fn(ThreadId, &Surface) -> bool) {
        for (thread, tabs) in &mut self.of {
            while let Some(at) = tabs.surfaces.iter().position(|one| is_gone(*thread, one)) {
                let open = tabs.open;
                tabs.change(Wish::Close(at));
                tabs.open &= open;
            }
        }
    }
}

impl Tabs {
    fn has(&self, page: &str) -> bool {
        self.surfaces.iter().any(|one| matches!(one, Surface::Site(id) if id == page))
    }

    pub fn front(&self) -> Option<&Surface> {
        self.surfaces.get(self.at)
    }

    /// The file that this would close with something typed in it and not saved.
    pub fn holds(&self, wish: &Wish, store: &Store, thread: ThreadId) -> Option<Surface> {
        let mut after = self.clone();
        after.change(wish.clone());
        let mut lost = self.surfaces.iter().filter(|one| !after.surfaces.contains(one));
        lost.find(|one| matches!(one, Surface::File(path) if store.typed.holds(thread, path))).cloned()
    }

    pub fn change(&mut self, wish: Wish) {
        match wish {
            Wish::Toggle => self.open = !self.open,
            Wish::Key(surface) if self.open && self.front() == Some(&surface) => self.open = false,
            Wish::Key(surface) | Wish::Show(surface) => {
                self.open = true;
                let listed = surface.listed();
                self.used.retain(|one| *one != listed);
                self.used.push(listed);
                // What a mochi does and what it is are two sides of one tab. An older window kept one for each.
                if surface.is_desk()
                    && let Some(at) = self.surfaces.iter().position(Surface::is_desk)
                {
                    self.surfaces[at] = surface.clone();
                    let mut nth = 0..;
                    self.surfaces.retain(|one| nth.next() == Some(at) || !one.is_desk());
                }
                self.at = self.surfaces.iter().position(|one| *one == surface).unwrap_or_else(|| {
                    self.surfaces.push(surface);
                    self.surfaces.len() - 1
                });
            }
            Wish::Close(tab) if tab < self.surfaces.len() => {
                self.surfaces.remove(tab);
                if self.at > tab || self.at == self.surfaces.len() {
                    self.at = self.at.saturating_sub(1);
                }
                self.open = !self.surfaces.is_empty();
            }
            Wish::Others(tab) if tab < self.surfaces.len() => {
                self.surfaces = vec![self.surfaces.swap_remove(tab)];
                self.at = 0;
            }
            Wish::After(tab) => {
                self.surfaces.truncate(tab + 1);
                self.at = self.at.min(tab);
            }
            Wish::All => {
                self.surfaces.clear();
                (self.at, self.open) = (0, false);
            }
            Wish::Shut if self.at < self.surfaces.len() => self.change(Wish::Close(self.at)),
            Wish::Close(_) | Wish::Shut => self.open = false,
            Wish::Others(_) | Wish::Grow | Wish::Float | Wish::Flip(_) => {}
        }
    }
}

/// What a person wants of the panel.
#[derive(Clone, Debug)]
pub enum Wish {
    Toggle,
    Show(Surface),
    /// The same by its key, which puts away what is in front already.
    Key(Surface),
    Close(usize),
    /// Closes all but this one, those after this one, or all of them.
    Others(usize),
    After(usize),
    All,
    /// Closes the one in front.
    Shut,
    /// All of the page for it, or its own side again.
    Grow,
    /// Out of its side to float over the page, or back in it.
    Float,
    /// Opens or closes a part of what is in front.
    Flip(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_opens_a_surface_and_puts_it_away() {
        let mut tabs = Tabs::default();
        for wish in [Wish::Key(Surface::Files), Wish::Key(Surface::Changes), Wish::Key(Surface::Files)] {
            tabs.change(wish);
        }
        assert_eq!((tabs.open, tabs.at, tabs.surfaces.len()), (true, 0, 2), "a surface has one tab");
        tabs.change(Wish::Key(Surface::Files));
        assert!(!tabs.open);
        tabs.change(Wish::Toggle);
        assert_eq!((tabs.open, tabs.front()), (true, Some(&Surface::Files)), "it opens as it was left");
        tabs.change(Wish::Show(Surface::Changes));
        tabs.change(Wish::Close(1));
        assert_eq!(tabs.front(), Some(&Surface::Files), "the one before the one that closes comes in front");
        tabs.change(Wish::Close(0));
        assert!(!tabs.open);
    }

    #[test]
    fn a_mochi_has_one_tab_though_an_older_window_kept_two() {
        let surfaces = vec![Surface::Files, Surface::Desk, Surface::Browser, Surface::Card];
        let mut tabs = Tabs { surfaces, at: 3, open: true, ..Tabs::default() };
        tabs.change(Wish::Show(Surface::Card));
        assert_eq!((&*tabs.surfaces, tabs.at), (&[Surface::Files, Surface::Card, Surface::Browser][..], 1));
    }

    #[test]
    fn a_desk_alone_is_a_column() {
        let (mut layout, thread) = (Layout::default(), ThreadId::new());
        layout.change(thread, Wish::Show(Surface::Desk));
        layout.change(thread, Wish::Show(Surface::Card));
        assert_eq!(layout.wide(thread), DESK);
        layout.change(thread, Wish::Show(Surface::Browser));
        assert_eq!(layout.wide(thread), WIDE);
        layout.wide = 320.0;
        layout.change(thread, Wish::Close(2));
        assert_eq!(layout.wide(thread), 320.0, "a person made it narrower");
    }

    #[test]
    fn two_clicks_on_its_edge_give_the_usual_width_and_then_the_one_before() {
        let mut layout = Layout::default();
        layout.pulled(700.4);
        layout.turn();
        assert_eq!((layout.wide, layout.before), (WIDE, Some(700.0)));
        layout.turn();
        assert_eq!((layout.wide, layout.before), (700.0, None));
        layout.turn();
        layout.pulled(500.0);
        layout.turn();
        assert_eq!((layout.wide, layout.before), (WIDE, Some(500.0)), "what is pulled takes the place of it");
    }

    #[test]
    fn a_width_from_before_that_leaves_less_to_the_conversation_is_the_usual_one_once() {
        let mut layout = Layout { wide: 1033.0, ..Layout::default() };
        layout.weigh(1932.0);
        assert_eq!((layout.wide, layout.before), (WIDE, Some(1033.0)));
        layout.turn();
        layout.weigh(1932.0);
        assert_eq!(layout.wide, 1033.0, "the person chose it here");
        let mut layout = Layout { wide: 700.0, ..Layout::default() };
        layout.weigh(1932.0);
        assert_eq!(layout.wide, 700.0);
    }

    #[test]
    fn the_tabs_around_one_close() {
        let files = ["a", "b", "c", "d"].map(|path| Surface::File(path.into()));
        let left = |wish: Wish| {
            let mut tabs = Tabs { open: true, surfaces: files.to_vec(), at: 3, ..Tabs::default() };
            tabs.change(wish);
            let front = tabs.front().cloned();
            (tabs.open, tabs.surfaces, front)
        };
        assert_eq!(left(Wish::Others(1)), (true, vec![files[1].clone()], Some(files[1].clone())));
        assert_eq!(left(Wish::After(1)), (true, files[..2].to_vec(), Some(files[1].clone())));
        assert_eq!(left(Wish::All), (false, Vec::new(), None));
    }
}
