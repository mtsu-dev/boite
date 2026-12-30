//! What the core said of the projects that belong together with one of a contact: which they are, the conversations of
//! both sides, and what the other side did here. It is asked for while something shows it, and let go of after.

use super::Heard;
use crate::{link::Link, store::News, store::Store};
use api::{
    ProjectId, ThreadId,
    contacts::Offer,
    shared::{
        Activity, ActivityPage, ActivityParams, Connection, Get, Job, Jobs, Kind, List, Listed, Place, Read, ReadAsked,
        ReadParams, Scope, SharedThread, State, Subscribe, SubscribeParams, ThreadRef, Threads, View,
    },
    talk::{Entry, Page, Transcript},
    threads::ThreadParams,
};
use std::{
    collections::{BTreeSet, HashMap},
    mem,
};

/// How many messages of a conversation are read at once.
const PAGE: u32 = 30;

/// What the core says of them. The number tells an answer from one to an older question.
#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(clippy::large_enum_variant, reason = "it is boxed whole where it travels")
)]
pub enum Said {
    All(ProjectId, u64, Result<Vec<View>, String>),
    One(String, Result<View, String>),
    Threads(String, u64, Result<Listed, String>),
    Jobs(String, u64, Result<Vec<Job>, String>),
    Access(String, u64, Result<ActivityPage, String>),
    Entries(u64, bool, Result<Transcript, String>),
    Changed(Scope, Vec<Kind>),
}

#[derive(Default)]
pub struct Shares {
    /// The projects of which the list shows what is shared, and those that the page of a contact shows.
    pub list: BTreeSet<ProjectId>,
    pub page: BTreeSet<ProjectId>,
    /// The one that is open over the window.
    pub over: Option<Scope>,
    pub read: Option<Reading>,
    projects: HashMap<ProjectId, Associated>,
    scopes: HashMap<String, Open>,
    asked: u64,
}

/// What belongs together with a project here.
#[derive(Default)]
pub struct Associated {
    /// The conversation here that the core is asked in the name of.
    pub by: Option<ThreadId>,
    pub all: Vec<View>,
    pub refused: Option<String>,
    asked: u64,
}

/// One of them, with what is in it.
pub struct Open {
    pub scope: Scope,
    pub view: Option<View>,
    pub threads: Option<Vec<SharedThread>>,
    /// One of the two machines did not answer.
    pub is_partial: bool,
    pub jobs: Option<Vec<Job>>,
    pub access: Option<ActivityPage>,
    /// The last thing that was seen on the page before, when it is not the first page.
    pub after: Option<String>,
    pub refused: Option<String>,
    is_whole: bool,
    asked: [u64; 3],
}

/// A conversation of the other side, as far as it is read.
pub struct Reading {
    pub target: ThreadRef,
    pub entries: Vec<Entry>,
    pub more: bool,
    pub ready: bool,
    pub refused: Option<String>,
    asked: u64,
}

/// Where the project that a contact offers is.
pub fn place(offer: &Offer, core: &str) -> Place {
    offer.shared_project.clone().unwrap_or_else(|| Place {
        owner_core_id: core.into(),
        core_id: core.into(),
        project_id: offer.project_id.clone(),
    })
}

/// The conversation of a project that the core is asked in the name of: the same one as long as it is there.
fn speaks(store: &Store, project: ProjectId, before: Option<ThreadId>) -> Option<ThreadId> {
    let mut can = store
        .threads
        .iter()
        .filter(|thread| thread.project_id == Some(project) && !thread.archived && !thread.incognito)
        .map(|thread| thread.id);
    let kept = before.filter(|before| can.clone().any(|one| one == *before));
    kept.or_else(|| can.next())
}

fn hears<T>(said: impl FnOnce(Result<T, String>) -> Said) -> impl FnOnce(Result<T, api::Problem>) -> News {
    |answer| News::People(Heard::Shares(Box::new(said(answer.map_err(|problem| problem.message)))))
}

