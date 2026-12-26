//! Previews: a page of the project as it is on the disk, with the files beside it, at an address of its own. So its
//! scripts share nothing with the app, and nothing with another preview.
//!
//! An address is open until somebody closes it, its conversation is put away, or [`MOST`] others were looked at since.

use super::web;
use crate::{
    App,
    error::{Result, refuse},
    files, panel, policy,
    router::Ctx,
    server::{Body, whole},
    store::Tx,
    tickets, token, words,
};
use api::{
    DONE, Done, ThreadId,
    artifacts::Previewing,
    files::FileParams,
    panel::{Previewed, Surface},
    policy::Rule,
};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::Incoming,
    header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, HeaderName, REFERRER_POLICY},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use percent_encoding::percent_decode_str;
use std::{
    convert::Infallible,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    task::{AbortHandle, JoinSet},
    time::sleep,
};

const MOST: usize = 16;
/// The page runs its scripts, and can neither lead the page around it elsewhere nor open a window.
const POLICY: &str = "sandbox allow-scripts allow-same-origin; object-src 'none'; frame-src 'none'; base-uri 'self'";
/// What an administrator can add: nothing but what this core serves.
const NEAR: &str = "; default-src 'self' data: blob:; script-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; \
    style-src 'self' 'unsafe-inline' data:; connect-src 'self'; form-action 'none'";

/// What is open, the last to be looked at last.
pub type Previews = Vec<Preview>;

pub struct Preview {
    thread: ThreadId,
    /// From the folder of the conversation.
    path: String,
    /// The folder of the page, without a link on the way: all that is served.
    folder: PathBuf,
    /// The same as the conversation names it. A link on the way may lead elsewhere one day.
    way: PathBuf,
    /// The start of each path. Whoever does not know it finds nothing.
    token: String,
    port: u16,
    serving: AbortHandle,
}

impl Preview {
    /// Where it answers on this machine.
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

pub async fn open(ctx: Ctx, FileParams { thread_id, path }: FileParams) -> Result<Previewing> {
    let app = ctx.app;
    let cwd = files::folder(app, thread_id).await?;
    app.read(|view| super::in_use(view, thread_id))?;
    let (found, _) = files::a_file(&cwd, ("artifacts.preview path", &path))?;
    if !super::is_page(&found.relative) {
        refuse!("artifacts.preview path must be an HTML file");
    }
    let folder = host::real(found.absolute.parent().expect("a file is in a folder"))?;
    let path = found.relative;
    let way = cwd.join(&path).parent().expect("a file is in a folder").to_path_buf();
    let same = |open: &Preview| open.thread == thread_id && open.path == path && open.folder == folder;
    let known = {
        let mut previews = app.previews.lock();
        let at = previews.iter().position(same);
        at.map(|at| looked_at(&mut previews, at)).map(|open| (open.token.clone(), open.port))
    };
    let (token, port) = match known {
        Some(known) => known,
        None => {
            let doors = doors(app).await?;
            let (token, port) = (token::new(), doors[0].local_addr()?.port());
            let serving = host::task::spawn(serve(app, doors, port)).abort_handle();
            let preview =
                Preview { thread: thread_id, path: path.clone(), folder, way, token: token.clone(), port, serving };
            let mut previews = app.previews.lock();
            previews.retain(|open| open.thread != thread_id || open.path != path);
            let over = (previews.len() + 1).saturating_sub(MOST);
            previews.drain(..over);
            previews.push(preview);
            (token, port)
        }
    };
    let name = words::escaped(path.rsplit('/').next().unwrap_or_default());
    let url = app.reach.url(&format!("http://127.0.0.1:{port}/{token}/{name}"));
    let surface = Surface::Browser { url: url.clone(), artifact: Some(Previewed { path, port }) };
    Ok(Previewing { url, shown: panel::show(app, thread_id, surface) })
}

/// The last to be looked at is the last to be closed for another.
fn looked_at(previews: &mut [Preview], at: usize) -> &Preview {
    previews[at..].rotate_left(1);
    previews.last().expect("it was found there")
}

/// It works too once the file is gone.
pub async fn close(ctx: Ctx, FileParams { thread_id, path }: FileParams) -> Result<Done> {
    let path =
        files::inside(&files::folder(ctx.app, thread_id).await?, ("artifacts.previewClose path", &path))?.relative;
    ctx.app.previews.lock().retain(|open| open.thread != thread_id || open.path != path);
    Ok(DONE)
}

/// The conversation is put away, or removed.
pub fn close_all(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| app.previews.lock().retain(|open| open.thread != thread));
}

/// The same port at each address the core has now, that of this machine first.
async fn doors(app: &App) -> Result<Vec<TcpListener>> {
    let mut doors = vec![TcpListener::bind(("127.0.0.1", 0)).await?];
    let port = doors[0].local_addr()?.port();
    if let Some(address) = app.reach.address() {
        doors.push(TcpListener::bind((address, port)).await?);
    }
    Ok(doors)
}

