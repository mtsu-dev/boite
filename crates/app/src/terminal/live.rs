//! What a shell shows and how it stands: its cells, and the commands that it marks in them.

use super::{
    colours,
    marks::{Mark, Marks},
};
use crate::theme::Theme;
use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point},
    term::{Config, Osc52, cell::Cell, test::TermSize},
    vte::ansi::{CursorShape, CursorStyle, Processor, Timeout},
};
use api::terminals::Shell as Named;
use std::{
    ops::RangeInclusive,
    sync::mpsc::{Receiver, Sender, channel},
};
use web_time::{Duration, Instant};

/// Until when a program may take to end an update that it began: nothing of it is shown before.
#[derive(Default)]
pub struct Update(Option<Instant>);

impl Timeout for Update {
    fn set_timeout(&mut self, time: Duration) {
        self.0 = Some(Instant::now() + time);
    }

    fn clear_timeout(&mut self) {
        self.0 = None;
    }

    fn pending_timeout(&self) -> bool {
        self.0.is_some()
    }
}

/// A line where a command begins keeps how it stands with its first letter, as signs that write nothing: they move with
/// the line, and go with it.
const SIGNS: RangeInclusive<char> = READY..=FAILED;
pub const READY: char = '\u{f0000}';
pub const RUNS: char = '\u{f0001}';
pub const PASSED: char = '\u{f0002}';
pub const FAILED: char = '\u{f0003}';

/// What a program asks of its terminal, and waits for.
pub struct Asks(Sender<Event>);

