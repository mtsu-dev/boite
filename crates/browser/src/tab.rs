//! A tab: what its page is doing, as its events say, and what waits for it.

use crate::{
    Told,
    console::{Shows, holds_documents},
    dialogs::Answers,
    hears::{prepare, say},
    kit::{Frame, given},
    masks::is_address,
    net::Calls,
    passkeys::{Asks, hold},
    program::Identity,
    snapshot::Seen,
    wire::Session,
};
use anyhow::{Context, Result, anyhow};
use api::{
    Time,
    browser::{ColorScheme, Complaint, Dialog, Health, Sizing},
};
use parking_lot::Mutex;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};
use tokio::{
    sync::{
        mpsc::{UnboundedSender, unbounded_channel},
        watch,
    },
    time::timeout_at,
};

/// What a page complained of last, for whoever asks.
const COMPLAINTS: usize = 200;
const PAST: usize = 100;

pub struct Tab {
    /// Its number in the browser.
    pub id: String,
    /// Whether the desktop app shows it, in a view of its own.
    pub is_hosted: bool,
    pub(crate) session: Session,
    pub(crate) root: Session,
    pub(crate) page: watch::Sender<Page>,
    /// The page, then each frame of another site that was read.
    pub(crate) frames: Mutex<Vec<Frame>>,
    /// How many there ever were. A number is never given twice, so that a ref of one that left is taken for no other.
    framed: AtomicU32,
    /// The frames that have a process of their own.
    pub(crate) apart: Mutex<HashMap<String, Session>>,
    pub(crate) identity: Mutex<Option<Identity>>,
    /// Where the window that its page opens now leads.
    pub(crate) opens: Mutex<Option<String>>,
    /// How the questions of the page are answered.
    pub(crate) answers: Mutex<Answers>,
    pub(crate) seen: Mutex<Seen>,
    /// The size somebody last fitted the page to, for when the agent gives it back. Held while its size changes.
    pub(crate) fitted: Mutex<Option<(u32, u32)>>,
    /// The one that took its place, with the size it had. Set while `fitted` is held.
    next: OnceLock<Arc<Self>>,
    pub(crate) watchers: AtomicU32,
    /// When a person last acted in the page.
    pub(crate) driven: watch::Sender<Option<tokio::time::Instant>>,
    /// When a person last scrolled the page.
    pub(crate) scrolled: Mutex<Option<tokio::time::Instant>>,
    /// Where an action left the pointer.
    pub(crate) pointer: Mutex<Option<(f64, f64)>>,
    /// When somebody last needed the page, and whether it sleeps since. Nobody woke a new one.
    pub(crate) uses: watch::Sender<tokio::time::Instant>,
    pub(crate) asleep: tokio::sync::Mutex<bool>,
    /// The frames in the page: a download names the one it began in.
    pub(crate) inner: Mutex<HashSet<String>>,
    /// The page it shows, for whether its console is listened to.
    pub(crate) console: UnboundedSender<Shows>,
    /// What gives the channel of the script that holds its passkeys, and whose turn it is to set who answers them.
    pub(crate) key: String,
    pub(crate) passkeys: tokio::sync::Mutex<()>,
    pub(crate) told: UnboundedSender<Told>,
}

/// What a page is doing.
#[derive(Default)]
pub struct Page {
    pub url: String,
    pub title: String,
    /// Counts the documents it had.
    pub document: u64,
    /// The one that said its title by itself.
    pub(crate) titled: Option<u64>,
    /// What Chrome calls the next one, should it be on its way to one.
    pub(crate) next: Option<String>,
    /// And the times it went elsewhere in the same one.
    pub moves: u64,
    /// And the times that whoever watches was to be shown it again.
    pub shown: u64,
    /// On its way to another document.
    pub starting: bool,
    pub ready: bool,
    pub loaded: bool,
    pub calls: Calls,
    pub http_error: Option<u16>,
    pub failed_scripts: u32,
    pub complaints: VecDeque<Complaint>,
    /// How many complaints were let go for later ones.
    pub dropped: u32,
    /// What was done in it last.
    pub past: VecDeque<Past>,
    /// Whether somebody asked what it asks its servers for.
    pub listed: bool,
    /// The last questions that an action raised, and how many there ever were.
    pub dialogs: VecDeque<Dialog>,
    pub dialogs_raised: usize,
    pub sizing: Sizing,
    /// The size it was told to have, else that of its window.
    pub size: Option<(u32, u32)>,
    pub colors: ColorScheme,
    /// The passkey it waits for.
    pub asks: Option<Asks>,
    /// Its process died. It loads again once somebody needs it.
    pub crashed: bool,
    /// Counts the times it did.
    pub(crate) ends: u64,
    /// Why nothing can be done in it any more.
    pub lost: Option<String>,
}

