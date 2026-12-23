//! What a shell says about itself in its output: where a prompt is, what runs, how it ended and in which folder. The
//! screen shows none of it.

/// Longer than this, a sequence is not one of these marks.
const LONGEST: usize = 4096;
const ESCAPE: u8 = 0x1b;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    Prompt,
    /// What follows is what the person writes.
    Input,
    Run,
    Done(Option<i32>),
    Folder(String),
}

/// Finds the marks in an output that comes in pieces, cut anywhere.
#[derive(Default)]
pub struct Marks(State);

#[derive(Default)]
enum State {
    #[default]
    Text,
    Escape,
    Inside(Vec<u8>),
}

impl Marks {
    /// Reads up to the end of the next mark, or all of it. Gives how much it read.
    pub fn next(&mut self, bytes: &[u8]) -> (usize, Option<Mark>) {
        let mut at = 0;
        while let Some(byte) = bytes.get(at) {
            match &mut self.0 {
                State::Text => match bytes[at..].iter().position(|byte| *byte == ESCAPE) {
                    Some(more) => (self.0, at) = (State::Escape, at + more + 1),
                    None => break,
                },
                State::Escape if *byte == ESCAPE => at += 1,
                State::Escape if *byte == b']' => (self.0, at) = (State::Inside(Vec::new()), at + 1),
                State::Escape => self.0 = State::Text,
                State::Inside(data) => {
                    at += 1;
                    match byte {
                        0x07 | 0x1b => {
                            let found = if data.len() > LONGEST { None } else { read(&String::from_utf8_lossy(data)) };
                            self.0 = if *byte == ESCAPE { State::Escape } else { State::Text };
                            if found.is_some() {
                                return (at, found);
                            }
                        }
                        0x18 | 0x1a => self.0 = State::Text,
                        0..0x20 => {}
                        _ if data.len() <= LONGEST => data.push(*byte),
                        _ => {}
                    }
                }
            }
        }
        (bytes.len(), None)
    }
}

fn read(data: &str) -> Option<Mark> {
    let (code, data) = data.split_once(';')?;
    let folder = match code {
        "133" => {
            let (kind, exit) = data.split_once(';').unwrap_or((data, ""));
            return match kind {
                "A" => Some(Mark::Prompt),
                "B" => Some(Mark::Input),
                "C" => Some(Mark::Run),
                "D" => Some(Mark::Done(exit.parse().ok())),
                _ => None,
            };
        }
        "633" => data.strip_prefix("P;Cwd=")?.to_string(),
        "7" => of_url(data)?,
        "9" => data.strip_prefix("9;")?.trim_matches('"').to_string(),
        _ => return None,
    };
    (!folder.is_empty()).then_some(Mark::Folder(folder))
}

/// The folder that `file://machine/path` says. A `%` that encodes nothing is one of the path.
fn of_url(url: &str) -> Option<String> {
    let path = url.strip_prefix("file://")?;
    let path = &path[path.find('/')?..];
    let hex = |at: usize| u8::from_str_radix(path.get(at..at + 2)?, 16).ok();
    let (mut plain, mut at) = (Vec::new(), 0);
    while let Some(byte) = path.as_bytes().get(at) {
        let coded = if *byte == b'%' { hex(at + 1) } else { None };
        plain.push(coded.unwrap_or(*byte));
        at += if coded.is_some() { 3 } else { 1 };
    }
    let path = String::from_utf8(plain).unwrap_or_else(|_| path.to_string());
    let drive = path.as_bytes().get(2) == Some(&b':');
    Some(if drive { path[1..].to_string() } else { path })
}

/// The last part of a path of any system. A root stays whole.
pub fn base(path: &str) -> &str {
    let name = path.trim_end_matches(['/', '\\']);
    if name.is_empty() { path } else { name.rsplit(['/', '\\']).next().unwrap_or(name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(pieces: &[&str]) -> Vec<Mark> {
        let mut marks = Marks::default();
        let mut found = Vec::new();
        for piece in pieces {
            let mut rest = piece.as_bytes();
            while !rest.is_empty() {
                let (read, mark) = marks.next(rest);
                rest = &rest[read..];
                found.extend(mark);
            }
        }
        found
    }

    #[test]
    fn the_marks_of_a_shell_are_read() {
        let folder = |path: &str| vec![Mark::Folder(path.into())];
        let cases: Vec<(&[&str], Vec<Mark>)> = vec![
            (&["a\x1b]133;A\x07$ \x1b]133;B\x07ls\n\x1b]133;C\x07"], vec![Mark::Prompt, Mark::Input, Mark::Run]),
            (&["\x1b]133;D;1\x07\x1b]133;D\x1b\\"], vec![Mark::Done(Some(1)), Mark::Done(None)]),
            (&["\x1b", "]13", "3;D;", "130", "\x1b", "\\"], vec![Mark::Done(Some(130))]),
            (&["\x1b]633;P;Cwd=/a b\x07"], folder("/a b")),
            (&["\x1b]633;P;HistoryFile=/h\x07\x1b]2;title\x07\x1b]7;nowhere\x07"], vec![]),
            (&["\x1b]7;file://box/tmp/%C3%A9t%C3%A9\x1b\\"], folder("/tmp/été")),
            (&["\x1b]7;file:///tmp/100%\x07"], folder("/tmp/100%")),
            (&["\x1b]7;file:///C:/Users\x07"], folder("C:/Users")),
            (&["\x1b]9;9;\"C:\\a\"\x07\x1b]9;hello\x07"], folder("C:\\a")),
            (&["\x1b]133;A\x18\x1b]133;C\x07"], vec![Mark::Run]),
            (&["\x1b[31m\x1b\x1b]133;A\x07"], vec![Mark::Prompt]),
        ];
        for (pieces, marks) in cases {
            assert_eq!(all(pieces), marks, "{pieces:?}");
        }
        assert_eq!(all(&["\x1b]7;", &"x".repeat(5000), "\x07\x1b]133;A\x07"]), [Mark::Prompt], "a long one is skipped");
    }

    #[test]
    fn a_folder_has_a_short_name() {
        for (path, name) in [("/", "/"), ("/tmp/", "tmp"), ("C:\\", "C:"), ("C:\\a\\b", "b"), ("x", "x")] {
            assert_eq!(base(path), name);
        }
    }
}
