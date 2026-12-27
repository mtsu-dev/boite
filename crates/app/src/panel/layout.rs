//! What is open in the panel of each conversation, and how a person changes it.

use super::{Film, Surface, WIDE};
use crate::{diff::Ways, store::Store, web::Site};
use api::ThreadId;
use serde::{Deserialize, Serialize};

/// Of how many conversations the tabs are remembered.
const MOST: usize = 100;

/// How the panel was left: how wide, and with which tabs in each conversation, the last one shown at the end.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub(super) wide: f32,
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
        Self { wide: WIDE, of: Vec::new(), ways: Ways::default(), film: Film::default(), sites: Vec::new() }
    }
}

impl Layout {
    pub(super) fn tabs(&self, thread: ThreadId) -> Option<&Tabs> {
        self.of.iter().find(|(of, _)| *of == thread).map(|(_, tabs)| tabs)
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