/// Lets everybody in at these doors, until it is dropped with all who came.
async fn serve(app: &'static App, doors: Vec<TcpListener>, port: u16) {
    let mut open = JoinSet::new();
    for door in doors {
        open.spawn(async move {
            let mut guests = JoinSet::new();
            loop {
                while guests.try_join_next().is_some() {}
                let Ok((stream, from)) = door.accept().await else {
                    // Too many files are open, most likely: that passes.
                    sleep(Duration::from_millis(200)).await;
                    continue;
                };
                // The owner may have closed the network since.
                if from.ip().is_loopback() || app.reach.is_open() {
                    guests.spawn(connect(app, stream, port));
                }
            }
        });
    }
    open.join_all().await;
}

async fn connect(app: &'static App, stream: TcpStream, port: u16) {
    let answer = service_fn(move |request: Request<Incoming>| async move {
        let page = matches!(*request.method(), Method::GET | Method::HEAD);
        let answer = if page { answer(app, port, request.uri().path(), request.headers()).await } else { None };
        Ok::<_, Infallible>(answer.unwrap_or_else(|| {
            let mut nothing = Response::new(whole("There is no such file in this preview."));
            *nothing.status_mut() = StatusCode::NOT_FOUND;
            nothing
        }))
    });
    // One that goes away in the middle is no concern of ours.
    let _ = http1::Builder::new().timer(TokioTimer::new()).serve_connection(TokioIo::new(stream), answer).await;
}

async fn answer(app: &'static App, port: u16, path: &str, headers: &HeaderMap) -> Option<Response<Body>> {
    let (token, path) = path.strip_prefix('/')?.split_once('/')?;
    let (folder, way) = {
        let mut previews = app.previews.lock();
        let at = previews.iter().position(|open| open.port == port && open.token == token)?;
        let open = looked_at(&mut previews, at);
        (open.folder.clone(), open.way.clone())
    };
    if host::real(&way).ok()? != folder {
        return None;
    }
    let (file, mime) = beside(&folder, path)?;
    let is_near = policy::forbids(Rule::PreviewsRemoteResources);
    let policy = [POLICY, if is_near { NEAR } else { "" }].concat();
    let also = [
        (CACHE_CONTROL, "no-store"),
        (REFERRER_POLICY, "no-referrer"),
        (HeaderName::from_static("cross-origin-resource-policy"), "same-origin"),
        (CONTENT_SECURITY_POLICY, &policy),
    ];
    tickets::send(&file, mime, headers, &also).await
}

/// The file a page asks for and its type: only what a page may need, in the folder, and nothing hidden.
fn beside(folder: &Path, asked: &str) -> Option<(PathBuf, &'static str)> {
    let asked = percent_decode_str(asked).decode_utf8().ok()?;
    if asked.split(['/', '\\']).any(|piece| piece.starts_with('.') || piece.contains(':')) {
        return None;
    }
    let mime = web(&asked)?;
    // Whoever puts a link in the place of the folder does not widen what is served.
    if host::real(folder).ok()? != folder {
        return None;
    }
    let file = files::existing(folder, &*asked).ok()?.0.absolute;
    // A link has a name of its own.
    let is_hidden = file.strip_prefix(folder).ok()?.iter().any(|piece| piece.to_string_lossy().starts_with('.'));
    (!is_hidden).then_some((file, mime))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process};

    #[test]
    fn a_page_is_given_what_is_beside_it_and_no_more() {
        let outside = env::temp_dir().join(format!("boite-preview-{}", process::id()));
        fs::create_dir_all(outside.join("site/.git")).unwrap();
        let folder = host::real(&outside).unwrap().join("site");
        for name in ["a b.js", "notes.txt", ".env.js", ".git/hook.js", "../secret.js"] {
            fs::write(folder.join(name), "1").unwrap();
        }
        let absolute = outside.join("secret.js").to_string_lossy().replace('\\', "/");
        for (to, name) in [("", "near"), ("..", "far"), (".git", "git")] {
            host::link_folder(&folder.join(to), &folder.join(name)).unwrap();
        }
        for (asked, given) in [
            ("a%20b.js", true),
            ("near/a%20b.js", true),
            ("gone.js", false),
            ("notes.txt", false),
            (".env.js", false),
            ("%2eenv.js", false),
            ("near/.env.js", false),
            (".git/hook.js", false),
            ("git/hook.js", false),
            ("../secret.js", false),
            ("..%2fsecret.js", false),
            ("..%5csecret.js", false),
            ("far/secret.js", false),
            ("a%20b.js:stream.js", false),
            (&absolute, false),
        ] {
            assert_eq!(beside(&folder, asked).is_some(), given, "{asked}");
        }
        fs::remove_dir_all(outside).unwrap();
    }
}