/// Asks for what is wanted and not known, and lets go of what nothing shows any more.
pub fn tend(store: &mut Store, link: &Link) {
    let shares = &store.people.shares;
    let wanted: Vec<_> = shares.list.union(&shares.page).copied().collect();
    let known = |project: &ProjectId| shares.projects.get(project).and_then(|known| known.by);
    let speaks: Vec<_> = wanted.into_iter().map(|project| (project, speaks(store, project, known(&project)))).collect();
    let shares = &mut store.people.shares;
    shares.projects.retain(|project, _| speaks.iter().any(|(wanted, _)| wanted == project));
    for (project, by) in speaks {
        let is_new = shares.projects.get(&project).is_none_or(|known| known.by != by);
        if is_new {
            shares.projects.insert(project, Associated { by, ..Associated::default() });
            shares.lists(project, link);
        }
    }
    shares.opens(link);
}

impl Shares {
    pub fn of(&self, project: ProjectId) -> Option<&Associated> {
        self.projects.get(&project)
    }

    pub fn open(&self, id: &str) -> Option<&Open> {
        self.scopes.get(id)
    }

    /// Asks again for all that shows.
    pub fn again(&mut self, link: &Link) {
        let all: Vec<_> = self.projects.keys().copied().collect();
        all.into_iter().for_each(|project| self.lists(project, link));
        let all: Vec<_> = self.scopes.values().filter(|open| open.is_whole || open.refused.is_some()).collect();
        let all: Vec<_> = all.into_iter().map(|open| open.scope.clone()).collect();
        all.into_iter().for_each(|scope| self.one(scope, link));
    }

    fn lists(&mut self, project: ProjectId, link: &Link) {
        self.asked += 1;
        let asked = self.asked;
        let Some(known) = self.projects.get_mut(&project) else { return };
        known.asked = asked;
        if let Some(thread_id) = known.by {
            let params = ThreadParams { thread_id };
            link.try_ask::<List>(params, hears(move |all| Said::All(project, asked, all)));
        }
    }

    fn one(&self, scope: Scope, link: &Link) {
        let id = scope.shared_project_id.clone();
        link.try_ask::<Get>(scope, hears(move |one| Said::One(id, one)));
    }

    /// Hears of those that show, and of no other.
    fn opens(&mut self, link: &Link) {
        let of = |project: &ProjectId| {
            let known = self.projects.get(project)?;
            Some((known.by?, &known.all))
        };
        let listed = self.list.iter().filter_map(of).flat_map(|(thread_id, all)| {
            let all = all.iter().filter(|view| view.shared.state == State::Active);
            all.map(move |view| (Scope { thread_id, shared_project_id: view.shared.id.clone() }, Some(view.clone())))
        });
        let mut wanted: Vec<_> = listed.collect();
        if let Some(over) = &self.over
            && wanted.iter().all(|(scope, _)| scope != over)
        {
            wanted.push((over.clone(), None));
        }
        let gone: Vec<_> = self.scopes.values().map(|open| open.scope.clone()).collect();
        for scope in gone.into_iter().filter(|scope| wanted.iter().all(|(wanted, _)| wanted != scope)) {
            self.scopes.remove(&scope.shared_project_id);
            link.try_ask::<Subscribe>(SubscribeParams { scope, enabled: false }, |_| News::Done);
        }
        for (scope, view) in wanted {
            let (id, is_whole) = (scope.shared_project_id.clone(), self.over.as_ref() == Some(&scope));
            let is_new = !self.scopes.contains_key(&id);
            if is_new {
                let open = Open::of(scope.clone(), view);
                self.scopes.insert(id.clone(), open);
                link.try_ask::<Subscribe>(SubscribeParams { scope: scope.clone(), enabled: true }, |_| News::Done);
                self.reads(&id, Kind::Threads, link);
            }
            let Some(open) = self.scopes.get_mut(&id) else { continue };
            let was_whole = mem::replace(&mut open.is_whole, is_whole);
            if !is_whole {
                (open.jobs, open.access, open.after) = (None, None, None);
            }
            if is_whole && !was_whole {
                self.one(scope, link);
                [Kind::Compute, Kind::Access].into_iter().for_each(|kind| self.reads(&id, kind, link));
            }
        }
    }

