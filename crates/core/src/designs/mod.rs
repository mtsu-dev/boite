//! Designs: drawings of a screen on a canvas, each in a [folder](folder) of the project.
//!
//! That folder is all there is. An agent edits its pages like any other file, and whoever has the design open is told
//! when a tool of the conversation wrote there.

mod changes;
mod document;
mod folder;
mod import;
mod system;

pub use changes::look;

use crate::{
    contacts,
    error::{Error, Result, refuse},
    files::{self, Reader},
    markup, order,
    router::{Ctx, Routes},
    settings::experiments,
    token,
};
use api::{
    ThreadId, Time,
    designs::{
        Annotate, AnnotateParams, Annotation, Author, Bundle, Create, CreateParams, Delete, Deleted, Device, Document,
        ExtractSystem, Extracted, Frame, Get, Import, Imported, List, Number, Origin, RemoveFrame, Save, SaveParams,
        Source, Summary, WriteFrame, WriteFrameParams,
    },
};
use changes::Changes;
use folder::Folder;
use host::task::spawn_blocking;
use parking_lot::{Mutex, MutexGuard};
use std::path::PathBuf;

const ADDS: &str = "Paired devices can only add to what is said of a design.";

/// What the core knows of the designs that somebody looked at. Whoever changes one holds it until it is written.
pub type Designs = Mutex<Known>;

#[derive(Default)]
pub struct Known {
    /// What the owner said on a canvas, since the core started. A folder of the project may come from anywhere: a file
    /// that says something is the owner's is not believed.
    said: Vec<(PathBuf, Annotation)>,
    changes: Changes,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(|ctx, asked| at_work(ctx, asked.thread_id, |desk| desk.list()));
    routes.call::<Get, _>(|ctx, asked| at_work(ctx, asked.thread_id, move |desk| desk.get(&asked.slug)));
    routes.call::<Create, _>(|ctx, asked| at_work(ctx, asked.thread_id, move |desk| desk.create(asked)));
    routes.call::<Save, _>(|ctx, asked| at_work(ctx, asked.thread_id, move |desk| desk.save(asked)));
    routes.call::<WriteFrame, _>(|ctx, asked| at_work(ctx, asked.thread_id, move |desk| desk.write_frame(asked)));
    routes.call::<RemoveFrame, _>(|ctx, asked| {
        at_work(ctx, asked.thread_id, move |desk| desk.remove_frame(&asked.slug, &asked.frame_id))
    });
    routes.call::<Annotate, _>(|ctx, asked| at_work(ctx, asked.thread_id, move |desk| desk.annotate(asked)));
    routes.call::<Import, _>(|ctx, asked| async move {
        experiments::refuse_without("design")?;
        let fetched = import::fetch(&asked.source).await?;
        at_work(ctx, asked.thread_id, move |desk| {
            let made = import::read(&desk.cwd, asked.source, fetched, asked.title)?;
            desk.import(asked.slug, made)
        })
        .await
    });
    routes.call::<ExtractSystem, _>(|ctx, asked| {
        at_work(ctx, asked.thread_id, move |desk| desk.extract(asked.slug.as_deref()))
    });
    routes.call::<Delete, _>(|ctx, asked| at_work(ctx, asked.thread_id, move |desk| desk.delete(&asked.slug)));
}

/// Where somebody works on designs: the folder of a conversation.
struct Desk {
    ctx: Ctx,
    cwd: PathBuf,
    reader: Reader,
}

async fn at_work<T: Send + 'static>(
    ctx: Ctx,
    thread: ThreadId,
    work: impl FnOnce(Desk) -> Result<T> + Send + 'static,
) -> Result<T> {
    experiments::refuse_without("design")?;
    contacts::refuse_around(ctx.app, thread)?;
    let (cwd, reader) = files::folder_for(ctx, thread).await?;
    spawn_blocking(move || work(Desk { ctx, cwd, reader })).await?
}

impl Desk {
    fn folder(&self, slug: &str) -> Result<Folder> {
        Folder::new((self.ctx.app, &self.reader), &self.cwd, slug)
    }

    fn list(&self) -> Result<Vec<Summary>> {
        let folders = folder::all((self.ctx.app, &self.reader), &self.cwd)?;
        // One that is damaged, or not written yet, is not one.
        let mut list: Vec<_> = folders.iter().filter_map(|folder| folder.read().ok()).map(summary).collect();
        order::by_key(&mut list, |design| std::cmp::Reverse(design.updated_at));
        self.ctx.app.designs.lock().changes.follow(self.ctx.app, &self.cwd);
        Ok(list)
    }

    fn get(&self, slug: &str) -> Result<Bundle> {
        let folder = self.folder(slug)?;
        let mut known = self.ctx.app.designs.lock();
        known.changes.follow(self.ctx.app, &self.cwd);
        let mut document = folder.read()?;
        known.believe(&folder, &mut document);
        // The page of a frame may be written after the frame.
        let frames = document.frames.iter();
        let frames = frames.map(|frame| (frame.id.clone(), folder.text(&frame.file).unwrap_or_default())).collect();
        let tokens_css = folder.text(&document.tokens_file).unwrap_or_default();
        Ok(Bundle { frames, tokens_css, asset_urls: folder.assets()?, document })
    }

