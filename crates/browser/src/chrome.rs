//! Finds a browser on this machine, starts it with no window, and keeps the tabs it opens.

use crate::{
    tab::Tab,
    wire::{Event, Session, Wire},
};
use anyhow::{Context, Result};
use host::{Driven, browsers, drive, graphics, locate};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    path::{MAIN_SEPARATOR, Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    process::Command,
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender},
        oneshot, watch,
    },
    time::timeout,
};

/// Names the browser to use. No other is looked for then.
pub const VARIABLE: &str = "BOITE_BROWSER";
/// Where a tab is before its first page.
const NOWHERE: &str = "about:blank";
/// `off` where the graphics card misbehaves.
const GRAPHICS: &str = "BOITE_BROWSER_GPU";
const NAMES: [&str; 8] = [
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
    "microsoft-edge",
    "microsoft-edge-stable",
    "brave-browser",
    "chrome-headless-shell",
];
/// A disk that spins, and a first start that fills a profile.
const STARTS_WITHIN: Duration = Duration::from_secs(30);
const ENDS_WITHIN: Duration = Duration::from_secs(5);

/// The program `VARIABLE` names, else the first browser of the Chromium family there is.
pub fn find() -> Result<PathBuf> {
    if let Some(named) = env::var_os(VARIABLE).filter(|named| !named.is_empty()) {
        let found = locate(&named.to_string_lossy());
        return found.with_context(|| format!("{VARIABLE} names {}, which does not exist", named.display()));
    }
    let known = browsers().into_iter().find(|program| program.is_file());
    known.or_else(|| NAMES.iter().find_map(|name| locate(name))).with_context(|| {
        format!(
            "no Chromium-based browser (Chrome, Chromium, Edge or Brave) was found on this machine; install one or set \
             {VARIABLE} to its executable"
        )
    })
}

/// What happens to a browser that nobody asked for.
pub enum Told {
    /// A page opened a window.
    Opened {
        by: Arc<Tab>,
        tab: Arc<Tab>,
    },
    /// The title, the address or the health of a tab.
    Changed(Arc<Tab>),
    Closed(Arc<Tab>),
    /// Its process is dead: it was too large, or it failed.
    Crashed(Arc<Tab>),
    /// A page, or none that is known, downloads a file.
    Begun(Option<Arc<Tab>>, Begun),
    Moved(Progress),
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

/// What it says it is. Sites turn away one that says it has no window.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub user_agent: String,
    pub metadata: Value,
}

pub struct Chrome {
    root: Session,
    driven: tokio::sync::Mutex<Driven>,
    tabs: watch::Sender<HashMap<String, Arc<Tab>>>,
    /// The page it opened by itself, for the first tab.
    spare: Mutex<Option<Arc<Tab>>>,
    told: UnboundedSender<Told>,
    identity: Mutex<Option<Identity>>,
    /// Who waits for a page that is no tab, by what its cookies are apart in.
    rooms: Mutex<HashMap<String, oneshot::Sender<Session>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    target_id: String,
    title: String,
    url: String,
    opener_id: Option<String>,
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
struct Named {
    target_id: String,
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
        let last = last_line(driven.child.stderr.take());
        let (to, from) = driven.pipe.take().context("it has no pipe")?;
        let (root, events) = Wire::new(to, from).session("");
        let chrome = Arc::new(Self {
            root,
            driven: driven.into(),
            tabs: watch::Sender::default(),
            spare: Mutex::default(),
            told,
            identity: Mutex::default(),
            rooms: Mutex::default(),
        });
        tokio::spawn(chrome.clone().follow(events));
        if let Err(error) =
            timeout(STARTS_WITHIN, chrome.meet(folder, downloads, rename)).await.unwrap_or_else(|late| Err(late.into()))
        {
            chrome.end().await;
            let last = last.lock().clone();
            return Err(error.context(format!("{} did not start: {last}", program.display())));
        }
        Ok(chrome)
    }

