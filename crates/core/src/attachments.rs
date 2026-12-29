//! Files that go with a prompt.
//!
//! Each is stored as `files/<id>/<name>` in the data folder, out of sight until it is complete. The id of one that came
//! whole comes from its bytes, so that the same is there once. The journal says which part of a message [holds](hold)
//! it: one that nobody holds any more [leaves](let_go).

mod copies;
mod holds;
mod incoming;
mod keep;
mod limits;
mod picture;

pub use copies::given;
pub use holds::{all_held, forget_thread, hold, hold_all, hold_too, let_go, name, path, review};
pub use incoming::{Incoming, forget};
pub use keep::{copy, place_all, share, write};
pub use limits::{check, check_each, weight};
pub use picture::{measure, reader};

use holds::{erase, held};
use host::task::spawn_blocking;
use keep::store;

use crate::{
    App, contacts,
    error::{Error, Result, refuse},
    messages::Place,
    providers::models,
    router::Routes,
    store::{Db, Tx, View},
};
use agents::{Prompt, Protocol};
use api::{
    DONE, ThreadId,
    accounts::Account,
    attachments::{
        Append, Begin, Cancel, Heard, Hears, HearsParams, Images, ImagesParams, LARGEST, Read, Release, Sent,
        Supported, Upload,
    },
    composer::Named,
    messages::{Attachment, File, Image, Kind, Outline, Part},
    projects::{Project, ProjectKind},
    threads::Thread,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn routes(routes: &mut Routes) {
    routes.call::<Begin, _>(incoming::begin);
    routes.call::<Append, _>(incoming::append);
    routes.call::<Cancel, _>(incoming::cancel);
    routes.call::<Upload, _>(|ctx, asked| {
        in_background(move || {
            check(std::slice::from_ref(&asked.attachment))?;
            Ok(Sent { id: store(ctx.app, &asked.attachment)?.id })
        })
    });
    // Another prompt may be about to name the same file: it leaves with those that nobody named.
    routes.read::<Release>(|_, _| Ok(DONE));
    routes.call::<Read, _>(copies::read);
    routes.read::<Images>(images);
    routes.read::<Hears>(|view, HearsParams { provider_id, account_id, model }| {
        if view.get::<Account>(account_id)?.provider_id != provider_id {
            return Err(Error::Invalid("drafts.media.accountId: expected an account of this provider".into()));
        }
        let provider = view.app.providers.get(&provider_id)?;
        let listed = models::known(view, &provider, account_id)?;
        let hears =
            listed.iter().any(|one| Some(&one.id) == model.as_ref() && one.media.iter().any(|takes| takes == "audio"));
        let sounds = provider.protocol.filter(|_| hears).map_or(&[][..], Protocol::sounds);
        Ok(Heard { audio: sounds.iter().map(|sound| sound.to_string()).collect() })
    });
}

/// Whether a prompt may carry images: the first of a conversation, or the next one on a model that is only picked.
fn images(view: &View, asked: ImagesParams) -> Result<Supported> {
    let ImagesParams { project_id, provider_id, account_id, model, thread_id, worktree, incognito } = asked;
    let project = view.get::<Project>(project_id)?;
    let (provider, account) = (view.app.providers.get(&provider_id)?, view.get::<Account>(account_id)?);
    let wrong = |field: &str, why: String, expected: &str| {
        Err(Error::Wrong(format!("drafts.images.{field}: {why}"), json!({ "field": field, "expected": expected })))
    };
    if account.provider_id != provider.id {
        return wrong("accountId", format!("expected an account of {}", provider.name), &provider.id);
    }
    let thread = thread_id.map(|id| view.get::<Thread>(id)).transpose()?;
    if let Some(thread) = &thread {
        if thread.project_id != Some(project.id) {
            let why = format!("{} is not a thread of {}", thread.id, project.id);
            return wrong("threadId", why, &project.id.to_string());
        }
        if let Some((field, _)) = [("worktree", worktree), ("incognito", incognito)].iter().find(|(_, asked)| *asked) {
            return wrong(field, format!("{} already runs in {}", thread.id, thread.cwd), "absent with threadId");
        }
    }
    if incognito && project.kind != Some(ProjectKind::Drafts) {
        return wrong("incognito", format!("{} is not the drafts project", project.id), "the drafts project");
    }
    // A folder that is still to be made has nothing of what lies in that of the project.
    let is_new = worktree || project.kind == Some(ProjectKind::Drafts);
    let cwd = thread.map(|thread| thread.cwd).or_else(|| (!is_new).then_some(project.path));
    let to = models::To { model: model.as_deref(), cwd: cwd.as_deref(), thread: None };
    Ok(Supported { supported: models::blind(view.app, view, &provider, &account, &to)?.is_none() })
}

/// The disk has its own threads.
pub async fn in_background<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    spawn_blocking(work).await?
}