    fn reads(&mut self, id: &str, kind: Kind, link: &Link) {
        self.asked += 1;
        let (asked, id) = (self.asked, id.to_string());
        let Some(open) = self.scopes.get_mut(&id) else { return };
        open.asked[kind as usize] = asked;
        let scope = open.scope.clone();
        match kind {
            Kind::Threads => link.try_ask::<Threads>(scope, hears(move |all| Said::Threads(id, asked, all))),
            Kind::Compute => link.try_ask::<Jobs>(scope, hears(move |all| Said::Jobs(id, asked, all))),
            Kind::Access => {
                let params = ActivityParams { scope, after: open.after.clone() };
                link.try_ask::<Activity>(params, hears(move |page| Said::Access(id, asked, page)));
            }
        }
    }

    /// Shows what happened after this one, or the last things.
    pub fn turns(&mut self, id: &str, after: Option<String>, link: &Link) {
        if let Some(open) = self.scopes.get_mut(id) {
            open.after = after;
            self.reads(id, Kind::Access, link);
        }
    }

    /// Reads a conversation of the one that is open: what was said last in it, or what came before that.
    pub fn read(&mut self, target: Option<ThreadRef>, before: bool, link: &Link) {
        let Some((scope, target)) = self.over.clone().zip(target) else {
            self.read = None;
            return;
        };
        self.asked += 1;
        let asked = self.asked;
        let known = self.read.take().filter(|read| read.target == target);
        let mut read = known.unwrap_or_else(|| Reading::of(target.clone()));
        let before = read.entries.first().map(|entry| entry.at).filter(|_| before);
        (read.asked, read.refused) = (asked, None);
        self.read = Some(read);
        let page = Page { limit: Some(PAGE), before, ..Page::default() };
        let params = ReadParams { scope, asked: ReadAsked { target, page } };
        link.try_ask::<Read>(params, hears(move |page| Said::Entries(asked, before.is_some(), page)));
    }

    /// Takes what the core says.
    pub fn hear(&mut self, said: Said, link: &Link) {
        match said {
            Said::All(project, asked, all) => {
                if let Some(known) = self.projects.get_mut(&project).filter(|known| known.asked == asked) {
                    match all {
                        Ok(all) => (known.all, known.refused) = (all, None),
                        Err(why) => known.refused = Some(why),
                    }
                    let views = self.projects.get(&project).map(|known| known.all.clone()).unwrap_or_default();
                    views.into_iter().for_each(|view| self.stands(view, link));
                }
                self.opens(link);
            }
            Said::One(_, Ok(view)) => {
                for known in self.projects.values_mut() {
                    known.all.iter_mut().filter(|one| one.shared.id == view.shared.id).for_each(|one| {
                        *one = view.clone();
                    });
                }
                self.stands(view, link);
                self.opens(link);
            }
            Said::One(id, Err(why)) => self.refuses(&id, why),
            Said::Threads(id, asked, all) => {
                let Some(open) = self.open_as(&id, asked, Kind::Threads) else { return };
                match all {
                    Ok(all) => {
                        (open.threads, open.refused) = (Some(all.threads), None);
                        open.is_partial = !all.unavailable.is_empty();
                    }
                    Err(why) => open.refused = Some(why),
                }
            }
            Said::Jobs(id, asked, all) => {
                let Some(open) = self.open_as(&id, asked, Kind::Compute) else { return };
                match all {
                    Ok(all) => open.jobs = Some(all),
                    Err(why) => open.refused = Some(why),
                }
            }
            Said::Access(id, asked, page) => {
                let Some(open) = self.open_as(&id, asked, Kind::Access) else { return };
                match page {
                    Ok(page) => open.access = Some(page),
                    Err(why) => open.refused = Some(why),
                }
            }
            Said::Entries(asked, before, page) => {
                if let Some(read) = self.read.as_mut().filter(|read| read.asked == asked) {
                    read.hear(before, page);
                }
            }
            Said::Changed(scope, kinds) => self.changed(&scope, &kinds, link),
        }
    }