    fn create(&self, asked: CreateParams) -> Result<Document> {
        let title = asked.title.trim().to_string();
        // Somebody wrote this one: only what an imported page is called is cut.
        if !document::is_text(&title, document::NAME) {
            refuse!("design.create title must be 1 to 160 characters");
        }
        let mut tokens = asked.tokens_css.unwrap_or_else(|| include_str!("tokens.css").into());
        if asked.from_project_tokens {
            let system = system::extract(&self.cwd);
            if system.token_count > 0 {
                tokens = system.tokens_css;
            }
        }
        let page = include_str!("starter.html").replace("{title}", &title.replace(['<', '>', '&'], ""));
        let main = Frame {
            device: Some(Device::Desktop),
            ..document::frame("home".into(), "Main".into(), Number(1280.0), Number(800.0))
        };
        let tweaks = import::tweaks(&markup::variables(&tokens));
        let document = Document { description: asked.description, tweaks, ..document::new(title, Origin::Boite, None) };
        let made = import::Made {
            document: Document { frames: vec![main], ..document },
            tokens,
            pages: vec![page],
            assets: vec![],
            tokens_found: 0,
            warnings: vec![],
        };
        Ok(self.import(asked.slug, made)?.document)
    }

    /// Writes a design that is new, in a folder that has none.
    fn import(&self, slug: Option<String>, made: import::Made) -> Result<Imported> {
        let mut known = self.turn()?;
        let folder = match slug {
            Some(slug) => {
                let folder = self.folder(slug.trim())?;
                if folder.has_design() {
                    refuse!(
                        { "says": "design-exists", "name": folder.slug },
                        "The design {} already exists.",
                        folder.slug
                    );
                }
                folder
            }
            None => self.free(&document::slug(&made.document.title))?,
        };
        let mut document = Document { slug: folder.slug.clone(), ..made.document };
        document::check(&document)?;
        folder.write(&document.tokens_file, made.tokens.as_bytes())?;
        for (frame, page) in document.frames.iter().zip(&made.pages) {
            folder.write(&frame.file, page.as_bytes())?;
        }
        for (name, bytes) in &made.assets {
            folder.write(&format!("assets/{name}"), bytes)?;
        }
        folder.save(&mut document)?;
        self.wrote(&mut known, &folder.slug, document.updated_at)?;
        Ok(Imported {
            frames_imported: document.frames.len(),
            tokens_extracted: made.tokens_found,
            assets_imported: made.assets.len(),
            warnings: made.warnings,
            document,
        })
    }

    /// A folder that no design has yet, by a name or the next ones.
    fn free(&self, slug: &str) -> Result<Folder> {
        let mut folder = self.folder(slug)?;
        for next in 2.. {
            if !folder.has_design() {
                break;
            }
            folder = self.folder(&format!("{slug}-{next}"))?;
        }
        Ok(folder)
    }

