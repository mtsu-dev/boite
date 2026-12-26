//! Makes a design of what was drawn elsewhere: a page, a drawing, a picture, what Claude Design exports, and Figma.

mod archive;
mod boards;
mod draw;
mod figma;
mod kiwi;
mod tokens;

pub use tokens::{css, tweaks};

use super::document;
use crate::{
    attachments,
    error::{Result, refuse},
    files, markup, words,
};
use api::designs::{Document, ImportSource, Origin};
use base64::prelude::*;
use boards::{Board, SIDES, framed};
use figma::Fetched;
use std::{fs, path::Path};

/// What is imported at once, packed or not.
const LARGEST: u64 = 25 << 20;

/// The name of a picture or a font under `assets/`, and what is in it.
type Asset = (String, Vec<u8>);

/// A design that is not written yet, with a page for each of its frames.
pub struct Made {
    pub document: Document,
    pub tokens: String,
    pub pages: Vec<String>,
    pub assets: Vec<Asset>,
    pub tokens_found: usize,
    pub warnings: Vec<String>,
}

/// What was read of a source.
#[derive(Default)]
pub struct Drawn {
    /// Where it comes from, for the document.
    origin: Option<String>,
    /// The name it has there.
    name: Option<String>,
    boards: Vec<Board>,
    variables: Vec<(String, String)>,
    /// A style that goes with the variables.
    style: String,
    assets: Vec<Asset>,
    warnings: Vec<String>,
}

/// What a source has on another machine.
pub async fn fetch(source: &ImportSource) -> Result<Option<Fetched>> {
    let ImportSource::FigmaApi { url, token } = source else { return Ok(None) };
    figma::fetch(url, token.as_deref()).await.map(Some)
}

pub fn read(cwd: &Path, source: ImportSource, fetched: Option<Fetched>, title: Option<String>) -> Result<Made> {
    let (kind, usual, drawn) = match source {
        ImportSource::Html { path, html, title: named, width, height } => {
            let mut drawn = page(cwd, path, html, title.as_deref().or(named.as_deref()))?;
            for board in &mut drawn.boards {
                let asked = [width, height].map(|side| side.map(|side| side.0));
                board.sides = [asked[0].unwrap_or(board.sides[0]), asked[1].unwrap_or(board.sides[1])];
            }
            (Origin::Html, "HTML Design", drawn)
        }
        ImportSource::ClaudeDesign { path, html, zip_base64, file_name } => {
            let named = title.as_deref().or(file_name.as_deref().map(stem));
            let archive = match (&path, zip_base64) {
                (Some(path), _) if words::extension(path) == "zip" => Some(file(cwd, path)?),
                (None, Some(packed)) => Some(unpacked(&packed)?),
                _ => None,
            };
            let mut drawn = match archive {
                Some(archive) => archive::read(figma::opened(&archive)?)?,
                None => page(cwd, path.clone(), html, named)?,
            };
            drawn.origin = file_name.clone().or(path);
            (Origin::ClaudeDesign, "Claude Design Import", drawn)
        }
        ImportSource::FigmaFile { path, bytes_base64, file_name } => {
            let bytes = match (&path, bytes_base64) {
                (Some(path), _) => file(cwd, path)?,
                (None, Some(packed)) => unpacked(&packed)?,
                (None, None) => refuse!(
                    { "says": "import-figma-file" },
                    "Give the file of Figma to import, or its path."
                ),
            };
            (Origin::FigmaFile, "Figma Import", figma::file(bytes, path.or(file_name))?)
        }
        ImportSource::FigmaApi { .. } => {
            (Origin::FigmaApi, "Figma Import", fetched.expect("it is fetched before it is read").drawn()?)
        }
        ImportSource::FigmaClipboard { html } => (Origin::FigmaClipboard, "Figma Paste", pasted(html)?),
    };
    let named =
        title.into_iter().chain(drawn.name.clone()).chain(drawn.origin.as_deref().map(|path| stem(path).into()));
    let title = named.map(|title| title.trim().to_string()).find(|title| !title.is_empty());
    made(kind, title.unwrap_or_else(|| usual.into()), drawn)
}

fn made(kind: Origin, title: String, mut drawn: Drawn) -> Result<Made> {
    boards::fit(&mut drawn.boards, &mut drawn.warnings)?;
    let Drawn { origin, boards, variables, style, assets, warnings, .. } = drawn;
    let document = document::new(title, kind, origin);
    let document = Document { tweaks: tweaks(&variables), frames: boards::lay(&boards), ..document };
    let mut tokens = css(&variables);
    if !style.is_empty() {
        tokens = tokens + "\n" + &style;
    }
    let pages = boards.into_iter().map(|board| board.page).collect();
    Ok(Made { document, tokens, pages, assets, tokens_found: variables.len(), warnings })
}

