//! The two sides of the dialog: those that can go together, and what they become.

use super::{
    Merging,
    lines::{check, says, tells, two, wears},
    plan, sub,
};
use crate::{
    app::{Order, View},
    form::{self, CONTROL, Field, Form, button_wide},
    mochis::{face, meet, sheet::rules},
    sheet::Look,
    texts::{ANSWER, CHECK_AGAIN, DONE, OPEN, RETRY, Text},
    theme::{Face, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::{
    MochiId,
    merges::{Block, Candidate, UndoBlock},
    mochis::Get,
};
use egui::{Key, Rect, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo, accesskit::Role, pos2, vec2};

const YOURS: Text = Text("Your mochis", "Vos mochis");
const AFTER: Text = Text("Your mochis, after", "Vos mochis, après");
const BECOME: Text = Text("Become", "Deviennent");
const NAME: Text = Text("Name of the merged mochi", "Nom du mochi regroupé");
const TO_READ: Text = Text("To read before merging", "À lire avant fusion");
const UNREAD: [Text; 2] =
    [Text("1 unread reply", "1 réponse non lue"), Text("{} unread replies", "{} réponses non lues")];
const PICK_TWO: Text = Text("Check at least two mochis.", "Cochez au moins deux mochis.");
const SUBMIT: Text = Text("Merge", "Regrouper");
const MERGES: Text = Text("Merging", "Regroupement");
const KEPT: Text = Text("Nothing lost", "Rien perdu");
const IN_ARCHIVES: Text = Text(
    "the old mochis are in the archives, with their conversation",
    "les anciens mochis sont dans les archives, avec leur conversation",
);
pub const UNMERGE: Text = Text("Undo", "Défaire");
const UNMERGES: Text = Text("Undoing", "Annulation");
const FOOT: f32 = 48.0;

/// One of the list, as the person sees it.
struct Row<'a> {
    one: &'a Candidate,
    /// It goes with the others, or is the one that was made.
    on: bool,
    /// The person can say so.
    may: bool,
    /// The keyboard goes there.
    first: bool,
}

impl Merging {
    pub(super) fn left(&mut self, ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let (mut toggled, mut seen, mut again) = (None, None, false);
        let mut written = std::mem::take(&mut self.written);
        let words = view.set.words;
        form::page(ui, *view, (place, f32::INFINITY, "merge from"), (&mut written, orders), |form| {
            if let Some(done) = &self.done {
                form.card(words.say(AFTER), |form| match &done.after {
                    None => form.wait(),
                    Some(all) => {
                        for one in all {
                            row(
                                form,
                                &Row { one, on: one.agent_id == done.merged.agent_id, may: false, first: false },
                                true,
                            );
                        }
                    }
                });
                return;
            }
            form.card(words.say(YOURS), |form| {
                let Some(said) = &self.said else {
                    return if self.problem.is_none() {
                        form.wait()
                    };
                };
                for one in &said.candidates {
                    let row_of = Row {
                        one,
                        on: self.checked.contains(&one.agent_id),
                        may: one.blocked.is_none() && !self.is_sent(),
                        first: !std::mem::replace(&mut self.held, true),
                    };
                    let (pressed, fixed) = row(form, &row_of, false);
                    toggled = pressed.then_some(one.agent_id).or(toggled);
                    match one.blocked.filter(|_| fixed) {
                        Some(Block::Busy | Block::Waiting) => seen = Some(one.agent_id),
                        Some(Block::Moving | Block::Builtin) => again = true,
                        None => {}
                    }
                }
            });
        });
        self.written = written;
        if let Some(id) = toggled {
            self.toggle(id, orders);
        }
        if let Some(id) = seen {
            self.visit(view, id, orders);
        }
        if again {
            self.again();
        }
    }

    /// Goes to its conversation, with only the way back here over it.
    fn visit(&mut self, view: &View, id: MochiId, orders: &mut Vec<Order>) {
        self.aside = true;
        orders.push(view.store.mochis.iter().find(|mochi| mochi.id == id).map_or_else(|| meet(id), face::open));
    }

    pub(super) fn right(&mut self, ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let theme = view.set.theme;
        let why = self.problem.as_ref().or(self.refusal.as_ref());
        let why = why.map(|why| view.set.text(why, Theme::text(Face::Text, TEXT_META, theme.danger), place.width()));
        let tall = why.as_ref().map_or(0.0, |why| why.size().y + 8.0);
        let (page, foot) = place.split_top_bottom_at_y(place.bottom() - FOOT - tall);
        let mut written = std::mem::take(&mut self.written);
        let (mut seen, mut sends) = (None, false);
        form::page(ui, *view, (page, f32::INFINITY, "merge to"), (&mut written, orders), |form| {
            if self.done.is_some() { self.made(form) } else { (seen, sends) = self.becomes(form) }
        });
        self.written = written;
        if let Some(id) = seen {
            self.visit(view, id, orders);
        }
        let mut ui = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("merge foot"));
        if let Some(why) = why {
            let read =
                ui.interact(Rect::from_min_size(foot.min, why.size()), ui.scope_id().with("why"), Sense::hover());
            read.widget_info(|| WidgetInfo::labeled(Role::Alert, true, why.text()));
            ui.painter().galley(foot.min, why, theme.danger);
        }
        let foot = foot.with_min_y(foot.bottom() - CONTROL);
        if self.done.is_some() {
            self.undoing(&mut ui, view, foot, orders)
        } else {
            self.ends(&mut ui, view, foot, sends, orders)
        }
    }

    /// Its face and name, what is to be read before, and the plan. Gives the one to go and read, and whether Enter was
    /// pressed in the name.
    fn becomes(&mut self, form: &mut Form) -> (Option<MochiId>, bool) {
        let (set, words) = (form.view.set, form.view.set.words);
        let (mut seen, mut sends) = (None, false);
        let Some(said) = &self.said else { return (None, false) };
        let find = |id: MochiId| said.candidates.iter().find(|one| one.agent_id == id);
        let is_free = !self.is_sent();
        let mut name = self.name.clone().unwrap_or_default();
        form.card(words.say(BECOME), |form| {
            let rect = form.room(68.0);
            if let Some(one) = find(self.into) {
                wears(form, set, one, true, (pos2(rect.left() + 20.0, rect.center().y), 20.0));
            }
            let field = Rect::from_min_max(
                pos2(rect.left() + 54.0, rect.center().y - CONTROL / 2.0),
                pos2(rect.right(), rect.center().y + CONTROL / 2.0),
            );
            form.part("name", is_free, |form| {
                let called = words.say(NAME);
                let was = form.has(called);
                let written = form.write(field, called, &name, Field::default());
                if let Some(now) = written.or_else(|| form.held(called).map(Into::into)) {
                    name = now.chars().take(super::LONGEST).collect();
                }
                sends = was && form.ui.input(|input| input.key_pressed(Key::Enter));
            });
            seen = self.unread(form, is_free);
            let Some(plan) = self.plan() else { return };
            // Why it cannot be done comes first: the plan is longer than the dialog.
            let called = |list: &str| rules::called(list).map_or_else(|| list.into(), |name| words.say(name).into());
            for problem in &plan.problems {
                form.note(&plan::problem(words, problem, called), set.theme.danger);
            }
            let weigh = |one: &Candidate| format!("{} · {}", one.name, words.short(one.memory as u64));
            let books: Vec<_> = plan.agent_ids.iter().filter_map(|id| find(*id)).map(weigh).collect();
            for line in plan::lines(words, plan, (name.trim(), books.join(", "))) {
                says(form, &line);
            }
        });
        self.name = Some(name);
        (seen, sends)
    }

    /// What the checked ones said and nobody read, which would wait in the archives.
    fn unread(&self, form: &mut Form, is_free: bool) -> Option<MochiId> {
        let words = form.view.set.words;
        let known = form.view.store.facts.known::<Get>()?;
        let count = |id: MochiId| known.status.iter().find(|status| status.agent_id == id).map_or(0, |all| all.unread);
        let said = self.said.as_ref()?;
        let chosen = said.candidates.iter().filter(|one| self.checked.contains(&one.agent_id));
        let all: Vec<_> = chosen.map(|one| (one, count(one.agent_id))).filter(|(_, count)| *count > 0).collect();
        if all.is_empty() {
            return None;
        }
        let mut seen = None;
        form.note(words.say(TO_READ), form.view.set.theme.muted);
        for (one, count) in all {
            let what = plan::counted(words, u64::from(count), UNREAD);
            // A phone has no room for both in one line.
            let what = if form.wide() < NARROW_ROW {
                let name = Theme::text(Face::Text, TEXT_META, form.view.set.theme.foreground);
                let place = form.more(20.0);
                let name = form.view.set.line(&one.name, name, place.width());
                form.read(place.min, name, form.view.set.theme.foreground);
                what
            } else {
                words.either(format!("{}: {what}", one.name), format!("{}\u{a0}: {what}", one.name))
            };
            form.part(one.agent_id, is_free, |form| {
                let rect = form.more(CONTROL);
                let look = (Some(icon::ARROW_RIGHT), &*what);
                if form.start(&mut { rect.left() }, rect.center().y, look, Look::Bare).clicked() {
                    seen = Some(one.agent_id);
                }
            });
        }
        seen
    }

    /// The button that does it, and how many there will be.
    fn ends(&mut self, ui: &mut Ui, view: &View, foot: Rect, sends: bool, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let does = words.say(if self.merges.is_some() { MERGES } else { SUBMIT });
        if self.problem.is_some() {
            let place = foot.with_max_x(foot.left() + button_wide(set, words.say(RETRY)));
            if form::button(ui, set, place, ("", words.say(RETRY)), Look::Outline) {
                self.again();
            }
            return;
        }
        let place = foot.with_max_x(foot.left() + button_wide(set, does));
        let is_ready = self.is_ready();
        let mut inside = ui.new_child(UiBuilder::new().max_rect(place).id_salt("does"));
        if !is_ready {
            inside.disable();
        }
        let pressed = form::button(&inside, set, place, ("", does), Look::Primary);
        let tally = match (self.plan(), &self.said) {
            (Some(plan), Some(said)) => {
                let before = said.candidates.len();
                format!("{before} mochis → {}", before + 1 - plan.agent_ids.len())
            }
            _ if self.checked.len() > 1 => String::new(),
            _ => words.say(PICK_TWO).into(),
        };
        tells(ui, set, foot.with_min_x(place.right() + 14.0), &tally);
        if is_ready && (pressed || sends) {
            self.submit(orders);
        }
    }

    /// What was made, and what became of the others.
    fn made(&self, form: &mut Form) {
        let (set, words) = (form.view.set, form.view.set.words);
        let Some(done) = &self.done else { return };
        form.card(words.say(DONE), |form| {
            let rect = form.room(68.0);
            let after = done.after.iter().flatten().find(|one| one.agent_id == done.merged.agent_id);
            if let Some(one) = after {
                wears(form, set, one, true, (pos2(rect.left() + 20.0, rect.center().y), 20.0));
            }
            let (count, names) = (done.merged.from.len(), done.merged.from.join(", "));
            let about = words
                .either(format!("follows {count} domains: {names}"), format!("suit {count} domaines\u{a0}: {names}"));
            two(form, rect.with_min_x(rect.left() + 54.0), (&done.merged.name, &about, set.theme.muted));
            let line = plan::Line { name: KEPT, says: words.say(IN_ARCHIVES).into(), hints: Vec::new() };
            says(form, &line);
            if let Some(why) = self.kept(form.view) {
                form.note(words.say(plan::kept(why)), set.theme.muted);
            }
        });
    }

    /// Why what was made cannot be undone now: its first turn runs at once.
    fn kept(&self, view: View) -> Option<UndoBlock> {
        let id = self.done.as_ref()?.merged.agent_id;
        let status = view.store.facts.known::<Get>()?.status.iter().find(|status| status.agent_id == id)?;
        status.merged.as_ref()?.undo
    }

    fn undoing(&mut self, ui: &mut Ui, view: &View, foot: Rect, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let Some(done) = &self.done else { return };
        let does = words.say(if self.undoes.is_some() { UNMERGES } else { UNMERGE });
        let place = foot.with_max_x(foot.left() + button_wide(set, does));
        let mut inside = ui.new_child(UiBuilder::new().max_rect(place).id_salt("does"));
        if self.is_sent() || self.kept(*view).is_some() {
            inside.disable();
        }
        let (id, before) = (done.merged.agent_id, done.before);
        let pressed = form::button(&inside, set, place, ("", does), Look::Outline);
        if let Some(after) = &done.after {
            let count = after.len();
            let tally = words
                .either(format!("{count} mochis instead of {before}"), format!("{count} mochis au lieu de {before}"));
            tells(ui, set, foot.with_min_x(place.right() + 14.0), &tally);
        }
        if pressed {
            self.undo(id, orders);
        }
    }
}

