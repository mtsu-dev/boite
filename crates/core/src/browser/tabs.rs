//! The tabs of each conversation, by the names that clients call them.

use super::{Browsers, profiles, queue::Running, script::Script};
use crate::{
    App,
    error::{Result, refuse},
    token,
};
use ::browser::{Tab, Take};
use api::{
    QuestionId, ThreadId,
    browser::{self, Changed, Stuck},
};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

pub const TABS: usize = 8;
/// Of every conversation together: each is a process that a computer has to hold.
pub const ALL: usize = 24;
/// How long a tab is of the person who acts in it, after the last thing they did.
pub const HOLD: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Conversation {
    pub tabs: Vec<Held>,
    pub active: Option<String>,
    /// Those that run, by their id.
    pub scripts: HashMap<String, Script>,
    /// One command after the other, as they came.
    pub turn: Arc<tokio::sync::Mutex<()>>,
    pub running: Option<Arc<Running>>,
}

/// A tab of a conversation.
#[derive(Clone)]
pub struct Held {
    pub name: String,
    pub profile: String,
    pub tab: Arc<Tab>,
    /// The tab that it was opened from, by whatever way: Chrome may keep them all in one process.
    pub family: String,
    /// When a person last acted in it.
    pub used: Option<Instant>,
    /// The question that a person opened it from.
    pub question: Option<QuestionId>,
    /// What was given up and still runs in it.
    pub stuck: Option<Stuck>,
    /// The recording of it, until it is discarded.
    pub take: Option<Arc<Take>>,
    /// A person began it: it does not end with the turn of an agent.
    pub stays: bool,
    /// Whether its last one was thrown away with the turn that left it running.
    pub discarded: bool,
    /// What it shows was opened by a script: once that one is over, another may open its own there.
    pub spare: bool,
}

impl Conversation {
    pub fn find(&self, name: Option<&str>) -> Result<Held> {
        let Some(wanted) = name.or(self.active.as_deref()) else {
            refuse!("no browser tab in this conversation; use browser open first")
        };
        let Some(held) = self.tabs.iter().find(|held| held.name == wanted) else {
            refuse!("no browser tab {wanted} in this conversation; browser status lists them")
        };
        Ok(held.clone())
    }

    /// The tab that a step without one goes to: that of the last step of its script, else the current one.
    pub fn tab_of(&self, script: Option<&str>) -> Result<Held> {
        let own = script.and_then(|script| self.scripts.get(script)?.tab.as_deref());
        own.and_then(|own| self.find(Some(own)).ok()).map_or_else(|| self.find(None), Ok)
    }

    /// Whether a script would take this tab from another one.
    pub fn is_taken(&self, held: &Held, script: Option<&str>) -> bool {
        script.is_some() && self.scripts.iter().any(|(id, other)| Some(&**id) != script && other.is_at(&held.name))
    }

    pub fn add(&mut self, profile: &str, tab: Arc<Tab>) -> Held {
        let name = format!("browser:{}", token::id::<12>(""));
        let held = Held {
            name: name.clone(),
            profile: profile.into(),
            family: tab.id.clone(),
            tab,
            used: None,
            question: None,
            stuck: None,
            take: None,
            stays: false,
            discarded: false,
            spare: false,
        };
        self.active = Some(name);
        self.tabs.push(held.clone());
        held
    }

    pub fn remove(&mut self, tab: &Tab) {
        self.tabs.retain(|held| held.tab.id != tab.id);
        if !self.tabs.iter().any(|held| Some(&held.name) == self.active.as_ref()) {
            self.active = self.tabs.last().map(|held| held.name.clone());
        }
    }
}

impl Browsers {
    pub fn held(&self, thread: ThreadId, tab: Option<&str>) -> Result<Held> {
        self.of.lock().entry(thread).or_default().find(tab)
    }

    /// The tab of a step that names none.
    pub fn tab_of(&self, thread: ThreadId, script: Option<&str>) -> Result<Held> {
        self.of.lock().entry(thread).or_default().tab_of(script)
    }

    /// One that a script may open an address in while another script is in its tab, if there is one.
    pub fn spare(&self, thread: ThreadId, script: Option<&str>, profile: &str) -> Option<Held> {
        let of = self.of.lock();
        let of = of.get(&thread)?;
        let is_free = |held: &&Held| held.spare && held.stuck.is_none() && !of.is_taken(held, script);
        of.tabs.iter().filter(is_free).find(|held| held.profile == profile).cloned()
    }

    pub fn is_taken(&self, thread: ThreadId, held: &Held, script: Option<&str>) -> bool {
        self.of.lock().get(&thread).is_some_and(|of| of.is_taken(held, script))
    }

