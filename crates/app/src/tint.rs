//! The colours of a code. It is read once, away from the window: the text shows at once in the ink of the rest, or in the
//! colours of what it was a moment ago, and has its own as soon as they are known.

mod languages;
mod scan;

pub use languages::{Language, language};

use crate::{sheet::Setter, theme::Theme};
use egui::{
    Color32, Context, Galley, TextFormat,
    mutex::Mutex,
    text::{ByteIndex, LayoutJob, LayoutSection, TextWrapping},
};
pub use scan::Spans;
use scan::{Kind, scan};
use std::{
    cell::OnceCell,
    ops::Range,
    sync::{
        Arc, LazyLock,
        mpsc::{Sender, channel},
    },
    thread,
};

/// A longer one stays as it is.
const LONGEST: usize = 200_000;
/// So many letters are kept with their parts, the last that were asked for.
const KEPT: usize = 2_000_000;

struct Known {
    text: Arc<str>,
    language: &'static Language,
    spans: Option<Arc<Spans>>,
}

static ALL: LazyLock<Mutex<Vec<Known>>> = LazyLock::new(Mutex::default);

type Ask = (Arc<str>, &'static Language, Context);

static READER: LazyLock<Sender<Ask>> = LazyLock::new(|| {
    let (asks, asked) = channel::<Ask>();
    thread::spawn(move || {
        for (text, language, ctx) in asked {
            let spans = Arc::new(scan(&text, language));
            let mut all = ALL.lock();
            for known in all.iter_mut().filter(|known| Arc::ptr_eq(&known.text, &text)) {
                known.spans = Some(spans.clone());
            }
            drop(all);
            ctx.request_repaint();
        }
    });
    asks
});

/// The parts of a text, or those of what it was before more was written after it, and whether they are its own.
fn parts(ctx: &Context, text: &str, language: &'static Language) -> (Option<Arc<Spans>>, bool) {
    let mut all = ALL.lock();
    let same = |known: &Known| std::ptr::eq(known.language, language);
    if let Some(at) = all.iter().rposition(|known| same(known) && *known.text == *text) {
        // The last asked for is the last to go.
        let known = all.remove(at);
        let spans = known.spans.clone();
        all.push(known);
        if spans.is_some() {
            return (spans, true);
        }
    } else {
        let own: Arc<str> = text.into();
        all.push(Known { text: own.clone(), language, spans: None });
        let _ = READER.send((own, language, ctx.clone()));
        let mut letters: usize = all.iter().map(|known| known.text.len()).sum();
        while letters > KEPT {
            letters -= all.remove(0).text.len();
        }
    }
    let grown = |known: &&Known| same(known) && known.spans.is_some() && text.starts_with(&*known.text);
    (all.iter().rev().take(16).find(grown).and_then(|known| known.spans.clone()), false)
}

/// The parts of a file, for one that is read away from the window already.
pub fn read(text: &str, path: &str) -> Spans {
    language(path, None).filter(|_| text.len() <= LONGEST).map(|language| scan(text, language)).unwrap_or_default()
}

/// Adds some of a text that was read, a line of it for one, each part in its colour.
pub fn add(
    job: &mut LayoutJob,
    theme: &Theme,
    (text, spans): (&str, &Spans),
    range: Range<usize>,
    format: &TextFormat,
) {
    let (mut from, inks) = (range.start, theme.syntax());
    let first = spans.partition_point(|(end, _)| *end <= from);
    for (end, kind) in &spans[first..] {
        if from >= range.end {
            break;
        }
        let end = (*end).min(range.end);
        job.append(&text[from..end], 0.0, inked(theme, inks, *kind, format));
        from = end;
    }
    if from < range.end || range.is_empty() {
        job.append(&text[from..range.end], 0.0, format.clone());
    }
}

/// Lays a ground under some parts of a text, which come one after the other.
pub fn mark(job: &mut LayoutJob, marks: &[Range<usize>], ground: Color32) {
    if marks.is_empty() {
        return;
    }
    let mut marks = marks.iter().peekable();
    let mut sections = Vec::with_capacity(job.sections.len() + 2 * marks.len());
    for section in std::mem::take(&mut job.sections) {
        let (start, last) = (section.byte_range.start.0, section.byte_range.end.0);
        let mut at = start;
        while at < last {
            while marks.next_if(|mark| mark.end <= at).is_some() {}
            let (end, is_marked) = match marks.peek() {
                Some(mark) if mark.start <= at => (mark.end.min(last), true),
                Some(mark) => (mark.start.min(last), false),
                None => (last, false),
            };
            let mut format = section.format.clone();
            if is_marked {
                format.background = ground;
            }
            let leading_space = if at == start { section.leading_space } else { 0.0 };
            let byte_range = ByteIndex(at)..ByteIndex(end);
            sections.push(LayoutSection { leading_space, wrap_indent: section.wrap_indent, byte_range, format });
            at = end;
        }
        if start == last {
            sections.push(section);
        }
    }
    job.sections = sections;
}

fn inked(theme: &Theme, [word, value, remark]: [Color32; 3], kind: Kind, format: &TextFormat) -> TextFormat {
    let mut format = format.clone();
    match kind {
        Kind::Plain => {}
        Kind::Word => format.color = word,
        Kind::Value => format.color = value,
        Kind::Remark => (format.color, format.italics) = (remark, true),
        Kind::Come => format.color = theme.success,
        Kind::Gone => format.color = theme.danger,
    }
    format
}

/// Parts of a text that have a ground of their own, and which.
pub type Marked = (Vec<Range<usize>>, Color32);

/// A code that is laid out, and laid out again in its colours once it is on screen.
pub struct Code {
    pub plain: Arc<Galley>,
    marked: Marked,
    language: &'static Language,
    format: TextFormat,
    coloured: OnceCell<Arc<Galley>>,
}

impl Code {
    pub fn new(
        set: &Setter,
        text: String,
        marked: Marked,
        language: &'static Language,
        (format, width): (TextFormat, f32),
    ) -> Self {
        let plain = plain(set, text, &marked, (format.clone(), width));
        Self { plain, marked, language, format, coloured: OnceCell::new() }
    }

    pub fn galley(&self, ctx: &Context) -> Arc<Galley> {
        if let Some(coloured) = self.coloured.get() {
            return coloured.clone();
        }
        let width = self.plain.job.wrap.max_width;
        let (mut job, done) = job(ctx, self.plain.text(), Some(self.language), &self.format, width);
        mark(&mut job, &self.marked.0, self.marked.1);
        let galley = ctx.fonts_mut(|fonts| fonts.layout_job(job));
        if done {
            let _ = self.coloured.set(galley.clone());
        }
        galley
    }
}

/// A code in the ink of the rest.
pub fn plain(set: &Setter, text: String, (marks, ground): &Marked, (format, width): (TextFormat, f32)) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text, format);
    job.wrap = TextWrapping::wrap_at_width(width);
    mark(&mut job, marks, *ground);
    set.job(job)
}