impl EventListener for Asks {
    fn send_event(&self, event: Event) {
        if matches!(event, Event::PtyWrite(_) | Event::ColorRequest(..)) {
            let _ = self.0.send(event);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Opening,
    Open,
    Over,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Prompt,
    Running,
}

pub struct Live {
    pub screen: Term<Asks>,
    pub parser: Processor<Update>,
    pub marks: Marks,
    asked: Receiver<Event>,
    /// How far what it printed was read.
    pub sequence: u64,
    pub state: State,
    pub shell: Option<Named>,
    pub folder: String,
    phase: Phase,
    /// How the last command ended.
    exit: Option<i32>,
    /// What runs, once the shell says so.
    command: String,
    /// The column where the person writes.
    input: usize,
    /// Another one each time something changes.
    pub version: u64,
    pub theme: Option<Theme>,
    /// The shape it has until a program asks for another.
    cursor: CursorShape,
}

fn config(shape: CursorShape) -> Config {
    let default_cursor_style = CursorStyle { shape, blinking: true };
    Config { default_cursor_style, osc52: Osc52::Disabled, ..Config::default() }
}

impl Live {
    /// Gives the cursor the shape that the person chose.
    pub fn point(&mut self, shape: CursorShape) {
        if std::mem::replace(&mut self.cursor, shape) != shape {
            self.screen.set_options(config(shape));
        }
    }

    pub fn new(columns: usize, lines: usize) -> Self {
        let (asks, asked) = channel();
        let cursor = CursorShape::Beam;
        Self {
            screen: Term::new(config(cursor), &TermSize::new(columns, lines), Asks(asks)),
            cursor,
            parser: Processor::new(),
            marks: Marks::default(),
            asked,
            sequence: 0,
            state: State::Opening,
            shell: None,
            folder: String::new(),
            phase: Phase::Idle,
            exit: None,
            command: String::new(),
            input: 0,
            version: 0,
            theme: None,
        }
    }

    /// Begins again with nothing on the screen: the core gives the end of what was printed.
    pub fn open(&mut self, shell: Named, folder: String, sequence: u64) {
        let (columns, lines) = self.size();
        let (theme, version) = (self.theme, self.version + 1);
        let begun = Self::new(columns, lines);
        *self = Self { state: State::Open, shell: Some(shell), folder, sequence, theme, version, ..begun };
    }

    /// What runs, or nothing.
    pub fn running(&self) -> Option<&str> {
        (self.phase == Phase::Running).then_some(&self.command)
    }

    /// How the last command failed.
    pub fn failed(&self) -> Option<i32> {
        self.exit.filter(|exit| *exit != 0 && self.phase != Phase::Running)
    }

    /// Whether the shell marks its commands.
    pub fn marked(&self) -> bool {
        self.shell.as_ref().is_some_and(|shell| shell.integrated)
    }

    pub fn size(&self) -> (usize, usize) {
        (self.screen.columns(), self.screen.screen_lines())
    }

    pub fn resize(&mut self, (columns, lines): (usize, usize)) {
        self.screen.resize(TermSize::new(columns, lines));
        self.version += 1;
    }

    pub fn mark(&mut self, mark: Mark) {
        let at = self.screen.grid().cursor.point;
        match mark {
            Mark::Prompt => self.phase = Phase::Prompt,
            Mark::Input => {
                self.input = at.column.0;
                self.sign(at.line, READY);
            }
            // Bash says it once more for each command of a line.
            Mark::Run if self.phase == Phase::Prompt => {
                self.phase = Phase::Running;
                if let Some(line) = self.signed(at.line) {
                    let written = self.screen.bounds_to_string(Point::new(line, Column(self.input)), at);
                    self.command = written.lines().next().unwrap_or_default().trim().to_string();
                    self.sign(line, RUNS);
                }
            }
            Mark::Done(exit) if self.phase == Phase::Running => {
                (self.phase, self.exit) = (Phase::Idle, exit);
                if let Some(line) = self.signed(at.line) {
                    self.sign(line, if exit.unwrap_or(0) == 0 { PASSED } else { FAILED });
                }
            }
            Mark::Run | Mark::Done(_) => {}
            Mark::Folder(path) => self.folder = path,
        }
    }

    fn sign(&mut self, line: Line, sign: char) {
        let cell = &mut self.screen.grid_mut()[line][Column(0)];
        cell.extra = None;
        cell.push_zerowidth(sign);
    }

    /// The last line up to this one where a command begins.
    fn signed(&self, from: Line) -> Option<Line> {
        (self.screen.topmost_line().0..=from.0).rev().map(Line).find(|line| self.sign_of(*line).is_some())
    }

    pub fn sign_of(&self, line: Line) -> Option<char> {
        sign(&self.screen.grid()[line][Column(0)])
    }

    /// Shows the command before the first line in view, or the one after it.
    pub fn jump(&mut self, back: bool) {
        let shown = self.screen.grid().display_offset() as i32;
        let (first, last) = (self.screen.topmost_line().0, self.screen.bottommost_line().0);
        let begins = |line: &i32| self.sign_of(Line(*line)).is_some();
        let to = if back { (first..-shown).rev().find(begins) } else { (1 - shown..=last).find(begins) };
        let scroll = match to {
            Some(line) => Scroll::Delta((-line).max(0) - shown),
            None if back => return,
            None => Scroll::Bottom,
        };
        self.screen.scroll_display(scroll);
        self.version += 1;
    }

    /// Ends an update that the program began and did not end. Gives when to look again.
    pub fn settle(&mut self) -> Option<Instant> {
        let until = self.parser.sync_timeout().0?;
        if until > Instant::now() {
            return Some(until);
        }
        self.parser.stop_sync(&mut self.screen);
        self.version += 1;
        None
    }

    /// What the program waits for.
    pub fn answers(&self) -> String {
        let answer = |event| match event {
            Event::PtyWrite(text) => Some(text),
            Event::ColorRequest(index, write) => Some(write(colours::rgb(colours::of(&self.theme?, index)))),
            _ => None,
        };
        self.asked.try_iter().filter_map(answer).collect()
    }
}

pub fn sign(cell: &Cell) -> Option<char> {
    cell.zerowidth()?.iter().copied().find(|sign| SIGNS.contains(sign))
}
