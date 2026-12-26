//! The icons that the files of a project name: a page, the manifest of a web app, the settings of a bundle.

use crate::order;
use serde_json::Value;
use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
};

/// The longest file read for what it says.
const LONGEST: u64 = 256 << 10;
const PAGES: [&str; 4] = ["index.html", "public/index.html", "src/index.html", "web/index.html"];
const MANIFESTS: [&str; 9] = [
    "manifest.json",
    "site.webmanifest",
    "manifest.webmanifest",
    "public/manifest.json",
    "public/site.webmanifest",
    "public/manifest.webmanifest",
    "static/manifest.json",
    "static/site.webmanifest",
    "web/manifest.json",
];

/// Where they may be, the one to try first at the front.
pub(super) fn all(root: &Path) -> Vec<PathBuf> {
    let mut all = vec![];
    for page in PAGES.map(|page| root.join(page)) {
        let text = small(&page).unwrap_or_default();
        all.extend(links(&text).into_iter().flat_map(|link| named(root, page.parent().unwrap_or(root), link)));
    }
    for manifest in MANIFESTS.map(|manifest| root.join(manifest)) {
        let icons = json(&manifest).unwrap_or_default();
        let mut icons: Vec<&Value> = icons["icons"].as_array().into_iter().flatten().collect();
        order::by_key(&mut icons, |icon| Reverse(width(icon)));
        let names = icons.into_iter().filter_map(|icon| icon["src"].as_str());
        all.extend(names.flat_map(|name| named(root, manifest.parent().unwrap_or(root), name)));
    }
    let bundle = root.join("src-tauri");
    let settings = json(&bundle.join("tauri.conf.json")).unwrap_or_default();
    let icons = settings["bundle"]["icon"].as_array().into_iter().flatten().filter_map(Value::as_str);
    all.extend(icons.flat_map(|name| named(root, &bundle, name)));
    let package = json(&root.join("package.json")).unwrap_or_default();
    all.extend(package["icon"].as_str().into_iter().flat_map(|name| named(root, root, name)));
    all
}

/// A file that is not long, as text.
pub(super) fn small(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    let bytes = (metadata.is_file() && metadata.len() <= LONGEST).then(|| fs::read(path).ok())??;
    Some(String::from_utf8_lossy(&bytes).into())
}

pub(super) fn json(path: &Path) -> Option<Value> {
    serde_json::from_str(&small(path)?).ok().filter(Value::is_object)
}

/// The first of the sizes it says it has: `512x512`.
fn width(icon: &Value) -> u32 {
    let sizes = icon["sizes"].as_str().unwrap_or_default();
    sizes.split(['x', ' ']).next().and_then(|size| size.parse().ok()).unwrap_or(0)
}

/// The files that an address may mean. One that leads out of the project means none, and one from the root of the site
/// is looked for where a server has its public files.
fn named(root: &Path, base: &Path, address: &str) -> Vec<PathBuf> {
    let address = address.trim();
    if address.starts_with("//") || address.contains([':', '\\']) || address.contains("..") {
        return vec![];
    }
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let name = path.trim_start_matches('/');
    if name.is_empty() {
        return vec![];
    }
    let mut all = vec![base.join(name), root.join(name)];
    if path.starts_with('/') {
        all.extend(["public", "static", "web"].map(|public| root.join(public).join(name)));
    }
    all
}

/// The addresses of the icons of a page. The one a browser fills with a color is none.
fn links(page: &str) -> Vec<&str> {
    let small = page.to_ascii_lowercase();
    let tags = small.match_indices("<link").filter_map(|(at, _)| {
        let tag = &page[at + "<link".len()..];
        Some(&tag[..tag.find('>')?])
    });
    tags.filter(|tag| {
        let rel = attribute(tag, "rel").unwrap_or_default().to_ascii_lowercase();
        rel.split_whitespace().any(|word| matches!(word, "icon" | "apple-touch-icon")) && !rel.contains("mask-icon")
    })
    .filter_map(|tag| attribute(tag, "href"))
    .filter(|address| !address.is_empty())
    .collect()
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let small = tag.to_ascii_lowercase();
    small.match_indices(name).find_map(|(at, _)| {
        let starts = small[..at].ends_with(char::is_whitespace);
        let value = tag[at + name.len()..].trim_start().strip_prefix('=').filter(|_| starts)?.trim_start();
        match value.chars().next()? {
            quote @ ('"' | '\'') => value[1..].split_once(quote).map(|(value, _)| value),
            _ => value.split(char::is_whitespace).next(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_that_leaves_the_project_names_no_file() {
        let root = Path::new("/p");
        for out in ["../a.png", "https://example.com/a.png", "C:/a.png", "//cdn/a.png", "data:image/png;base64,AA", " "]
        {
            assert!(named(root, root, out).is_empty(), "{out}");
        }
        assert_eq!(named(root, &root.join("web"), "a.png?v=2"), [root.join("web/a.png"), root.join("a.png")]);
        assert!(named(root, root, "/a.png").contains(&root.join("static/a.png")));
    }

    #[test]
    fn a_page_names_its_icons() {
        let page = "<LINK rel='shortcut icon' href=fav.ico><link rel=\"mask-icon\" href=\"/mask.svg\">
            <link href=\"/mark.png\" rel=\"icon\"><link rel=stylesheet href=a.css><link data-href=x rel=icon>";
        assert_eq!(links(page), ["fav.ico", "/mark.png"]);
    }
}
