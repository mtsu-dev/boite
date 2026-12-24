//! What a server says, in pieces of any size, made whole again.

use super::{LARGEST, Trouble};
use api::mcp::Failure;
use bytes::{Buf, BytesMut};
use std::{mem::take, time::Duration};

/// Text that comes in pieces, a line at a time.
#[derive(Default)]
pub struct Lines {
    pub rest: BytesMut,
    /// How much of it is known to have no end of a line.
    scanned: usize,
    /// The last line ended with half of an end: a line feed that comes next belongs to it.
    half: bool,
    /// How much they made already of something that is not whole yet.
    kept: usize,
}

impl Lines {
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        self.rest.extend_from_slice(bytes);
        if self.kept + self.rest.len() > LARGEST {
            return Err(Trouble::new(Failure::Exited, "The MCP server wrote an oversized response"));
        }
        Ok(())
    }

    /// The next line that a line feed ends.
    pub fn next(&mut self) -> Option<String> {
        self.line(|byte| byte == b'\n')
    }

    /// The next line, however it ends.
    fn any(&mut self) -> Option<String> {
        if self.half && !self.rest.is_empty() {
            self.half = false;
            if self.rest[0] == b'\n' {
                self.rest.advance(1);
            }
        }
        let line = self.line(|byte| matches!(byte, b'\n' | b'\r'))?;
        if line.ends_with('\r') {
            self.half = true;
        }
        Some(line.trim_end_matches(['\r', '\n']).into())
    }

    fn line(&mut self, is_end: fn(u8) -> bool) -> Option<String> {
        let Some(end) = self.rest[self.scanned..].iter().position(|byte| is_end(*byte)) else {
            self.scanned = self.rest.len();
            return None;
        };
        let line = self.rest.split_to(self.scanned + end + 1);
        self.scanned = 0;
        Some(String::from_utf8_lossy(&line).into())
    }
}

/// The events of a stream over HTTP.
pub struct Events {
    pub lines: Lines,
    event: Event,
    /// The name of the event that is on its way, and of the last one that came whole.
    id: Option<String>,
    last: Option<String>,
    /// How long to wait before going on with a stream that was cut.
    pub pause: Duration,
}

/// What came at once.
#[derive(Default)]
pub struct Event {
    /// A message, if it is one.
    pub data: Option<String>,
    /// Its other lines, as they came.
    pub others: Vec<String>,
}

impl Default for Events {
    fn default() -> Self {
        Self { lines: Lines::default(), event: Event::default(), id: None, last: None, pause: Duration::from_secs(1) }
    }
}

impl Events {
    /// The stream was cut: the half of an event goes, since it comes again. Gives the last one that was whole.
    pub fn cut(&mut self) -> Option<String> {
        let last = self.last.take();
        *self = Self { pause: self.pause, ..Self::default() };
        last
    }

    /// The next event that is all there.
    pub fn next(&mut self) -> Option<Event> {
        while let Some(line) = self.lines.any() {
            self.lines.kept += line.len() + 1;
            if line.is_empty() {
                self.lines.kept = 0;
                self.last = self.id.take().or(self.last.take());
                let event = take(&mut self.event);
                if event.data.is_some() || !event.others.is_empty() {
                    return Some(event);
                }
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((&line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "data" => {
                    match &mut self.event.data {
                        Some(data) => data.extend(["\n", value]),
                        none => *none = Some(value.into()),
                    }
                    continue;
                }
                "id" => self.id = Some(value.into()),
                "retry" => self.pause = value.parse().map_or(self.pause, Duration::from_millis),
                _ => {}
            }
            self.event.others.push(line);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_come_whole_however_they_are_cut() {
        let stream = ": hello\n\nid: 7\nretry: 20\ndata: {\"a\":\ndata: 1}\r\n\r\nevent: message\ndata:two\n\ndata: three\r\rid: 8\ndata: cut";
        for size in [1, 2, 5, stream.len()] {
            let (mut events, mut heard) = (Events::default(), vec![]);
            for piece in stream.as_bytes().chunks(size) {
                events.lines.push(piece).unwrap();
                heard.extend(std::iter::from_fn(|| events.next()));
            }
            let data = heard.iter().map(|event| event.data.as_deref()).collect::<Vec<_>>();
            assert_eq!(data, [None, Some("{\"a\":\n1}"), Some("two"), Some("three")], "{size} bytes at a time");
            assert_eq!(
                (&*heard[1].others, &*heard[2].others),
                (&["id: 7".into(), "retry: 20".into()][..], &["event: message".into()][..])
            );
            assert_eq!((events.cut().as_deref(), events.pause), (Some("7"), Duration::from_millis(20)));
            events.lines.push(b"data: again\n\n").unwrap();
            assert_eq!(events.next().unwrap().data.as_deref(), Some("again"), "without what was cut");
        }
    }

    #[test]
    fn an_event_without_an_end_is_too_large_at_last() {
        let (mut events, line) = (Events::default(), format!("data: {}\n", "a".repeat(1 << 20)));
        let mut push = |line: &str| {
            let pushed = events.lines.push(line.as_bytes());
            pushed.map(|()| events.next().is_some())
        };
        for _ in 0..2 {
            assert!((0..15).all(|_| push(&line).is_ok_and(|is_whole| !is_whole)));
            assert!(push("\n").unwrap(), "each has the whole room");
        }
        assert!((0..17).any(|_| push(&line).is_err()));
    }
}
