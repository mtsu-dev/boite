//! What a server says, in pieces of any size, made whole again.

use super::{LARGEST, Trouble};
use api::mcp::Failure;
use bytes::BytesMut;
use std::{mem::take, time::Duration};

/// Text that comes in pieces, a line at a time.
#[derive(Default)]
pub struct Lines {
    pub rest: BytesMut,
    /// How much of it is known to have no end of a line.
    scanned: usize,
}

impl Lines {
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        self.rest.extend_from_slice(bytes);
        if self.rest.len() > LARGEST {
            return Err(Trouble::new(Failure::Exited, "The MCP server sent more than 16 MB at once."));
        }
        Ok(())
    }

    pub fn next(&mut self) -> Option<String> {
        let Some(end) = self.rest[self.scanned..].iter().position(|byte| *byte == b'\n') else {
            self.scanned = self.rest.len();
            return None;
        };
        let line = self.rest.split_to(self.scanned + end + 1);
        self.scanned = 0;
        Some(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).into())
    }
}

/// The events of a stream over HTTP.
pub struct Events {
    pub lines: Lines,
    data: String,
    /// Where to go on from if the stream is cut, and how long to wait before that.
    pub last: Option<String>,
    pub pause: Duration,
}

impl Default for Events {
    fn default() -> Self {
        Self { lines: Lines::default(), data: String::new(), last: None, pause: Duration::from_secs(1) }
    }
}

impl Events {
    /// The data of the next event that is all there.
    pub fn next(&mut self) -> Option<String> {
        while let Some(line) = self.lines.next() {
            let (field, value) = line.split_once(':').unwrap_or((&line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "" if line.is_empty() && !self.data.is_empty() => {
                    self.data.pop();
                    return Some(take(&mut self.data));
                }
                "data" => {
                    self.data += value;
                    self.data.push('\n');
                }
                "id" => self.last = Some(value.into()),
                "retry" => self.pause = value.parse().map_or(self.pause, Duration::from_millis),
                _ => {}
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_come_whole_however_they_are_cut() {
        let stream =
            ": hello\n\nid: 7\nretry: 20\ndata: {\"a\":\ndata: 1}\r\n\r\nevent: message\ndata:two\n\ndata: cut";
        for size in [1, 2, 5, stream.len()] {
            let (mut events, mut heard) = (Events::default(), vec![]);
            for piece in stream.as_bytes().chunks(size) {
                events.lines.push(piece).unwrap();
                heard.extend(std::iter::from_fn(|| events.next()));
            }
            assert_eq!(heard, ["{\"a\":\n1}", "two"], "{size} bytes at a time");
            assert_eq!((events.last.as_deref(), events.pause), (Some("7"), Duration::from_millis(20)));
        }
    }
}
