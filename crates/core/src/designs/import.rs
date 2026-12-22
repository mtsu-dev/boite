//! Makes a design of what was drawn elsewhere: a page, a drawing or a picture.

use super::{
    document::{self, GAP},
    folder,
};
use crate::{
    error::{Result, refuse},
    files,
    markup::{self, Tag},
};
use api::designs::{Control, Device, Document, Frame, ImportSource, Number, Origin, Tweak};
use image::ImageReader;
use std::{fs, path::Path};

const BOARDS: usize = 64;
const PICTURE: u64 = 25 << 20;
const TWEAKS: usize = 12;
/// How wide a row of frames may be.
const ROW: f64 = 4200.0;
/// The sides of a page that says none.
const SIDES: [f64; 2] = [1280.0, 800.0];
const FIGMA: &str = "Boite reads no Figma file. In Figma, export the frames as SVG or PNG, then import those.";

/// The name of a picture under `assets/`, and what is in it.
type Asset = (String, Vec<u8>);

/// A design that is not written yet, with a page for each of its frames.
pub struct Made {
    pub document: Document,
    pub tokens: String,
    pub pages: Vec<String>,
    pub assets: Vec<Asset>,
    pub tokens_found: usize,
}

/// What one frame will show.
struct Board {
    title: String,
    sides: [f64; 2],
    page: String,
}

pub fn read(cwd: &Path, source: ImportSource, title: Option<String>) -> Result<Made> {
    let (path, html, named, sides, kind) = match source {
        ImportSource::Html { path, html, title, width, height } => (path, html, title, [width, height], Origin::Html),
        ImportSource::ClaudeDesign { path, html, file_name } => {
            (path, html, file_name.map(|name| stem(&name).into()), [None; 2], Origin::ClaudeDesign)
        }
        ImportSource::FigmaClipboard { html } => match drawing(&html) {
            Some(svg) => (None, Some(framed("", svg)), None, [None; 2], Origin::FigmaClipboard),
            None => refuse!("{FIGMA}"),
        },
        ImportSource::FigmaFile {} | ImportSource::FigmaApi {} => refuse!("{FIGMA}"),
    };
    let (html, asset) = match (html, &path) {
        (Some(html), _) => (html, None),
        (None, Some(path)) => page(cwd, path)?,
        (None, None) => refuse!("Give the page to import, or its path."),
    };
    let name = path.as_deref().map(|path| stem(path).to_string());
    let title = [title, named, name, markup::title(&html)].into_iter().flatten().map(|title| title.trim().to_string());
    let title = title.into_iter().find(|title| !title.is_empty()).unwrap_or_else(|| "HTML Design".into());

    let mut boards = boards(&html, &title);
    if boards.is_empty() {
        boards.push(Board {
            title: markup::title(&html).unwrap_or(title.clone()),
            sides: whole(&html),
            page: html.clone(),
        });
    }
    for board in &mut boards {
        for (side, asked) in board.sides.iter_mut().zip(sides) {
            *side = asked.map_or(*side, |asked| asked.0);
        }
    }
    let variables = markup::variables(&styles(&html).concat());
    let document = Document { tweaks: tweaks(&variables), frames: lay(&boards), ..document::new(title, kind, path) };
    let pages = boards.into_iter().map(|board| board.page).collect();
    let (tokens, tokens_found) = (css(&variables), variables.len());
    Ok(Made { document, tokens, pages, assets: asset.into_iter().collect(), tokens_found })
}

