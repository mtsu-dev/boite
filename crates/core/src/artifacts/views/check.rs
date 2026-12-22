//! A page tried before anybody sees it: a browser of this machine opens it once, without a window, in two frames as
//! wide as an answer is on a desktop and on a phone. That one run says what went wrong and how tall the page stands,
//! and draws it.

use super::page::POLICY;
use crate::{App, error::Result};
use api::artifacts::{Capture, Scheme};
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{DynamicImage, ImageFormat};
use serde::Deserialize;
use serde_json::Value;
use std::{env, fs, io::Cursor, path::PathBuf, time::Duration};
use tokio::{process::Command, sync::Mutex, task::spawn_blocking};

/// How wide the page is in an answer, on a desktop and on a phone.
const WIDTHS: [u32; 2] = [816, 330];
/// What a frame has around the page on each side, so that no border is cut.
const BLEED: u32 = 4;
/// How tall a frame may be.
const HEIGHTS: (u32, u32) = (24, 2400);
/// A slow browser never holds an answer back.
const LIMIT: Duration = Duration::from_secs(20);

/// What came of a page.
pub struct Tried {
    pub errors: Vec<String>,
    pub heights: [u32; 2],
    pub captures: Vec<Capture>,
}

/// What the page of the check writes about its two frames.
#[derive(Deserialize)]
struct Found {
    errors: Vec<String>,
    /// Nothing for a page that never said it was there.
    frames: [Option<Frame>; 2],
}

#[derive(Deserialize)]
struct Frame {
    height: u32,
    /// What ends past the right edge, and how far.
    wide: Option<String>,
    value: Option<Value>,
}

/// Tries a whole page, with a script that runs in it at each width. Nothing when no browser says what it saw.
pub async fn attempt(app: &'static App, page: String, script: Option<String>, scheme: Scheme) -> Result<Option<Tried>> {
    static ONE: Mutex<()> = Mutex::const_new(());
    let _one = ONE.lock().await;
    let Some(browser) = browser() else { return Ok(None) };
    let folder = app.dir.join("check");
    let (tried, drawn) = (folder.join("check.html"), folder.join("page.png"));
    let mut command = Command::new(browser);
    command
        .args(["--headless=new", "--disable-gpu", "--mute-audio", "--hide-scrollbars", "--no-first-run"])
        // The frames share the clock of the page around them, which runs ahead of ours: 8 s of theirs are over at once.
        .args(["--disable-features=IsolateSandboxedIframes", "--virtual-time-budget=8000"])
        .args(["--no-default-browser-check", "--disable-extensions", "--disable-background-networking"])
        // No name and no address is found: a browser knocks at one before it looks at the policy of the page.
        .arg("--host-resolver-rules=MAP * ~NOTFOUND")
        .arg(format!("--window-size={},{}", WIDTHS[0] + WIDTHS[1] + 4 * BLEED, HEIGHTS.1))
        .arg(format!("--user-data-dir={}", folder.join("profile").display()))
        .arg(format!("--screenshot={}", drawn.display()))
        .arg("--dump-dom")
        .arg(&tried);
    let made = folder.clone();
    spawn_blocking(move || {
        let _ = fs::remove_dir_all(&made);
        fs::create_dir_all(&made)?;
        fs::write(tried, framed(&page, script.as_deref(), scheme))
    })
    .await??;
    let ran = host::run(command, &[], LIMIT).await;
    let tried = spawn_blocking(move || {
        let picture = image::open(drawn).ok();
        let _ = fs::remove_dir_all(folder);
        Some(told(read(&String::from_utf8_lossy(&ran.ok()?.stdout))?, picture.as_ref()))
    });
    Ok(tried.await?)
}

/// What the browser saw and drew, the two frames side by side.
fn told(Found { mut errors, frames }: Found, picture: Option<&DynamicImage>) -> Tried {
    let heights =
        frames.each_ref().map(|frame| frame.as_ref().map_or(0, |frame| frame.height).clamp(HEIGHTS.0, HEIGHTS.1));
    let (mut captures, mut left) = (vec![], 0);
    for ((frame, width), height) in frames.into_iter().zip(WIDTHS).zip(heights) {
        let Some(Frame { wide, value, .. }) = frame else {
            errors.push(format!(
                "at {width}px wide the page was not there in the end: it went to another address, which a view cannot \
                 do, or a script of it never ended."
            ));
            continue;
        };
        errors.extend(wide.map(|wide| {
            format!(
                "at {width}px wide the page is cut on the right and the reader cannot scroll sideways: {wide}. Use \
                 fluid widths (.grid, minmax(0, 1fr), max-width: 100%) and SVG with a viewBox and width:100%."
            )
        }));
        let whole = width + 2 * BLEED;
        let mut png = Cursor::new(vec![]);
        let drawn =
            picture.map(|picture| picture.crop_imm(left, 0, whole, height).write_to(&mut png, ImageFormat::Png));
        if drawn.is_some_and(|drawn| drawn.is_ok()) {
            captures.push(Capture { width, height, png: BASE64_STANDARD.encode(png.into_inner()), value });
        }
        left += whole;
    }
    Tried { errors, heights, captures }
}

