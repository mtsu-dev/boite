//! A browser with no window: starts it, keeps the tabs it opens, and hears what happens to them.

use crate::{
    program::{self, IDENTITY, Identity, LastWords, address, flags},
    room::Room,
    tab::Tab,
    wire::{Event, Session, Wire},
};
use anyhow::{Context, Result, bail};
use host::{Driven, drive};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    process::{ExitStatus, Stdio},
    sync::Arc,
    time::Duration,
};
use tokio::{
    process::Command,
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender},
        oneshot, watch,
    },
    time::timeout,
};

/// Where a tab is before its first page.
pub const NOWHERE: &str = "about:blank";
/// A disk that spins, a first start that fills a profile, and a guard that reads the program first.
pub(crate) const STARTS_WITHIN: Duration = Duration::from_secs(60);
const ENDS_WITHIN: Duration = Duration::from_secs(5);
const QUITS_WITHIN: Duration = Duration::from_millis(500);
/// How long a window that a page opened has to become a tab.
const JOINS_WITHIN: Duration = Duration::from_secs(5);

/// What happens to a browser that nobody asked for.
pub enum Told {
    /// A page opened a window.
    Opened {
        by: Arc<Tab>,
        tab: Arc<Tab>,
        joins: Joins,
    },
    /// The title, the address or the health of a tab.
    Changed(Arc<Tab>),
    Closed(Arc<Tab>),
    /// Its process is dead: it was too large, or it failed.
    Crashed(Arc<Tab>),
    /// A page, or none that is known, downloads a file.
    Begun(Option<Arc<Tab>>, Begun),
    Moved(Progress),
    /// It is gone, and so is every tab of it.
    Ended,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Begun {
    frame_id: String,
    /// The name of its file in the folder of downloads.
    pub guid: String,
    pub url: String,
    #[serde(rename = "suggestedFilename")]
    pub name: String,
}

#[derive(Deserialize)]
pub struct Progress {
    pub guid: String,
    #[serde(rename = "receivedBytes", deserialize_with = "whole")]
    pub received: u64,
    /// 0 when it is not known.
    #[serde(rename = "totalBytes", deserialize_with = "whole")]
    pub total: u64,
    /// `inProgress`, `completed` or `canceled`.
    pub state: String,
}

/// Chrome writes its numbers of bytes with a point.
fn whole<'a, D: serde::Deserializer<'a>>(from: D) -> Result<u64, D::Error> {
    f64::deserialize(from).map(|number| number as u64)
}

/// A window on its way to be a tab, until whoever is told of it lets go of this.
pub struct Joins(watch::Sender<usize>);

impl Drop for Joins {
    fn drop(&mut self) {
        self.0.send_modify(|windows| *windows -= 1);
    }
}

pub struct Chrome {
    pub(crate) root: Session,
    /// None when the desktop app shows its tabs.
    pub(crate) driven: Option<tokio::sync::Mutex<Driven>>,
    pub(crate) tabs: watch::Sender<HashMap<String, Arc<Tab>>>,
    pub(crate) told: UnboundedSender<Told>,
    identity: Mutex<Option<Identity>>,
    /// Who waits for a page that is no tab, by what its cookies are apart in.
    rooms: Mutex<HashMap<String, oneshot::Sender<Session>>>,
    /// The downloads under way.
    downloads: Mutex<HashSet<String>>,
    /// How many windows are on their way to be tabs.
    joining: watch::Sender<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Target {
    pub target_id: String,
    pub title: String,
    pub url: String,
    pub opener_id: Option<String>,
    browser_context_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attached {
    session_id: String,
    target_info: Target,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Named {
    pub target_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct About {
    pub target_info: Target,
}

impl Chrome {
    /// Starts one on the profile kept in `folder`, which writes in `downloads` what its pages download. `rename` makes
    /// its user agent the one of that profile.
    pub async fn start(
        program: &Path,
        folder: &Path,
        downloads: &Path,
        rename: impl FnOnce(String) -> String,
        told: UnboundedSender<Told>,
    ) -> Result<Arc<Self>> {
        fs::create_dir_all(folder)?;
        let mut command = Command::new(program);
        command
            .args(flags(folder))
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut driven = drive(command).with_context(|| format!("could not start {}", program.display()))?;
        let last = LastWords::of(driven.child.stderr.take().context("it has no errors")?);
        let (to, from) = driven.pipe.take().context("it has no pipe")?;
        let (root, events) = Wire::piped(to, from).session("");
        let chrome = Arc::new(Self::of(root, Some(driven.into()), told));
        host::task::spawn(chrome.clone().follow(events));
        if let Err(error) =
            timeout(STARTS_WITHIN, chrome.meet(folder, downloads, rename)).await.unwrap_or_else(|late| Err(late.into()))
        {
            let program = program.display();
            // Asked before it is told to end, which would pass for the reason.
            let why = match chrome.quit().await {
                Some(status) => {
                    format!("{program} exited while starting ({status}); another process may hold its profile folder")
                }
                None => format!("{program} did not start: {error:#}"),
            };
            chrome.end().await;
            let last = last.said().await;
            bail!("{why}{}{last}", if last.is_empty() { "" } else { ". It last wrote: " });
        }
        Ok(chrome)
    }

    /// How it ended by itself. Its connection closes a moment before.
    async fn quit(&self) -> Option<ExitStatus> {
        let mut driven = self.driven.as_ref()?.lock().await;
        timeout(QUITS_WITHIN, driven.child.wait()).await.ok()?.ok()
    }

    pub(crate) fn of(root: Session, driven: Option<tokio::sync::Mutex<Driven>>, told: UnboundedSender<Told>) -> Self {
        let (tabs, identity, rooms, downloads, joining) = Default::default();
        Self { root, driven, tabs, told, identity, rooms, downloads, joining }
    }

    pub(crate) fn joins(&self) -> Joins {
        self.joining.send_modify(|windows| *windows += 1);
        Joins(self.joining.clone())
    }

    /// Returns once every window that a page opened is a tab.
    pub async fn joined(&self) {
        let _ = timeout(JOINS_WITHIN, self.joining.subscribe().wait_for(|windows| *windows == 0)).await;
    }

    /// Asks to be told of each page, and reads what the browser is in the first. That one stays and is no tab: a Chrome
    /// whose last page closes forgets each cookie that passes with it, and those are most of the sign-ins.
    async fn meet(&self, folder: &Path, downloads: &Path, rename: impl FnOnce(String) -> String) -> Result<()> {
        // Its first answer takes as long as it takes to start.
        self.root.wait::<Value>("Target.setDiscoverTargets", json!({ "discover": true })).await?;
        let pages = json!([{ "type": "page" }]);
        let attach = json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": pages });
        self.root.order("Target.setAutoAttach", attach).await?;
        // Under names of its own, so that nothing a page names is ever opened by its name.
        let kept = json!({ "behavior": "allowAndName", "downloadPath": downloads, "eventsEnabled": true });
        self.root.order("Browser.setDownloadBehavior", kept).await?;
        let mut tabs = self.tabs.subscribe();
        let first = tabs.wait_for(|tabs| !tabs.is_empty()).await?.values().next().cloned().context("no page")?;
        fs::write(folder.join("boite.html"), "<!doctype html><title>Boite</title>")?;
        first.go(&address(&folder.join("boite.html"))).await?;
        let mut identity: Identity = first.evaluate(IDENTITY).await?;
        identity.user_agent = rename(identity.user_agent.replace("HeadlessChrome", "Chrome"));
        first.present(&identity);
        first.go(NOWHERE).await?;
        *self.identity.lock() = Some(identity);
        Ok(())
    }

    /// A new tab, on no page yet.
    pub async fn open(&self) -> Result<Arc<Tab>> {
        if self.is_hosted() {
            return self.open_view().await;
        }
        let made: Named = self.root.ask("Target.createTarget", json!({ "url": NOWHERE })).await?;
        let mut tabs = self.tabs.subscribe();
        let opened = timeout(STARTS_WITHIN, tabs.wait_for(|tabs| tabs.contains_key(&made.target_id))).await;
        opened.context("the browser opened no tab")??.get(&made.target_id).cloned().context("the tab closed at once")
    }

    /// A page of our own that is no tab, in what shares no cookie with any other and goes with it.
    pub async fn room(&self) -> Result<Room> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Made {
            browser_context_id: String,
        }
        let apart = json!({ "disposeOnDetach": true });
        let Made { browser_context_id: context } = self.root.ask("Target.createBrowserContext", apart).await?;
        if self.is_hosted() {
            let session = self.room_view(&context).await?;
            return Ok(Room { session, root: self.root.clone(), context });
        }
        let (made, session) = oneshot::channel();
        self.rooms.lock().insert(context.clone(), made);
        self.root.order("Target.createTarget", json!({ "url": NOWHERE, "browserContextId": context })).await?;
        let session = timeout(STARTS_WITHIN, session).await.context("the browser opened no page")??;
        Ok(Room { session, root: self.root.clone(), context })
    }

    pub fn cancel(&self, guid: &str) {
        drop(self.root.send("Browser.cancelDownload", json!({ "guid": guid })));
    }

    /// Its cookies as `give_cookies` takes them. Chrome forgets some when it ends, and writes the others down late.
    pub async fn cookies(&self) -> Result<Vec<Value>> {
        #[derive(Deserialize)]
        struct Held {
            cookies: Vec<Value>,
        }
        let Held { mut cookies } = self.root.ask("Storage.getCookies", json!({})).await?;
        for cookie in cookies.iter_mut().filter_map(Value::as_object_mut) {
            let passes = cookie.remove("session") == Some(true.into());
            cookie.remove("size");
            if passes || cookie.get("expires").and_then(Value::as_f64).is_none_or(|at| at <= 0.0) {
                cookie.remove("expires");
            }
        }
        Ok(cookies)
    }

    /// What it is called and its version, and whether it names who made it.
    pub fn brand(&self) -> Option<program::Named> {
        self.identity.lock().as_ref()?.brand()
    }

    pub async fn give_cookies(&self, cookies: &[Value]) -> Result<()> {
        self.root.order("Storage.setCookies", json!({ "cookies": cookies })).await
    }

    /// Lets it write its profile down, then ends it.
    pub async fn end(&self) {
        // It would ask a person whether to leave them, on macOS in a window of its own.
        self.downloads.lock().drain().for_each(|guid| self.cancel(&guid));
        if let Some(driven) = &self.driven {
            driven.lock().await.is_closing = true;
        }
        let _ = timeout(ENDS_WITHIN, self.root.send("Browser.close", json!({}))).await;
        // The app goes on, with none of the views.
        let Some(driven) = &self.driven else { return self.let_go() };
        let mut driven = driven.lock().await;
        let _ = timeout(ENDS_WITHIN, driven.child.wait()).await;
        driven.end();
    }

    pub(crate) async fn follow(self: Arc<Self>, mut events: UnboundedReceiver<Event>) {
        while let Some(event) = events.recv().await {
            if let Err(error) = self.hear(&event) {
                eprintln!("the browser said something else: {error:#}");
            }
        }
        for tab in self.tabs.send_replace(HashMap::new()).into_values() {
            tab.lost("the browser is gone");
        }
        self.told.send(Told::Ended).ok();
    }

    fn hear(self: &Arc<Self>, event: &Event) -> Result<()> {
        match event.name.as_str() {
            "Target.targetCreated" if self.is_hosted() => self.window(event.read::<About>()?.target_info),
            // Whoever enters a view of the app has its session from the answer.
            "Target.attachedToTarget" if !self.is_hosted() => self.attached(event.read()?),
            "Target.detachedFromTarget" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Detached {
                    target_id: Option<String>,
                }
                let target = event.read::<Detached>()?.target_id;
                if let Some(tab) = target.and_then(|target| self.tab(&target)) {
                    host::task::spawn(tab.refuse_passkeys());
                }
            }
            "Target.targetInfoChanged" => {
                let now = event.read::<About>()?.target_info;
                if let Some(tab) = self.tab(&now.target_id) {
                    tab.is_named(&now.url, &now.title);
                }
            }
            "Target.targetCrashed" => {
                if let Some(tab) = self.tab(&event.read::<Named>()?.target_id) {
                    tab.page.send_modify(|page| page.crashed = true);
                    self.told.send(Told::Crashed(tab)).ok();
                }
            }
            "Target.targetDestroyed" => {
                let gone: Named = event.read()?;
                let mut left = None;
                self.tabs.send_if_modified(|tabs| {
                    left = tabs.remove(&gone.target_id);
                    left.is_some()
                });
                if let Some(tab) = left {
                    tab.lost("the tab is closed");
                    self.told.send(Told::Closed(tab)).ok();
                }
            }
            "Browser.downloadWillBegin" => {
                let begun: Begun = event.read()?;
                self.downloads.lock().insert(begun.guid.clone());
                let by = self.tabs.borrow().values().find(|tab| tab.has(&begun.frame_id)).cloned();
                self.told.send(Told::Begun(by, begun)).ok();
            }
            "Browser.downloadProgress" => {
                let progress: Progress = event.read()?;
                if progress.state != "inProgress" {
                    self.downloads.lock().remove(&progress.guid);
                }
                self.told.send(Told::Moved(progress)).ok();
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn tab(&self, target: &str) -> Option<Arc<Tab>> {
        self.tabs.borrow().get(target).cloned()
    }

    fn attached(&self, Attached { session_id, target_info: target }: Attached) {
        // The session of somebody who watches.
        if self.tab(&target.target_id).is_some() {
            return;
        }
        let context = target.browser_context_id.unwrap_or_default();
        if let Some(room) = self.rooms.lock().remove(&context) {
            let (session, _) = self.root.sibling(&session_id);
            drop(session.send("Runtime.runIfWaitingForDebugger", json!({})));
            room.send(session).ok();
            return;
        }
        let tab = Tab::attach(
            &self.root,
            &session_id,
            &target.target_id,
            None,
            self.identity.lock().as_ref(),
            self.told.clone(),
        );
        self.tabs.send_modify(|tabs| drop(tabs.insert(target.target_id, tab.clone())));
        if let Some(by) = target.opener_id.and_then(|opener| self.tab(&opener)) {
            // Chrome says no address before the site answers.
            let leads_to = by.opens.lock().take();
            tab.page.send_if_modified(|page| page.url.is_empty() && leads_to.map(|url| page.url = url).is_some());
            self.told.send(Told::Opened { by, tab, joins: self.joins() }).ok();
        }
    }
}
