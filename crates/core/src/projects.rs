//! Projects: the folders Boite works in, and the groups the person puts them in.

use crate::{
    App,
    error::{Error, Result, log, refuse},
    files, find, icons,
    router::{Ctx, Routes},
    store::{Db, Row, Tx},
    threads,
};
use api::{
    DONE, Done, ProjectId, ThreadId, Time,
    projects::{
        Add, AddCategory, AddCategoryParams, AddParams, Added, Archive, ArchiveParams, Browse, BrowseParams, Browsed,
        Categories, CategoriesChanged, Category, CategoryParams, Drafts, Folder, Icon, IconImage, List, ListFiles,
        Look, Looked, OrderCategories, OrderParams, Project, ProjectIcon, ProjectKind, ProjectParams, RefreshIcon,
        Remove, RemoveCategory, Removed, Rename, RenameCategory, RenameCategoryParams, RenameParams,
        SetAutoArchiveMergedPr, SetAutoRemoveWorktrees, SetCategory, SetCategoryParams, SetWorktreeDefault,
        SwitchParams, Updated,
    },
    threads::ArchiveParams as ArchiveThread,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tokio::task::spawn_blocking;

const LONGEST_NAME: usize = 1024;
const LONGEST_CATEGORY: usize = 64;
/// How many files a mention offers, unless it asks for more, and at most.
const OFFERED: usize = 50;
const MOST_OFFERED: usize = 200;
/// The document that lists the categories.
pub const CATEGORIES: &str = "categories";

impl Row for Project {
    const TABLE: &'static str = "projects";
    const NAME: &'static str = "project";
    type Id = ProjectId;

    fn id(&self) -> ProjectId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.project_changed(self.id);
    }
}

pub fn routes(routes: &mut Routes) {
    // The answer says what is known of the folders. Those that changed since are told right after.
    routes.open::<List>(
        |app, _, _| {
            spawn_blocking(move || look_at_all(app));
            Ok(())
        },
        |view, _| list(view),
    );
    routes.call::<Add, _>(|ctx, asked| async move { spawn_blocking(move || add(ctx, asked, |_, _| Ok(()))).await? });
    routes.write::<Rename>(rename);
    routes.write::<Remove>(remove);
    routes.write::<Archive>(|tx, ArchiveParams { project_id, archived }| {
        let archived = archived.unwrap_or(true);
        if archived {
            not_drafts(tx, project_id)?;
        }
        edit(tx, project_id, |project| project.archived = archived.then_some(true))
    });
    routes.write::<SetWorktreeDefault>(|tx, SwitchParams { project_id, enabled }| {
        let project = tx.get::<Project>(project_id)?;
        if enabled && (!project.repository || project.kind.is_some()) {
            refuse!("{} is not a git repository: a worktree needs one.", project.name);
        }
        edit(tx, project_id, |project| project.worktree_default = Some(enabled))
    });
    routes.write::<SetAutoRemoveWorktrees>(|tx, SwitchParams { project_id, enabled }| {
        edit(tx, project_id, |project| project.auto_remove_worktrees = Some(enabled))
    });
    routes.write::<SetAutoArchiveMergedPr>(|tx, SwitchParams { project_id, enabled }| {
        edit(tx, project_id, |project| project.auto_archive_merged_pr = Some(enabled))
    });
    routes.call::<Look, _>(|ctx, ProjectParams { project_id }| async move {
        spawn_blocking(move || look_again(ctx.app, project_id)).await?
    });
    routes.call::<Browse, _>(|_, BrowseParams { path }| async move { spawn_blocking(move || browse(path)).await? });
    routes.call::<ListFiles, _>(|ctx, asked| async move {
        let project = ctx.app.read(|view| view.get::<Project>(asked.project_id))?;
        let limit = asked.limit.unwrap_or(OFFERED).clamp(1, MOST_OFFERED);
        find::files(ctx.app, project.path.into(), asked.query, limit).await
    });
    routes.call::<Drafts, _>(|ctx, _| async move { spawn_blocking(move || drafts(ctx)).await? });
    routes.read::<Icon>(|view, ProjectParams { project_id }| {
        let project = view.get::<Project>(project_id)?;
        let Some(ProjectIcon::Image { version }) = project.icon else { refuse!("{} has no image.", project.name) };
        Ok(IconImage { version, data_url: view.document(&icon(project_id))? })
    });
    routes.call::<RefreshIcon, _>(|ctx, ProjectParams { project_id }| async move {
        spawn_blocking(move || find_icon(ctx.app, project_id)).await?
    });
    routes.read::<Categories>(|view, _| view.document(CATEGORIES));
    routes.write::<AddCategory>(add_category);
    routes.write::<RenameCategory>(rename_category);
    routes.write::<RemoveCategory>(remove_category);
    routes.write::<OrderCategories>(order_categories);
    routes.write::<SetCategory>(set_category);
}

