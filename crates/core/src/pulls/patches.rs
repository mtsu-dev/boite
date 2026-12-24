//! The files of a pull request, with as much of their patches as an agent or a screen can take.

mod budget;

use super::{REVIEWED, address::Address, github};
use crate::{
    App,
    error::{Result, refuse},
};
use api::pulls::{PullFile, PullFiles};
use serde_json::Value;

/// Files a page, as GitHub gives them.
const PAGE: usize = 30;
const PAGES: u32 = 100;
/// Characters of a patch read alone, and of a path.
const ALONE: usize = 100_000;
const LONGEST: usize = 2000;

pub async fn read(app: &'static App, address: &Address, page: u32, path: Option<&str>) -> Result<PullFiles> {
    if !(1..=PAGES).contains(&page) {
        refuse!("pull request files page must be between 1 and {PAGES}");
    }
    if path.is_some_and(|path| path.is_empty() || path.chars().count() > LONGEST) {
        let expected = format!("a path of 1 to {LONGEST} characters");
        refuse!({ "field": "path", "expected": expected }, "pull request file path must be a file path of the page");
    }
    let read = async { Ok(github::files(address, page, PAGE).await) };
    let found = app.pulls.files.keep((address.url(), page), REVIEWED, read).await??;
    let more = found.len() == PAGE;
    let mut files: Vec<_> = found.iter().map(file).collect();
    match path {
        Some(path) => {
            let names: Vec<_> = files.iter().map(|file| file.path.clone()).collect();
            files.retain(|file| file.path == path);
            let Some(file) = files.first_mut() else {
                let expected = if names.is_empty() { "a page with files".into() } else { names.join(", ") };
                refuse!({ "field": "path", "expected": expected }, "page {page} has no file {path}");
            };
            let patch = file.patch.take();
            file.omitted = patch.as_ref().and_then(|patch| patch.chars().count().checked_sub(ALONE)).filter(|n| *n > 0);
            file.patch = patch.map(|patch| patch.chars().take(ALONE).collect());
        }
        None => budget::fit(&mut files, page),
    }
    let truncated = more && page == PAGES || files.iter().any(|file| file.omitted.is_some());
    Ok(PullFiles { files, page, has_more: more && page < PAGES, truncated })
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
