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
}

impl Lines {
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        self.rest.extend_from_slice(bytes);
        if self.rest.len() > LARGEST {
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
    /// Where to go on from if the stream is cut, and how long to wait before that.
    pub last: Option<String>,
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
        Self { lines: Lines::default(), event: Event::default(), last: None, pause: Duration::from_secs(1) }
    }
}

impl Events {
    /// The next event that is all there.
    pub fn next(&mut self) -> Option<Event> {
        while let Some(line) = self.lines.any() {
            if line.is_empty() {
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
                        Some(data) => *data = format!("{data}\n{value}"),
                        none => *none = Some(value.into()),
                    }
                    continue;
                }
                "id" => self.last = Some(value.into()),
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
        let stream = ": hello\n\nid: 7\nretry: 20\ndata: {\"a\":\ndata: 1}\r\n\r\nevent: message\ndata:two\n\ndata: three\r\rdata: cut";
        for size in [1, 2, 5, stream.len()] {
            let (mut events, mut heard) = (Events::default(), vec![]);
            for piece in stream.as_bytes().chunks(size) {
                events.lines.push(piece).unwrap();
                heard.extend(std::iter::from_fn(|| events.next()));
            }
            let data = heard.iter().map(|event| event.data.as_deref()).collect::<Vec<_>>();
            assert_eq!(data, [None, Some("{\"a\":\n1}"), Some("two"), Some("three")], "{size} bytes at a time");
            assert_eq!((events.last.as_deref(), events.pause), (Some("7"), Duration::from_millis(20)));
            assert_eq!(
                (&*heard[1].others, &*heard[2].others),
                (&["id: 7".into(), "retry: 20".into()][..], &["event: message".into()][..])
            );
        }
    }
}
