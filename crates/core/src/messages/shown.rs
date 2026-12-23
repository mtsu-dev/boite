//! What those who watch a conversation get of a part that is being written, or has just changed.

use super::{light, parts, read};
use crate::{
    error::Result,
    hub::{Changed, Piece, Running},
    store::{Db, Tx, View},
};
use api::{
    Json, MessageId, ThreadId,
    messages::{Light, Part, ToolParams},
};

/// The copy of a call for somebody who hears it end, or `None` when that is all of it.
pub fn live(part: &Part, light: Light) -> Option<Part> {
    light::copy(part, light::Look::live(light))
}

/// Tells those who read a conversation of a part, of which `copy` is what pages show.
pub fn show(tx: &mut Tx, of: (ThreadId, MessageId), part_index: usize, part: &Part, copy: &Json<Part>) -> Result<()> {
    let part = match part {
        // Its bytes are for whoever asks.
        Part::Image(_) | Part::File(_) => copy.read()?,
        part => part.clone(),
    };
    tx.stream(Piece::Part(Changed { thread_id: of.0, message_id: of.1, part_index, part }.into()));
    Ok(())
}

/// The parts of what is being written in a conversation, as they are now.
pub fn written(db: &Db, thread: ThreadId, running: Option<&Running>) -> Result<Vec<Changed>> {
    let open = "SELECT seq, id FROM messages WHERE thread = ?1 AND data ->> 'state' = 'streaming' ORDER BY seq";
    let mut all = vec![];
    for (seq, id) in db.all(open, [thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, MessageId>(1)?)))? {
        let mut found = parts(db, seq)?;
        for (index, part) in running.into_iter().flat_map(|running| running.parts_of(id)) {
            match found.get_mut(index) {
                Some(place) => *place = part.clone(),
                None => found.push(part.clone()),
            }
        }
        let changed = |(part_index, part)| Changed { thread_id: thread, message_id: id, part_index, part };
        all.extend(found.into_iter().enumerate().map(changed));
    }
    Ok(all)
}

/// The whole of a call. While it runs, the clients know more of it than the journal.
pub(super) fn call(view: &View, asked: &ToolParams) -> Result<Part> {
    let running = view.live.get(asked.thread_id);
    let mut live = running.into_iter().flat_map(|running| running.parts_of(asked.message_id)).map(|(_, part)| part);
    match live.find(|part| matches!(part, Part::Tool(tool) if tool.tool_id == asked.tool_id)) {
        Some(part) => Ok(part.clone()),
        None => read(
            view,
            "message = (SELECT seq FROM messages WHERE id = ?1) AND head ->> 'toolId' = ?2",
            (asked.message_id, &asked.tool_id),
        ),
    }
}