/// The page of a file, and the file itself when the page only shows it.
fn page(cwd: &Path, path: &str) -> Result<(String, Option<Asset>)> {
    let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension).to_lowercase();
    match extension.as_str() {
        "html" | "htm" => return Ok((folder::text(cwd, path)?, None)),
        "svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" => {}
        "fig" => refuse!("{FIGMA}"),
        "zip" => refuse!("Boite does not open archives: unpack it, then import its page."),
        _ => refuse!("A design is made from an HTML page, an SVG or a picture, and {path} is none of them."),
    }
    let (found, metadata) = files::existing(cwd, path)?;
    if !metadata.is_file() || metadata.len() > PICTURE {
        refuse!("{path} is not a picture of 25 MB at the most.");
    }
    let bytes = fs::read(&found.absolute)?;
    let [width, height] = if extension == "svg" {
        let svg = String::from_utf8_lossy(&bytes);
        let sides = markup::tags(&svg).iter().find(|tag| tag.name == "svg").map(|tag| drawn(&svg, tag));
        let Some(sides) = sides else { refuse!("{path} is not an SVG.") };
        sides
    } else {
        match ImageReader::open(&found.absolute)?.with_guessed_format()?.into_dimensions() {
            Ok((width, height)) => [width.into(), height.into()],
            Err(_) => refuse!("{path} is not a picture that Boite can read."),
        }
    };
    let name = format!("{}.{extension}", document::slug(stem(path)));
    // The sides are those of the page too, where they are read again for its frame.
    let picture = format!(
        r#"<meta name="viewport" content="width={width}, height={height}"><style>body {{ margin: 0 }} img {{ display: block; width: 100% }}</style>"#
    );
    Ok((framed(&picture, &format!(r#"<img src="../assets/{name}" alt="">"#)), Some((name, bytes))))
}

fn framed(head: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><link rel=\"stylesheet\" href=\"../tokens.css\">{head}\
         </head><body>{body}</body></html>\n"
    )
}

/// The elements that say they are a screen each, without those inside another.
fn boards(page: &str, title: &str) -> Vec<Board> {
    let tags = markup::tags(page);
    let head: String = styles(page).iter().map(|css| format!("<style>{css}</style>")).collect();
    let (mut boards, mut after) = (vec![], 0);
    for (index, tag) in tags.iter().enumerate() {
        if tag.at.start < after || boards.len() == BOARDS || !is_board(page, tag) {
            continue;
        }
        let Some(end) = closing(&tags[index..]) else { continue };
        after = end.at.end;
        let named = ["data-title", "data-artboard", "data-name", "aria-label"];
        let named = named.iter().filter_map(|name| tag.value(page, name)).find(|name| !name.is_empty());
        boards.push(Board {
            title: named.map_or_else(|| format!("{title} {}", boards.len() + 1), Into::into),
            sides: [("width", SIDES[0]), ("height", SIDES[1])]
                .map(|(name, usual)| side(page, tag, name).unwrap_or(usual)),
            page: framed(&head, &page[tag.at.end..end.at.start]),
        });
    }
    boards
}

fn is_board(page: &str, tag: &Tag) -> bool {
    let classes = tag.value(page, "class").unwrap_or_default();
    matches!(tag.name.as_str(), "section" | "article" | "div")
        && (["data-artboard", "data-frame"].iter().any(|name| tag.value(page, name).is_some())
            || classes.split_whitespace().any(|class| matches!(class, "artboard" | "slide" | "design-frame")))
}

/// The tag that closes the first one.
fn closing(tags: &[Tag]) -> Option<&Tag> {
    let mut depth = 0;
    tags.iter().find(|tag| {
        if tag.name == tags[0].name {
            depth += 1;
        } else if tag.name.strip_prefix('/') == Some(&tags[0].name) {
            depth -= 1;
        }
        depth == 0
    })
}

fn side(page: &str, tag: &Tag, name: &str) -> Option<f64> {
    let styled = || {
        let mut rules = tag.value(page, "style")?.split(';').filter_map(|rule| rule.split_once(':'));
        rules.find(|(of, _)| of.trim() == name).and_then(|(_, value)| value.trim().strip_suffix("px"))
    };
    pixels(tag.value(page, &format!("data-{name}")).or_else(styled)?)
}

fn pixels(length: &str) -> Option<f64> {
    length.trim().trim_end_matches("px").parse().ok().filter(|length: &f64| length.is_finite() && *length > 0.0)
}

/// The sides a page gives its viewport.
fn whole(page: &str) -> [f64; 2] {
    let tags = markup::tags(page);
    let viewport = tags.iter().filter(|tag| tag.name == "meta" && tag.value(page, "name") == Some("viewport"));
    let content = viewport.filter_map(|tag| tag.value(page, "content")).next().unwrap_or_default();
    let said = |name| content.split(',').filter_map(|rule| rule.split_once('=')).find(|(of, _)| of.trim() == name);
    let [width, height] = ["width", "height"].map(|name| said(name).and_then(|(_, length)| pixels(length)));
    let svg = || tags.iter().find(|tag| tag.name == "svg" && page[..tag.at.start].trim_end().ends_with("<body>"));
    match (width, svg()) {
        (None, Some(tag)) => drawn(page, tag),
        _ => [width.unwrap_or(SIDES[0]), height.unwrap_or(SIDES[1])],
    }
}

/// The sides of an SVG: those it says, or those of its box.
fn drawn(page: &str, svg: &Tag) -> [f64; 2] {
    let corners = svg.value(page, "viewbox").unwrap_or_default().split([' ', ',']).filter(|corner| !corner.is_empty());
    let corners: Vec<_> = corners.skip(2).map(pixels).collect();
    let side = |name, index: usize| svg.value(page, name).and_then(pixels).or_else(|| *corners.get(index)?);
    [side("width", 0).unwrap_or(SIDES[0]), side("height", 1).unwrap_or(SIDES[1])]
}

/// The first drawing of what was copied.
fn drawing(html: &str) -> Option<&str> {
    let tags = markup::tags(html);
    let first = tags.iter().position(|tag| tag.name == "svg")?;
    Some(&html[tags[first].at.start..closing(&tags[first..])?.at.end])
}

fn styles(page: &str) -> Vec<&str> {
    markup::tags(page).into_iter().filter(|tag| tag.name == "style").map(|tag| &page[tag.body]).collect()
}

/// Side by side, a row under the other.
fn lay(boards: &[Board]) -> Vec<Frame> {
    let (mut x, mut y, mut tallest) = (0.0, 0.0, 0.0_f64);
    let place = |(index, board): (usize, &Board)| {
        let id: String = document::slug(&board.title).chars().take(40).collect();
        let [width, height] = board.sides.map(Number);
        let frame = document::frame(
            format!("{id}-{}", index + 1),
            board.title.chars().take(document::TITLE).collect(),
            width,
            height,
        );
        if x > 0.0 && x + frame.width.0 > ROW {
            (x, y, tallest) = (0.0, y + tallest + GAP, 0.0);
        }
        let device = match frame.width.0 {
            ..=460.0 => Device::Mobile,
            ..=960.0 => Device::Tablet,
            _ => Device::Desktop,
        };
        let frame = Frame { x: Number(x), y: Number(y), device: Some(device), ..frame };
        x += frame.width.0 + GAP;
        tallest = tallest.max(frame.height.0);
        frame
    };
    boards.iter().enumerate().map(place).collect()
}

/// Variables as a style.
pub fn css(variables: &[(String, String)]) -> String {
    let rules: String = variables.iter().map(|(name, value)| format!("  {name}: {value};\n")).collect();
    format!(":root {{\n{rules}}}\n")
}

/// A control for each variable that is a color or a length.
pub fn tweaks(variables: &[(String, String)]) -> Vec<Tweak> {
    variables.iter().filter_map(|(name, value)| tweak(name, value)).take(TWEAKS).collect()
}

fn tweak(variable: &str, value: &str) -> Option<Tweak> {
    let name = variable.trim_start_matches("--");
    let is_color = value.strip_prefix('#').is_some_and(|hex| hex.bytes().all(|digit| digit.is_ascii_hexdigit()));
    let is_length = ["radius", "gap", "space", "pad", "font", "size"].iter().any(|word| name.contains(word));
    let length = || {
        let unit = ["rem", "px"].into_iter().find(|unit| value.ends_with(unit))?;
        Some((unit, value.strip_suffix(unit)?.parse::<f64>().ok().filter(|length| length.is_finite())?))
    };
    let (kind, range) = match length().filter(|_| is_length) {
        Some(range) => (Control::Range, Some(range)),
        None if is_color => (Control::Color, None),
        None => return None,
    };
    let steps = range.map(|(unit, length)| {
        let (least, step) = if unit == "px" { (32.0, 1.0) } else { (4.0, 0.125) };
        (Number((length * 2.0).ceil().max(least)), Number(step), unit.to_string())
    });
    let short = ["figma-", "color-", "radius-", "space-"].iter().find_map(|start| name.strip_prefix(start));
    let label = short.unwrap_or(name).replace(['-', '_'], " ");
    let label = label.chars().take(1).flat_map(char::to_uppercase).chain(label.chars().skip(1)).take(60).collect();
    Some(Tweak {
        id: format!("tw_{name}").chars().take(48).collect(),
        label,
        variable: variable.into(),
        kind,
        value: value.into(),
        min: range.map(|_| Number(0.0)),
        max: steps.as_ref().map(|(most, ..)| *most),
        step: steps.as_ref().map(|(_, step, _)| *step),
        unit: steps.map(|(.., unit)| unit),
        options: None,
    })
}

/// The name of a file without its folder and its type.
fn stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}
