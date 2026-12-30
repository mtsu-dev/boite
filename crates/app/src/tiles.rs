//! What came of the last turn, in tiles under its answer: the files it changed, its last command, the pull request of the
//! conversation, and a picture the agent published.

use crate::{
    app::Order,
    diff,
    panel::{Surface, Wish},
    pictures::{Picture, shapes},
    said::Scene,
    sheet::{Look, Setter, Sheet, meta},
    store::Conversation,
    strip::Open,
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    tool,
    work::Source,
};
use api::{
    TurnId,
    messages::{Artifact, Document, Gone, Part, ToolStatus},
    pulls::{LinkedPullRequest, PullState},
    steps::Deed,
};
use egui::{Align2, Color32, Rect, pos2, text::LayoutJob, vec2};

const CHANGES: Text = Text("Show what changed", "Voir ce qui a changé");
const HEIGHT: f32 = 104.0;
const GAP: f32 = 8.0;
/// Below this width the files have a row of their own, and the others go two by two.
const NARROW: f32 = 700.0;
/// How many files are named.
const NAMED: usize = 4;

/// The lines that came and went in each file.
type Files<'a> = Vec<(&'a str, (usize, usize))>;

enum Tile<'a> {
    Files(Files<'a>),
    Command(Source, &'a [Part]),
    Pull(&'a LinkedPullRequest),
    Picture(Picture, &'a str),
}

impl Tile<'_> {
    /// How wide it is, and its share of the room that is left.
    const fn width(&self) -> (f32, f32) {
        match self {
            Self::Files(_) => (300.0, 0.0),
            Self::Command(..) => (0.0, 1.0),
            Self::Pull(_) => (0.0, 1.5),
            Self::Picture(..) => (150.0, 0.0),
        }
    }
}

/// The tiles of a turn, empty when nothing came of it.
pub fn tiles(scene: &Scene, turn: TurnId) -> Sheet {
    let mut sheet = Sheet::default();
    let tiles = found(scene, turn);
    for (tile, place) in tiles.iter().zip(places(&tiles, scene.width)) {
        lay(scene.set, tile, place, turn, &mut sheet);
    }
    sheet
}

/// Whether a picture has its tile, and no other place: the last one that was published in the last turn.
pub fn shows(open: &Conversation, from: Source) -> bool {
    let last = open.messages.last().map(|last| last.head.turn_id);
    let messages = open.messages.iter().rev().take_while(|message| Some(message.head.turn_id) == last);
    let mut parts =
        messages.flat_map(|message| message.parts.iter().enumerate().rev().map(|part| (message.head.id, part)));
    let picture = |part: &Part| matches!(part, Part::Artifact(file) if file.outline.gone.is_none() && shapes::is_seen(&file.mime_type));
    let found =
        parts.find(|(message, (index, part))| picture(part) && open.shapes.get(&(*message, *index)) != Some(&None));
    found.is_some_and(|(message, (index, _))| (message, index) == from)
}

fn found<'a>(scene: &Scene<'a>, turn: TurnId) -> Vec<Tile<'a>> {
    let (mut files, mut command, mut picture) = (Files::new(), None, None);
    for message in scene.open.messages.iter().filter(|message| message.head.turn_id == turn) {
        for (index, part) in message.parts.iter().enumerate() {
            match part {
                Part::Tool(call) if call.status != ToolStatus::Done && call.deed != Some(Deed::Command) => {}
                Part::Tool(call) if call.deed == Some(Deed::Command) && call.finished_at.is_some() => {
                    command = Some(Tile::Command((message.head.id, index), &message.parts));
                }
                Part::Tool(call) if call.deed == Some(Deed::Edit) => {
                    let whole = call.documents.iter().filter_map(|document| match document {
                        Document::Diff { path, old_text, new_text } => {
                            Some((&**path, diff::count(&diff::lines(old_text, new_text))))
                        }
                        Document::Markdown { .. } | Document::Image { .. } => None,
                    });
                    // A light copy and an old call only say how many lines there are.
                    let light = || tool::subject(call).map(|path| (path, (call.lines.unwrap_or_default() as usize, 0)));
                    let is_bare = call.documents.is_empty() || call.gone == Some(Gone::Details);
                    let light = if is_bare { light() } else { None };
                    whole.filter(|_| !is_bare).chain(light).for_each(|(path, changed)| add(&mut files, path, changed));
                }
                Part::Artifact(Artifact { name, .. }) if shows(scene.open, (message.head.id, index)) => {
                    let shown = Picture { message: message.head.id, part: index, document: None, side: 0 };
                    picture = Some(Tile::Picture(shown.at(300.0, scene.set.ctx.pixels_per_point()), name));
                }
                _ => {}
            }
        }
    }
    let files = (!files.is_empty()).then_some(Tile::Files(files));
    let pull = scene.open.pulls.first().map(Tile::Pull);
    files.into_iter().chain(command).chain(pull).chain(picture).collect()
}

fn add<'a>(files: &mut Files<'a>, path: &'a str, (come, gone): (usize, usize)) {
    match files.iter_mut().find(|(known, _)| *known == path) {
        Some((_, changed)) => *changed = (changed.0 + come, changed.1 + gone),
        None => files.push((path, (come, gone))),
    }
}

