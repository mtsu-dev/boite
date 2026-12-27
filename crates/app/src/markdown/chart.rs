//! The diagrams that a fence writes in the language of Mermaid: a flow of steps and a talk between parts are drawn here,
//! in the inks of the window. The other kinds stay as they are written.

mod flow;
mod look;
mod nodes;
mod place;
mod shapes;
#[cfg(test)]
mod speed;
mod talk;
mod turns;

use crate::{
    sheet::{Setter, Sheet},
    texts::Text,
};

pub const DIAGRAM: Text = Text("Diagram", "Diagramme");
const LINE: Text = Text("line {}", "ligne {}");
const KIND: Text =
    Text("this kind of diagram is only shown as its code", "ce genre de diagramme ne se montre qu'en code");
const LARGE: Text = Text("it is too large", "il est trop grand");

/// Why a diagram stays as it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Kind,
    Large,
    /// A line that nobody could read, counted from one.
    Line(usize),
}

impl Why {
    pub fn say(self, words: &crate::words::Words) -> String {
        match self {
            Self::Kind => words.say(KIND).into(),
            Self::Large => words.say(LARGE).into(),
            Self::Line(line) => words.fill(LINE, line),
        }
    }
}

/// How large a text of a diagram is, and all the room around, of what they are at most.
#[derive(Clone, Copy)]
struct Scale(f32);

/// The size of one that has the room: its text is then about as large as that of the answer.
const WHOLE: f32 = 1.15;
/// The smallest that a text is still read at.
const LEAST: f32 = 0.55;
/// The smallest that shows how a diagram goes, which is then read near. One that needs less is no picture any more.
const TINY: f32 = 0.1;
/// The longest source, in bytes: that of Mermaid.
const LONGEST: usize = 50_000;

/// What a diagram says, before it is laid out.
enum Read {
    Flow(nodes::Flow),
    Talk(turns::Talk),
}

impl Read {
    fn of(source: &str) -> Result<Self, Why> {
        if source.len() > LONGEST {
            return Err(Why::Large);
        }
        let lines = lines(source);
        let (_, first) = *lines.first().ok_or(Why::Line(1))?;
        match first.split([' ', '\t', ';']).next().unwrap_or_default() {
            "graph" | "flowchart" | "flowchart-elk" => flow::read(&lines).map(Self::Flow),
            "sequenceDiagram" => turns::read(&lines).map(Self::Talk),
            _ => Err(Why::Kind),
        }
    }

    fn draw(&self, set: &Setter, scale: f32) -> Result<Sheet, Why> {
        match self {
            Self::Flow(flow) => look::draw(set, flow, flow.along, Scale(scale)),
            Self::Talk(talk) => Ok(talk::draw(set, talk, Scale(scale))),
        }
    }
}

/// Draws a diagram at a size of its own.
pub fn sized(set: &Setter, source: &str, scale: f32) -> Result<Sheet, Why> {
    Read::of(source)?.draw(set, scale)
}

/// Draws a diagram in this width: smaller when it does not fit.
pub fn draw(set: &Setter, source: &str, width: f32) -> Result<Sheet, Why> {
    let read = Read::of(source)?;
    let lies = |scale| read.draw(set, scale);
    let (sheet, scale) = fits(width, (WHOLE, LEAST), &lies)?;
    // A wide one that would be too small stands up.
    if let Read::Flow(flow) = &read
        && (sheet.size.x > width || flow.along.is_beside() && look::wide(set, flow)? > width * 1.5)
    {
        let stands = |scale| look::draw(set, flow, flow.along.upright(), Scale(scale));
        let (upright, scale) = fits(width, (WHOLE, LEAST), &stands)?;
        if upright.size.x < sheet.size.x || upright.size.x <= width {
            return whole(width, (upright, scale), &stands);
        }
    }
    whole(width, (sheet, scale), &lies)
}

type Draws<'a> = &'a dyn Fn(f32) -> Result<Sheet, Why>;

/// The largest that this width has room for, between two sizes. The smaller one may still be too wide.
fn fits(width: f32, (most, least): (f32, f32), draw: Draws) -> Result<(Sheet, f32), Why> {
    let mut scale = most;
    let mut sheet = draw(scale)?;
    // The room between does not shrink with every letter, so that it takes more than once.
    for _ in 0..3 {
        if sheet.size.x <= width || scale <= least {
            break;
        }
        scale = (scale * (width - 2.0) / sheet.size.x).max(least);
        sheet = draw(scale)?;
    }
    Ok((sheet, scale))
}