/// Something that was done in a tab: not what was typed or run, which can be a password.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Past {
    pub at: Time,
    pub action: String,
    pub ok: bool,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Page {
    /// Where it is: the document, and how often that went elsewhere by itself.
    pub const fn place(&self) -> (u64, u64) {
        (self.document, self.moves)
    }

    /// Says whether that is news.
    fn is_at(&mut self, url: &str, title: String, is_hosted: bool) -> bool {
        // Nobody else says that a view of the app is at another place of the same document.
        self.moves += u64::from(is_hosted && self.url != url);
        let moved = self.url != url || self.title != title;
        (self.url, self.title) = (url.into(), title);
        moved
    }

    pub fn health(&self) -> Health {
        Health {
            loading: self.starting || !self.loaded,
            http_error: self.http_error,
            failed_scripts: self.failed_scripts,
        }
    }

    pub(crate) fn complain(&mut self, complaint: Complaint) {
        if self.complaints.len() == COMPLAINTS {
            self.complaints.pop_front();
            self.dropped += 1;
        }
        self.complaints.push_back(complaint);
    }
}

impl Tab {
    /// The tab of a session. `frame` is that of its page in a view of the desktop app: in a browser of ours it has the
    /// number of the tab.
    pub(crate) fn attach(
        root: &Session,
        session: &str,
        target: &str,
        frame: Option<String>,
        identity: Option<&Identity>,
        told: UnboundedSender<Told>,
    ) -> Arc<Self> {
        let (session, events) = root.sibling(session);
        let is_hosted = frame.is_some();
        let id = frame.unwrap_or_else(|| target.into());
        let page = watch::Sender::default();
        let main = Frame { session: session.clone(), id, number: 0, shown_in: None, page: page.subscribe() };
        let (console, shown) = unbounded_channel();
        let tab = Arc::new(Self {
            id: target.into(),
            is_hosted,
            session,
            root: root.clone(),
            page,
            frames: Mutex::new(vec![main]),
            framed: AtomicU32::default(),
            apart: Mutex::default(),
            identity: Mutex::default(),
            opens: Mutex::default(),
            answers: Mutex::default(),
            seen: Mutex::default(),
            fitted: Mutex::default(),
            next: OnceLock::new(),
            watchers: AtomicU32::default(),
            driven: watch::Sender::default(),
            scrolled: Mutex::default(),
            pointer: Mutex::default(),
            uses: watch::Sender::new(tokio::time::Instant::now()),
            asleep: (!is_hosted).into(),
            inner: Mutex::default(),
            console,
            key: String::from_utf8_lossy(&api::random::<40>("")).into(),
            passkeys: tokio::sync::Mutex::default(),
            told,
        });
        if let Some(identity) = identity {
            tab.present(identity);
        }
        let tell = |method: &str, params: Value| drop(tab.session.send(method, params));
        tell("Page.enable", json!({}));
        if is_hosted {
            tell("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }));
        } else {
            holds_documents(&tab.session);
            hold(&tab.session, &tab.key);
            // The app says each title of its views.
            host::task::spawn(tab.clone().titles());
        }
        prepare(&tab.session, false);
        host::task::spawn(tab.clone().follow(events));
        host::task::spawn(tab.clone().follow_console(shown));
        tab
    }

    /// Has it say what the same browser says with a window.
    pub(crate) fn present(&self, identity: &Identity) {
        say(&self.session, identity);
        *self.identity.lock() = Some(identity.clone());
    }

    pub fn page(&self) -> watch::Ref<'_, Page> {
        self.page.borrow()
    }

