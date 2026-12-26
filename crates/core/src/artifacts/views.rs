//! Views: a page an agent wrote, drawn in the answer that speaks of it.
//!
//! It is [made whole](page) once, [tried](check) before anybody sees it, then kept as a file like any other. A client
//! frames it from an address where nothing else is served as a page: it runs there without an origin, without storage,
//! and with no way to the core.

mod check;
mod document;
mod page;

use super::{artifact, in_use, say_now};
use crate::{
    App, attachments,
    error::{Error, Result, refuse},
    files, markup,
    router::Ctx,
    server::{Body, whole},
    tickets, token, words,
};
use api::{
    ThreadId,
    artifacts::{Address, CheckParams, Checked, Scheme, ViewParams, Viewed},
    messages::{Artifact, InlineView, Part},
};
use bytes::Bytes;
use flate2::{Compression, write::GzEncoder};
use host::task::spawn_blocking;
use hyper::{
    Response,
    header::{
        CACHE_CONTROL, CONTENT_ENCODING, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderValue, REFERRER_POLICY, VARY,
        X_CONTENT_TYPE_OPTIONS,
    },
};
use std::{
    fs,
    io::{self, Write as _},
    path::Path,
};
use tokio::io::AsyncReadExt as _;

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
    let title = title.as_deref().map(words::line).filter(|title| !title.is_empty());
    let title = title.or(own).unwrap_or_else(|| name.rsplit_once('.').map_or("", |(name, _)| name).into());
    let heights = tried.as_ref().map(|tried| tried.heights);
    let view = InlineView {
        title: words::start(&title, TITLE),
        height: heights.map_or(HEIGHT, |[height, _]| height),
        narrow_height: heights.map(|[_, height]| height),
        source: Some(path),
    };
    spawn_blocking(move || {
        let file = attachments::write(app, whole.as_bytes(), &name, MIME)?;
        let page = artifact(file, name, view.source.clone(), MIME.into());
        let page = Part::Artifact(Artifact { view: Some(view), ..page });
        let message = app.write(|tx| say_now(tx, thread_id, &[page]))?;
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
    app.read(|view| in_use(view, thread))?;
    let cwd = files::folder(app, thread).await?;
    spawn_blocking(move || {
        let what = format!("{method} path");
        let (found, metadata) = files::a_file(&cwd, (&*what, &path))?;
        if !super::is_page(&found.relative) {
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
        let (title, whole) = (markup::title(&source), document::whole(&built.html));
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
        let takes = "the page of a view block, at most 512 KB";
        refuse!({ "field": "html", "expected": takes }, "html: expected {takes}");
    }
    let id = token::hash(html);
    let mut blocks = ctx.app.blocks.lock();
    let held = blocks.iter().position(|(held, _)| *held == id).map(|at| blocks.remove(at));
    let page = held.map_or_else(|| document::whole(html).into(), |(_, page)| page);
    let url = format!("{ROUTE}{id}");
    if blocks.len() == HELD {
        blocks.remove(0);
    }
    blocks.push((id, page));
    Ok(Address { url })
}

/// The page at an address. Whoever opens it by itself has it under the same policy as in its frame. It is mostly text:
/// packed, a phone waits for a fifth of it.
pub async fn answer(app: &'static App, id: &str, is_packed: bool) -> Option<Response<Body>> {
    let held = app.blocks.lock().iter().find(|(held, _)| held == id).map(|(_, page)| page.clone());
    let page = match held {
        Some(page) => page,
        None => {
            let (_, file) = tickets::given(app, id).await.filter(|(given, _)| given.mime == MIME)?;
            let mut page = vec![];
            tokio::fs::File::from_std(file).read_to_end(&mut page).await.ok()?;
            page.into()
        }
    };
    let page = if is_packed { spawn_blocking(move || packed(&page)).await.ok()?.ok()? } else { page };
    let mut response = Response::new(whole(page));
    if is_packed {
        response.headers_mut().insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    let policy = format!("sandbox allow-scripts; {}", document::POLICY);
    for (name, value) in [
        (CONTENT_TYPE, "text/html; charset=utf-8"),
        (CACHE_CONTROL, "no-store"),
        (VARY, "accept-encoding"),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (REFERRER_POLICY, "no-referrer"),
        (CONTENT_SECURITY_POLICY, &policy),
    ] {
        response.headers_mut().insert(name, HeaderValue::from_str(value).expect("ASCII"));
    }
    Some(response)
}

fn packed(page: &[u8]) -> io::Result<Bytes> {
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    packed.write_all(page)?;
    Ok(packed.finish()?.into())
}