/// A page and its screens, or a picture as the page that shows it. A `name` that was given goes before those it has.
fn page(cwd: &Path, path: Option<String>, html: Option<String>, name: Option<&str>) -> Result<Drawn> {
    let (html, asset) = match (html, &path) {
        (_, Some(path)) => match &*words::extension(path) {
            "html" | "htm" => (String::from_utf8_lossy(&file(cwd, path)?).into_owned(), None),
            kind @ ("svg" | "png" | "jpg" | "jpeg" | "gif" | "webp") => {
                let (html, asset) = picture(path, kind, file(cwd, path)?)?;
                (html, Some(asset))
            }
            _ => refuse!(
                { "says": "import-kind", "path": path },
                "A design is made from an HTML page, an SVG, a picture, a .fig or a .zip, and {path} is none of them."
            ),
        },
        (Some(html), None) if !html.trim().is_empty() => (html, None),
        _ => refuse!({ "says": "import-page" }, "Give the page to import, or its path."),
    };
    let given = name.map(str::trim).filter(|name| !name.is_empty()).map(String::from);
    let name = given.or_else(|| path.as_deref().map(|path| stem(path).into())).or_else(|| markup::title(&html));
    let boards = boards::of(&html, name.as_deref().unwrap_or("HTML Design"));
    let variables = markup::variables(&boards::styles(&html).concat());
    Ok(Drawn { origin: path, name, boards, variables, assets: asset.into_iter().collect(), ..Drawn::default() })
}

/// The page that shows a picture, and the picture under a name that no page has to escape.
fn picture(path: &str, kind: &str, bytes: Vec<u8>) -> Result<(String, Asset)> {
    let sides = if kind == "svg" {
        boards::sides(&String::from_utf8_lossy(&bytes))
    } else {
        let read = attachments::reader(&bytes)?.into_dimensions();
        read.ok().map(|(width, height)| [width.into(), height.into()])
    };
    let Some([width, height]) = sides else {
        refuse!({ "says": "import-picture", "path": path }, "{path} is not a picture that Boite can read.")
    };
    let name = format!("{}.{kind}", document::slug(stem(path)));
    // The sides are those of the page too, where they are read again for its frame.
    let head = format!(
        r#"<meta name="viewport" content="width={width}, height={height}"><style>body {{ margin: 0 }} img {{ display: block; width: 100% }}</style>"#
    );
    Ok((framed(&head, &format!(r#"<img src="../assets/{name}" alt="">"#)), (name, bytes)))
}

/// What was copied in Figma: its frames, or else the drawing or the page beside them.
fn pasted(html: String) -> Result<Drawn> {
    if html.trim().is_empty() {
        refuse!({ "says": "import-nothing" }, "Nothing was pasted.");
    }
    let mut warnings = vec![];
    match figma::copied(&html) {
        Some(Ok(drawn)) => return Ok(drawn),
        Some(Err(error)) => {
            warnings.push(format!("Figma clipboard binary decode fell back to HTML/SVG: {error}."));
        }
        None => {}
    }
    let html = boards::drawing(&html).map(|svg| framed("", svg)).unwrap_or(html);
    let boards = boards::of(&html, "Figma Paste");
    let variables = markup::variables(&boards::styles(&html).concat());
    let (name, origin) = (Some("Figma Paste".into()), Some("clipboard".into()));
    Ok(Drawn { name, origin, boards, variables, warnings, ..Drawn::default() })
}

/// What is in a file of the conversation.
fn file(cwd: &Path, path: &str) -> Result<Vec<u8>> {
    let (found, metadata) = files::existing(cwd, path)?;
    if !metadata.is_file() || metadata.len() > LARGEST {
        refuse!(
            { "says": "import-size", "path": path, "max": LARGEST >> 20 },
            "{path} is not a file of {} MB at the most.",
            LARGEST >> 20
        );
    }
    Ok(fs::read(found.absolute)?)
}

/// What somebody chose in a window, which sends it as text.
fn unpacked(text: &str) -> Result<Vec<u8>> {
    let text = text.strip_prefix("data:").and_then(|url| url.split_once(',')).map_or(text, |(_, text)| text);
    let text: String = text.split_ascii_whitespace().collect();
    match BASE64_STANDARD.decode(text) {
        Ok(bytes) if bytes.is_empty() => refuse!({ "says": "import-empty" }, "The file is empty."),
        Ok(bytes) if bytes.len() as u64 > LARGEST => refuse!(
            { "says": "import-large", "max": LARGEST >> 20 },
            "The file is over {} MB.",
            LARGEST >> 20
        ),
        Ok(bytes) => Ok(bytes),
        Err(error) => refuse!(
            { "says": "import-cut", "error": error.to_string() },
            "The file did not arrive whole: {error}."
        ),
    }
}

/// The name of a file without its folder and its type.
fn stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}
