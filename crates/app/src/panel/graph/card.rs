//! One step of a workflow on its card: what it is called, how it stands, on what it runs and since when.

use super::laid::{BAR, LINE, PAD, TITLE};
use crate::{
    app::{Order, View},
    choices,
    order::State,
    panel::{
        Wish,
        agents::said::{self, Worked},
        graph::plan::Plan,
    },
    sheet::{self, Look, Setter, Sheet, Sign},
    store::Store,
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    Time,
    team::Profile,
    workflows::{Instance, Node, Run, Step, StepStatus},
};
use egui::{
    Align2, Color32, Rect, Shape, Vec2, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

pub const PER_ITEM: Text = Text("One per item of {}", "Une par élément de {}");
const LOOPS_BACK: Text = Text("Loops back to {}", "Repart vers {}");
const TURN: Text = Text(
    "Round {round} of {max}: back to {from} until {condition}",
    "Tour {round} sur {max}\u{a0}: retour à {from} jusqu'à {condition}",
);
pub const HELD: Text = Text("Waiting to continue", "Attend la suite");

/// How a loop stands, which its line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goes {
    Idle,
    Live,
    Over,
    Failed,
}

/// All that a card shows: it is laid out again when one of these is another.
#[derive(PartialEq)]
pub struct Card {
    id: String,
    title: String,
    pub status: StepStatus,
    is_held: bool,
    under: String,
    time: Worked,
    count: String,
    round: Option<(String, Goes)>,
    bar: Vec<StepStatus>,
    back: String,
    tip: String,
}

/// What a step runs on: what its first execution did, or what was planned for it.
pub fn runs_on(view: &View, profiles: &[Profile], node: &Node, step: Option<&Step>, one: Option<&Instance>) -> String {
    let store: &Store = view.store;
    let started = one.or_else(|| node.instances.iter().find(|one| one.provider_id.is_some()));
    let started = started.filter(|one| one.provider_id.is_some());
    let profile = profiles.iter().find(|own| Some(&own.id) == node.profile_id.as_ref());
    let planned = step.and_then(|step| step.model.as_deref());
    let name = |provider: &str, id: Option<&str>| {
        let models = store.provider(provider).map_or(&[][..], |provider| &provider.models);
        let known = models.iter().find(|model| id.map_or(model.default, |id| id == model.id));
        known.map_or_else(|| id.unwrap_or_else(|| store.agent(provider)).to_string(), |model| model.name.clone())
    };
    let model = match (started, planned, profile) {
        (Some(one), ..) => one.provider_id.as_deref().map(|provider| name(provider, one.model.as_deref())),
        (None, Some(planned), _) => Some(planned.to_string()),
        (None, None, Some(own)) => Some(name(&own.provider_id, Some(&own.model))),
        (None, None, None) => None,
    };
    let effort = started.and_then(|one| one.effort.as_deref());
    let effort = effort.or_else(|| step?.effort.as_deref()).or_else(|| profile?.effort.as_deref());
    let there = started.and_then(|one| one.machine.as_ref().map(|there| there.name.clone()));
    let effort = effort.filter(|_| model.is_some()).map(|effort| choices::effort(view.set.words, view.store, effort));
    model.into_iter().chain(effort).chain(there).collect::<Vec<_>>().join(", ")
}

impl Card {
    pub fn new(view: &View, profiles: &[Profile], (run, plan): (&Run, &Plan), at: usize, now: Time) -> Self {
        let (words, node) = (view.set.words, &run.nodes[at]);
        let step = run.plan.steps.iter().find(|step| step.id == node.id);
        let is_held = said::is_held(run, node);
        let never = !node.instances.iter().any(|one| one.started_at.is_some());
        let error = node.error.as_ref().map(|error| said::step_error(words, run, node, error));
        let under = match (&error, &node.for_each) {
            _ if is_held => words.say(HELD).into(),
            (Some(error), _) if node.status == StepStatus::Stopped && never => error.clone(),
            _ if node.status == StepStatus::Skipped => words.say(said::status(node.status)).into(),
            (_, Some(path)) if node.instances.is_empty() => words.fill(PER_ITEM, path),
            _ => match runs_on(view, profiles, node, step, None) {
                on if on.is_empty() => words.say(said::status(node.status)).into(),
                on => on,
            },
        };
        let ends = plan.loops.iter().find(|around| around.to == at).zip(step.and_then(|step| step.repeat.as_ref()));
        let round = ends.map(|(around, repeat)| {
            let round = node.round.unwrap_or(1);
            let said = if round > repeat.max { round.to_string() } else { format!("{round}/{}", repeat.max) };
            (said, goes(run, &around.body, node))
        });
        let from = ends.map(|(around, _)| said::title(&run.nodes[around.from]));
        let turn = ends.zip(from.as_ref()).map(|((_, repeat), from)| {
            words
                .say(TURN)
                .replace("{round}", &node.round.unwrap_or(1).to_string())
                .replace("{max}", &repeat.max.to_string())
                .replace("{from}", from)
                .replace("{condition}", &said::condition(words, &repeat.until))
        });
        let (done, all) =
            (node.instances.iter().filter(|one| one.status == StepStatus::Done).count(), node.instances.len());
        let is_many = node.for_each.is_some() && all > 0;
        Self {
            id: node.id.clone(),
            title: said::title(node),
            status: node.status,
            is_held,
            under,
            time: said::worked(node.instances.iter().chain(node.previous.iter().flatten()), now),
            count: if is_many { format!("{done}/{all}") } else { String::new() },
            round,
            bar: if is_many { node.instances.iter().map(|one| one.status).collect() } else { Vec::new() },
            back: from.map(|from| words.fill(LOOPS_BACK, from)).unwrap_or_default(),
            tip: error.into_iter().chain(turn).collect::<Vec<_>>().join("\n"),
        }
    }