/// A code in its colours, to be laid out, and whether they are all there. The window is drawn again when they are.
pub fn job(
    ctx: &Context,
    text: &str,
    language: Option<&'static Language>,
    format: &TextFormat,
    width: f32,
) -> (LayoutJob, bool) {
    let mut job = LayoutJob { wrap: TextWrapping::wrap_at_width(width), ..LayoutJob::default() };
    let (spans, done) = match language.filter(|_| text.len() <= LONGEST) {
        Some(language) => parts(ctx, text, language),
        None => (None, true),
    };
    // The parts of what the text was before end where that did.
    let none = Spans::new();
    add(&mut job, &Theme::of(ctx), (text, spans.as_deref().unwrap_or(&none)), 0..text.len(), format);
    (job, done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_its_colours_and_its_marks() {
        let (text, theme) = ("/* a\nb */ let c = 1;", Theme::chosen(None, true, 0));
        let (spans, format) = (read(text, "one.ts"), TextFormat::default());
        let mut job = LayoutJob::default();
        add(&mut job, &theme, (text, &spans), 5..text.len(), &format);
        assert_eq!(job.text, "b */ let c = 1;");
        let ink = |job: &LayoutJob, word: &str| {
            let at = ByteIndex(job.text.find(word).unwrap());
            let section = job.sections.iter().find(|section| section.byte_range.contains(&at)).unwrap();
            (section.format.color, section.format.background)
        };
        let [word, value, remark] = theme.syntax();
        assert_eq!(
            ["b", "let", "1"].map(|part| ink(&job, part).0),
            [remark, word, value],
            "a line knows what is above it"
        );
        mark(&mut job, &[7..10, 13..14], Color32::RED);
        assert_eq!(
            ["le", "t", " c", "1", ";"].map(|part| ink(&job, part).1 == Color32::RED),
            [false, true, true, true, false]
        );
        let ends: Vec<_> = job.sections.iter().map(|section| section.byte_range.end.0).collect();
        assert!(ends.is_sorted() && ends.last() == Some(&job.text.len()), "{ends:?}");
    }
}
