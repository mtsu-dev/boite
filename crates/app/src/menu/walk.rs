//! The keys that go from one line of a menu to the next.

use crate::composer;
use egui::{EventFilter, FocusDirection, Id, Key, Modifiers, Response, Ui};

/// The lines of one menu, by the frame they were drawn in.
#[derive(Clone, Default)]
struct Lines {
    frame: u64,
    now: Vec<Id>,
    all: Vec<Id>,
}

/// The arrows go from this line to the others and around, Home and End to the ends. A menu that just opened leaves the
/// keyboard where it is until one of them is pressed.
pub fn walk(ui: &Ui, line: &Response) {
    let (key, frame, last_held) =
        (ui.layer_id().id.with("lines"), ui.ctx().cumulative_frame_nr(), Id::unique("held line"));
    let all = ui.data_mut(|data| {
        let lines = data.get_temp_mut_or_default::<Lines>(key);
        let begins = lines.frame != frame;
        if begins {
            let drawn = std::mem::take(&mut lines.now);
            lines.all = if lines.frame + 1 < frame { Vec::new() } else { drawn };
            lines.frame = frame;
        }
        lines.now.push(line.id);
        if begins { lines.all.clone() } else { Vec::new() }
    });
    if line.has_focus() {
        let keeps = EventFilter { vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(line.id, keeps));
        ui.data_mut(|data| data.insert_temp(last_held, (key, frame)));
    }
    if all.is_empty() {
        return;
    }
    let held = ui.memory(|memory| memory.focused());
    let at = held.and_then(|held| all.iter().position(|id| *id == held));
    // A field in the menu keeps its keys, and the lines that opened beside this one have theirs.
    let writes = held.is_some_and(|held| held != composer::field()) && ui.ctx().text_edit_focused();
    let beside = ui.data(|data| data.get_temp::<(Id, u64)>(last_held));
    if at.is_none() && (writes || beside.is_some_and(|(menu, then)| menu != key && then + 1 >= frame)) {
        return;
    }
    let last = all.len() - 1;
    let ways = [
        (Key::ArrowDown, at.map_or(0, |at| if at == last { 0 } else { at + 1 })),
        (Key::ArrowUp, at.and_then(|at| at.checked_sub(1)).unwrap_or(last)),
        (Key::Home, 0),
        (Key::End, last),
    ];
    let pressed = |(key, _): &&(Key, usize)| ui.input_mut(|input| input.consume_key(Modifiers::NONE, *key));
    if let Some((_, to)) = ways.iter().find(pressed) {
        ui.memory_mut(|memory| {
            memory.move_focus(FocusDirection::None);
            memory.request_focus(all[*to]);
        });
    }
}