    /// Asks to be told of each page, and reads what the browser is in the first.
    async fn meet(&self, folder: &Path, downloads: &Path, rename: impl FnOnce(String) -> String) -> Result<()> {
        self.root.order("Target.setDiscoverTargets", json!({ "discover": true })).await?;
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
        *self.spare.lock() = Some(first);
        Ok(())
    }

    /// A new tab, on no page yet.
    pub async fn open(&self) -> Result<Arc<Tab>> {
        if let Some(spare) = self.spare.lock().take() {
            return Ok(spare);
        }
        let made: Named = self.root.ask("Target.createTarget", json!({ "url": NOWHERE })).await?;
        let mut tabs = self.tabs.subscribe();
        let opened = timeout(STARTS_WITHIN, tabs.wait_for(|tabs| tabs.contains_key(&made.target_id))).await;
        opened.context("the browser opened no tab")??.get(&made.target_id).cloned().context("the tab closed at once")
    }

    /// A page of our own that is no tab, in what shares no cookie with any other and goes with it.
    pub(crate) async fn room(&self) -> Result<(String, Session)> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Made {
            browser_context_id: String,
        }
        let apart = json!({ "disposeOnDetach": true });
        let Made { browser_context_id: context } = self.root.ask("Target.createBrowserContext", apart).await?;
        let (made, session) = oneshot::channel();
        self.rooms.lock().insert(context.clone(), made);
        self.root.order("Target.createTarget", json!({ "url": NOWHERE, "browserContextId": context })).await?;
        Ok((context, timeout(STARTS_WITHIN, session).await.context("the browser opened no page")??))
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

    /// What it is called and its version, and whether it names who made it: some sites refuse one that does not.
    pub fn brand(&self) -> Option<(String, String, bool)> {
        #[derive(Clone, Deserialize)]
        struct Brand {
            brand: String,
            version: String,
        }
        let list = self.identity.lock().as_ref()?.metadata["fullVersionList"].clone();
        let mut brands: Vec<Brand> = serde_json::from_value(list).ok()?;
        // Among them is one that means nothing, so that no site relies on their order: `Not.A/Brand`.
        brands.retain(|brand| !(brand.brand.starts_with("Not") && brand.brand.ends_with("Brand")));
        brands.sort_by_key(|brand| brand.brand == "Chromium");
        brands.into_iter().next().map(|Brand { brand, version }| (brand.clone(), version, brand != "Chromium"))
    }

    pub async fn give_cookies(&self, cookies: &[Value]) -> Result<()> {
        self.root.order("Storage.setCookies", json!({ "cookies": cookies })).await
    }

    /// Lets it write its profile down, then ends it.
    pub async fn end(&self) {
        self.told.send(Told::Ended).ok();
        let _ = timeout(ENDS_WITHIN, self.root.send("Browser.close", json!({}))).await;
        let mut driven = self.driven.lock().await;
        let _ = timeout(ENDS_WITHIN, driven.child.wait()).await;
        driven.end();
    }

    async fn follow(self: Arc<Self>, mut events: UnboundedReceiver<Event>) {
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

    fn hear(&self, event: &Event) -> Result<()> {
        match event.name.as_str() {
            "Target.attachedToTarget" => self.attached(event.read()?),
            "Target.detachedFromTarget" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Detached {
                    target_id: Option<String>,
                }
                let target = event.read::<Detached>()?.target_id;
                if let Some(tab) = target.and_then(|target| self.tab(&target)) {
                    tokio::spawn(tab.refuse_passkeys());
                }
            }
            "Target.targetInfoChanged" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Changed {
                    target_info: Target,
                }
                let Changed { target_info: now } = event.read()?;
                if let Some(tab) = self.tab(&now.target_id) {
                    tab.is_at(&now.url, &now.title);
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
                let by = self.tabs.borrow().values().find(|tab| tab.has(&begun.frame_id)).cloned();
                self.told.send(Told::Begun(by, begun)).ok();
            }
            "Browser.downloadProgress" => drop(self.told.send(Told::Moved(event.read()?))),
            _ => {}
        }
        Ok(())
    }