/// The archived conversations of a project: how many, how many of them are done, and when one last moved.
type PutAway = (u32, u32, Option<Time>);

/// By project, or for one of them.
fn put_away(db: &Db, one: Option<ProjectId>) -> Result<HashMap<ProjectId, PutAway>> {
    let sql = "SELECT project, count(*), count(data ->> 'doneAt'),
                      max(coalesce(data ->> 'lastUserMessageAt', data ->> 'createdAt'))
                 FROM threads WHERE archived AND parent IS NULL AND project IS NOT NULL AND (?1 IS NULL OR project = ?1)
                GROUP BY project";
    let read = |row: &rusqlite::Row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)));
    Ok(db.all(sql, [one], read)?.into_iter().collect())
}

/// The name of every project there is or was, and whether it was taken off the list.
pub fn names(db: &Db) -> Result<Vec<(ProjectId, String, bool)>> {
    let all = "SELECT id, data ->> 'name', 0 FROM projects
               UNION ALL SELECT data ->> '$.project.id', data ->> '$.project.name', 1 FROM documents
                WHERE id LIKE 'removed/%'";
    db.all(all, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
}

/// A project as the clients receive it.
fn shown(project: Project, (archived, done, last): PutAway) -> Project {
    let some = |count| Some(count).filter(|count| *count > 0);
    Project {
        // The app shows the switch only for a core that says how it stands.
        auto_archive_merged_pr: Some(project.auto_archive_merged_pr.unwrap_or(true)),
        archived_threads: some(archived),
        done_threads: some(done),
        archived_activity_at: last,
        ..project
    }
}

fn list(db: &Db) -> Result<Vec<Project>> {
    let mut away = put_away(db, None)?;
    let projects = db.rows::<Project>("ORDER BY rowid", [])?.into_iter();
    Ok(projects
        .map(|project| (away.remove(&project.id).unwrap_or_default(), project))
        .map(|(away, project)| shown(project, away))
        .collect())
}

pub fn one(db: &Db, id: ProjectId) -> Result<Option<Project>> {
    let away = put_away(db, Some(id))?.remove(&id).unwrap_or_default();
    Ok(db.find::<Project>(id)?.map(|project| shown(project, away)))
}

/// The project of a conversation, if it has one that is still on the list.
pub fn of(db: &Db, thread: &Thread) -> Result<Option<Project>> {
    Ok(thread.project_id.map(|id| db.find::<Project>(id)).transpose()?.flatten())
}

pub fn updated(db: &Db, id: ProjectId) -> Result<Option<Updated>> {
    Ok(one(db, id)?.map(Updated))
}

pub fn edit(tx: &mut Tx, id: ProjectId, change: impl FnOnce(&mut Project)) -> Result<Project> {
    tx.edit(id, change)?;
    one(tx, id)?.ok_or_else(|| Error::missing(Project::NAME, id))
}

fn look(folder: &Path) -> Looked {
    let repository = folder.ancestors().any(|folder| folder.join(".git").exists());
    // A disk that does not answer has not lost the folder.
    let missing = fs::metadata(folder).is_err_and(|error| error.kind() == ErrorKind::NotFound);
    Looked { repository, missing: missing.then_some(true) }
}

/// Looks at the folder of a project, and tells the clients when it is not as it was.
fn look_again(app: &'static App, id: ProjectId) -> Result<Looked> {
    let known = app.read(|view| view.get::<Project>(id))?;
    let looked = look(Path::new(&known.path));
    if looked != (Looked { repository: known.repository, missing: known.missing }) {
        app.write(|tx| {
            edit(tx, id, |project| (project.repository, project.missing) = (looked.repository, looked.missing))
        })?;
    }
    Ok(looked)
}

fn look_at_all(app: &'static App) {
    let looked = app
        .read(|view| view.rows::<Project>("", []))
        .and_then(|projects| projects.iter().try_for_each(|project| look_again(app, project.id).map(drop)));
    if let Err(error) = looked {
        log!("projects: {error:?}");
    }
}

/// Why a folder cannot be a project, in a form a client explains by itself.
fn unfit(path: &Path, reason: &str, why: &str) -> Error {
    let data = json!({ "field": "path", "path": path, "reason": reason, "expected": "a readable folder" });
    Error::Because(format!("{} {why}.", path.display()), data)
}

pub fn folder(path: &str) -> Result<PathBuf> {
    let folder = Path::new(path);
    if !folder.is_absolute() {
        return Err(unfit(folder, "relative", "is not a folder: projects.add.path must be an absolute path"));
    }
    // Without `..` or a slash at the end, whatever was typed.
    let folder = std::path::absolute(folder)?.components().collect::<PathBuf>();
    match fs::read_dir(&folder) {
        Ok(_) => Ok(folder),
        Err(error) => Err(match error.kind() {
            ErrorKind::NotFound => unfit(&folder, "missing", "does not exist"),
            ErrorKind::NotADirectory => unfit(&folder, "not-a-folder", "is not a folder"),
            _ => unfit(&folder, "unreadable", "cannot be read"),
        }),
    }
}

/// What a project that was taken off the list comes back with.
#[derive(Serialize, Deserialize)]
struct Away {
    project: Project,
    /// The conversations that were open.
    open: Vec<ThreadId>,
}

fn away(path: &str) -> String {
    format!("removed/{path}")
}

/// The project of a folder.
pub fn at(db: &Db, folder: &str) -> Result<Option<Project>> {
    Ok(db.rows("WHERE data ->> 'path' = ?1", [folder])?.pop())
}

/// A folder is one project however many times it is added. `also` is what goes with it, or nothing is added.
pub fn add(
    ctx: Ctx,
    AddParams { path, name }: AddParams,
    also: impl FnOnce(&mut Tx, &Project) -> Result<()>,
) -> Result<Project> {
    let folder = folder(&path)?;
    if ctx.caller.is_guest() && files::holds_logins(ctx.app, &folder) {
        let why =
            "holds logins of this machine, and a paired device does not add boite's data folder or another of those";
        return Err(unfit(&folder, "device-kept", why));
    }
    let name = name.map(|name| named(&name, LONGEST_NAME)).transpose()?;
    register(ctx, &folder, name, None, also)
}

fn register(
    ctx: Ctx,
    folder: &Path,
    name: Option<String>,
    kind: Option<ProjectKind>,
    also: impl FnOnce(&mut Tx, &Project) -> Result<()>,
) -> Result<Project> {
    let path = folder.to_string_lossy().into_owned();
    let looked = look(folder);
    let (project, new) = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        if let Some(known) = at(tx, &path)? {
            return Ok((edit(tx, known.id, |project| project.archived = None)?, false));
        }
        if let Some(Away { project, open }) = tx.document::<Option<Away>>(&away(&path))? {
            let project = Project { archived: None, repository: looked.repository, missing: None, ..project };
            tx.put(&project)?;
            tx.emit(&Added(project.clone()));
            tx.execute("DELETE FROM documents WHERE id = ?1", [away(&path)])?;
            for thread_id in open {
                if tx.find::<api::threads::Thread>(thread_id)?.is_some() {
                    threads::archive(tx, ArchiveThread { thread_id, archived: Some(false), only_if_idle: false })?;
                }
            }
            also(tx, &project)?;
            return Ok((project, false));
        }
        let folder_name = folder.file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into());
        let project = Project {
            id: ProjectId::new(),
            name: name.unwrap_or(folder_name),
            repository: looked.repository,
            path,
            created_at: tx.now,
            missing: None,
            kind,
            archived: None,
            worktree_default: None,
            auto_remove_worktrees: None,
            auto_archive_merged_pr: None,
            icon: None,
            category: None,
            archived_threads: None,
            done_threads: None,
            archived_activity_at: None,
        };
        tx.put(&project)?;
        tx.emit(&Added(project.clone()));
        also(tx, &project)?;
        Ok((project, true))
    })?;
    if new && kind.is_none() {
        // Nobody waits for it.
        spawn_blocking(move || find_icon(ctx.app, project.id).inspect_err(|error| log!("icon: {error:?}")));
    }
    Ok(project)
}

