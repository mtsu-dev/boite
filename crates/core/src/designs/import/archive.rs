//! An archive of Claude Design: pages, their styles, and the pictures and fonts that they name.

use super::{Asset, Drawn, boards};
use crate::{
    error::{Result, refuse},
    markup, words,
};
use std::collections::HashMap;

/// What a page can name.
const NAMED: [&str; 9] = ["png", "jpg", "jpeg", "webp", "gif", "svg", "avif", "woff", "woff2"];
/// A longer name is none.
const NAME: usize = 512;

pub fn read(files: Vec<(String, Vec<u8>)>) -> Result<Drawn> {
    let mut drawn = Drawn::default();
    let (mut pages, mut style, mut places) = (vec![], String::new(), Places::default());
    for (name, bytes) in files {
        if name.starts_with("__MACOSX/") || name.ends_with(".DS_Store") {
            continue;
        }
        match &*words::extension(&name) {
            "html" | "htm" => pages.push((name, String::from_utf8_lossy(&bytes).into_owned())),
            "css" => style = style + &String::from_utf8_lossy(&bytes) + "\n",
            kind if NAMED.contains(&kind) => {
                let kept = free(&drawn.assets, &name);
                if kept != flat(&name) {
                    drawn.warnings.push(format!("Renamed colliding asset \"{name}\" to \"assets/{kept}\"."));
                }
                let bare = name.rsplit('/').next().unwrap_or(&name).to_string();
                places.bare.entry(bare).and_modify(|place| *place = None).or_insert_with(|| Some(kept.clone()));
                places.whole.insert(name, kept.clone());
                drawn.assets.push((kept, bytes));
            }
            _ => {}
        }
    }
    if pages.is_empty() {
        refuse!({ "says": "import-archive-page" }, "The archive has no .html page to import.");
    }
    let mut sheets = style.clone();
    for (name, page) in pages {
        let page = led(&page, &places);
        sheets.extend(boards::styles(&page));
        drawn.boards.extend(boards::of(&page, super::stem(&name)));
    }
    (drawn.variables, drawn.style) = (markup::variables(&sheets), style);
    Ok(drawn)
}

/// Where each file is put.
#[derive(Default)]
struct Places {
    whole: HashMap<String, String>,
    /// A page may leave the folder out. A name that two of them have is that of none.
    bare: HashMap<String, Option<String>>,
}

/// The name of a file without the folders it is in.
fn flat(name: &str) -> String {
    let parts = name.split(['/', '\\']).filter(|part| !matches!(*part, "" | "." | ".."));
    let plain = |letter: char| if letter.is_ascii_alphanumeric() || "._-".contains(letter) { letter } else { '-' };
    parts.map(|part| part.chars().map(plain).collect::<String>()).collect::<Vec<_>>().join("-")
}

/// The same, or the next one that no other has.
fn free(assets: &[Asset], name: &str) -> String {
    let name = flat(name);
    let (stem, kind) = name.rsplit_once('.').unwrap_or((&name, ""));
    let next = (2..).map(|next| format!("{stem}-{next}.{kind}"));
    let mut names = std::iter::once(name.clone()).chain(next);
    names.find(|name| !assets.iter().any(|(known, _)| known == name)).expect("there is always a next one")
}

/// A page that names each file where it is now.
fn led(page: &str, places: &Places) -> String {
    let (mut led, mut rest) = (String::with_capacity(page.len()), page);
    while let Some(at) = rest.find(['"', '\'', '(', '=']) {
        let (before, after) = rest.split_at(at + 1);
        led += before;
        rest = after;
        let ends = |letter: char| match before.as_bytes()[at] {
            b'(' => letter == ')',
            b'=' => letter == '>' || letter.is_ascii_whitespace(),
            quote => letter == char::from(quote),
        };
        let named = after.char_indices().take(NAME).find(|(_, letter)| ends(*letter)).map(|(end, _)| &after[..end]);
        let Some(named) = named else { continue };
        let mut name = named;
        while let Some(inner) = name.strip_prefix("./").or_else(|| name.strip_prefix("../")) {
            name = inner;
        }
        if let Some(place) = places.whole.get(name).or_else(|| places.bare.get(name)?.as_ref()) {
            led = led + "../assets/" + place;
            rest = &after[named.len()..];
        }
    }
    led + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_names_its_files_where_they_are_put() {
        let page = r#"<img src="./img/a b.png"><img src=logo.png><i style="background: url(../img/logo.png)"></i>
            <a href="logo.png.html">logo.png</a><img src='two.png'>"#;
        let files = ["img/a b.png", "img/logo.png", "a/two.png", "b/two.png", "a-two.png"];
        let mut files: Vec<_> = files.iter().map(|name| (name.to_string(), vec![1])).collect();
        files.push(("home.html".into(), page.into()));
        files.push(("main.css".into(), b":root { --gap: 4px }".into()));
        let read = read(files).unwrap();
        let wanted = r#"<img src="../assets/img-a-b.png"><img src=../assets/img-logo.png><i style="background: url(../assets/img-logo.png)"></i>
            <a href="logo.png.html">logo.png</a><img src='two.png'>"#;
        assert_eq!(read.boards[0].page, wanted);
        assert_eq!(read.assets.last().unwrap().0, "a-two-2.png");
        assert_eq!((read.warnings.len(), read.variables.len()), (1, 1));
    }
}