    /// Whether `met` came true of the page before `end`. An error says that the page is gone.
    pub async fn until(&self, end: Instant, met: impl Fn(&Page) -> bool) -> Result<bool> {
        let mut page = self.page.subscribe();
        let seen = timeout_at(end.into(), page.wait_for(|page| page.lost.is_some() || met(page))).await;
        match seen {
            Ok(page) => page?.lost.as_ref().map_or(Ok(true), |lost| Err(anyhow!("{lost}"))),
            Err(_) => Ok(false),
        }
    }

    /// Changes when anything does that is known of the page.
    pub fn changes(&self) -> watch::Receiver<Page> {
        self.page.subscribe()
    }

    /// Whether it had no page yet.
    pub fn is_nowhere(&self) -> bool {
        self.stands().1
    }

    /// The document that is there, and whether it is one of nowhere. Read at once: whoever holds the page and asks for
    /// it again waits for ever when somebody is to change it in between.
    pub(crate) fn stands(&self) -> (u64, bool) {
        let page = self.page();
        (page.document, matches!(page.url.as_str(), "" | "about:blank"))
    }

    /// Runs a script as one of the page's own.
    pub async fn evaluate<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        let answer = self.given(expression).await?.unwrap_or_default();
        api::from_value(&answer).context("the script gave something else")
    }

    /// What a script gives, none for `undefined`.
    pub async fn given(&self, expression: &str) -> Result<Option<Value>> {
        let asked = json!({
            "expression": expression, "awaitPromise": true, "returnByValue": true, "userGesture": true,
        });
        Ok(given(&self.session, asked).await?.read()?.given())
    }

    /// Has the page measure as much as this, or as its window, by the will of somebody. A panel that only `follows` its
    /// own size does not undo what somebody chose.
    pub(crate) async fn resize(&self, size: Option<(u32, u32)>, sizing: Sizing, follows: bool) -> Result<()> {
        let ordered = {
            // Two can come together: what is known of the page and what Chrome hears stay the same.
            let mut fitted = self.fitted.lock();
            match self.next.get() {
                Some(next) => Err(next.clone()),
                None => {
                    // Even when it is not to be now.
                    if sizing == Sizing::Fit {
                        *fitted = size;
                    }
                    if !takes(&self.page, (size, sizing), follows) {
                        return Ok(());
                    }
                    Ok(self.measures())
                }
            }
        };
        match ordered {
            Ok(ordered) => ordered.await,
            Err(next) => Box::pin(next.resize(size, sizing, follows)).await,
        }
    }

    /// The agent has no use for a size any more: the panels that show the page choose again.
    pub(crate) async fn give_back(&self) -> Result<()> {
        let ordered = {
            let fitted = self.fitted.lock();
            match self.next.get() {
                Some(next) => Err(next.clone()),
                None => {
                    takes(&self.page, (*fitted, Sizing::Free), false);
                    Ok(self.measures())
                }
            }
        };
        match ordered {
            Ok(ordered) => ordered.await,
            Err(next) => Box::pin(next.give_back()).await,
        }
    }

    /// Takes the place of another one for good. Somebody can have chosen a size while this one came, and what still
    /// reaches the other one is for this one.
    pub fn replaces(self: &Arc<Self>, before: &Self) {
        drop(self.measure_as(before, Some(self)));
    }

    /// Has the page measure as much as another one does, which has a `next` one from there. It is ordered at once: what is
    /// given waits for Chrome.
    pub(crate) fn measure_as(
        &self,
        before: &Self,
        next: Option<&Arc<Self>>,
    ) -> impl Future<Output = Result<()>> + use<> {
        let mut fitted = self.fitted.lock();
        let wanted = {
            let asked = before.fitted.lock();
            if let Some(next) = next {
                before.next.set(next.clone()).ok();
            }
            *fitted = *asked;
            before.sized()
        };
        let ordered = (self.sized() != wanted).then(|| {
            takes(&self.page, wanted, false);
            self.measures()
        });
        async move {
            match ordered {
                Some(ordered) => ordered.await,
                None => Ok(()),
            }
        }
    }

    fn sized(&self) -> (Option<(u32, u32)>, Sizing) {
        let page = self.page();
        (page.size, page.sizing)
    }

    /// Has the page measure once more what somebody chose, as Chrome lost it.
    pub(crate) fn hold_size(&self) {
        let _fitted = self.fitted.lock();
        drop(self.measures());
    }

    /// Orders the size that the page is to have, or that of its window. While `fitted` is held, so that the last order
    /// is the last size.
    fn measures(&self) -> impl Future<Output = Result<()>> + use<> {
        let (method, size) = match self.page().size {
            Some((width, height)) => {
                let size = json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": false });
                ("Emulation.setDeviceMetricsOverride", size)
            }
            None => ("Emulation.clearDeviceMetricsOverride", json!({})),
        };
        self.session.order_now(method, size)
    }

    /// The document of another site that an element of `frame` shows.
    pub(crate) async fn shown_by(&self, frame: &Frame, target: &str) -> Result<Frame> {
        let element = frame.element(target).await?;
        let node: Value = frame.session.ask("DOM.describeNode", json!({ "objectId": element })).await?;
        let id = node["node"]["frameId"].as_str().context("it shows no document")?;
        let session = self.apart.lock().get(id).unwrap_or(&frame.session).clone();
        let mut frames = self.frames.lock();
        if let Some(known) = frames.iter().find(|known| known.id == id && known.session.is(&session)) {
            return Ok(known.clone());
        }
        let number = self.framed.fetch_add(1, Ordering::Relaxed) + 1;
        let (shown_in, page) = (Some((frame.number, target.into())), self.page.subscribe());
        let shown = Frame { session, id: id.into(), number, shown_in, page };
        // The same frame, whose site is another now and so its process.
        frames.retain(|known| known.id != id);
        frames.push(shown.clone());
        Ok(shown)
    }

    /// A frame left the page, or all of them did.
    pub(crate) fn drop_frame(&self, id: Option<&str>) {
        self.frames.lock().retain(|frame| frame.number == 0 || id.is_some_and(|id| frame.id != id));
        self.apart.lock().retain(|frame, _| id.is_some_and(|id| frame != id));
        self.inner.lock().retain(|frame| id.is_some_and(|id| frame != id));
    }

    pub fn remember(&self, past: Past) {
        self.page.send_modify(|page| {
            if page.past.len() == PAST {
                page.past.pop_front();
            }
            page.past.push_back(past);
        });
    }

    pub async fn close(&self) {
        let _ = self.root.order("Target.closeTarget", json!({ "targetId": self.id })).await;
    }

    pub(crate) fn lost(&self, why: &str) {
        self.session.forget();
        self.page.send_if_modified(|page| {
            let first = page.lost.is_none();
            page.lost.get_or_insert_with(|| why.into());
            first
        });
    }

    pub(crate) fn is_at(self: &Arc<Self>, url: &str, title: &str) {
        self.change(|page| page.is_at(url, title.into(), self.is_hosted));
    }

    /// The same, as Chrome says it. It names a document by its address until it hears its title, and can say so, or the
    /// title from before, once the page said its own.
    pub(crate) fn is_named(self: &Arc<Self>, url: &str, title: &str) {
        self.change(|page| {
            let (is_there, is_own) = (page.url == url, page.titled == Some(page.document));
            // Of a view of the app, nobody else says each title either.
            if is_own && (!self.is_hosted || is_there && is_address(title, url)) {
                page.next = (!is_there).then(|| title.into());
                return page.is_at(url, page.title.clone(), self.is_hosted);
            }
            page.is_at(url, title.into(), self.is_hosted)
        });
    }
}

