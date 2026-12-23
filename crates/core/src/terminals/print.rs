//! What a shell prints, on its way to whoever looks at it.

use super::{KEPT, Saved, shell};
use crate::{App, words};
use api::terminals::{Printed, TerminalId};
use std::mem;

/// A shell says where its history is when it starts, or never.
const SOON: u64 = 64 << 10;

/// What is whole of `bytes`. A character of which only the start came waits for the rest.
pub fn text(bytes: &mut Vec<u8>) -> String {
    let started = |last: &[u8]| str::from_utf8(last).is_err_and(|error| error.error_len().is_none());
    let last = bytes.utf8_chunks().last().map_or(&[][..], |chunk| chunk.invalid());
    let rest = bytes.split_off(bytes.len() - if started(last) { last.len() } else { 0 });
    String::from_utf8_lossy(&mem::replace(bytes, rest)).into_owned()
}

pub fn print(app: &'static App, id: TerminalId, data: &str, end: u64) {
    let mut shells = app.terminals.shells.lock();
    let Some(shell) = shells.get_mut(&id).filter(|_| !data.is_empty()) else { return };
    shell.screen += data;
    // Every piece moves it, so that a client tells the new ones from those it has.
    shell.printed = end.max(shell.printed + 1);
    if !shell.placed
        && shell.printed <= SOON
        && let Some(file) = shell::history_file(&shell.screen).map(String::from)
    {
        shell.placed = true;
        let saved = app.write(|tx| tx.edit(id, |saved: &mut Saved| saved.history = Some(file)));
        if let Err(error) = saved {
            crate::error::log!("{id}: its history has no place: {error:?}");
        }
    }
    if shell.screen.len() > 2 * KEPT {
        words::keep_end(&mut shell.screen, KEPT);
        let line = shell.screen.find('\n').map_or(0, |end| end + 1);
        shell.screen.drain(..line);
    }
    app.hub.lock().emit(&Printed { id, data: data.into(), sequence: shell.printed });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_in_two_pieces_is_shown_once_it_is_whole() {
        let mut bytes = b"a\xffb\xc3".to_vec();
        assert_eq!((text(&mut bytes), bytes.len()), ("a\u{fffd}b".into(), 1));
        bytes.push(0xa9);
        assert_eq!((text(&mut bytes), bytes.len()), ("\u{e9}".into(), 0));
    }
}