    fn changed(&mut self, scope: &Scope, kinds: &[Kind], link: &Link) {
        let id = &scope.shared_project_id;
        let Some(open) = self.scopes.get(id).filter(|open| open.scope == *scope) else { return };
        let is_whole = open.is_whole;
        self.one(scope.clone(), link);
        for kind in kinds.iter().filter(|kind| is_whole || **kind == Kind::Threads) {
            self.reads(id, *kind, link);
        }
        let target = self.read.as_ref().map(|read| read.target.clone());
        if is_whole && kinds.contains(&Kind::Threads) && target.is_some() {
            self.read(target, false, link);
        }
    }

    fn open_as(&mut self, id: &str, asked: u64, kind: Kind) -> Option<&mut Open> {
        self.scopes.get_mut(id).filter(|open| open.asked[kind as usize] == asked)
    }

    fn refuses(&mut self, id: &str, why: String) {
        if let Some(open) = self.scopes.get_mut(id) {
            open.refused = Some(why);
        }
    }

    /// How one of them stands now. The other machine that came back is asked again for its conversations.
    fn stands(&mut self, view: View, link: &Link) {
        let id = view.shared.id.clone();
        let Some(open) = self.scopes.get_mut(&id) else { return };
        let is_active = view.shared.state == State::Active;
        let was = open.view.replace(view).map(|was| was.connection);
        let is_back = open.view.as_ref().is_some_and(|view| view.connection == Connection::Connected)
            && was.is_some_and(|was| was != Connection::Connected);
        if !is_active {
            (open.threads, open.jobs, open.access, open.refused) = (None, None, None, None);
            self.read.take_if(|_| self.over.as_ref().is_some_and(|over| over.shared_project_id == id));
        } else if is_back || open.refused.is_some() {
            self.reads(&id, Kind::Threads, link);
        }
    }

    /// Lets go of all of it.
    pub fn close(&mut self, link: &Link) {
        for open in self.scopes.values() {
            let params = SubscribeParams { scope: open.scope.clone(), enabled: false };
            link.try_ask::<Subscribe>(params, |_| News::Done);
        }
        *self = Self::default();
    }
}

impl Open {
    fn of(scope: Scope, view: Option<View>) -> Self {
        let (threads, jobs, access, after, refused, asked) = (None, None, None, None, None, [0; 3]);
        Self { scope, view, threads, is_partial: false, jobs, access, after, refused, is_whole: false, asked }
    }

    /// The conversations of the other side.
    pub fn theirs(&self) -> impl Iterator<Item = &SharedThread> {
        let remote = self.view.as_ref().map(|view| &view.remote);
        let all = self.threads.iter().flatten();
        all.filter(move |thread| remote.is_some_and(|remote| thread.place.project == *remote))
    }

    /// What the machine of a side calls itself, once one of its conversations said it.
    pub fn machine(&self, of: &Place) -> Option<&str> {
        let mut all = self.threads.iter().flatten();
        all.find(|thread| thread.place.project == *of).map(|thread| &*thread.machine)
    }
}

impl Reading {
    fn of(target: ThreadRef) -> Self {
        Self { target, entries: Vec::new(), more: false, ready: false, refused: None, asked: 0 }
    }

    fn hear(&mut self, before: bool, page: Result<Transcript, String>) {
        let page = match page {
            Ok(page) => page,
            Err(why) => return self.refused = Some(why),
        };
        self.ready = true;
        let has = |all: &[Entry], id: &str| all.iter().any(|entry| entry.id == id);
        if before {
            let rest = mem::take(&mut self.entries);
            self.entries = page.entries.into_iter().filter(|entry| !has(&rest, &entry.id)).collect();
            self.entries.extend(rest);
            self.more = page.more;
            return;
        }
        // What is older stays when it reaches the page that came.
        let begins = page.entries.first().map(|entry| entry.id.clone());
        let kept = begins.and_then(|begins| self.entries.iter().position(|entry| entry.id == begins)).unwrap_or(0);
        self.entries.truncate(kept);
        if kept == 0 {
            self.more = page.more;
        }
        self.entries.extend(page.entries);
    }
}
