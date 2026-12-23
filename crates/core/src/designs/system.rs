//! The style a project already has: the variables of its style sheets, and the names of its components.

use super::import::css;
use crate::{files, markup};
use api::designs::Extracted;
use std::{fs, path::Path};

/// Where the variables of a project usually are, the first to name one being right.
const STYLES: [&str; 11] = [
    "packages/ui/src/app.css",
    "src/app.css",
    "app.css",
    "src/index.css",
    "src/styles/globals.css",
    "src/styles/tokens.css",
    "styles/globals.css",
    "styles/tokens.css",
    "tokens.css",
    "src/tokens.css",
    "app/globals.css",
];
const COMPONENTS: [&str; 4] = ["packages/ui/src/components", "src/components", "components", "app/components"];
const HEAVIEST: u64 = 512 << 10;
const VARIABLES: usize = 200;
const NAMES: usize = 40;

pub fn extract(cwd: &Path) -> Extracted {
    let (mut variables, mut sources): (Vec<(String, String)>, _) = (vec![], vec![]);
    for style in STYLES {
        let Some(sheet) = sheet(cwd, style) else { continue };
        let before = variables.len();
        for (name, value) in markup::variables(&sheet) {
            if variables.len() < VARIABLES && !variables.iter().any(|(known, _)| *known == name) {
                variables.push((name, value));
            }
        }
        if variables.len() > before {
            sources.push(style.to_string());
        }
    }
    let from = if sources.is_empty() { "no project stylesheets".into() } else { sources.join(", ") };
    let mut summary = format!("Extracted {} CSS custom properties from {from}.", variables.len());
    let components = components(cwd);
    if !components.is_empty() {
        summary += &format!("\nComponents ({}): {}", components.len(), components.join(", "));
    }
    let tokens_css = format!("/* Extracted from project stylesheets by Boite Design */\n{}", css(&variables));
    Extracted { tokens_css, summary, sources, token_count: variables.len() }
}

fn sheet(cwd: &Path, path: &str) -> Option<String> {
    let (found, metadata) = files::existing(cwd, path).ok()?;
    let bytes = (metadata.is_file() && metadata.len() <= HEAVIEST).then(|| fs::read(found.absolute).ok())??;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The names in the first folder of components there is.
fn components(cwd: &Path) -> Vec<String> {
    let folder = COMPONENTS.iter().find_map(|folder| fs::read_dir(files::existing(cwd, *folder).ok()?.0.absolute).ok());
    let names = folder.into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
    let is_one = |name: &String| {
        [".svelte", ".tsx", ".jsx", ".vue"].iter().any(|end| name.ends_with(end)) && !name.contains(".test.")
    };
    let mut names: Vec<_> = names.filter(is_one).collect();
    names.sort_unstable();
    names.truncate(NAMES);
    names
}
