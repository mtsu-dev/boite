//! Finding a file of a project by some letters of its name.

use crate::{
    App,
    error::Result,
    git::{Git, records},
};
use api::projects::Files;
use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::task::spawn_blocking;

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

/// The files of a project that answer a query, the best first.
pub async fn files(app: &'static App, root: PathBuf, query: String, limit: usize) -> Result<Files> {
    let names = app.names.keep(root.clone(), KEPT, async { Ok(Arc::new(names(root).await?)) }).await?;
    let rank = move || {
        let words: Vec<_> = query.to_lowercase().split_whitespace().map(String::from).collect();
        let mut found: Vec<_> = names
            .files
            .iter()
            .map(|path| (Reverse(score(&words, path)), path.len(), path))
            .filter(|(score, ..)| score.0 > 0)
            .collect();
        found.sort_unstable();
        let total = found.len();
        let files = found.into_iter().take(limit).map(|(.., path)| path.clone()).collect();
        Files { files, total, capped: names.capped }
    };
    Ok(spawn_blocking(rank).await?)
}

async fn names(root: PathBuf) -> Result<Names> {
    let listed = Git::at(&root).finish(["ls-files", "--cached", "--others", "--exclude-standard", "-z"], &[]).await?;
    if !listed.status.success() {
        return Ok(spawn_blocking(move || walk(&root)).await?);
    }
    let skipped = |path: &str| path.ends_with('/') || path.split('/').any(|part| SKIPPED.contains(&part));
    let mut files =
        records(&listed.stdout).map(|path| String::from_utf8_lossy(path).into_owned()).filter(|path| !skipped(path));
    // A file in conflict is there once for each side, one after the other.
    let mut names: Vec<_> = files.by_ref().take(LISTED).collect();
    names.dedup();
    Ok(Names { files: names, capped: files.next().is_some() })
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
    let tail = tail.trim_start_matches("./");
    if tail.is_empty() || Path::new(path).is_absolute() || tail.split('/').any(|part| part == "..") {
        return vec![];
    }
    let ending = format!("/{tail}");
    let (mut level, mut read) = (vec![String::new()], 0);
    while !level.is_empty() {
        let (mut found, mut next) = (vec![], vec![]);
        for folder in level {
            for entry in fs::read_dir(root.join(&folder)).into_iter().flatten().flatten() {
                read += 1;
                if read > WALKED {
                    // The only one so far may have a twin further on.
                    return if found.len() > 1 { found } else { vec![] };
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = format!("{folder}{name}");
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() && !SKIPPED.contains(&&*name) => next.push(path + "/"),
                    Ok(kind) if kind.is_file() && format!("/{path}").ends_with(&ending) => found.push(path),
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
