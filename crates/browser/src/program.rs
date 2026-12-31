//! The program that a browser is: where it is on this machine, how it is started, and what it says it is.

use crate::chrome::NOWHERE;
use anyhow::{Context, Result};
use host::{browsers, graphics, locate, task::Task};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::Value;
use std::{
    env,
    path::{MAIN_SEPARATOR, Path, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    time::timeout,
};

/// Names the browser to use. No other is looked for then.
pub const VARIABLE: &str = "BOITE_BROWSER";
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

/// What it says it is. Sites turn away one that says it has no window.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub user_agent: String,
    pub metadata: Value,
}

/// What a browser is called, its version, and whether it names who made it.
pub type Named = (String, String, bool);

impl Identity {
    pub fn brand(&self) -> Option<Named> {
        #[derive(Clone, Deserialize)]
        struct Brand {
            brand: String,
            version: String,
        }
        let list = self.metadata["fullVersionList"].clone();
        let mut brands: Vec<Brand> = api::from_value(&list).ok()?;
        // Among them is one that means nothing, so that no site relies on their order: `Not.A/Brand`.
        brands.retain(|brand| !(brand.brand.starts_with("Not") && brand.brand.ends_with("Brand")));
        brands.sort_by_key(|brand| brand.brand == "Chromium");
        brands.into_iter().next().map(|Brand { brand, version }| (brand.clone(), version, brand != "Chromium"))
    }

    /// What to say of a browser that names nobody, when a site refused it.
    pub fn advice(&self) -> Option<String> {
        let (name, version, _) = self.brand().filter(|(_, _, named)| !named)?;
        Some(advice(&name, &version))
    }
}

/// For whoever owns a machine whose browser does not say who made it.
pub fn advice(name: &str, version: &str) -> String {
    format!(
        "this machine's browser is {name} {version}, which names no vendor, as Chrome for Testing does, and some sites \
         refuse it: once Google Chrome stable is installed there, Boite uses it unless {VARIABLE} names another"
    )
}

/// Read in a page of a file: `about:blank` is not told these.
pub const IDENTITY: &str = r#"(async () => {
  const wanted = ['architecture', 'bitness', 'formFactors', 'fullVersionList', 'model', 'platformVersion', 'wow64'];
  const said = navigator.userAgentData ? await navigator.userAgentData.getHighEntropyValues(wanted) : null;
  const metadata = JSON.parse(JSON.stringify(said).replaceAll('HeadlessChrome', 'Google Chrome'));
  return { userAgent: navigator.userAgent, metadata };
})()"#;

fn card() -> Option<&'static [&'static str]> {
    let off = env::var(GRAPHICS).is_ok_and(|set| set.eq_ignore_ascii_case("off"));
    graphics().filter(|_| !off)
}

/// A screencast is as sharp as the screen is, whatever a page is told. On the processor that is paid four times.
fn scale_on(card: Option<&[&str]>) -> u32 {
    if card.is_some() { 2 } else { 1 }
}

/// How many pixels a picture has for one of the page, at most.
pub static SCALE: LazyLock<u32> = LazyLock::new(|| scale_on(card()));

pub fn flags(folder: &Path) -> Vec<String> {
    let card = card();
    let scale = scale_on(card);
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
pub fn address(path: &Path) -> String {
    let path = path.to_string_lossy().replace(MAIN_SEPARATOR, "/");
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/:-_.~".contains(&byte);
    let escaped = path.bytes().map(|byte| if plain(byte) { char::from(byte).into() } else { format!("%{byte:02X}") });
    format!("file:///{}", escaped.collect::<String>().trim_start_matches('/'))
}

/// The end of what a browser writes of itself, which says why one does not start.
pub struct LastWords {
    said: Arc<Mutex<String>>,
    reads: Task<()>,
}

impl LastWords {
    /// Reads for as long as it writes: nobody else does.
    pub fn of(errors: impl AsyncRead + Send + Unpin + 'static) -> Self {
        let said = Arc::<Mutex<String>>::default();
        let (kept, mut lines) = (said.clone(), BufReader::new(errors).lines());
        let reads = host::task::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                let mut kept = kept.lock();
                line.split_whitespace().for_each(|word| kept.extend([word, " "]));
                let too_much = kept.char_indices().rev().nth(399).map_or(0, |(at, _)| at);
                kept.drain(..too_much);
            }
        });
        Self { said, reads }
    }

    /// Of one that is over. What it started may hold its errors open.
    pub async fn said(self) -> String {
        let _ = timeout(Duration::from_millis(200), self.reads).await;
        self.said.lock().trim().into()
    }
}
