//! The Chrome of each profile: started when a tab needs it, ended when none has for a while.

use super::{
    failed, profiles,
    queue::Running,
    tabs::{ALL, Held, TABS},
};
use crate::{
    App,
    disk::write_private,
    error::{Error, Result, log, refuse},
    logs::story,
    server::machine_name,
};
use ::browser::{Chrome, Tab, Told};
use api::{ThreadId, browser::Step, logs::Level, settings::Engine};
use futures_util::future::join_all;
use parking_lot::Mutex;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::spawn_blocking,
    time::{Instant, sleep, sleep_until},
};

/// How long one with no tab waits for the next.
const IDLE: Duration = Duration::from_secs(60);
/// A page can change its title all the time. Clients are told of it this often.
const PACE: Duration = Duration::from_millis(100);

/// How long a tab that nobody uses or watches stays awake: what it left moving costs a processor for no one.
const NAP: Duration = Duration::from_secs(30);
const AT_WORK: Duration = Duration::from_secs(5 * 60);
/// In the folder of a profile: its cookies. Chrome writes its own late, and never those that pass with it.
const COOKIES: &str = "boite-cookies.json";
/// How often they are written down while a tab is open, and how long after a page moved: a sign-in ends on another.
const KEEPS: Duration = Duration::from_secs(30);
const SIGNS_IN: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Chromes(pub Mutex<HashMap<String, Arc<Chrome>>>);

impl App {
    pub(super) async fn end_all(&'static self) {
        let all: Vec<_> = self.browsers.chromes.0.lock().drain().collect();
        join_all(all.iter().map(|(profile, chrome)| self.end(profile, chrome))).await;
    }

    async fn end(&self, profile: &str, chrome: &Chrome) {
        self.keep_cookies(profile, chrome).await;
        chrome.end().await;
    }

    /// Writes down what a profile is signed in to.
    pub(super) async fn keep_cookies(&self, profile: &str, chrome: &Chrome) {
        if profile == profiles::PRIVATE {
            return;
        }
        let kept = async {
            let file = self.profile_folder(profile).join(COOKIES);
            let cookies = serde_json::to_vec(&chrome.cookies().await?)?;
            if fs::read(&file).is_ok_and(|before| before == cookies) {
                return anyhow::Ok(());
            }
            Ok(write_private(&file, &cookies)?)
        };
        if let Err(error) = kept.await {
            log!("the cookies of browser profile {profile} could not be saved: {error:#}");
        }
    }

    pub(super) async fn keep_sign_ins(&self, profile: &str) {
        let chrome = self.browsers.chromes.0.lock().get(profile).cloned();
        if let Some(chrome) = chrome {
            self.keep_cookies(profile, &chrome).await;
        }
    }

    /// Closes a tab, whose sign-ins are kept before anything can end its browser.
    pub(super) async fn close(&'static self, thread: ThreadId, held: &Held) {
        self.keep_sign_ins(&held.profile).await;
        held.tab.close().await;
        if let Some(of) = self.browsers.of.lock().get_mut(&thread) {
            of.remove(&held.tab);
        }
        self.tabs_changed(thread, false);
    }

    /// A tab of a profile, on no page yet.
    pub(super) async fn new_tab(&'static self, profile: &str, running: &Running) -> Result<Arc<Tab>> {
        running.enter(Step::Start)?;
        let chrome = self.chrome(profile).await?;
        running.enter(Step::Attach)?;
        chrome.open().await.map_err(failed)
    }

    /// Lets a tab sleep once nobody uses it. A turn at work comes back to its tab.
    pub(super) fn lull(&'static self, thread: ThreadId, tab: Arc<Tab>) {
        // The app says when one of its views may.
        if tab.is_hosted {
            return;
        }
        let works = move || {
            let schedule = self.read(|view| crate::turns::schedule(view));
            schedule.is_ok_and(|schedule| schedule.running.iter().any(|turn| turn.thread_id == thread))
        };
        tokio::spawn(async move { tab.doze(|| if works() { AT_WORK } else { NAP }).await });
    }

    fn profile_folder(&self, profile: &str) -> PathBuf {
        self.dir.join("browser").join(profile)
    }

    pub(super) async fn chrome(&'static self, profile: &str) -> Result<Arc<Chrome>> {
        let folder = self.profile_folder(profile);
        // One that ends still holds the folder.
        let _turn = self.repositories.lock(folder.clone()).await;
        if let Some(chrome) = self.browsers.chromes.0.lock().get(profile) {
            return Ok(chrome.clone());
        }
        host::private_folder(&self.dir.join("browser")).map_err(anyhow::Error::from)?;
        let (told, heard) = unbounded_channel();
        let is_hosted = self.browsers.host.is_attached() && profiles::engine(self, profile)? == Engine::App;
        let chrome = if is_hosted {
            // The views keep the cookies of the app. A copy is kept here, so that a sign-in follows the profile whether
            // the app shows it or not.
            host::private_folder(&folder).map_err(anyhow::Error::from)?;
            self.views(profile, told).await?
        } else {
            self.start_chrome(profile, &folder, told).await?
        };
        // One that cannot be read is no reason to do without a browser: a person signs in again.
        let kept =
            fs::read(folder.join(COOKIES)).ok().and_then(|text| serde_json::from_slice::<Vec<Value>>(&text).ok());
        if let Some(kept) = kept {
            let given = if is_hosted { chrome.give_missing(kept).await } else { chrome.give_cookies(&kept).await };
            if let Err(error) = given {
                log!("the saved cookies of browser profile {profile} are lost: {error:#}");
            }
        }
        self.browsers.chromes.0.lock().insert(profile.into(), chrome.clone());
        tokio::spawn(self.follow(profile.into(), chrome.clone(), heard));
        Ok(chrome)
    }