/// The project of the conversations that are about none, made when first asked for.
pub fn drafts(ctx: Ctx) -> Result<Project> {
    let Some(folder) = drafts_folder() else { refuse!("This machine has no home folder: set BOITE_DRAFTS_DIR.") };
    if let Err(error) = fs::create_dir_all(&folder) {
        refuse!("The folder of the drafts, {}, could not be made: {error}.", folder.display());
    }
    register(ctx, &folder, Some("Drafts".into()), Some(ProjectKind::Drafts), |_, _| Ok(()))
}

fn drafts_folder() -> Option<PathBuf> {
    let chosen = env::var_os("BOITE_DRAFTS_DIR").filter(|chosen| !chosen.is_empty()).map(PathBuf::from);
    let folder = chosen.or_else(|| Some(env::home_dir()?.join("Documents").join("Boite")))?;
    Some(folder.components().collect())
}

/// What the project of a folder is, when it is not like the others.
pub fn kind(path: &str) -> Option<ProjectKind> {
    drafts_folder().is_some_and(|folder| folder == Path::new(path)).then_some(ProjectKind::Drafts)
}

/// The folder a new conversation works in when nobody chose one: in the drafts, one of its own.
pub fn folder_of(project: &Project) -> Result<String> {
    if project.kind != Some(ProjectKind::Drafts) {
        return Ok(project.path.clone());
    }
    let name = String::from_utf8_lossy(&api::random::<8>("")).into_owned();
    let folder = Path::new(&project.path).join(name);
    fs::create_dir_all(&folder)?;
    Ok(folder.to_string_lossy().into())
}

