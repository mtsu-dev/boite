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
/// What the summary shows of the variables: a title, what their names have in them, and how many it names.
const KINDS: [(&str, &[&str], usize); 3] = [
    ("Colors", &["color", "bg", "surface", "accent", "ink", "border", "edge", "fg", "foreground", "muted"], 8),
    ("Radii", &["radius"], 6),
    ("Fonts", &["font"], 4),
];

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
    summary += &shown(&variables);
    let components = components(cwd);
    if !components.is_empty() {
        summary += &format!("\nComponents ({}): {}", components.len(), components.join(", "));
    }
    let tokens_css = format!("/* Extracted from project stylesheets by Boite Design */\n{}", css(&variables));
    Extracted { tokens_css, summary, sources, token_count: variables.len() }
}

/// The first variables of each kind with their values, a line for each: an agent may read no more than this.
fn shown(variables: &[(String, String)]) -> String {
    let kind = |name: &str| {
        let name = name.to_lowercase();
        KINDS.iter().position(|(_, words, _)| words.iter().any(|word| name.contains(word)))
    };
    let line = |(at, (title, _, most)): (usize, &(&str, &[&str], usize))| {
        let all = variables.iter().filter(|(name, _)| kind(name) == Some(at));
        let all: Vec<_> = all.map(|(name, value)| format!("{name}: {value}")).collect();
        let first = all[..all.len().min(*most)].join(", ");
        (!all.is_empty()).then(|| format!("\n{title} ({}): {first}", all.len()))
    };
    KINDS.iter().enumerate().filter_map(line).collect()
}

fn sheet(cwd: &Path, path: &str) -> Option<String> {
    let (found, metadata) = files::existing(cwd, path).ok()?;
    let bytes = (metadata.is_file() && metadata.len() <= HEAVIEST).then(|| fs::read(found.absolute).ok())??;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The names in the first folder that has components.
fn components(cwd: &Path) -> Vec<String> {
    let is_one = |name: &String| {
        [".svelte", ".tsx", ".jsx", ".vue"].iter().any(|end| name.ends_with(end)) && !name.contains(".test.")
    };
    let names = |folder: &&str| {
        let entries = fs::read_dir(files::existing(cwd, *folder).ok()?.0.absolute).ok()?;
        let names = entries.flatten().filter_map(|entry| entry.file_name().into_string().ok());
        Some(names.filter(is_one).collect::<Vec<_>>()).filter(|names| !names.is_empty())
    };
    let mut names = COMPONENTS.iter().find_map(names).unwrap_or_default();
    names.sort_unstable();
    names.truncate(NAMES);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_says_in_a_few_lines_how_it_looks() {
        let cwd = std::env::temp_dir().join(format!("boite-system-{}", std::process::id()));
        for folder in ["src/components/parts", "components"] {
            fs::create_dir_all(cwd.join(folder)).unwrap();
        }
        let many: String = (1..=9).map(|at| format!("--color-{at}:#00{at};")).collect();
        let sheet = format!(":root{{{many}--cardRadius:8px;--font-sans:Inter;--gap:4px}}");
        fs::write(cwd.join("app.css"), sheet).unwrap();
        fs::write(cwd.join("components/Card.tsx"), "").unwrap();
        let Extracted { summary, token_count, .. } = extract(&cwd);
        fs::remove_dir_all(cwd).unwrap();
        let colors = (1..=8).map(|at| format!("--color-{at}: #00{at}")).collect::<Vec<_>>().join(", ");
        let wanted = [
            "Extracted 12 CSS custom properties from app.css.",
            &format!("Colors (9): {colors}"),
            "Radii (1): --cardRadius: 8px",
            "Fonts (1): --font-sans: Inter",
            "Components (1): Card.tsx",
        ];
        assert_eq!((summary.lines().collect::<Vec<_>>(), token_count), (wanted.to_vec(), 12));
    }
}
