//! Views: a page an agent wrote, drawn in the answer that speaks of it.
//!
//! It is [made whole](page) once, [tried](check) before anybody sees it, then kept as a file like any other. A client
//! frames it from an address where nothing else is served as a page: it runs there without an origin, without storage,
//! and with no way to the core.

mod check;
mod page;

use super::{artifact, say_now};
use crate::{
    App, attachments,
    error::{Error, Result, refuse},
    files, markup,
    router::Ctx,
    server::{Body, whole},
    tickets,
};
use api::{
    ThreadId,
    artifacts::{Address, CheckParams, Checked, Scheme, ViewParams, Viewed},
    messages::{InlineView, Part},
};
use bytes::Bytes;
use hyper::{
    Response,
    header::{
        CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderValue, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
    },
};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use tokio::task::spawn_blocking;

/// Where a view opens as a page.
pub const ROUTE: &str = "/view/";
pub const MIME: &str = "text/html";
/// How tall a frame is when no browser measured its page, until the page says it itself.
const HEIGHT: u32 = 320;
const TITLE: usize = 120;
/// What a page written in the answer itself may weigh, and how many of them are held.
const BLOCK: usize = 512 << 10;
const HELD: usize = 64;

/// The pages that answers were written with, each by the hash of its text. The last to be drawn is the last.
pub type Blocks = Vec<(String, Bytes)>;

/// A page that can be shown.
struct Ready {
    /// The path of its file, and the title it gives itself.
    path: String,
    title: Option<String>,
    whole: String,
    advice: Vec<String>,
}

pub async fn view(ctx: Ctx, ViewParams { thread_id, path, title }: ViewParams) -> Result<Viewed> {
    let app = ctx.app;
    let Ready { path, title: own, whole, advice } = ready(app, thread_id, path, "artifacts.view").await?;
    let tried = check::attempt(app, whole.clone(), None, Scheme::Dark).await?;
    if let Some(tried) = tried.as_ref().filter(|tried| !tried.errors.is_empty()) {
        return Err(not_ready("artifacts.view", &tried.errors));
    }
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    let title =
        title.map(|title| title.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|title| !title.is_empty());
    let title = title.or(own).unwrap_or_else(|| name.rsplit_once('.').map_or("", |(name, _)| name).into());
    let heights = tried.as_ref().map(|tried| tried.heights);
    let view = InlineView {
        title: title.chars().take(TITLE).collect(),
        height: heights.map_or(HEIGHT, |[height, _]| height),
        narrow_height: heights.map(|[_, height]| height),
        source: Some(path),
    };
    spawn_blocking(move || {
        let file = attachments::write(app, whole.as_bytes(), &name, MIME)?;
        let mut part = artifact(file, name, view.source.clone(), MIME.into());
        if let Part::Artifact(artifact) = &mut part {
            artifact.view = Some(view);
        }
        let message = app.write(|tx| say_now(tx, thread_id, &[part]))?;
        Ok(Viewed { message, checked: heights.is_some(), advice })
    })
    .await?
}

pub async fn check(ctx: Ctx, CheckParams { thread_id, path, script, scheme }: CheckParams) -> Result<Checked> {
    let Ready { whole, advice, .. } = ready(ctx.app, thread_id, path, "artifacts.viewCheck").await?;
    let tried = check::attempt(ctx.app, whole, script, scheme.unwrap_or_default()).await?;
    Ok(match tried {
        Some(tried) => Checked { checked: true, errors: tried.errors, advice, captures: tried.captures },
        None => {
            let why = "the draft could not be checked: this machine has no available browser, or the browser did not \
                       answer in time";
            Checked { checked: false, errors: vec![why.into()], advice, captures: vec![] }
        }
    })
}

/// Reads a page of the folder and makes it whole, or says all that keeps it from being shown.
async fn ready(app: &'static App, thread: ThreadId, path: String, method: &'static str) -> Result<Ready> {
    let cwd = files::folder(app, thread).await?;
    spawn_blocking(move || {
        let (found, metadata) = files::existing(&cwd, &path)?;
        if !metadata.is_file() || !super::is_page(&found.relative) {
            refuse!("{method} path must be an HTML file");
        }
        if metadata.len() > page::HEAVIEST as u64 {
            refuse!("{method} page must be at most 4 MB");
        }
        let source = String::from_utf8_lossy(&fs::read(&found.absolute)?).into_owned();
        if source.trim().is_empty() {
            refuse!("{method} page is empty");
        }
        let built = page::build(&source, found.absolute.parent().unwrap_or(Path::new("")), &cwd);
        if !built.problems.is_empty() {
            return Err(not_ready(method, &built.problems));
        }
        let (title, whole) = (markup::title(&source), page::document(&built.html));
        if whole.len() > page::HEAVIEST {
            refuse!("{method} page is over 4 MB with its files embedded. Use smaller images.");
        }
        Ok(Ready { path: found.relative, title, whole, advice: built.advice })
    })
    .await?
}

fn not_ready(method: &str, problems: &[String]) -> Error {
    let problems = problems.iter().map(|problem| format!("\n- {problem}")).collect::<String>();
    Error::Refused(format!("{method} page is not ready to show. Fix the file and run the command again:{problems}"))
}

/// A page that an answer has in its own text: held for as long as it is drawn, and written nowhere.
pub fn block(ctx: Ctx, html: &str) -> Result<Address> {
    if html.trim().is_empty() || html.len() > BLOCK {
        return Err(Error::Invalid("html: expected the page of a view block, at most 512 KB".into()));
    }
    let id: String = Sha256::digest(html).iter().map(|byte| format!("{byte:02x}")).collect();
    let mut blocks = ctx.app.blocks.lock();
    let held = blocks.iter().position(|(held, _)| *held == id).map(|at| blocks.remove(at));
    let page = held.map_or_else(|| page::document(html).into(), |(_, page)| page);
    let url = format!("{ROUTE}{id}");
    if blocks.len() == HELD {
        blocks.remove(0);
    }
    blocks.push((id, page));
    Ok(Address { url })
}

/// The page at an address. Whoever opens it by itself has it under the same policy as in its frame.
pub async fn answer(app: &'static App, id: &str) -> Option<Response<Body>> {
    let held = app.blocks.lock().iter().find(|(held, _)| held == id).map(|(_, page)| page.clone());
    let page = match held {
        Some(page) => page,
        None => {
            let file = tickets::given(app, id).await.filter(|file| file.mime == MIME)?;
            tokio::fs::read(file.path).await.ok()?.into()
        }
    };
    let mut response = Response::new(whole(page));
    let policy = format!("sandbox allow-scripts; {}", page::POLICY);
    for (name, value) in [
        (CONTENT_TYPE, "text/html; charset=utf-8"),
        (CACHE_CONTROL, "no-store"),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (REFERRER_POLICY, "no-referrer"),
        (CONTENT_SECURITY_POLICY, &policy),
    ] {
        response.headers_mut().insert(name, HeaderValue::from_str(value).expect("ASCII"));
    }
    Some(response)
}
