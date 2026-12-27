//! What the agent set itself to do.

use crate::{
    app::View,
    ongoing,
    order::State,
    panel::page::{Mark, Row, Rows},
    sheet::{Sheet, Sign},
    store::Doing,
    texts::Text,
    theme::icon,
};
use api::threads::TaskStatus;

const AGENT_TASKS: Text = Text("Agent tasks", "Tâches de l'agent");

/// What the agent plans, in its order.
pub(super) fn planned(rows: &mut Rows, view: &View, doing: &Doing) {
    let (tasks, theme) = (&doing.activity.tasks, view.set.theme);
    let words = view.set.words;
    if tasks.is_empty() || !rows.part(words.say(AGENT_TASKS), &ongoing::done(words, tasks)) {
        return;
    }
    for task in tasks {
        let (mark, quiet) = match task.status {
            TaskStatus::Pending => (Mark::Icon(icon::CIRCLE, theme.muted), false),
            TaskStatus::InProgress => (Mark::Sign(Sign::State(State::Works)), false),
            TaskStatus::Completed => (Mark::Icon(icon::CIRCLE_CHECK, theme.success), true),
        };
        rows.row(Row {
            mark: Some(mark),
            title: task.text.clone(),
            tip: task.text.clone(),
            quiet,
            struck: quiet,
            ..Row::default()
        });
    }
    let mut under = Sheet::default();
    under.size.y = 10.0;
    rows.sheet(under);
}