    /// Nobody else writes until it is given back. What is on the disk by then is told first: a write would hide it.
    fn turn(&self) -> Result<MutexGuard<'static, Known>> {
        let app = self.ctx.app;
        let mut known = app.designs.lock();
        changes::catch_up(app, &mut known.changes, &self.cwd)?;
        Ok(known)
    }

    fn wrote(&self, known: &mut Known, slug: &str, at: Time) -> Result<()> {
        known.changes.wrote(self.ctx.app, &self.cwd, slug);
        changes::tell(self.ctx.app, &self.cwd, slug, at, false)
    }

    /// Changes a design in its turn, and tells those who look at it.
    fn change(
        &self,
        slug: &str,
        change: impl FnOnce(&Folder, &mut Known, &mut Document) -> Result<()>,
    ) -> Result<Document> {
        let mut known = self.turn()?;
        let folder = self.folder(slug)?;
        let mut document = folder.read()?;
        known.believe(&folder, &mut document);
        change(&folder, &mut known, &mut document)?;
        document::check(&document)?;
        folder.save(&mut document)?;
        self.wrote(&mut known, slug, document.updated_at)?;
        Ok(document)
    }

    fn save(&self, SaveParams { slug, document: mut asked, tokens_css, .. }: SaveParams) -> Result<Document> {
        if asked.slug != slug {
            return Err(Error::Invalid(format!("document.slug: expected {slug}")));
        }
        document::check(&asked)?;
        let author = self.author();
        self.change(&slug, |folder, known, document| {
            if asked.updated_at != document.updated_at {
                refuse!(
                    { "says": "design-changed" },
                    "This design changed since it was opened. Load it again and make the change once more."
                );
            }
            let said = std::mem::take(&mut document.annotations);
            if author == Author::User {
                for one in &mut asked.annotations {
                    match said.iter().find(|before| words(before) == words(one)) {
                        Some(before) => one.author = before.author,
                        None => known.sign(folder, one, author),
                    }
                }
            } else {
                // An agent moves what is on the canvas. What was said of it changes one word at a time.
                asked.annotations = said;
                asked.annotations.retain(|one| asked.frames.iter().any(|frame| frame.id == one.frame_id));
            }
            if let Some(css) = tokens_css {
                folder.write(&asked.tokens_file, css.as_bytes())?;
            }
            *document = asked;
            Ok(())
        })
    }

    fn write_frame(&self, asked: WriteFrameParams) -> Result<Document> {
        let WriteFrameParams { slug, mut frame, html, html_file, .. } = asked;
        let page = match html_file {
            Some(path) => Some(folder::text(&self.cwd, &path)?),
            None => html,
        };
        self.change(&slug, |folder, _, document| {
            match document.frames.iter_mut().find(|known| known.id == frame.id) {
                Some(known) => *known = frame.clone(),
                None => {
                    if (frame.x.0, frame.y.0) == (0.0, 0.0) {
                        (frame.x, frame.y) = document::free_place(&document.frames, &frame);
                    }
                    document.frames.push(frame.clone());
                }
            }
            document::check(document)?;
            page.map_or(Ok(()), |page| folder.write(&frame.file, page.as_bytes()))
        })
    }

    fn remove_frame(&self, slug: &str, id: &str) -> Result<Document> {
        self.change(slug, |folder, _, document| {
            let Some(at) = document.frames.iter().position(|frame| frame.id == id) else {
                return Err(Error::missing("frame", id));
            };
            let gone = document.frames.remove(at);
            document.edges.retain(|edge| edge.from != id && edge.to != id);
            document.annotations.retain(|one| one.frame_id != id);
            folder.remove(&gone.file)
        })
    }

    fn annotate(&self, asked: AnnotateParams) -> Result<Document> {
        let author = self.author();
        if author == Author::Device
            && (asked.annotation.is_none() || asked.remove_id.is_some() || asked.resolve_id.is_some())
        {
            refuse!("{ADDS}");
        }
        self.change(&asked.slug, |folder, known, document| {
            let said = &mut document.annotations;
            if let Some(id) = &asked.remove_id {
                said.retain(|one| one.id != *id);
            }
            if let Some(id) = &asked.resolve_id {
                let one = said
                    .iter_mut()
                    .find(|one| one.id == *id)
                    .ok_or_else(|| Error::NotFound(format!("pin not found: {id}")))?;
                one.resolved = Some(asked.resolved.unwrap_or(true));
            }
            let Some(mut one) = asked.annotation else { return Ok(()) };
            if !document::is_id(&one.id) {
                one.id = token::id::<16>("pin_");
            }
            known.sign(folder, &mut one, author);
            let before = said.iter_mut().find(|before| before.id == one.id);
            if author == Author::Device {
                one.resolved = None;
                if before.is_some() {
                    refuse!("{ADDS}");
                }
            }
            one.created_at = before.as_ref().map_or_else(Time::now, |before| before.created_at);
            match before {
                Some(before) => *before = one,
                None => said.push(one),
            }
            Ok(())
        })
    }

    fn extract(&self, slug: Option<&str>) -> Result<Extracted> {
        let system = system::extract(&self.cwd);
        if let Some(slug) = slug.filter(|_| system.token_count > 0) {
            self.change(slug, |folder, _, document| folder.write(&document.tokens_file, system.tokens_css.as_bytes()))?;
        }
        Ok(system)
    }

    fn delete(&self, slug: &str) -> Result<Deleted> {
        let mut known = self.turn()?;
        let deleted = self.folder(slug)?.delete()?;
        if deleted {
            self.wrote(&mut known, slug, Time::now())?;
        }
        Ok(Deleted { deleted })
    }

    /// Whose words the caller says.
    fn author(&self) -> Author {
        match self.ctx.caller {
            crate::Caller::Agent(_) => Author::Agent,
            caller if caller.is_guest() => Author::Device,
            _ => Author::User,
        }
    }
}

impl Known {
    fn sign(&mut self, folder: &Folder, one: &mut Annotation, author: Author) {
        one.author = Some(author);
        if author == Author::User {
            self.said.push((folder.path.clone(), words(one)));
        }
    }

    /// Leaves out that the owner said something, where only the file says so.
    fn believe(&self, folder: &Folder, document: &mut Document) {
        for one in document.annotations.iter_mut().filter(|one| one.author == Some(Author::User)) {
            let said = words(one);
            if !self.said.iter().any(|(path, known)| *path == folder.path && *known == said) {
                one.author = None;
            }
        }
    }
}

/// What a pin says, whoever settled it since.
fn words(one: &Annotation) -> Annotation {
    Annotation { author: None, resolved: None, created_at: Time::default(), ..one.clone() }
}

fn summary(design: Document) -> Summary {
    Summary {
        frame_count: design.frames.len(),
        open_annotations: design.annotations.iter().filter(|one| one.resolved != Some(true)).count(),
        source_kind: design.source.map(|source: Source| source.kind),
        slug: design.slug,
        title: design.title,
        description: design.description,
        updated_at: design.updated_at,
    }
}
