//! A page stays where it is under the eyes of its person when what is above them comes late, grows or goes.

use crate::wheel;
use egui::{
    Align, AsIdSalt, Context, Id, IdSalt, Rangef, Rect, ScrollArea, Ui, scroll_area::State, style::ScrollAnimation,
};

/// What can be found again in the next frame, and how far down the page it is.
type Lines = Vec<(Id, f32)>;

/// Where a page was asked to go, until it is there.
#[derive(Clone, Copy)]
struct Goal {
    /// How far down the page it is.
    range: Rangef,
    align: Option<Align>,
    animation: ScrollAnimation,
    until: f64,
    /// The line it is nearest to, which says where it is once something came or went over it.
    near: Option<(Id, f32)>,
    /// What scrolled before it, which leads nowhere else.
    before: State,
}

/// Where a line is among these. Two of one name say nothing.
fn find(lines: &Lines, line: Id) -> Option<f32> {
    let mut all = lines.iter().filter(|(one, _)| *one == line);
    all.next().filter(|_| all.next().is_none()).map(|(_, at)| *at)
}

fn drawn() -> Id {
    Id::unique("the lines of the page being drawn")
}

/// Says where a line of the page is.
pub fn mark(ui: &Ui, line: impl AsIdSalt, top: f32) {
    let line = ui.scope_id().with(line);
    ui.data_mut(|data| data.get_temp_mut_or_default::<Lines>(drawn()).push((line, top)));
}

/// Where what has the focus was drawn in this frame, if it belongs to the page.
pub fn held(ui: &Ui) -> Option<(Id, Rect)> {
    let focused = ui.memory(|memory| memory.focused())?;
    let drawn = ui.ctx().viewport(|viewport| viewport.this_pass.widgets.get(focused).copied())?;
    // What is beside the page is not cut where the page is.
    let (seen, clip) = (drawn.interact_rect, ui.clip_rect());
    // What is out of sight was cut at an end of its own page, and not at one of another over or under this one.
    let is_cut_here = seen.height() >= 0.0 || seen.top() == clip.top() || seen.bottom() == clip.bottom();
    let is_mine = drawn.layer_id == ui.layer_id() && seen.intersect(clip) == seen && is_cut_here;
    is_mine.then_some((focused, drawn.rect))
}

/// Has this page begin at its top, as in a dialog that comes, wherever it was the last time.
pub fn begin(ctx: &Context, id: impl AsIdSalt) {
    let salt = IdSalt::new(id);
    ctx.data_mut(|data| {
        data.remove::<Lines>(Id::unique(("what is in sight", salt)));
        data.remove::<Goal>(Id::unique(("where to go", salt)));
        data.insert_temp(Id::unique(("where to be", salt)), 0.0_f32);
    });
}