/// Under this width a line has what is at its end under it, this tall.
const NARROW_ROW: f32 = 300.0;
const FIX: f32 = 40.0;

/// Says whether it was pressed, and whether what is at its end was.
fn row(form: &mut Form, row: &Row, is_after: bool) -> (bool, bool) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let one = row.one;
    let rect = form.room(56.0);
    let (mut right, middle) = (rect.right(), rect.center().y);
    let why = one.blocked.filter(|_| !is_after).map(|block| (block, plan::blocked(block)));
    let fix = why.and_then(|(block, _)| match block {
        Block::Builtin => None,
        Block::Busy => Some(OPEN),
        Block::Waiting => Some(ANSWER),
        Block::Moving => Some(CHECK_AGAIN),
    });
    let mut fixed = false;
    let id = form.ui.scope_id().with(("merge row", one.agent_id));
    // A phone has no room for it beside the words.
    let under = (fix.is_some() && form.wide() < NARROW_ROW).then(|| form.more(FIX));
    let (mut end, level) = under.map_or((right, middle), |under| (under.right(), under.top() + FIX / 2.0 - 4.0));
    form.part(("fix", one.agent_id), true, |form| {
        fixed = fix.is_some_and(|fix| form.end(&mut end, level, (None, words.say(fix)), Look::Outline).clicked());
    });
    if under.is_none() {
        right = end;
    }
    let place = rect.with_max_x(right - 6.0);
    let mut left = place.left();
    let mut pressed = false;
    if !is_after {
        let sense = if row.may { Sense::click() } else { Sense::hover() };
        let mut said = form.ui.interact(place.expand2(vec2(8.0, 0.0)), id, sense);
        said.widget_info(|| WidgetInfo::selected(Role::CheckBox, row.may, row.on, &one.name));
        if let Some((_, [_, whole])) = why {
            said = said.on_hover_text(words.say(whole));
        }
        if row.first {
            said.request_focus();
        }
        if row.may && said.hovered() {
            form.ui.painter().rect_filled(said.rect, RADIUS_SM, theme.hover);
            form.ui.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if said.has_focus() {
            form.ui.painter().rect_stroke(said.rect, RADIUS_SM, (2.0, theme.accent), StrokeKind::Inside);
        }
        check(form.ui, set, pos2(left + 8.0, middle), row.on, why.is_none());
        pressed = said.clicked();
        left += 28.0;
    }
    wears(form, set, one, row.on, (pos2(left + 13.0, middle), 13.0));
    let (about, ink) = match why {
        Some((_, [short, _])) => (words.say(short).to_string(), theme.muted),
        None => (sub(words, one), theme.muted),
    };
    two(form, place.with_min_x(left + 36.0), (&one.name, &about, ink));
    (pressed, fixed)
}