/// A file the journal knows.
pub struct Stored {
    pub id: String,
    /// On the disk.
    name: String,
    pub outline: Outline,
}

impl Stored {
    pub fn find(db: &Db, id: &str) -> Result<Option<Self>> {
        let read = |row: &rusqlite::Row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?));
        let Some((name, outline)) = db.all("SELECT name, outline FROM files WHERE id = ?1", [id], read)?.pop() else {
            return Ok(None);
        };
        Ok(Some(Self { id: id.into(), name, outline: serde_json::from_str(&outline)? }))
    }

    /// The one a prompt names, as `upload:<id>:<bytes>`.
    fn named(db: &Db, data: &str) -> Result<Self> {
        match Self::find(db, id_in(data))? {
            Some(file) if file.name() == data => Ok(file),
            _ => refuse!({ "says": "file-gone" }, "This file is no longer on this machine. Attach it again."),
        }
    }

    /// How a prompt names it.
    pub fn name(&self) -> String {
        format!("upload:{}:{}", self.id, self.bytes())
    }

    pub fn bytes(&self) -> u64 {
        self.outline.bytes.unwrap_or_default()
    }

    pub fn path(&self, app: &App) -> PathBuf {
        folder(app, &self.id).join(&self.name)
    }

    /// Whether nobody took it away or cut it.
    fn is_whole(&self, app: &App) -> bool {
        fs::metadata(self.path(app)).is_ok_and(|found| found.len() == self.bytes())
    }
}

fn folder(app: &App, id: &str) -> PathBuf {
    app.dir.join("files").join(id)
}

/// The id in `upload:<id>:<bytes>`.
pub fn id_in(data: &str) -> &str {
    data.strip_prefix("upload:").and_then(|named| named.split(':').next()).unwrap_or_default()
}

fn is_named(data: &str) -> bool {
    data.starts_with("upload:")
}

/// Whether a file is one that the core still has.
pub fn is_kept(db: &Tx, file: &Attachment) -> Result<bool> {
    Ok(is_named(&file.data) && Stored::find(db, id_in(&file.data))?.is_some_and(|stored| stored.is_whole(db.app)))
}

/// Has the core keep the files of a prompt before it is said: from here on, all of them are named.
pub fn settle(app: &'static App, files: &mut [Attachment], sent: &[Option<String>]) -> Result<()> {
    if !sent.is_empty() && sent.len() != files.len() {
        refuse!("attachment upload IDs must align with attachments: expected a string or null for every attachment");
    }
    for (file, id) in files.iter_mut().zip(sent) {
        let Some(id) = id else { continue };
        let Some(stored) = app.read(|view| Stored::find(view, id))?.filter(|stored| stored.is_whole(app)) else {
            let why = json!({ "id": id, "reason": "attachment-upload-expired" });
            return Err(Error::Because("the attachment upload expired: send its bytes again".into(), why));
        };
        file.data = stored.name();
    }
    check(files)?;
    for file in files.iter_mut() {
        if !is_named(&file.data) {
            file.data = store(app, file)?.name();
        }
        if !app.read(|view| Stored::named(view, &file.data))?.is_whole(app) {
            refuse!(
                { "says": "file-changed", "file": limits::label(file, 0) },
                "{}: missing or changed upload on this machine. Attach the file again.",
                limits::label(file, 0)
            );
        }
    }
    Ok(())
}

/// What a file of a prompt says.
pub fn bytes(app: &'static App, file: &Attachment) -> Result<Vec<u8>> {
    Ok(fs::read(app.read(|view| Stored::named(view, &file.data))?.path(app))?)
}

/// Has the core keep one file, unless an upload just did, and gives the id for something to name it by.
pub fn receive(app: &'static App, file: &Attachment) -> Result<String> {
    check(std::slice::from_ref(file))?;
    let kept = if is_named(&file.data) { app.read(|view| Stored::named(view, &file.data)) } else { store(app, file) };
    Ok(kept?.id)
}