fn places(tiles: &[Tile], width: f32) -> Vec<Rect> {
    let narrow = width < NARROW;
    let (fixed, shares) =
        tiles.iter().map(Tile::width).fold((0.0, 0.0), |sum, (fixed, share)| (sum.0 + fixed, sum.1 + share));
    let one = ((width - fixed - GAP * (tiles.len().max(1) - 1) as f32) / f32::max(shares, 1.0)).min(220.0);
    let mut at = pos2(0.0, 0.0);
    let place = |tile: &Tile| {
        let wide = match (narrow, tile) {
            (true, Tile::Files(_)) => width,
            (true, _) => (width - GAP) / 2.0,
            (false, tile) => tile.width().0 + tile.width().1 * one,
        };
        if at.x + wide > width + 0.5 {
            at = pos2(0.0, at.y + HEIGHT + GAP);
        }
        let place = Rect::from_min_size(at, vec2(wide, HEIGHT));
        at.x = place.right() + GAP;
        place
    };
    tiles.iter().map(place).collect()
}

fn lay(set: &Setter, tile: &Tile, place: Rect, turn: TurnId, sheet: &mut Sheet) {
    let theme = set.theme;
    let mut ground = |name: &str, order: Order| {
        sheet.fill(place, RADIUS_LG, theme.card, theme.edge);
        sheet.press(place, name, Look::Bare, order);
    };
    let (left, right, first) = (place.left() + 14.0, place.right() - 14.0, place.top() + 22.0);
    let (sign, title, said) = match tile {
        Tile::Picture(picture, name) => {
            sheet.picture(place, *picture, RADIUS_LG, true);
            sheet.press(place, *name, Look::Drawn, Order::Look(*picture, (*name).into()));
            return;
        }
        Tile::Files(files) => {
            ground(set.words.say(CHANGES), Order::Panel(Wish::Show(Surface::Changes)));
            let shown = if files.len() > NAMED { NAMED - 1 } else { files.len() };
            for (row, (path, changed)) in files[..shown].iter().enumerate() {
                let middle = first + row as f32 * 20.5;
                let changed = diff::tally(set, *changed);
                let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
                let mono = Theme::text(Face::Mono, diff::CODE, theme.foreground);
                let name = set.line(name, mono, right - left - changed.size().x - 10.0);
                sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), name);
                sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), changed);
            }
            if shown < files.len() {
                let more = meta(set, set.words.more_files(files.len() - shown), theme.suggestion);
                sheet.mark(Align2::LEFT_CENTER, pos2(left, first + shown as f32 * 20.5), more);
            }
            return;
        }
        Tile::Command(from, parts) => {
            let about = tool::about(set.words, parts, from.1);
            ground(&about.name, Order::Unfold(turn, Open::Steps(Some(*from))));
            let Part::Tool(call) = &parts[from.1] else {
                return;
            };
            let failed = matches!(call.status, ToolStatus::Error | ToolStatus::Denied);
            let sign = if failed { (icon::CLOSE, theme.danger) } else { (icon::CHECK, theme.success) };
            let took = call.started_at.zip(call.finished_at).map(|(from, to)| (to.0 - from.0) as f32 / 1000.0);
            let title = if about.detail.is_empty() { about.name } else { about.detail };
            (sign, title, (took.map(|took| set.words.within(took)).unwrap_or_default(), theme.suggestion))
        }
        Tile::Pull(pull) => {
            ground(&pull.title, Order::Visit(pull.url.clone()));
            let sign = match pull.state {
                PullState::Open => (icon::PULL_OPEN, theme.success),
                PullState::Merged => (icon::PULL_MERGED, theme.accent),
                PullState::Closed => (icon::PULL_CLOSED, theme.danger),
            };
            (sign, format!("#{}", pull.number), (pull.title.clone(), theme.foreground))
        }
    };
    sheet.mark(Align2::LEFT_CENTER, pos2(left, first), set.icon(sign.0, 16.0, sign.1));
    let words = |said: String, size: f32, ink: Color32, width: f32| {
        let mut format = Theme::text(Face::Text, size, ink);
        format.line_height = Some(19.0);
        let mut job = LayoutJob::single_section(said, format);
        (job.wrap.max_width, job.wrap.max_rows) = (width, 2);
        set.job(job)
    };
    let title = words(title, TEXT_BODY, theme.foreground, right - left - 24.0);
    let below = first - 9.5 + title.size().y + 6.5;
    sheet.mark(Align2::LEFT_TOP, pos2(left + 24.0, first - 9.5), title);
    sheet.mark(Align2::LEFT_TOP, pos2(left, below), words(said.0, TEXT_META, said.1, right - left));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_file_is_named_once() {
        let mut files = Files::new();
        [("a.rs", (3, 1)), ("b.rs", (1, 0)), ("a.rs", (2, 0))]
            .into_iter()
            .for_each(|(path, by)| add(&mut files, path, by));
        assert_eq!(files, [("a.rs", (5, 1)), ("b.rs", (1, 0))]);
    }

    #[test]
    fn tiles_fill_a_wide_column_and_wrap_in_a_narrow_one() {
        let from = (api::MessageId::new(), 0);
        let picture = Picture { message: from.0, part: 0, document: None, side: 320 };
        let tiles = [Tile::Files(Files::new()), Tile::Command(from, &[]), Tile::Picture(picture, "")];
        let wide = places(&tiles, 820.0);
        assert!(wide.iter().all(|place| place.top() == 0.0 && place.right() <= 820.0), "{wide:?}");
        let narrow = places(&tiles, 500.0);
        assert_eq!((narrow[0].width(), narrow[1].top(), narrow[2].top()), (500.0, HEIGHT + GAP, HEIGHT + GAP));
    }
}
