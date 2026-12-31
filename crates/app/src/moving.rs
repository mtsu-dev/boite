//! What a conversation says of its way to another machine: who suggests it, how far it is, and where it is now.

use crate::{
    app::{Order, Shown, View},
    docked::{self, Notice, Way},
    menu::{self, going},
    sheet::Look,
    texts::{CANCEL_MOVE, CLOSE, OPEN_CONVERSATION, Text},
    theme::{icon, pad},
};
use api::{
    moves::{Cancel, MachineMove},
    threads::{Thread, ThreadParams},
};
use egui::{Rect, Ui};

const PROPOSED: Text =
    Text("The agent suggests moving this conversation", "L'agent propose de déplacer cette conversation");
const CHOOSE: Text = Text("Choose a machine", "Choisir une machine");
const UNKNOWN: Text =
    Text("This computer does not know that machine yet", "Cet ordinateur ne connaît pas encore cette machine");

/// In the place of the box, once nothing can be said here any more. Says how tall it is.
pub fn instead(ui: &Ui, view: &View, thread: &Thread, column: Rect, orders: &mut Vec<Order>) -> Option<f32> {
    use MachineMove::{Confirming, Moved, Moving};
    let leaves = matches!(thread.machine_move, Some(Moving { .. } | Confirming { .. } | Moved { .. }));
    leaves.then(|| draw(ui, view, thread, column, orders))
}

/// On top of the box, while it is still here. Says how much room it takes.
pub fn show(ui: &Ui, view: &View, thread: &Thread, rect: Rect, orders: &mut Vec<Order>) -> f32 {
    if thread.machine_move.is_none() {
        return 0.0;
    }
    draw(ui, view, thread, rect.with_max_y(rect.top() - pad::APART).with_min_y(f32::NEG_INFINITY), orders) + pad::APART
}

fn draw(ui: &Ui, view: &View, thread: &Thread, column: Rect, orders: &mut Vec<Order>) -> f32 {
    let (set, words) = (view.set, view.set.words);
    let Some(state) = &thread.machine_move else { return 0.0 };
    let stop = || Order::tell::<Cancel>(ThreadParams { thread_id: thread.id });
    // The first line says how far it is, the next one why.
    let said = going(words, thread).unwrap_or_else(|| words.say(PROPOSED).to_string());
    let title = said.lines().next().unwrap_or_default();
    let reason = match state {
        MachineMove::Proposed { reason }
        | MachineMove::Failed { reason, .. }
        | MachineMove::Confirming { reason, .. } => reason,
        _ => "",
    };
    let lines = if reason.is_empty() { Vec::new() } else { vec![words.kept(reason)] };
    let goes = menu::can_go(view, thread);
    let there = match state {
        MachineMove::Moved { target, thread } => {
            let seat = view.machines.seat(&target.core_id);
            seat.zip(thread.thread_id.parse().ok()).map(|(seat, id)| Order::Show(Shown::Thread(id)).on(seat))
        }
        _ => None,
    };
    let open = Way { hint: words.say(UNKNOWN), off: true, ..Way::new(words.say(OPEN_CONVERSATION), Look::Primary) };
    let open = if there.is_some() { Way { hint: "", off: false, ..open } } else { open };
    let ways = match state {
        MachineMove::Moved { .. } => vec![open],
        MachineMove::Waiting { .. } => vec![Way::new(words.say(CANCEL_MOVE), Look::Outline)],
        MachineMove::Proposed { .. } | MachineMove::Failed { .. } => {
            let choose = goes.then(|| Way::new(words.say(CHOOSE), Look::Primary));
            choose.into_iter().chain([Way::new(words.say(CLOSE), Look::Outline)]).collect()
        }
        MachineMove::Moving { .. } | MachineMove::Confirming { .. } => Vec::new(),
    };
    let ink = if matches!(state, MachineMove::Failed { .. }) { set.theme.danger } else { set.theme.muted };
    let notice = Notice { sign: (icon::MOVE, ink), title, info: None, lines: &lines, ways: &ways };
    let (tall, pressed) = docked::show(ui, view, &notice, column);
    match (state, &pressed[..]) {
        (MachineMove::Moved { .. }, [open]) if open.clicked() => orders.extend(there),
        (MachineMove::Moved { .. }, _) => (),
        (_, [choose, close]) => {
            menu::under(choose, |ui| menu::targets(ui, view, thread, orders));
            if close.clicked() {
                orders.push(stop());
            }
        }
        (_, [only]) if only.clicked() => orders.push(stop()),
        _ => (),
    }
    tall
}