/// The page of the check, with the page in both frames. Its policy is theirs too, and keeps them where they are.
fn framed(page: &str, script: Option<&str>, scheme: Scheme) -> String {
    // On the line of the theme, so that an error keeps its line.
    let watch = include_str!("check.js").lines().map(str::trim).collect::<Vec<_>>().join(" ");
    let theme = "<style id=\"boite-view-theme\">";
    let mut page = page.replacen(theme, &format!("<script>{watch}</script>{theme}"), 1);
    if let Some(script) = script {
        let script = script.replace("</script", "<\\/script");
        page += &format!("<script>window.boiteCheck = async () => {{\n{script}\n}};</script>");
    }
    let page = page.replace('&', "&amp;").replace('"', "&quot;");
    let frame = |width: u32, left: u32| {
        format!("<iframe sandbox=\"allow-scripts\" style=\"left:{left}px;width:{width}px\" srcdoc=\"{page}\"></iframe>")
    };
    let [wide, narrow] = WIDTHS.map(|width| width + 2 * BLEED);
    let (scheme, ground) = match scheme {
        Scheme::Dark => ("dark", "#101013"),
        Scheme::Light => ("light", "#f3f3f6"),
    };
    let whole = include_str!("check.html").replace("{policy}", POLICY);
    let whole = whole.replace("{scheme}", scheme).replace("{ground}", ground);
    whole.replace("{frames}", &(frame(wide, 0) + &frame(narrow, wide)))
}

/// What the page of the check wrote, in the markup the browser gives back.
fn read(markup: &str) -> Option<Found> {
    let (_, found) = markup.rsplit_once("data-found=\"")?;
    serde_json::from_slice(&BASE64_STANDARD.decode(found.split('"').next()?).ok()?).ok()
}

/// A browser of the Chromium family: the one of `BOITE_BROWSER`, else the first there is.
fn browser() -> Option<PathBuf> {
    if let Some(named) = env::var_os("BOITE_BROWSER").filter(|named| !named.is_empty()) {
        return Some(PathBuf::from(named)).filter(|path| path.is_file());
    }
    let apps = ["Google Chrome", "Chromium", "Microsoft Edge", "Brave Browser"]
        .map(|name| PathBuf::from(format!("/Applications/{name}.app/Contents/MacOS/{name}")));
    let packaged = ["chrome", "chrome-beta", "chrome-unstable"].map(|name| format!("/opt/google/{name}/chrome").into());
    let roots = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].into_iter().filter_map(env::var_os);
    let programs = roots.flat_map(|root| {
        [
            "Google/Chrome/Application/chrome.exe",
            "Microsoft/Edge/Application/msedge.exe",
            "Chromium/Application/chrome.exe",
            "BraveSoftware/Brave-Browser/Application/brave.exe",
        ]
        .map(|program| PathBuf::from(&root).join(program))
    });
    let names = [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "microsoft-edge-stable",
        "brave-browser",
        "chrome-headless-shell",
    ];
    let known = apps.into_iter().chain(packaged).chain(programs);
    known.into_iter().find(|path| path.is_file()).or_else(|| names.into_iter().find_map(host::locate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_gives_back_what_the_page_wrote() {
        let found = r#"{"errors":["é"],"frames":[{"height":40,"wide":null},{"height":9000,"wide":"<b>","value":[1]}]}"#;
        let markup = format!("<body data-found=\"{}\"><iframe></iframe>", BASE64_STANDARD.encode(found));
        let Found { errors, frames: [Some(desktop), Some(phone)] } = read(&markup).unwrap() else {
            panic!("two frames")
        };
        assert_eq!((errors, desktop.height, phone.value), (vec!["é".to_string()], 40, Some(serde_json::json!([1]))));
        assert!(read("<body>").is_none());
    }
}