    /// The next step of a script goes to the tab of this one.
    pub fn stays_in(&self, thread: ThreadId, script: Option<&str>, held: &Held) {
        let mut of = self.of.lock();
        if let Some(script) = script.and_then(|script| of.get_mut(&thread)?.scripts.get_mut(script)) {
            script.tab = Some(held.name.clone());
        }
    }

    /// Changes a tab, if it still is there.
    pub fn edit(&self, thread: ThreadId, name: &str, change: impl FnOnce(&mut Held)) {
        let mut of = self.of.lock();
        let mut tabs = of.get_mut(&thread).into_iter().flat_map(|of| &mut of.tabs);
        if let Some(held) = tabs.find(|held| held.name == name) {
            change(held);
        }
    }

    pub fn all_of(&self, thread: ThreadId) -> Vec<Held> {
        self.of.lock().get(&thread).map(|of| of.tabs.clone()).unwrap_or_default()
    }

    /// Removes the tabs that are gone with their browser, and says whose they were.
    pub fn without_lost(&self) -> Vec<ThreadId> {
        let mut of = self.of.lock();
        let losing = of.iter_mut().filter_map(|(thread, of)| {
            let is_lost = |held: &&Held| held.tab.page().lost.is_some();
            let lost: Vec<_> = of.tabs.iter().filter(is_lost).map(|held| held.tab.clone()).collect();
            lost.iter().for_each(|tab| of.remove(tab));
            (!lost.is_empty()).then_some(*thread)
        });
        losing.collect()
    }

    /// The conversation a tab is of.
    pub fn owner(&self, tab: &Tab) -> Option<ThreadId> {
        let of = self.of.lock();
        of.iter().find(|(_, of)| of.tabs.iter().any(|held| held.tab.id == tab.id)).map(|(thread, _)| *thread)
    }

    /// The tab that sleeps for the longest, with those that end with it, when nobody needs any of them.
    pub fn sleeping(&self) -> Option<Vec<Arc<Tab>>> {
        let of = self.of.lock();
        let held: Vec<_> = of.values().flat_map(|of| &of.tabs).collect();
        let families = held.iter().filter_map(|one| {
            let family: Vec<_> = held.iter().filter(|other| other.family == one.family).map(|held| &held.tab).collect();
            family.iter().all(|tab| tab.sleeps_since().is_some()).then(|| (one.tab.sleeps_since(), family))
        });
        let (_, family) = families.min_by_key(|(since, _)| *since)?;
        Some(family.into_iter().cloned().collect())
    }

    /// Refuses one tab too many.
    pub fn check_room(&self, thread: ThreadId) -> Result<()> {
        let of = self.of.lock();
        if of.get(&thread).is_some_and(|of| of.tabs.len() >= TABS) {
            refuse!(
                { "says": "tabs-full", "most": TABS },
                "a conversation has at most {TABS} browser tabs; close one first"
            );
        }
        if of.values().map(|of| of.tabs.len()).sum::<usize>() >= ALL {
            refuse!(
                { "says": "tabs-all-full", "all": ALL },
                "this machine's agent browser has {ALL} tabs open; close one first"
            );
        }
        Ok(())
    }
}

impl App {
    /// The tabs of a conversation as its clients are shown them.
    pub(super) fn tabs(&'static self, thread: ThreadId) -> (bool, Vec<browser::Tab>) {
        let names = profiles::names(self);
        let of = self.browsers.of.lock();
        let Some(conversation) = of.get(&thread) else { return (false, vec![]) };
        let shown = conversation.tabs.iter().map(|held| told(held, conversation, &names));
        (!conversation.tabs.is_empty(), shown.collect())
    }

    /// Tells whoever has the conversation open what became of its tabs.
    pub(super) fn tabs_changed(&'static self, thread_id: ThreadId, show: bool) {
        let (live, tabs) = self.tabs(thread_id);
        self.hub.lock().emit(&Changed { thread_id, live, tabs, show });
    }
}

fn told(held: &Held, conversation: &Conversation, names: &HashMap<String, String>) -> browser::Tab {
    // It reads the page too: whoever holds a page and asks for it again may wait for ever.
    let passkey = held.asks();
    let page = held.tab.page();
    browser::Tab {
        tab_id: held.name.clone(),
        url: page.url.clone(),
        title: page.title.clone(),
        profile: held.profile.clone(),
        profile_name: names.get(&held.profile).cloned(),
        active: conversation.active.as_ref() == Some(&held.name),
        view: held.tab.is_hosted.then(|| held.tab.id.clone()),
        stuck: held.stuck.clone(),
        health: Some(page.health()),
        passkey,
    }
}