    /// A Chrome of our own on the folder of a profile.
    async fn start_chrome(
        &'static self,
        profile: &str,
        folder: &Path,
        told: UnboundedSender<Told>,
    ) -> Result<Arc<Chrome>> {
        let machine = machine_name();
        let program = ::browser::find()
            .map_err(|reason| Error::Refused(format!("the agent browser cannot start on {machine}: {reason:#}")))?;
        if profile == profiles::PRIVATE {
            let _ = fs::remove_dir_all(folder);
        }
        let agent = profiles::agent(self, profile)?;
        let started = Chrome::start(&program, folder, &self.downloads_folder()?, agent, told).await;
        let chrome = match started {
            Ok(chrome) => chrome,
            Err(error) => {
                let message = format!("Agent browser for profile {profile} did not start: {error:#}");
                story::told(Level::Warn, "browser", "browser.start-failed", message, Value::Null);
                refuse!("the agent browser could not start on {machine}: {error:#}")
            }
        };
        *self.browsers.brand.lock() = chrome.brand().map(|brand| (program, brand));
        Ok(chrome)
    }

    /// Passes on what happens in a Chrome by itself, and ends it when it is of no use any more.
    async fn follow(&'static self, profile: String, chrome: Arc<Chrome>, mut heard: UnboundedReceiver<Told>) {
        let (mut changed, mut told) = (BTreeSet::new(), Instant::now());
        let mut keeps = Instant::now() + KEEPS;
        loop {
            tokio::select! {
                told = heard.recv() => match told {
                    Some(Told::Ended) | None => {
                        for thread in self.browsers.without_lost() {
                            self.tabs_changed(thread, false);
                        }
                        break;
                    }
                    Some(told) => {
                        if matches!(told, Told::Changed(_)) {
                            keeps = keeps.min(Instant::now() + SIGNS_IN);
                        }
                        changed.extend(self.told(&profile, &chrome, told));
                    }
                },
                () = sleep_until(told + PACE), if !changed.is_empty() => {
                    for thread in std::mem::take(&mut changed) {
                        self.tabs_changed(thread, false);
                    }
                    told = Instant::now();
                }
                () = sleep_until(keeps) => {
                    keeps = Instant::now() + KEEPS;
                    if self.has_tabs(&profile) {
                        self.keep_cookies(&profile, &chrome).await;
                    }
                }
                () = sleep(IDLE), if changed.is_empty() && !self.has_tabs(&profile) => {
                    let _turn = self.repositories.lock(self.profile_folder(&profile)).await;
                    // A tab came while this waited for its turn.
                    if self.has_tabs(&profile) {
                        continue;
                    }
                    self.browsers.chromes.0.lock().remove(&profile);
                    self.end(&profile, &chrome).await;
                    break;
                }
            }
        }
        self.downloads_lost(&chrome);
        let same = |_: &String, known: &mut Arc<Chrome>| !Arc::ptr_eq(known, &chrome);
        self.browsers.chromes.0.lock().retain(same);
        if profile == profiles::PRIVATE
            && !chrome.is_hosted()
            && let folder = self.profile_folder(&profile)
            && let Ok(Err(error)) = spawn_blocking(move || host::remove_folder(&folder)).await
        {
            log!("the folder of private tabs stays until the next one: {error}");
        }
    }

    fn has_tabs(&self, profile: &str) -> bool {
        self.browsers.of.lock().values().any(|of| of.tabs.iter().any(|held| held.profile == profile))
    }

    /// Takes in one thing that happened, and says whose tabs are others now.
    fn told(&'static self, profile: &str, chrome: &Arc<Chrome>, told: Told) -> Option<ThreadId> {
        match told {
            Told::Opened { by, tab } => {
                let thread = self.browsers.owner(&by);
                let mut of = self.browsers.of.lock();
                let is_full = of.values().map(|of| of.tabs.len()).sum::<usize>() >= ALL;
                let conversation = thread.and_then(|thread| of.get_mut(&thread));
                match conversation.filter(|of| of.tabs.len() < TABS && !is_full) {
                    Some(conversation) => {
                        let family = conversation.tabs.iter().find(|held| held.tab.id == by.id);
                        let family = family.map(|held| held.family.clone());
                        conversation.add(profile, tab.clone());
                        if let (Some(family), Some(held)) = (family, conversation.tabs.last_mut()) {
                            held.family = family;
                        }
                        thread.into_iter().for_each(|thread| self.lull(thread, tab.clone()));
                    }
                    // One too many, or that of a script, which nobody would see.
                    None => drop(tokio::spawn(async move { tab.close().await })),
                }
                thread
            }
            Told::Changed(tab) => self.browsers.owner(&tab),
            Told::Closed(tab) => {
                let thread = self.browsers.owner(&tab)?;
                self.browsers.of.lock().get_mut(&thread)?.remove(&tab);
                Some(thread)
            }
            Told::Crashed(tab) => {
                let message = "A browser tab's process ended: its page loads again when it is next watched or driven";
                story::told(Level::Warn, "browser", "browser.tab-crashed", message.into(), Value::Null);
                self.browsers.owner(&tab)
            }
            Told::Begun(by, begun) => {
                self.download_begun(by.and_then(|by| self.browsers.owner(&by)), chrome, begun);
                None
            }
            Told::Moved(progress) => {
                self.download_moved(progress);
                None
            }
            Told::Ended => None,
        }
    }
}