    fn tab(&self, target: &str) -> Option<Arc<Tab>> {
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
        let tab =
            Tab::attach(&self.root, &session_id, &target.target_id, self.identity.lock().as_ref(), self.told.clone());
        self.tabs.send_modify(|tabs| drop(tabs.insert(target.target_id, tab.clone())));
        if let Some(by) = target.opener_id.and_then(|opener| self.tab(&opener)) {
            self.told.send(Told::Opened { by, tab }).ok();
        }
    }
}

/// Read in a page of a file: `about:blank` is not told these.
const IDENTITY: &str = r#"(async () => {
  const wanted = ['architecture', 'bitness', 'formFactors', 'fullVersionList', 'model', 'platformVersion', 'wow64'];
  const said = navigator.userAgentData ? await navigator.userAgentData.getHighEntropyValues(wanted) : null;
  const metadata = JSON.parse(JSON.stringify(said).replaceAll('HeadlessChrome', 'Google Chrome'));
  return { userAgent: navigator.userAgent, metadata };
})()"#;

fn flags(folder: &Path) -> Vec<String> {
    let off = env::var(GRAPHICS).is_ok_and(|set| set.eq_ignore_ascii_case("off"));
    let card = graphics().filter(|_| !off);
    // A screencast is as sharp as the screen is, whatever a page is told. On the processor that is paid four times.
    let scale = if card.is_some() { 2 } else { 1 };
    let mut flags: Vec<String> = card.unwrap_or(&["--disable-gpu"]).iter().map(ToString::to_string).collect();
    flags.extend([
        format!("--force-device-scale-factor={scale}"),
        // Chrome 157 divides it by the scale twice.
        format!("--screen-info={{{}x{}}}", 1920 * scale * scale, 1080 * scale * scale),
        format!("--user-data-dir={}", folder.display()),
    ]);
    flags.extend(FLAGS.map(String::from));
    flags
}

const FLAGS: [&str; 24] = [
    // Where nothing draws for a page, it has no WebGL rather than one that takes every processor.
    "--disable-software-rasterizer",
    "--headless=new",
    "--remote-debugging-pipe",
    "--window-size=1280,800",
    "--hide-scrollbars",
    "--mute-audio",
    "--no-first-run",
    "--no-default-browser-check",
    // Every tab counts as shown: which of them sleeps is ours to say.
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    "--disable-backgrounding-occluded-windows",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    "--disk-cache-size=67108864",
    "--disable-features=Translate,MediaRouter,OptimizationHints,BackForwardCache",
    // Neither may ask this person for the password of their session.
    "--password-store=basic",
    "--use-mock-keychain",
    // A site refuses a browser that says it is driven, and that flag shows a bar unless the next one is there.
    "--disable-blink-features=AutomationControlled",
    "--test-type",
    // A window that a page opens becomes a tab.
    "--disable-popup-blocking",
    "--no-pings",
    "--disable-breakpad",
    NOWHERE,
];

/// A file as a page names it.
fn address(path: &Path) -> String {
    let path = path.to_string_lossy().replace(MAIN_SEPARATOR, "/");
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/:-_.~".contains(&byte);
    let escaped = path.bytes().map(|byte| if plain(byte) { char::from(byte).into() } else { format!("%{byte:02X}") });
    format!("file:///{}", escaped.collect::<String>().trim_start_matches('/'))
}

/// The last thing a browser wrote of itself, which says why one does not start.
fn last_line(errors: Option<impl AsyncRead + Send + Unpin + 'static>) -> Arc<Mutex<String>> {
    let last = Arc::new(Mutex::new(String::new()));
    if let Some(errors) = errors {
        let (kept, mut lines) = (last.clone(), BufReader::new(errors).lines());
        tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                *kept.lock() = line.chars().take(400).collect();
            }
        });
    }
    last
}