    pub fn goes(&self) -> Goes {
        self.round.as_ref().map_or(Goes::Idle, |(_, goes)| *goes)
    }

    /// The button is the second piece of it: see [`super::Graph::button`].
    pub fn lay(&self, set: &Setter, size: Vec2, (titles, wide, zoom): (usize, bool, f32)) -> Sheet {
        let theme = set.theme;
        let quiet = matches!(self.status, StepStatus::Waiting | StepStatus::Skipped);
        let whole = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut sheet = Sheet::default();
        let ground = if quiet { theme.background } else { theme.surface_2 };
        let is_skipped = self.status == StepStatus::Skipped;
        sheet.fill(whole, RADIUS_MD, ground, if is_skipped { Color32::TRANSPARENT } else { theme.border });
        let name = format!("{}, {}", self.title, self.stands(set));
        sheet.press(whole, name, Look::Bare, Order::Panel(Wish::Flip(format!("step {}", self.id))));
        sheet.known(sheet::whole());
        sheet.hint(&if self.tip.is_empty() { self.title.clone() } else { self.tip.clone() });
        if is_skipped {
            let inside = whole.shrink(0.5);
            let corners = [inside.left_top(), inside.right_top(), inside.right_bottom(), inside.left_bottom()];
            let around = [corners[0], corners[1], corners[2], corners[3], corners[0]];
            sheet.shape(Shape::Vec(Shape::dashed_line(&around, Theme::hairline(theme.edge), 4.0, 3.0)));
        }
        let pad = PAD * zoom;
        let middle = pad.y + TITLE * zoom / 2.0;
        self.mark(&mut sheet, set, pos2(pad.x + 6.0 * zoom, middle), zoom);
        let mut right = size.x - pad.x;
        if let Some((round, goes)) = &self.round {
            let ink = ink(theme, *goes);
            let said = set.line(round, Theme::text(Face::Text, 12.0 * zoom, ink), f32::INFINITY);
            let wide = said.size().x + 24.0 * zoom;
            let place = Rect::from_center_size(pos2(right - wide / 2.0, middle), vec2(wide, 19.0 * zoom));
            let ground = if *goes == Goes::Idle { theme.surface_3 } else { ink.gamma_multiply(0.15) };
            sheet.fill(place, 6, ground, Color32::TRANSPARENT);
            let turn = set.icon(icon::REFRESH, 11.0 * zoom, ink);
            sheet.mark(Align2::LEFT_CENTER, place.left_center() + vec2(5.0 * zoom, 0.0), turn);
            sheet.mark(Align2::RIGHT_CENTER, place.right_center() - vec2(5.0 * zoom, 0.0), said);
            right = place.left() - 6.0 * zoom;
        }
        if !self.count.is_empty() {
            let count = set.line(&self.count, Theme::text(Face::Text, 12.5 * zoom, theme.muted), f32::INFINITY);
            let wide = count.size().x;
            sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), count);
            right -= wide + 6.0 * zoom;
        }
        let left = pad.x + 20.0 * zoom;
        let ink = if quiet { theme.muted } else { theme.foreground };
        let mut title = LayoutJob::single_section(self.title.clone(), Theme::text(Face::Medium, TEXT_BODY * zoom, ink));
        title.wrap = TextWrapping { max_rows: titles, ..TextWrapping::wrap_at_width((right - left).max(10.0)) };
        sheet.mark(Align2::LEFT_TOP, pos2(left, pad.y - 0.5 * zoom), set.job(title));
        let mut middle = pad.y + titles as f32 * TITLE * zoom + LINE * zoom / 2.0;
        self.foot(&mut sheet, set, (pad.x, size.x - pad.x, middle), zoom);
        if !wide && !self.back.is_empty() {
            middle += LINE * zoom;
            let back =
                set.line(&self.back, Theme::text(Face::Text, TEXT_META * zoom, theme.muted), size.x - 2.0 * pad.x);
            sheet.mark(Align2::LEFT_CENTER, pos2(pad.x, middle), back);
        }
        self.bars(&mut sheet, theme, (pad.x, size.x - pad.x, size.y - pad.y - (BAR - 6.0) * zoom), zoom);
        sheet
    }

    fn stands<'a>(&self, set: &'a Setter) -> &'a str {
        set.words.say(if self.is_held { HELD } else { said::status(self.status) })
    }

    fn mark(&self, sheet: &mut Sheet, set: &Setter, at: egui::Pos2, zoom: f32) {
        let theme = set.theme;
        let (mark, ink) = match self.status {
            // Only what waits for the person is of this colour.
            StepStatus::Done if self.is_held => (icon::PAUSE, theme.live),
            StepStatus::Waiting => (icon::CIRCLE_DASHED, theme.faint),
            StepStatus::Done => (icon::CHECK, theme.success),
            StepStatus::Skipped => (icon::BAN, theme.faint),
            StepStatus::Running => return sheet.sign(at, Sign::State(State::Works)),
            StepStatus::Failed => return sheet.sign(at, Sign::State(State::Failed)),
            StepStatus::Stopped => return sheet.sign(at, Sign::State(State::Stopped)),
        };
        sheet.mark(Align2::CENTER_CENTER, at, set.icon(mark, 14.0 * zoom, ink));
    }

    /// Under the title: on what it runs, or why it does not, and at the end how long it took.
    fn foot(&self, sheet: &mut Sheet, set: &Setter, (left, mut right, middle): (f32, f32, f32), zoom: f32) {
        let (theme, words) = (set.theme, set.words);
        let text = |ink| Theme::text(Face::Text, TEXT_META * zoom, ink);
        match self.time {
            Worked::Never => {}
            Worked::Since(since) => {
                // The clock is of one size, which leaves no room beside it on a small card.
                sheet.clock(set, Align2::RIGHT_CENTER, pos2(right, middle), since, false);
                right -= 62.0;
            }
            Worked::For(from, to) => {
                let took = words.lasted((to.0 - from.0).max(0) as f32 / 1000.0);
                let took = set.line(took, text(theme.muted), f32::INFINITY);
                let wide = took.size().x;
                sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), took);
                right -= wide + 8.0 * zoom;
            }
        }
        let ink = if self.is_held { theme.live } else { theme.muted };
        if right - left > 24.0 {
            sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), set.line(&self.under, text(ink), right - left));
        }
    }

    /// One piece for each item of its list. Past what can be told apart, a share for each way they stand.
    fn bars(&self, sheet: &mut Sheet, theme: &Theme, (left, right, top): (f32, f32, f32), zoom: f32) {
        let count = self.bar.len();
        if count == 0 {
            return;
        }
        let mut all = self.bar.clone();
        let own = (right - left) / count as f32;
        let gap = if own > 5.0 { 2.0 } else { 0.0 };
        if gap == 0.0 {
            all.sort_by_key(|status| *status as u8);
        }
        let mut from = 0;
        while from < count {
            let same = all[from..].iter().take_while(|status| gap == 0.0 && **status == all[from]).count().max(1);
            let ink = match all[from] {
                StepStatus::Done => theme.success,
                StepStatus::Running => theme.accent_text,
                StepStatus::Failed | StepStatus::Stopped => theme.danger,
                StepStatus::Waiting | StepStatus::Skipped => theme.surface_3,
            };
            let place =
                Rect::from_min_size(pos2(left + from as f32 * own, top), vec2(same as f32 * own - gap, 4.0 * zoom));
            sheet.fill(place, 2, ink, Color32::TRANSPARENT);
            from += same;
        }
    }
}

/// How the steps that run again stand, by the one that says when they are done.
fn goes(run: &Run, body: &[bool], last: &Node) -> Goes {
    let mut within = run.nodes.iter().zip(body).filter(|(_, is_in)| **is_in);
    if within.any(|(node, _)| node.status == StepStatus::Running) {
        return Goes::Live;
    }
    match last.status {
        StepStatus::Failed | StepStatus::Stopped => Goes::Failed,
        StepStatus::Done => Goes::Over,
        StepStatus::Waiting | StepStatus::Running | StepStatus::Skipped => Goes::Idle,
    }
}

pub fn ink(theme: &Theme, goes: Goes) -> Color32 {
    match goes {
        Goes::Idle => theme.muted,
        Goes::Live => theme.accent_text,
        Goes::Over => theme.success,
        Goes::Failed => theme.danger,
    }
}
