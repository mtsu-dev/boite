//! Draws what Figma holds as pages: boxes that flow, letters, pictures. The colors and fonts become variables that all
//! the pages share.

use super::{Drawn, boards::Board, figma::Node};
use std::collections::HashMap;

const LETTERS: f64 = 14.0;
/// Letters from this size on are a heading.
const HEADING: f64 = 24.0;
/// No child of a flow is asked to be wider than this at the least.
const LEAST: f64 = 64.0;

/// What the pages share so far.
#[derive(Default)]
struct Style {
    colors: Vec<String>,
    fonts: Vec<String>,
}

/// Adds a page for each of these, and the variables that they use.
pub fn all(screens: Vec<Node>, pictures: &HashMap<String, String>, drawn: &mut Drawn) {
    let mut style = Style::default();
    let mut page = |screen: &Node| Board {
        title: screen.name.clone(),
        sides: screen.sides,
        page: format!(
            "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n\
             <link rel=\"stylesheet\" href=\"../tokens.css\">\n<style>html, body {{ margin: 0; padding: 0; width: 100%; \
             height: 100%; font-family: system-ui, sans-serif }}</style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
            spelled(&screen.name),
            style.draw(screen, Within::Nothing, pictures)
        ),
    };
    drawn.boards.extend(screens.iter().map(&mut page));
    drawn.variables = style.variables();
}

#[derive(PartialEq)]
enum Within {
    Nothing,
    Box,
    Flow,
}

impl Style {
    fn draw(&mut self, node: &Node, within: Within, pictures: &HashMap<String, String>) -> String {
        if node.is_hidden {
            return String::new();
        }
        let is_screen = within == Within::Nothing;
        let mut css = placed(node, &within);
        css.extend(node.flow.map(|way| flowing(node, way)).into_iter().flatten());
        if let (Some(color), false) = (&node.color, node.kind == "TEXT") {
            css.push(format!("background:{}", self.color(color)));
        }
        if let Some((width, color)) = &node.border {
            css.push(format!("border:{}px solid {}", width.round(), self.color(color)));
        }
        if node.radius > 0.0 {
            css.push(format!("border-radius:{}px", node.radius.round()));
        }
        if let Some(opacity) = node.opacity.filter(|opacity| *opacity < 0.995) {
            css.push(format!("opacity:{}", short(opacity.max(0.0))));
        }
        let name = spelled(&node.name);
        if node.kind == "TEXT" {
            css.extend(self.letters(node));
            let tag = if node.size.unwrap_or(LETTERS) >= HEADING { "h2" } else { "p" };
            let text = spelled(node.text.as_ref().unwrap_or(&node.name));
            return format!("<{tag} data-figma-name=\"{name}\" style=\"{}\">{text}</{tag}>", css.join(";"));
        }
        if let Some(place) = node.picture.as_ref().and_then(|picture| pictures.get(picture)) {
            css.push("object-fit:cover".into());
            let place = spelled(place);
            return format!(
                "<img data-figma-name=\"{name}\" src=\"{place}\" alt=\"{name}\" style=\"{}\">",
                css.join(";")
            );
        }
        let mut inside =
            |inner| self.draw(inner, if node.flow.is_some() { Within::Flow } else { Within::Box }, pictures);
        let inside = node.inside.iter().map(&mut inside).collect::<Vec<_>>().join("\n");
        let tag = match &*node.kind {
            _ if is_screen => "main",
            "COMPONENT" | "INSTANCE" => "section",
            _ => "div",
        };
        format!("<{tag} data-figma-name=\"{name}\" style=\"{}\">{inside}</{tag}>", css.join(";"))
    }

    fn letters(&mut self, node: &Node) -> Vec<String> {
        let at_least = |size: Option<f64>| size.filter(|size| *size > 0.0).map(f64::round);
        let said = [
            node.color.as_ref().map(|color| format!("color:{}", self.color(color))),
            at_least(node.size).map(|size| format!("font-size:{size}px")),
            at_least(node.weight).map(|weight| format!("font-weight:{weight}")),
            node.font.as_ref().and_then(|font| Some(format!("font-family:{}, sans-serif", self.font(font)?))),
            node.align.map(|align| format!("text-align:{align}")),
            Some("line-height:1.35;margin:0".into()),
        ];
        said.into_iter().flatten().collect()
    }

    fn color(&mut self, color: &str) -> String {
        format!("var(--figma-color-{})", place(&mut self.colors, color.into()))
    }

    /// Whatever a font is called, it stays in its rule.
    fn font(&mut self, font: &str) -> Option<String> {
        let name: String = font.chars().filter(|letter| !";{}<>\"\\\n".contains(*letter)).collect();
        let name = name.trim();
        (!name.is_empty()).then(|| format!("var(--figma-font-{})", place(&mut self.fonts, format!("\"{name}\""))))
    }

    fn variables(self) -> Vec<(String, String)> {
        let named = |kind: &'static str, all: Vec<String>| {
            all.into_iter().enumerate().map(move |(at, value)| (format!("--figma-{kind}-{}", at + 1), value))
        };
        named("color", self.colors).chain(named("font", self.fonts)).collect()
    }
}

/// Where one is in a list, from one on.
fn place(all: &mut Vec<String>, one: String) -> usize {
    let at = all.iter().position(|known| *known == one);
    at.unwrap_or_else(|| {
        all.push(one);
        all.len() - 1
    }) + 1
}

fn placed(node: &Node, within: &Within) -> Vec<String> {
    let ([left, top], [width, height]) = (node.place, node.sides);
    let mut css = vec![match within {
        Within::Nothing => "position:relative;width:100%;min-height:100%".into(),
        Within::Box => format!("position:absolute;left:{left}px;top:{top}px;width:{width}px;height:{height}px"),
        Within::Flow if node.kind == "TEXT" => return vec!["box-sizing:border-box".into()],
        Within::Flow => format!("min-width:{}px", width.min(LEAST)),
    }];
    css.push("box-sizing:border-box".into());
    css
}

fn flowing(node: &Node, way: &str) -> Vec<String> {
    let mut css = vec![format!("display:flex;flex-direction:{way}")];
    if node.gap != 0.0 {
        css.push(format!("gap:{}px", node.gap.round()));
    }
    let [top, right, bottom, left] = node.padding.map(f64::round);
    if node.padding.iter().any(|side| side.round() != 0.0) {
        css.push(format!("padding:{top}px {right}px {bottom}px {left}px"));
    }
    css.extend(node.along.map(|how| format!("justify-content:{how}")));
    css.extend(node.across.map(|how| format!("align-items:{how}")));
    css
}

/// A number with three places after the point at the most.
pub fn short(number: f64) -> f64 {
    (number * 1000.0).round() / 1000.0
}

/// A text as a page spells it, in a value too.
pub fn spelled(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