/// A name as it is kept, or why it is none.
fn named(name: &str, longest: usize) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.encode_utf16().count() > longest {
        refuse!("A name has 1 to {longest} letters.");
    }
    Ok(name.into())
}

fn not_drafts(db: &Db, id: ProjectId) -> Result<Project> {
    let project = db.get::<Project>(id)?;
    if project.kind == Some(ProjectKind::Drafts) {
        refuse!("The drafts stay as they are: a conversation with no project lands there.");
    }
    Ok(project)
}

fn rename(tx: &mut Tx, RenameParams { project_id, name }: RenameParams) -> Result<Project> {
    not_drafts(tx, project_id)?;
    let name = named(&name, LONGEST_NAME)?;
    edit(tx, project_id, |project| project.name = name)
}

/// Takes a project off the list, its conversations put away. Its folder is not touched, and adding it again brings
/// all of it back.
fn remove(tx: &mut Tx, ProjectParams { project_id }: ProjectParams) -> Result<Done> {
    let project = not_drafts(tx, project_id)?;
    let open = tx.all("SELECT id FROM threads WHERE project = ?1 AND NOT archived", [project_id], |row| row.get(0))?;
    for &thread_id in &open {
        threads::archive(tx, ArchiveThread { thread_id, archived: Some(true), only_if_idle: false })?;
    }
    tx.put_document(&away(&project.path), &Away { open, project })?;
    tx.remove::<Project>(project_id)?;
    tx.emit(&Removed { project_id });
    Ok(DONE)
}

fn browse(path: Option<String>) -> Result<Browsed> {
    let home = || env::home_dir().map(|home| home.to_string_lossy().into_owned());
    let folder = folder(&path.filter(|path| !path.is_empty()).or_else(home).unwrap_or_else(|| "/".into()))?;
    let mut directories: Vec<_> = fs::read_dir(&folder)?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| Folder {
            name: entry.file_name().to_string_lossy().into(),
            path: entry.path().to_string_lossy().into(),
        })
        .collect();
    directories.sort_by_cached_key(|folder| folder.name.to_lowercase());
    let parent = folder.parent().map(|parent| parent.to_string_lossy().into());
    Ok(Browsed { path: folder.to_string_lossy().into(), parent, directories })
}

