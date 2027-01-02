//! Finding a file of a project by some letters of its name.

use crate::{
    error::Result,
    files::Names as Told,
    git::{Git, records},
    router::Ctx,
};
use api::projects::Files;
use host::task::spawn_blocking;
use parking_lot::Mutex;
use std::{
    cmp::Reverse,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// How many files outside a repository are looked at, and how many of a repository, whose list costs git little.
const WALKED: usize = 20_000;
const LISTED: usize = 200_000;
/// A name typed letter by letter is looked for in one list.
const KEPT: Duration = Duration::from_secs(5);
/// Nobody means a file in there.
const SKIPPED: [&str; 3] = [".git", ".boite", "node_modules"];

/// The files of a folder, and whether there are more.
#[derive(Default)]
pub struct Names {
    files: Vec<String>,
    capped: bool,
}

/// How long an answer does before the first letter of a name.
const RECENT: Duration = Duration::from_secs(60);

/// What a project answered last before the first letter of a name and when, by the folder, how many were asked for and
/// whether a device did, which is told less.
pub type Openings = Mutex<HashMap<(PathBuf, usize, bool), (Instant, Files)>>;

/// The files of a project that answer a query, the best first. Git takes its time in a large project: before the first
/// letter a [recent](RECENT) answer does, and the next one is made meanwhile, with the list the letters are looked for in.
pub async fn files(ctx: Ctx, root: PathBuf, query: String, limit: usize) -> Result<Files> {
    if !query.trim().is_empty() {
        return ranked(ctx, root, query, limit).await;
    }
    let (app, opening) = (ctx.app, (root, limit, ctx.caller.is_guest()));
    let is_there = tokio::fs::metadata(&opening.0).await.is_ok();
    let last = {
        let mut openings = app.openings.lock();
        openings.retain(|_, (at, _)| at.elapsed() < RECENT);
        openings.get(&opening).filter(|_| is_there).map(|(_, files)| files.clone())
    };
    let next = async move {
        let files = ranked(ctx, opening.0.clone(), query, limit).await?;
        app.openings.lock().insert(opening, (Instant::now(), files.clone()));
        Ok(files)
    };
    let Some(last) = last else { return next.await };
    host::task::spawn(next);
    Ok(last)
}

async fn ranked(ctx: Ctx, root: PathBuf, query: String, limit: usize) -> Result<Files> {
    let folder = root.clone();
    let names = ctx.app.names.keep(root.clone(), KEPT, async { Ok(Arc::new(names(folder, LISTED).await?)) }).await?;
    let rank = move || {
        let told = Told::of(ctx, &root)?;
        let mut is_told = told.filter();
        let words: Vec<_> = query.to_lowercase().split_whitespace().map(String::from).collect();
        let mut found: Vec<_> = names
            .files
            .iter()
            .map(|path| (Reverse(score(&words, path)), path.len(), path))
            .filter(|(score, _, path)| score.0 > 0 && is_told(path))
            .collect();
        found.sort_unstable();
        let total = found.len();
        let files = found.into_iter().take(limit).map(|(.., path)| path.clone()).collect();
        Ok(Files { files, total, capped: names.capped })
    };
    spawn_blocking(rank).await?
}

/// As many as there is room for.
async fn names(root: PathBuf, room: usize) -> Result<Names> {
    let listed = Git::at(&root).finish(["ls-files", "--cached", "--others", "--exclude-standard", "-z"], &[]).await;
    let listed = match listed {
        Ok(listed) if listed.status.success() => listed.stdout,
        Err(error) if !root.is_dir() => return Err(error),
        // Without git, or with one that takes too long, the folder is still there to be read.
        _ => vec![],
    };
    if listed.is_empty() {
        // Also a folder that a repository around it ignores whole, as one of a home folder does.
        return Ok(spawn_blocking(move || walk(&root)).await?);
    }
    let modules = tokio::fs::read_to_string(root.join(".gitmodules")).await.unwrap_or_default();
    let modules: Vec<_> = modules.lines().filter_map(module).collect();
    let is_skipped = |path: &str| path.split('/').any(|part| SKIPPED.contains(&part));
    let mut files: Vec<_> = records(&listed)
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .filter(|path| !is_skipped(path))
        .collect();
    // A file in conflict is there once for each side, one after the other.
    files.dedup();
    // Of another repository in there git names the folder only.
    let inner: Vec<_> = files.extract_if(.., |path| path.ends_with('/') || modules.contains(&path.as_str())).collect();
    let mut names = Names { files, capped: false };
    for path in inner {
        let left = room.saturating_sub(names.files.len());
        if left == 0 && (names.capped || names.files.len() > room) {
            break;
        }
        let folder = root.join(&path);
        // A worktree has a file there as a module does, and the same files as this one.
        let is_other = folder.join(".git").is_dir() || !path.ends_with('/') && folder.join(".git").is_file();
        if is_other && !folder.is_symlink() {
            let more = Box::pin(self::names(folder, left)).await?;
            let path = path.trim_end_matches('/');
            names.files.extend(more.files.iter().map(|file| format!("{path}/{file}")));
            names.capped |= more.capped;
        }
    }
    names.capped |= names.files.len() > room;
    names.files.truncate(room);
    Ok(names)
}

/// The folder a line of `.gitmodules` names.
fn module(line: &str) -> Option<&str> {
    Some(line.trim().strip_prefix("path")?.trim_start().strip_prefix('=')?.trim().trim_matches('"'))
}

/// Every file below a folder that is in no repository. Of a `.gitignore` it has at its root, the plain names count.
fn walk(root: &Path) -> Names {
    let ignore = fs::read_to_string(root.join(".gitignore")).unwrap_or_default();
    let ignored: Vec<_> = ignore.lines().map(|line| line.trim().trim_matches('/')).collect();
    let mut names = Names::default();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(&folder)).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if SKIPPED.contains(&&*name) || ignored.contains(&&*name) {
                continue;
            }
            let path = format!("{folder}{name}");
            if kind.is_dir() {
                folders.push(path + "/");
            } else if kind.is_file() {
                if names.files.len() == WALKED {
                    return Names { capped: true, ..names };
                }
                names.files.push(path);
            }
        }
    }
    names
}

