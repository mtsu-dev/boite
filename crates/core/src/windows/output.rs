//! Where the picture of a window goes: a new file, and never one outside of what the conversation works on.

use crate::{
    App,
    error::{Error, Result, log, refuse},
};
use api::{ThreadId, Time, projects::Project, threads::Thread};
use std::{
    fs,
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
};

/// The folder of the pictures that nobody gave a place. It goes with its conversation.
fn own(app: &App, thread: ThreadId) -> PathBuf {
    app.dir.join("captures").join(thread.to_string())
}

/// The file a picture is asked for in, wherever links lead. Nothing is written yet.
pub fn place(app: &'static App, thread: &Thread, asked: Option<&Path>) -> Result<PathBuf> {
    let own = own(app, thread.id);
    host::private_folder(&own)?;
    let Some(asked) = asked else {
        let letters = api::random::<6>("");
        return Ok(own.canonicalize()?.join(format!(
            "window-{}-{}.png",
            Time::now().0,
            String::from_utf8_lossy(&letters)
        )));
    };
    let is_png = asked.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("png"));
    let (true, true, Some(folder), Some(name)) = (asked.is_absolute(), is_png, asked.parent(), asked.file_name())
    else {
        return Err(Error::Invalid("output: expected the absolute path of a new .png file".into()));
    };
    let Ok(folder) = folder.canonicalize() else {
        refuse!("There is no folder {} to write the picture in.", folder.display());
    };
    let project = thread.project_id.map(|project| app.read(|view| view.get::<Project>(project))).transpose()?;
    let mut roots = vec![own, PathBuf::from(&thread.cwd)];
    roots.extend(project.map(|project| PathBuf::from(project.path)));
    if !roots.iter().filter_map(|root| root.canonicalize().ok()).any(|root| folder.starts_with(root)) {
        refuse!(
            "A picture is written in the folder of the conversation or in its project, not in {}.",
            folder.display()
        );
    }
    Ok(folder.join(name))
}

/// A person may have taken minutes to allow it: a folder that leads elsewhere since is refused.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().unwrap_or(path);
    if folder.canonicalize().ok().as_deref() != Some(folder) {
        refuse!("{} is not what it was when the picture was asked for. Ask again.", folder.display());
    }
    match fs::File::create_new(path).and_then(|mut file| file.write_all(bytes)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            refuse!("{} is there already. Name a new file.", path.display())
        }
        Err(error) => refuse!("The picture cannot be written to {}: {error}.", path.display()),
    }
}

pub fn erase(app: &'static App, thread: ThreadId) {
    let folder = own(app, thread);
    if folder.exists()
        && let Err(error) = fs::remove_dir_all(folder)
    {
        log!("the pictures of windows of {thread} stay: {error}");
    }
}
