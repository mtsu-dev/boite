//! How many tasks of the project there are, by how they stand.

use crate::{texts::Text, words::Words};
use api::todos::{Todo, TodoStatus};

const TO_DO: Text = Text("{} to do", "{} à faire");
const CLAIMED: Text = Text("{} awaiting you", "{} en attente de vous");
const FINISHED: [Text; 2] = [Text("{} done", "{} faite"), Text("{} done", "{} faites")];

pub(super) fn said(todos: &[Todo], words: &Words) -> String {
    let count = |status| todos.iter().filter(|todo| todo.status == status).count();
    let done = count(TodoStatus::Done);
    let finished = FINISHED[usize::from(done > 1)];
    let all = [(count(TodoStatus::Open), TO_DO), (count(TodoStatus::Claimed), CLAIMED), (done, finished)];
    let there = all.into_iter().filter(|(count, _)| *count > 0);
    there.map(|(count, text)| words.fill(text, count)).collect::<Vec<_>>().join(", ")
}