/// How well a path answers: by its name first, then anywhere, then by letters in order. Its worst word counts.
fn score(words: &[String], path: &str) -> u32 {
    let path = path.to_lowercase();
    let name = path.rsplit('/').next().unwrap_or(&path);
    let one = |word: &String| match () {
        () if name == word => 100,
        () if name.starts_with(word) => 80,
        () if name.contains(word) => 60,
        () if path.contains(word) => 40,
        () if in_order(word, &path) => 20,
        () => 0,
    };
    words.iter().map(one).min().unwrap_or(1)
}

fn in_order(word: &str, path: &str) -> bool {
    let mut letters = path.chars();
    word.chars().all(|letter| letters.any(|found| found == letter))
}

/// The files a link of a message may mean: the path itself, or the shallowest ones that end with it.
pub fn locate(root: &Path, path: &str) -> Vec<String> {
    if root.join(path).exists() {
        return vec![path.into()];
    }
    let tail = path.replace('\\', "/");
    let parts: Vec<_> = tail.split('/').filter(|part| !["", "."].contains(part)).collect();
    if parts.is_empty() || Path::new(path).is_absolute() || parts.contains(&"..") {
        return vec![];
    }
    // Two names on Windows and macOS do not differ by their case alone.
    let fold = |path: String| if host::OS == "linux" { path } else { path.to_lowercase() };
    let ending = fold(format!("/{}", parts.join("/")));
    let (mut level, mut read) = (vec![String::new()], 0);
    while !level.is_empty() {
        let (mut found, mut next) = (vec![], vec![]);
        for folder in level {
            for entry in fs::read_dir(root.join(&folder)).into_iter().flatten().flatten() {
                read += 1;
                if read > WALKED {
                    // The only one so far may have a twin further on.
                    found.sort();
                    return if found.len() > 1 { found } else { vec![] };
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = format!("{folder}{name}");
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() && !SKIPPED.contains(&&*name) => next.push(path + "/"),
                    Ok(kind) if kind.is_file() && fold(format!("/{path}")).ends_with(&ending) => found.push(path),
                    _ => {}
                }
            }
        }
        if !found.is_empty() {
            found.sort();
            return found;
        }
        level = next;
    }
    vec![]
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn the_name_of_a_file_counts_most() {
        let score = |query: &str, path| score(&query.split(' ').map(String::from).collect::<Vec<_>>(), path);
        assert_eq!(score("main.rs", "src/Main.rs"), 100);
        assert_eq!(score("main", "src/main.rs"), 80);
        assert_eq!(score("ain", "src/main.rs"), 60);
        assert_eq!(score("src", "src/main.rs"), 40);
        assert_eq!(score("smn", "src/main.rs"), 20);
        assert_eq!(score("main zzz", "src/main.rs"), 0);
    }
}
