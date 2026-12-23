//! The files of a pull request, with as much of their patches as an agent or a screen can take.

use super::{address::Address, github};
use crate::error::{Result, refuse};
use api::pulls::{PullFile, PullFiles};
use serde_json::Value;

/// Files a page, as GitHub gives them.
const PAGE: usize = 30;
const PAGES: u32 = 100;
/// Characters of patches in a page, and in a file read alone.
const BUDGET: usize = 60_000;
const ALONE: usize = 100_000;
const FOLDERS: [&str; 4] = ["dist", "vendor", "node_modules", "__generated__"];
const LOCKS: [&str; 7] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "bun.lockb",
    "go.sum",
    "packages.lock.json",
    "yarn.lock",
];
const ENDINGS: [&str; 8] = [".lock", ".min.js", ".min.css", ".map", ".snap", ".pb.go", ".g.dart", "_pb2.py"];

pub async fn read(address: &Address, page: u32, path: Option<&str>) -> Result<PullFiles> {
    if !(1..=PAGES).contains(&page) {
        refuse!("pull request files page must be between 1 and {PAGES}");
    }
    let found = github::files(address, page, PAGE).await?;
    let more = found.len() == PAGE;
    let mut files: Vec<_> = found.iter().map(file).collect();
    match path {
        Some(path) => {
            files.retain(|file| file.path == path);
            let Some(file) = files.first_mut() else { refuse!("page {page} has no file {path}") };
            if let Some(patch) = &file.patch
                && patch.chars().count() > ALONE
            {
                cut(file, ALONE, "");
            }
        }
        None => fit(&mut files, page),
    }
    Ok(PullFiles { files, page, has_more: more && page < PAGES, truncated: more && page == PAGES })
}

fn file(found: &Value) -> PullFile {
    let text = |name: &str| found[name].as_str().map(str::to_string);
    let count = |name: &str| found[name].as_u64().unwrap_or(0) as u32;
    PullFile {
        path: text("filename").unwrap_or_default(),
        previous_path: text("previous_filename"),
        status: text("status").unwrap_or_default(),
        additions: count("additions"),
        deletions: count("deletions"),
        patch: text("patch"),
        omitted: None,
    }
}

/// Shares the budget out: what the small ones leave goes to the large ones, and what nobody wrote has none of it.
fn fit(files: &mut [PullFile], page: u32) {
    let size = |file: &PullFile| file.patch.as_ref().map_or(0, |patch| patch.chars().count());
    let mut order: Vec<_> = files.iter_mut().filter(|file| file.patch.is_some()).collect();
    order.sort_by_key(|file| if is_written(&file.path) { size(file) } else { 0 });
    let (mut left, mut waiting) = (BUDGET, order.len());
    for file in order {
        let (share, name) = (left / waiting, serde_json::json!(file.path));
        let how =
            format!("read it alone, up to {ALONE} characters, with threads.pullRequestFiles page {page} path {name}");
        if !is_written(&file.path) {
            let (more, less, size) = (file.additions, file.deletions, size(file));
            file.patch =
                Some(format!("[generated or lock file: +{more} -{less}, patch of {size} characters left out; {how}]"));
            file.omitted = Some(size);
        } else if size(file) > share {
            cut(file, share, &format!("; {how}"));
        }
        left = left.saturating_sub(size(file));
        waiting -= 1;
    }
}

/// Keeps whole lines, and a note that says so.
fn cut(file: &mut PullFile, limit: usize, how: &str) {
    let Some(patch) = &file.patch else { return };
    let size = patch.chars().count();
    let note = format!("[patch cut to fit, {size} characters in all{how}]");
    let mut room = limit.saturating_sub(note.chars().count());
    let mut kept = 0;
    for line in patch.split_inclusive('\n') {
        let Some(less) = room.checked_sub(line.chars().count()) else { break };
        (room, kept) = (less, kept + line.len());
    }
    file.omitted = Some(patch[kept..].chars().count());
    file.patch = Some(format!("{}{note}", &patch[..kept]));
}

/// Whether somebody wrote it, by its name.
fn is_written(path: &str) -> bool {
    let path = path.to_lowercase();
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let made = LOCKS.contains(&name)
        || ENDINGS.iter().any(|ending| name.ends_with(ending))
        || folders.split('/').any(|folder| FOLDERS.contains(&folder))
        || name
            .rsplit_once('.')
            .is_some_and(|(stem, _)| ["-", "_", "."].iter().any(|mark| stem.ends_with(&format!("{mark}generated"))));
    !made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_patches_stay_whole_and_large_ones_share_the_rest() {
        let of = |path: &str, lines: usize| PullFile {
            path: path.into(),
            previous_path: None,
            status: "modified".into(),
            additions: 1,
            deletions: 2,
            patch: Some("+123456789\n".repeat(lines)),
            omitted: None,
        };
        let mut files = vec![
            of("large.rs", 9000),
            of("Cargo.lock", 9000),
            of("small.rs", 100),
            of("web/dist/a.js", 1),
            of("b.rs", 4000),
        ];
        fit(&mut files, 3);
        let sizes: Vec<_> = files.iter().map(|file| file.patch.as_ref().unwrap().len()).collect();
        assert!(sizes.iter().sum::<usize>() <= BUDGET, "{sizes:?}");
        assert_eq!((files[2].omitted, sizes[2]), (None, 1100));
        assert!(sizes[0] > 28_000 && sizes[4] > 28_000, "{sizes:?}");
        let large = files[0].patch.as_ref().unwrap();
        let kept = large.find('[').unwrap();
        assert_eq!(files[0].omitted, Some(99_000 - kept));
        assert!(large.ends_with("threads.pullRequestFiles page 3 path \"large.rs\"]"), "{}", &large[kept..]);
        assert!(files[1].patch.as_ref().unwrap().starts_with("[generated or lock file: +1 -2, patch of 99000 char"));
        assert!(files[3].patch.as_ref().unwrap().starts_with('['));
    }
}