/// Has what is `inside` scroll.
pub fn scroll(ui: &mut Ui, id: impl AsIdSalt, inside: impl FnOnce(&mut Ui)) {
    let salt = IdSalt::new(id);
    let seen = Id::unique(("what is in sight", salt));
    let (back, goes) = (Id::unique(("where to be", salt)), Id::unique(("where to go", salt)));
    let mut area = ScrollArea::vertical().id_salt(salt).auto_shrink(false);
    let (due, goal) = ui.data_mut(|data| {
        data.remove_temp::<Lines>(drawn());
        let goal = data.get_temp::<Goal>(goes);
        data.remove::<Goal>(goes);
        (data.remove_temp::<f32>(back), goal)
    });
    if let Some(offset) = due {
        area = area.vertical_scroll_offset(offset);
    }
    // Who scrolls goes where they want.
    let (time, scrolls) = ui
        .input(|input| (input.time, input.smooth_scroll_delta().y != 0.0 || input.events.iter().any(wheel::is_reader)));
    let mut goal = goal.filter(|_| !scrolls);
    let before = goal.map(|goal| goal.before).or_else(|| State::load(ui.ctx(), ui.make_persistent_id(salt)));
    let shown = area.show(ui, |ui| {
        let top = ui.max_rect().top();
        inside(ui);
        let mut lines = ui.data_mut(|data| data.remove_temp::<Lines>(drawn())).unwrap_or_default();
        // What a person types in or stands on comes before what they only see.
        let held = held(ui).map(|(id, rect)| (id, rect.top()));
        if let Some(held) = held {
            lines.insert(0, held);
        }
        let clip = ui.clip_rect().y_range();
        lines.iter_mut().for_each(|(_, at)| *at -= top);
        let in_sight = lines.iter().filter(|(_, at)| clip.contains(at + top)).copied().collect::<Lines>();
        let mut strays = false;
        if let Some(asked) = ui.ctx().viewport(|viewport| viewport.this_pass.scroll_target[1]) {
            let range = Rangef::new(asked.range.min - top, asked.range.max - top);
            let far = |at: f32| (at - range.center()).abs();
            let near = lines.iter().copied().min_by(|one, other| far(one.1).total_cmp(&far(other.1)));
            let (align, animation) = (asked.align, asked.animation);
            let until = time + f64::from(animation.duration.max);
            goal = Some(Goal { range, align, animation, until, near, before: before.unwrap_or_default() });
        } else if let Some(goal) = &mut goal {
            if let Some((line, was)) = &mut goal.near
                && let Some(at) = find(&lines, *line)
            {
                let by = at - *was;
                strays = by.abs() >= 1.0;
                (*was, goal.range) = (at, Rangef::new(goal.range.min + by, goal.range.max + by));
            }
            if due.is_some() {
                let range = Rangef::new(goal.range.min + top, goal.range.max + top);
                let place = Rect::from_x_y_ranges(ui.clip_rect().x_range(), range);
                ui.scroll_to_rect_animation(place, goal.align, goal.animation);
                goal.until = time + f64::from(goal.animation.duration.max);
            }
        }
        (top, lines, in_sight, held.map(|(id, _)| id), strays)
    });
    let (top, lines, in_sight, held, strays) = shown.inner;
    let before = ui.data(|data| data.get_temp::<Lines>(seen)).unwrap_or_default();
    let moved = before.iter().find_map(|(line, was)| Some((*line, find(&lines, *line)? - was)));
    // At its top a page shows what comes there, unless its person is at something in it. What it scrolled is measured
    // as it was drawn: a page that got shorter says less already.
    let offset = shown.inner_rect.top() - top;
    let by = moved.filter(|(line, by)| by.abs() >= 1.0 && (offset > 0.0 || held == Some(*line)));
    let now = by.map_or(in_sight, |(_, by)| before.into_iter().map(|(line, at)| (line, at + by)).collect());
    ui.data_mut(|data| data.insert_temp(seen, now));
    if by.is_some() || strays {
        let to = offset + by.map_or(0.0, |(_, by)| by);
        ui.data_mut(|data| data.insert_temp(back, to.max(0.0)));
        // It is asked again from there, and not where it was before the change.
        if let Some(goal) = goal {
            goal.before.store(ui.ctx(), shown.id);
        }
        ui.ctx().request_discard("what is above has another height");
        ui.ctx().request_repaint();
    }
    // What was scrolled in a frame shows in the next one.
    let is_there = |goal: &Goal| time > goal.until && (shown.state.unclamped_offset().y - offset).abs() < 1.0;
    if let Some(goal) = goal.filter(|goal| by.is_some() || strays || !is_there(goal)) {
        ui.data_mut(|data| data.insert_temp(goes, goal));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{RawInput, pos2, vec2};

    /// Which line a page goes to, and how.
    type To = (u32, Option<Align>, ScrollAnimation);

    /// A page of forty lines, with this much over the first and over the twentieth. Gives where its thirtieth line is
    /// once the frame is over.
    fn frame(ctx: &Context, (first, twentieth): (f32, f32), goes: Option<To>) -> f32 {
        let mut at = 0.0;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let input = RawInput { screen_rect: Some(screen), ..RawInput::default() };
        let mut frame = ctx.run_ui(input, |ui| {
            scroll(ui, "page", |ui| {
                ui.add_space(first);
                for line in 0..40 {
                    if line == 20 {
                        ui.add_space(twentieth);
                    }
                    let rect = ui.allocate_space(vec2(100.0, 30.0)).1;
                    mark(ui, line, rect.top());
                    if line == 30 {
                        at = rect.top();
                    }
                    // It is asked once.
                    if let Some((_, align, animation)) = goes.filter(|(to, ..)| *to == line)
                        && ui.ctx().current_pass_index() == 0
                    {
                        ui.scroll_to_rect_animation(rect, align, animation);
                    }
                }
            });
        });
        frame.textures_delta.clear();
        at
    }

    #[test]
    fn what_comes_above_moves_nothing_in_sight() {
        let ctx = Context::default();
        frame(&ctx, (0.0, 0.0), Some((30, None, ScrollAnimation::none())));
        frame(&ctx, (0.0, 0.0), None);
        let was = frame(&ctx, (0.0, 0.0), None);
        assert!((0.0..300.0).contains(&was), "it is in sight: {was}");
        for above in [833.0, 833.0, 200.0, 0.0] {
            let now = frame(&ctx, (above, 0.0), None);
            assert!((now - was).abs() < 1.0, "{above} above: {was}, then {now}");
        }
    }

    #[test]
    fn a_page_goes_where_it_is_asked_while_what_is_over_it_comes_or_goes() {
        let ways = [(None, ScrollAnimation::none()), (Some(Align::Center), ScrollAnimation::default())];
        for (align, animation) in ways {
            // Where it ends when its line takes `room` from the frame `late` on.
            let ends = |from: u32, room: (f32, f32), late: u32| {
                let ctx = Context::default();
                let was = (50.0, 50.0);
                frame(&ctx, was, None);
                frame(&ctx, was, Some((from, None, ScrollAnimation::none())));
                (0..3).for_each(|_| _ = frame(&ctx, was, None));
                assert!(frame(&ctx, was, None) > 300.0, "it is out of sight");
                for nth in 0..60 {
                    let goes = (nth == 0).then_some((30, align, animation));
                    frame(&ctx, if nth < late { was } else { room }, goes);
                }
                frame(&ctx, room, None)
            };
            for from in [0, 12] {
                let want = ends(from, (50.0, 50.0), 0);
                assert!((0.0..=270.0).contains(&want), "it is in sight: {want}");
                for room in [(16.0, 50.0), (84.0, 50.0), (0.0, 0.0), (450.0, 50.0), (50.0, 450.0), (0.0, 450.0)] {
                    for late in 0..6 {
                        let end = ends(from, room, late);
                        // One that only wants to be seen may be anywhere in sight.
                        let is_there =
                            if align.is_some() { (end - want).abs() < 2.0 } else { (0.0..=270.0).contains(&end) };
                        assert!(is_there, "{align:?} from {from}, {room:?} at {late}: {end}, not {want}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_page_at_its_top_shows_what_comes_there() {
        let ctx = Context::default();
        frame(&ctx, (0.0, 0.0), None);
        let was = frame(&ctx, (0.0, 0.0), None);
        assert_eq!(frame(&ctx, (50.0, 0.0), None), was + 50.0);
    }
}
