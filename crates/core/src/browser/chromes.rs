//! The Chrome of each profile: started when a tab needs it, ended when none has for a while.

use super::{TABS, failed, profiles};
use crate::{
    App,
    disk::write_private,
    error::{Result, log},
};
use ::browser::{Chrome, Tab, Told};
use api::ThreadId;
use futures_util::future::join_all;
use parking_lot::Mutex;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
    task::spawn_blocking,
    time::{Instant, sleep, sleep_until},
};

/// How long one with no tab waits for the next.
const IDLE: Duration = Duration::from_secs(60);
/// A page can change its title all the time. Clients are told of it this often.
const PACE: Duration = Duration::from_millis(100);

/// How long a tab that nobody uses or watches stays awake: what it left moving costs a processor for no one. Longer
/// than any one command.
const NAP: Duration = Duration::from_secs(90);
const AT_WORK: Duration = Duration::from_secs(5 * 60);
/// In the folder of a profile: the cookies that Chrome does not keep.
const COOKIES: &str = "boite-cookies.json";

#[derive(Default)]
pub struct Chromes(pub Mutex<HashMap<String, Arc<Chrome>>>);

impl App {
    pub(super) async fn end_all(&'static self) {
        let all: Vec<_> = self.browsers.chromes.0.lock().drain().collect();
        join_all(all.iter().map(|(profile, chrome)| self.end(profile, chrome))).await;
    }

    async fn end(&self, profile: &str, chrome: &Chrome) {
        if profile != profiles::PRIVATE {
            let kept = async {
                let cookies = serde_json::to_vec(&chrome.passing_cookies().await?)?;
                anyhow::Ok(write_private(&self.profile_folder(profile).join(COOKIES), &cookies)?)
            };
            if let Err(error) = kept.await {
                log!("the sign-ins of browser profile {profile} that last as long as it runs are lost: {error:#}");
            }
        }
        chrome.end().await;
    }

    /// Lets a tab sleep once nobody uses it. A turn at work comes back to its tab.
    pub(super) fn lull(&'static self, thread: ThreadId, tab: Arc<Tab>) {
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
        let program = ::browser::find().map_err(failed)?;
        if profile == profiles::PRIVATE {
            let _ = fs::remove_dir_all(&folder);
        }
        host::private_folder(&self.dir.join("browser")).map_err(anyhow::Error::from)?;
        let agent = profiles::agent(self, profile)?;
        let (told, heard) = unbounded_channel();
        let chrome = Chrome::start(&program, &folder, &self.downloads_folder()?, agent, told).await.map_err(failed)?;
        // One that cannot be read is no reason to do without a browser: a person signs in again.
        let cookies =
            fs::read(folder.join(COOKIES)).ok().and_then(|text| serde_json::from_slice::<Vec<Value>>(&text).ok());
        if let Some(cookies) = cookies {
            chrome.give_cookies(&cookies).await.map_err(failed)?;
        }
        self.browsers.chromes.0.lock().insert(profile.into(), chrome.clone());
        tokio::spawn(self.follow(profile.into(), chrome.clone(), heard));
        Ok(chrome)
    }

    /// Passes on what happens in a Chrome by itself, and ends it when it is of no use any more.
    async fn follow(&'static self, profile: String, chrome: Arc<Chrome>, mut heard: UnboundedReceiver<Told>) {
        let (mut changed, mut told) = (BTreeSet::new(), Instant::now());
        loop {
            tokio::select! {
                told = heard.recv() => match told {
                    Some(told) => changed.extend(self.told(&profile, &chrome, told)),
                    None => break,
                },
                () = sleep_until(told + PACE), if !changed.is_empty() => {
                    for thread in std::mem::take(&mut changed) {
                        self.tabs_changed(thread, false);
                    }
                    told = Instant::now();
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
                let conversation = thread.and_then(|thread| of.get_mut(&thread));
                match conversation.filter(|of| of.tabs.len() < TABS) {
                    Some(conversation) => {
                        conversation.add(profile, tab.clone());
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