/// The files that something names by their ids, as a prompt has them.
pub fn by_id(app: &App, db: &Db, files: &[Named]) -> Result<Vec<Attachment>> {
    let whole = |Named { kind, mime_type, name, asset_id }: &Named| {
        let Some(file) = Stored::find(db, asset_id)?.filter(|file| file.is_whole(app)) else {
            let missing = "composer.assetId: a file is no longer on this machine. Attach it again.";
            return Err(Error::NotFound(missing.into()));
        };
        Ok(Attachment { kind: *kind, mime_type: mime_type.clone(), data: file.name(), name: name.clone() })
    };
    let files = files.iter().map(whole).collect::<Result<Vec<_>>>()?;
    check(&files)?;
    Ok(files)
}

/// Clears what a crash left: files that were still coming, and those the journal does not know.
pub fn start(app: &'static App) {
    let _ = fs::remove_dir_all(incoming::folder(app));
    spawn_blocking(move || {
        for entry in fs::read_dir(app.dir.join("files")).into_iter().flatten().flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            if app.read(|view| Stored::find(view, &id)).is_ok_and(|known| known.is_none()) {
                erase(app, &id);
            }
        }
    });
}

/// The files of a prompt as a client has them when it writes one. It has only the name of one that is too large, or gone.
pub fn give_back(app: &App, db: &Db, files: Vec<Attachment>) -> Result<Vec<Attachment>> {
    let whole = |file: Attachment| {
        let stored = Stored::named(db, &file.data)?;
        let data = if stored.bytes() > LARGEST { None } else { encoded(&stored.path(app)).ok() };
        Ok(Attachment { data: data.unwrap_or(file.data), ..file })
    };
    files.into_iter().map(whole).collect()
}

/// Some conversations take no file but what comes inside a message, where it can be looked at and leaves no trace.
pub fn refuse_named(app: &'static App, thread: ThreadId, files: &[Attachment]) -> Result<()> {
    if files.iter().any(|file| is_named(&file.data)) { contacts::refuse_pieces(app, thread) } else { Ok(()) }
}

/// The files of a prompt as an agent gets them.
pub fn for_agent(app: &App, db: &Db, files: Vec<Attachment>) -> Result<Vec<agents::Attachment>> {
    let given = |Attachment { kind, mime_type, data, name }: Attachment| {
        let file = Stored::named(db, &data)?;
        let path = file.path(app).to_string_lossy().into_owned();
        Ok(match kind {
            Kind::Image => agents::Attachment::Image { mime_type, path, data: String::new(), name },
            Kind::File => agents::Attachment::File { mime_type, path, name, bytes: file.bytes() },
        })
    };
    files.into_iter().map(given).collect()
}

/// The longest side of an image that is told again: there can be many, and each fills the context of its agent.
const EARLIER: u32 = 1280;

/// Reads the images an agent is about to be given, within the longest side it can have. The journal has only their
/// paths.
pub fn load(prompt: &mut Prompt, widest: Option<u32>) -> Result<()> {
    for (index, file) in prompt.attachments.iter_mut().enumerate() {
        if let agents::Attachment::Image { path, data, mime_type, .. } = file {
            let most = if index < prompt.earlier { Some(widest.unwrap_or(EARLIER).min(EARLIER)) } else { widest };
            let smaller = most.and_then(|most| copies::fitted(Path::new(path), mime_type, most));
            *data = encoded(smaller.as_deref().unwrap_or(Path::new(path)))?;
        }
    }
    Ok(())
}

/// Gives a part that names a file the bytes of it, unless they are gone.
pub fn fill(app: &App, db: &Db, place: Place, part: &mut Part) -> Result<()> {
    if let Part::Image(Image { data, outline, .. }) | Part::File(File { data, outline, .. }) = part
        && outline.data_deferred == Some(true)
        && let Some(file) = held(db, place)?.filter(|file| file.bytes() <= LARGEST)
        && let Ok(bytes) = encoded(&file.path(app))
    {
        (*data, *outline) = (bytes, Outline::default());
    }
    Ok(())
}

fn encoded(path: &Path) -> Result<String> {
    match fs::read(path) {
        Ok(bytes) => Ok(BASE64_STANDARD.encode(bytes)),
        Err(error) => Err(Error::NotFound(format!("{} cannot be read: {error}", path.display()))),
    }
}
