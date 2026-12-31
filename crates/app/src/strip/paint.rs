//! How the strip of a turn is painted, and what it says under the pointer.

use super::{LINE, LIT, Open, Stage, Strip, Turn};
use crate::{
    app::Order,
    diff,
    motion::takes,
    said::DOT,
    sheet::{Look, Setter, Sheet, meta, press},
    texts::{SHOW_STEPS, STOPPED, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, Theme, icon},
    tool::About,
    wave::{self, End, Kind},
    work::Work,
};
use api::steps::Deed;
use egui::{Align2, Color32, Galley, Id, LayerId, Pos2, Rect, StrokeKind, pos2, text::LayoutJob, vec2};
use std::sync::Arc;

const ANSWERING: Text = Text("Answering", "Répond");
const UNFOLD_WAVE: Text = Text("Show the wave of this turn", "Voir l'onde de ce tour");
const FOLD: Text = Text("Fold", "Replier");

impl Strip {
    pub(super) fn place(&self, at: Pos2) -> Rect {
        Rect::from_min_size(at, vec2(wave::width(self.wave.bars()), LINE))
    }

    pub(super) fn paint(&self, on: &Stage, pointed: Option<usize>, over: bool, unfolded: f32) {
        let (theme, painter, place) = (on.set.theme, on.ui.painter(), self.place(on.at));
        let own = match self.open {
            Open::Steps(Some(from)) => self.work.from.iter().position(|known| *known == Some(from)),
            Open::Steps(None) | Open::Folded | Open::Wave => None,
        };
        let step = pointed.or(self.pick).or(own);
        for (from, to) in step.into_iter().flat_map(|step| wave::spans(self.wave.bars(), step)) {
            let across = place.left() + from - 3.0..=place.left() + to + 3.0;
            painter.rect_filled(Rect::from_x_y_ranges(across, place.y_range().expand(4.0)), 5, theme.active);
        }
        let works = self.work.live && !on.turn.waits;
        let (lit, time) = (works || over || pointed.is_some(), takes(on.set.ctx, LIT));
        let lit = on.set.ctx.animate_bool_with_time(on.id().with("lit"), lit, time);
        let shown = place.with_max_x(place.left() + (place.width() + 2.0) * unfolded);
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(shown));
        wave::paint(&painter, theme, place, self.wave.bars(), wave::Look { lit, step, still: self.wave.is_still() });
    }

    /// What it left, how long it took, and when it was cut if it was: its words once it is over.
    fn over(&self, set: &Setter, turn: &Turn) -> Arc<Galley> {
        let (words, seconds) = (set.words, self.work.seconds);
        let text = |ink| Theme::text(Face::Text, TEXT_BODY, ink);
        let cut = turn.course.to.filter(|_| turn.course.cut).map(|to| words.ended(turn.status, to));
        // Nothing else says how it ended.
        let is_alone = self.left.is_empty();
        let mut took =
            if is_alone || cut.is_some() { words.worked(turn.status, seconds) } else { words.lasted(seconds) };
        took.extend(cut.iter().flat_map(|cut| [DOT, cut]));
        let mut job = LayoutJob::default();
        job.append(&self.left, 0.0, text(set.theme.foreground));
        job.append(&took, if is_alone { 0.0 } else { 12.0 }, text(set.theme.suggestion));
        set.job(job)
    }

    /// What it does now, or what it left, and for how long.
    pub(super) fn words(&self, set: &Setter, turn: &Turn, width: f32) -> Arc<Galley> {
        let Some(now) = self.work.now().filter(|_| self.work.live) else {
            return self.over(set, turn);
        };
        let theme = set.theme;
        let text = |ink| Theme::text(Face::Text, TEXT_BODY, ink);
        let mut job = LayoutJob::default();
        let mut seconds = self.work.seconds;
        let (step, about) = (&self.work.steps[now], &self.abouts[now]);
        let thinks = step.kind == Kind::Think;
        let does = match turn.phase.filter(|_| about.name.is_empty()) {
            _ if thinks && turn.answers() => set.words.say(ANSWERING),
            Some(phase) if thinks => phase,
            _ => set.words.verb(step.kind, about.deed, false),
        };
        job.append(does, 0.0, text(theme.foreground));
        if step.kind == Kind::Wait {
            seconds = step.seconds;
        } else if !about.name.is_empty() {
            let ink = if thinks { theme.suggestion } else { theme.foreground };
            let name = if about.code { Theme::text(Face::Mono, diff::CODE, ink) } else { text(ink) };
            // Cut before how long it takes, which stays.
            let short = set.line(&about.name, name.clone(), width - 220.0);
            let short: String = short.rows.iter().flat_map(|row| row.glyphs.iter().map(|glyph| glyph.chr)).collect();
            job.append(&short, 8.0, name);
        }
        job.append(&set.words.lasted(seconds), 12.0, text(theme.suggestion));
        set.job(job)
    }

    /// The words of the turn, which open it a little more each time and then fold it.
    pub(super) fn chip(&self, on: &Stage, at: Pos2, words: Arc<Galley>, whole: bool, orders: &mut Vec<Order>) {
        let Stage { ui, set, .. } = *on;
        let (next, name, icon) = match (self.open, whole) {
            (Open::Folded, false) => (Open::Wave, set.words.say(UNFOLD_WAVE), icon::CHEVRON_DOWN),
            (Open::Folded | Open::Wave, _) => (Open::Steps(None), set.words.say(SHOW_STEPS), icon::CHEVRON_DOWN),
            (Open::Steps(_), _) => (Open::Folded, set.words.say(FOLD), icon::CHEVRON_UP),
        };
        let chip = Rect::from_min_size(at, vec2(words.size().x + 40.0, LINE));
        let pressed =
            press(ui, on.id().with("chip"), chip, &format!("{}, {name}", words.text()), Look::Bare, set.theme);
        let chevron = set.icon(icon, 14.0, set.theme.suggestion);
        let right = chip.right() - 6.0 - chevron.size().x;
        for (left, galley) in [(at.x + 8.0, words), (right, chevron)] {
            let top = chip.center().y - galley.size().y / 2.0;
            ui.painter().galley(pos2(left, top), galley, Color32::PLACEHOLDER);
        }
        if pressed.clicked() {
            orders.push(Order::Unfold(on.turn.id, next));
        }
        pressed.on_hover_text(name);
    }

    /// The card of the step somebody points at, there on the wave or by the arrows: over what is below, or over what the
    /// wave follows where it would leave the page.
    pub(super) fn peek(&mut self, on: &Stage, (step, x): (usize, Option<f32>), below: f32) {
        let Stage { ui, set, at, width, .. } = *on;
        if self.card.as_ref().is_none_or(|(known, _)| *known != step) {
            self.card = Some((step, self.moment(set, step, width.min(460.0))));
        }
        let Some((_, card)) = &self.card else { return };
        let spans = wave::spans(self.wave.bars(), step);
        // A step that others cut in two is where the pointer is.
        let span = match x {
            Some(x) => {
                let off = |(from, to): &(f32, f32)| (from - x).max(x - to);
                spans.min_by(|a, b| off(a).total_cmp(&off(b)))
            }
            None => spans.reduce(|all, next| (all.0, next.1)),
        };
        let (from, to) = span.unwrap_or_default();
        let left = ((from + to - card.size.x) / 2.0).clamp(0.0, (width - card.size.x).max(0.0)).round();
        let top = if below + card.size.y > ui.clip_rect().bottom() { at.y - card.size.y - 8.0 } else { below };
        let rect = Rect::from_min_size(pos2(at.x + left, top), card.size);
        let painter = set.ctx.layer_painter(LayerId::new(egui::Order::Tooltip, Id::unique("moment")));
        painter.add(set.theme.shadow().as_shape(rect, RADIUS_LG));
        painter.rect(rect, RADIUS_LG, set.theme.overlay(), Theme::hairline(set.theme.edge), StrokeKind::Inside);
        card.paint(&painter, rect.min);
    }

    fn moment(&self, set: &Setter, index: usize, most: f32) -> Sheet {
        let (theme, step, about) = (set.theme, &self.work.steps[index], &self.abouts[index]);
        let cut = step.end == End::Failed && self.work.from[index].is_none();
        let verb =
            if cut { set.words.say(STOPPED) } else { set.words.verb(step.kind, about.deed, step.end != End::Open) };
        let ink = if about.code { theme.suggestion } else { theme.foreground };
        let verb = set.line(verb, Theme::text(Face::Text, TEXT_BODY, ink), most);
        let right = match about.changed {
            (0, 0) => meta(set, set.words.since(step.start), theme.suggestion),
            changed => diff::tally(set, changed),
        };
        let mut head = verb.size().x + right.size().x + 50.0;
        let mut card = Sheet::default();
        if about.code {
            let mono = Theme::text(Face::Mono, diff::CODE, theme.foreground);
            let name = set.line(&about.name, mono, most - head - 10.0);
            head += name.size().x + 10.0;
            card.mark(Align2::LEFT_CENTER, pos2(23.0 + verb.size().x, 21.0), name);
        }
        card.mark(Align2::LEFT_CENTER, pos2(13.0, 21.0), verb);

        let said = if about.code { &about.detail } else { &about.name };
        if !said.is_empty() {
            let said = set.text(said, Theme::text(Face::Text, TEXT_BODY, theme.muted), most - 26.0);
            card.text(pos2(13.0, 38.0), said);
        }
        card.size.x = head.max(card.size.x + 13.0).max(240.0).min(most);
        card.mark(Align2::RIGHT_CENTER, pos2(card.size.x - 13.0, 21.0), right);
        card.size.y = (card.size.y + 10.0).max(42.0);
        card
    }
}

/// What a turn left: the files it changed, else those it read, else how many commands it ran. Nothing when it only thought.
pub(super) fn left(set: &Setter, work: &Work, abouts: &[About]) -> String {
    let of =
        |kind: Kind| work.steps.iter().zip(abouts).filter(move |(step, _)| step.kind == kind).map(|(_, about)| about);
    let files = |kind: Kind| {
        let mut names: Vec<_> =
            of(kind).filter(|about| about.deed != Some(Deed::Search)).map(|about| &*about.name).collect();
        names.sort_unstable();
        names.dedup();
        names.len()
    };
    let counts = [
        (Deed::Edit, files(Kind::Edit)),
        (Deed::Read, files(Kind::Read)),
        (Deed::Command, of(Kind::Run).filter(|about| about.code).count()),
    ];
    let left = counts.into_iter().find(|(_, count)| *count > 0);
    left.map(|(deed, count)| set.words.deeds(deed, count)).unwrap_or_default()
}