/// Where the image of a project is kept.
fn icon(project: ProjectId) -> String {
    format!("icon/{project}")
}

fn find_icon(app: &'static App, id: ProjectId) -> Result<Project> {
    let project = app.read(|view| view.get::<Project>(id))?;
    let found = icons::find(Path::new(&project.path));
    app.write(|tx| {
        let icon = match found {
            Some((found, image)) => {
                if let Some(image) = image {
                    tx.put_document(&icon(id), &image)?;
                }
                Some(found)
            }
            None => None,
        };
        if tx.get::<Project>(id)?.icon != icon {
            tx.edit(id, |project: &mut Project| project.icon = icon)?;
        }
        one(tx, id)?.ok_or_else(|| Error::missing(Project::NAME, id))
    })
}

fn categories(tx: &mut Tx, categories: Vec<Category>) -> Result<Vec<Category>> {
    tx.put_document(CATEGORIES, &categories)?;
    tx.emit(&CategoriesChanged { categories: categories.clone() });
    Ok(categories)
}

/// The category of that name, whatever its case.
pub fn same<'a>(categories: &'a [Category], name: &str) -> Option<&'a Category> {
    categories.iter().find(|category| category.name.to_lowercase() == name.to_lowercase())
}

pub fn add_category(tx: &mut Tx, AddCategoryParams { name }: AddCategoryParams) -> Result<Category> {
    let name = named(&name, LONGEST_CATEGORY)?;
    let mut all: Vec<Category> = tx.document(CATEGORIES)?;
    if let Some(known) = same(&all, &name) {
        return Ok(known.clone());
    }
    let category = Category { id: String::from_utf8_lossy(&api::random::<24>("cat_")).into(), name };
    all.push(category.clone());
    categories(tx, all)?;
    Ok(category)
}

pub fn rename_category(tx: &mut Tx, asked: RenameCategoryParams) -> Result<Category> {
    let name = named(&asked.name, LONGEST_CATEGORY)?;
    let mut all: Vec<Category> = tx.document(CATEGORIES)?;
    if let Some(taken) = same(&all, &name).filter(|taken| taken.id != asked.category_id) {
        refuse!("There is already a category {}.", taken.name);
    }
    let category = all.iter_mut().find(|category| category.id == asked.category_id);
    let category = category.ok_or_else(|| Error::missing("category", &asked.category_id))?;
    category.name = name;
    let category = category.clone();
    categories(tx, all)?;
    Ok(category)
}

/// Its projects stay, in no category.
pub fn remove_category(tx: &mut Tx, CategoryParams { category_id }: CategoryParams) -> Result<Done> {
    let mut all: Vec<Category> = tx.document(CATEGORIES)?;
    all.retain(|category| category.id != category_id);
    categories(tx, all)?;
    for project in tx.rows::<Project>("WHERE data ->> 'category' = ?1", [category_id])? {
        tx.put(&Project { category: None, ..project })?;
    }
    Ok(DONE)
}

pub fn order_categories(tx: &mut Tx, OrderParams { category_ids }: OrderParams) -> Result<Vec<Category>> {
    let mut all: Vec<Category> = tx.document(CATEGORIES)?;
    let place = |category: &Category| category_ids.iter().position(|id| *id == category.id);
    if category_ids.len() != all.len() || !all.iter().all(|category| place(category).is_some()) {
        refuse!("An order names every category once.");
    }
    all.sort_by_key(place);
    categories(tx, all)
}

pub fn set_category(tx: &mut Tx, SetCategoryParams { project_id, category_id }: SetCategoryParams) -> Result<Project> {
    if let Some(id) = &category_id
        && !tx.document::<Vec<Category>>(CATEGORIES)?.iter().any(|category| category.id == *id)
    {
        return Err(Error::missing("category", id));
    }
    edit(tx, project_id, |project| project.category = category_id)
}
