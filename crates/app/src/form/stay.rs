//! A page stays where it is under the eyes of its person when what is above them comes late, grows or goes.

use egui::{AsIdSalt, Id, IdSalt, Rect, ScrollArea, Ui};

/// What can be found again in the next frame, and how far down the page it is.
type Lines = Vec<(Id, f32)>;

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
    let is_mine =
        drawn.layer_id == ui.layer_id() && drawn.interact_rect.intersect(ui.clip_rect()) == drawn.interact_rect;
    is_mine.then_some((focused, drawn.rect))
}

/// Has what is `inside` scroll.
pub fn scroll(ui: &mut Ui, id: impl AsIdSalt, inside: impl FnOnce(&mut Ui)) {
    let salt = IdSalt::new(id);
    let (seen, back) = (Id::unique(("what is in sight", salt)), Id::unique(("where to be", salt)));
    let mut area = ScrollArea::vertical().id_salt(salt).auto_shrink(false);
    let due = ui.data_mut(|data| {
        data.remove_temp::<Lines>(drawn());
        data.remove_temp::<f32>(back)
    });
    if let Some(offset) = due {
        area = area.vertical_scroll_offset(offset);
    }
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
        (top, lines, in_sight, held.map(|(id, _)| id))
    });
    let (top, lines, in_sight, held) = shown.inner;
    let before = ui.data(|data| data.get_temp::<Lines>(seen)).unwrap_or_default();
    let moved = before.iter().find_map(|(line, was)| {
        let mut now = lines.iter().filter(|(one, _)| one == line);
        // Two of one name say nothing.
        let at = now.next().filter(|_| now.next().is_none())?.1;
        Some((*line, at - was))
    });
    // At its top a page shows what comes there, unless its person is at something in it. What it scrolled is measured
    // as it was drawn: a page that got shorter says less already.
    let offset = shown.inner_rect.top() - top;
    let by = moved.filter(|(line, by)| by.abs() >= 1.0 && (offset > 0.0 || held == Some(*line)));
    let now = by.map_or(in_sight, |(_, by)| before.into_iter().map(|(line, at)| (line, at + by)).collect());
    ui.data_mut(|data| data.insert_temp(seen, now));
    if let Some((_, by)) = by {
        ui.data_mut(|data| data.insert_temp(back, (offset + by).max(0.0)));
        ui.ctx().request_discard("what is above has another height");
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, pos2, vec2};

    /// A page of forty lines, under what is this tall. Gives where its thirtieth line is once the frame is over.
    fn frame(ctx: &Context, above: f32, goes: bool) -> f32 {
        let mut at = 0.0;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let input = RawInput { screen_rect: Some(screen), ..RawInput::default() };
        let mut frame = ctx.run_ui(input, |ui| {
            scroll(ui, "page", |ui| {
                ui.add_space(above);
                for line in 0..40 {
                    let rect = ui.allocate_space(vec2(100.0, 30.0)).1;
                    mark(ui, line, rect.top());
                    if line == 30 {
                        at = rect.top();
                        if goes {
                            ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
                        }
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
        frame(&ctx, 0.0, true);
        frame(&ctx, 0.0, false);
        let was = frame(&ctx, 0.0, false);
        assert!((0.0..300.0).contains(&was), "it is in sight: {was}");
        for above in [833.0, 833.0, 200.0, 0.0] {
            let now = frame(&ctx, above, false);
            assert!((now - was).abs() < 1.0, "{above} above: {was}, then {now}");
        }
    }

    #[test]
    fn a_page_at_its_top_shows_what_comes_there() {
        let ctx = Context::default();
        frame(&ctx, 0.0, false);
        let was = frame(&ctx, 0.0, false);
        assert_eq!(frame(&ctx, 50.0, false), was + 50.0);
    }
}