/// All of it in this width, smaller than it is read at when it has to be.
fn whole(width: f32, (sheet, scale): (Sheet, f32), draw: Draws) -> Result<Sheet, Why> {
    if sheet.size.x <= width {
        return Ok(sheet);
    }
    let first = (scale * (width - 2.0) / sheet.size.x).max(TINY);
    let (sheet, _) = fits(width, (first, TINY), draw)?;
    if sheet.size.x > width { Err(Why::Large) } else { Ok(sheet) }
}

/// The lines that say something, each with its number.
fn lines(source: &str) -> Vec<(usize, &str)> {
    let mut lines: Vec<_> = (1..).zip(source.lines().map(str::trim)).collect();
    // What some write before it: a title and settings between two lines of dashes.
    if let Some(start) = lines.iter().position(|(_, line)| !line.is_empty())
        && lines[start].1 == "---"
        && let Some(end) = lines[start + 1..].iter().position(|(_, line)| *line == "---")
    {
        lines.drain(..start + end + 2);
    }
    lines.retain(|(_, line)| !line.is_empty() && !line.starts_with("%%"));
    lines
}

/// No tag or sign that a label knows is longer. Without its end, one is not looked for in all that follows.
const LONGEST_TAG: usize = 16;

/// The words of a label, as they are said: without quotes, on the lines it breaks them into.
fn label(text: &str) -> String {
    let text = text.trim();
    let text = text.strip_prefix('"').and_then(|text| text.strip_suffix('"')).unwrap_or(text).trim();
    let text = text.strip_prefix('`').and_then(|text| text.strip_suffix('`')).unwrap_or(text);
    let mut said = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['<', '#', '&', '\\']) {
        said.push_str(&rest[..at]);
        rest = &rest[at..];
        let last = if rest.starts_with('<') { b'>' } else { b';' };
        let end = rest.bytes().take(LONGEST_TAG).position(|sign| sign == last);
        let tag = end.map(|end| rest[..=end].to_ascii_lowercase());
        let is_break = |tag: &str| tag.trim_start_matches("<br").trim_matches([' ', '/', '>']).is_empty();
        let (sign, count) = match tag.as_deref() {
            _ if rest.starts_with("\\n") => ("\n", 2),
            Some(tag) if tag.starts_with("<br") && is_break(tag) => ("\n", tag.len()),
            Some("#quot;" | "&quot;") => ("\"", 6),
            Some("&amp;" | "#amp;") => ("&", 5),
            Some("&lt;" | "#lt;") => ("<", 4),
            Some("&gt;" | "#gt;") => (">", 4),
            Some("#35;") => ("#", 4),
            Some(tag) if ["<b>", "</b>", "<i>", "</i>", "<strong>", "</strong>", "<em>", "</em>"].contains(&tag) => {
                ("", tag.len())
            }
            _ => (&rest[..1], 1),
        };
        said.push_str(sign);
        rest = &rest[count..];
    }
    said.push_str(rest);
    said.replace("**", "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{theme::Theme, words::Words};

    #[test]
    fn a_label_is_said_without_its_signs() {
        assert_eq!(label(" \"a<br/>b <c> #quot;d#quot; & e; **f**\" "), "a\nb <c> \"d\" & e; f");
        assert_eq!(label("1 < 2\\n#x"), "1 < 2\n#x");
    }

    #[test]
    fn a_diagram_fits_or_says_why_it_is_none() {
        let ctx = egui::Context::default();
        Theme::install(&ctx);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: Words::of("en") };
            let draw = |source: &str| draw(&set, source, 600.0).map(|sheet| sheet.size);
            assert_eq!(draw("pie\n \"a\": 1"), Err(Why::Kind));
            assert_eq!(draw("graph TD\n A-->B\n -->"), Err(Why::Line(3)));
            assert_eq!(draw(""), Err(Why::Line(1)));
            let long = format!(
                "flowchart LR\n{}",
                (0..12).map(|at| format!("n{at}[Step number {at}] --> n{}\n", at + 1)).collect::<String>()
            );
            let size = draw(&long).unwrap();
            assert!(size.x <= 600.0 && size.y > 600.0, "a wide one stands up: {size:?}");
            let talk = draw("sequenceDiagram\n A->>B: Hello\n B-->>A: Good day to you").unwrap();
            assert!(talk.x <= 600.0 && talk.y > 80.0, "{talk:?}");
            // Its ways go through too many ranks to be laid out in a time that nobody notices.
            assert_eq!(draw(&speed::fan(200, "-->")), Err(Why::Large));
            // One that is far too wide is smaller, and not cut.
            let small = draw(&speed::crossed(20)).unwrap();
            assert!(small.x <= 600.0, "{small:?}");
        });
        frame.textures_delta.clear();
    }
}
