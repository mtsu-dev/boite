//! The screens of a page, and their place on the canvas.

use crate::{
    designs::document::{self, GAP},
    error::{Result, refuse},
    markup::{self, Tag},
    words,
};
use api::designs::{Device, Frame, Number, PAGE};

/// How many frames a design has at the most.
const MOST: usize = 64;
/// How wide a row of frames may be.
const ROW: f64 = 4200.0;
/// The sides of a page that says none.
pub const SIDES: [f64; 2] = [1280.0, 800.0];

/// What one frame will show.
pub struct Board {
    pub title: String,
    pub sides: [f64; 2],
    pub page: String,
}

/// The screens of a page, or all of it when it names none.
pub fn of(page: &str, title: &str) -> Vec<Board> {
    let boards = named(page, title);
    if !boards.is_empty() {
        return boards;
    }
    let title = markup::title(page).unwrap_or_else(|| title.into());
    vec![Board { title, sides: whole(page), page: page.into() }]
}

/// The elements that say they are a screen each, without those inside another.
fn named(page: &str, title: &str) -> Vec<Board> {
    let tags = markup::tags(page);
    let head: String = styles(page).iter().map(|css| format!("<style>{css}</style>")).collect();
    let (mut boards, mut after) = (vec![], 0);
    for (index, tag) in tags.iter().enumerate() {
        if tag.at.start < after || boards.len() == MOST || !is_board(page, tag) {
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

pub fn framed(head: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><link rel=\"stylesheet\" href=\"../tokens.css\">{head}\
         </head><body>{body}</body></html>\n"
    )
}

fn is_board(page: &str, tag: &Tag) -> bool {
    let classes = tag.value(page, "class").unwrap_or_default().to_lowercase();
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

/// The sides of the first SVG there is.
pub fn sides(svg: &str) -> Option<[f64; 2]> {
    markup::tags(svg).iter().find(|tag| tag.name == "svg").map(|tag| drawn(svg, tag))
}

/// The sides of an SVG: those it says, or those of its box.
fn drawn(page: &str, svg: &Tag) -> [f64; 2] {
    let corners = svg.value(page, "viewbox").unwrap_or_default().split([' ', ',']).filter(|corner| !corner.is_empty());
    let corners: Vec<_> = corners.skip(2).map(pixels).collect();
    let side = |name, index: usize| svg.value(page, name).and_then(pixels).or_else(|| *corners.get(index)?);
    [side("width", 0).unwrap_or(SIDES[0]), side("height", 1).unwrap_or(SIDES[1])]
}

/// The first drawing of what was copied.
pub fn drawing(html: &str) -> Option<&str> {
    let tags = markup::tags(html);
    let first = tags.iter().position(|tag| tag.name == "svg")?;
    Some(&html[tags[first].at.start..closing(&tags[first..])?.at.end])
}

pub fn styles(page: &str) -> Vec<&str> {
    markup::tags(page).into_iter().filter(|tag| tag.name == "style").map(|tag| &page[tag.body]).collect()
}

/// Leaves out what a design cannot have, and says so. One screen alone has to fit.
pub fn fit(boards: &mut Vec<Board>, warnings: &mut Vec<String>) -> Result<()> {
    let all = boards.len();
    if all > MOST {
        warnings.push(format!("Imported the first {MOST} of {all} frames."));
        boards.truncate(MOST);
    }
    boards.retain(|board| {
        let fits = board.page.len() as u64 <= PAGE;
        if !fits {
            let title = words::start(&board.title, 80);
            warnings.push(format!("Skipped frame \"{title}\" because its HTML exceeds {} KB.", PAGE >> 10));
        }
        fits
    });
    if boards.is_empty() {
        refuse!(
            { "says": "import-frames-large" },
            "A frame of a design is at most 1 MB of HTML, and what is imported has none that fits."
        );
    }
    Ok(())
}

/// Side by side, a row under the other.
pub fn lay(boards: &[Board]) -> Vec<Frame> {
    let (mut x, mut y, mut tallest) = (0.0, 0.0, 0.0_f64);
    let place = |(index, board): (usize, &Board)| {
        let id = words::start(&document::slug(&board.title), 40);
        let [width, height] = board.sides.map(Number);
        let frame =
            document::frame(format!("{id}-{}", index + 1), words::start(&board.title, document::TITLE), width, height);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_says_that_it_is_one_with_a_name_or_without() {
        let page = "<section data-artboard>a</section><div class=\"wide Artboard\">b</div>\
                    <article data-frame='Home'>c</article><div data-width=9>d</div>";
        let boards = of(page, "Plan");
        let titles: Vec<_> = boards.iter().map(|board| &*board.title).collect();
        assert_eq!(titles, ["Plan 1", "Plan 2", "Plan 3"]);
        assert!(boards[0].page.contains("<body>a</body>"));
    }
}