/// Notes the size that a page is to have. Says whether it takes it: at one time, as a panel can ask for its own at the
/// moment a person chooses one.
fn takes(page: &watch::Sender<Page>, (size, sizing): (Option<(u32, u32)>, Sizing), follows: bool) -> bool {
    page.send_if_modified(|page| {
        let is_taken = !(follows && page.sizing == Sizing::Pinned);
        if is_taken {
            (page.sizing, page.size) = (sizing, size);
        }
        is_taken
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;
    use futures_util::FutureExt;
    use std::{iter::from_fn, sync::Barrier, thread};
    use tokio::{
        runtime::Handle,
        sync::mpsc::{UnboundedReceiver, unbounded_channel},
    };

    const PHONE: Option<(u32, u32)> = Some((375, 667));
    const PANEL: Option<(u32, u32)> = Some((640, 700));

    /// A tab of a browser that answers nothing, and what it is ordered.
    fn tab() -> (Arc<Tab>, UnboundedReceiver<String>) {
        let (orders, ordered) = unbounded_channel();
        let (root, _events) = Wire::new(orders).session("");
        (Tab::attach(&root, "view", "tab", None, None, unbounded_channel().0), ordered)
    }

    /// The width that Chrome was asked for last, 0 for that of its window.
    fn ordered(orders: &mut UnboundedReceiver<String>) -> Option<u64> {
        let all = from_fn(|| orders.try_recv().ok()).map(|order| serde_json::from_str::<Value>(&order).unwrap());
        let sizes = all.filter(|order| order["method"].as_str().unwrap().ends_with("DeviceMetricsOverride"));
        sizes.last().map(|order| order["params"]["width"].as_u64().unwrap_or(0))
    }

    #[tokio::test]
    async fn a_size_that_a_person_chose_is_not_undone_by_a_panel() {
        const TIMES: usize = 20_000;
        let ((tab, mut orders), turn, here) = (tab(), Barrier::new(4), Handle::current());
        let undone = thread::scope(|all| {
            // Panels that ask for their own size at the moment it is chosen.
            for _ in 0..3 {
                all.spawn(|| {
                    let _here = here.enter();
                    for _ in 0..TIMES {
                        turn.wait();
                        tab.resize(PANEL, Sizing::Fit, true).now_or_never();
                        turn.wait();
                    }
                });
            }
            let undone = (0..TIMES).filter(|_| {
                tab.page.send_modify(|page| page.sizing = Sizing::Fit);
                turn.wait();
                tab.resize(PHONE, Sizing::Pinned, false).now_or_never();
                turn.wait();
                (tab.sized(), ordered(&mut orders)) != ((PHONE, Sizing::Pinned), Some(375))
            });
            undone.count()
        });
        assert_eq!(undone, 0, "of {TIMES}");
    }

    #[tokio::test]
    async fn a_page_that_is_given_back_measures_as_the_panel_does_by_then() {
        let (tab, mut orders) = tab();
        tab.resize(Some((984, 700)), Sizing::Fit, true).now_or_never();
        tab.resize(PHONE, Sizing::Pinned, false).now_or_never();
        // The panel was made narrower while the agent had its own size.
        tab.resize(PANEL, Sizing::Fit, true).now_or_never();
        assert_eq!(ordered(&mut orders), Some(375));
        tab.give_back().now_or_never();
        assert_eq!((ordered(&mut orders), tab.page().sizing), (Some(640), Sizing::Free));
    }

    #[tokio::test]
    async fn a_tab_of_another_profile_measures_as_the_one_before() {
        let ((before, mut late), (tab, mut orders)) = (tab(), tab());
        before.resize(PANEL, Sizing::Fit, true).now_or_never();
        before.resize(PHONE, Sizing::Pinned, false).now_or_never();
        tab.measure_as(&before, None).now_or_never();
        assert_eq!((ordered(&mut orders), tab.page().sizing), (Some(375), Sizing::Pinned));
        // Nobody chose another while its page came.
        tab.measure_as(&before, None).now_or_never();
        assert_eq!(ordered(&mut orders), None);
        before.give_back().now_or_never();
        tab.replaces(&before);
        assert_eq!((ordered(&mut orders), tab.page().sizing), (Some(640), Sizing::Free));
        assert_eq!(*tab.fitted.lock(), PANEL);
        // What was on its way to the one before is for this one.
        ordered(&mut late);
        before.resize(PHONE, Sizing::Pinned, false).now_or_never();
        assert_eq!((ordered(&mut late), ordered(&mut orders), tab.page().sizing), (None, Some(375), Sizing::Pinned));
        before.give_back().now_or_never();
        assert_eq!((ordered(&mut late), ordered(&mut orders), tab.page().sizing), (None, Some(640), Sizing::Free));
    }
}
