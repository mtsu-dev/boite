//! The shells the window is attached to. What they print is read into a screen of cells on the thread of the link, away
//! from the drawing, which only looks at it. A program that floods its screen slows down the link, not the window.

use super::{
    live::{Live, State},
    view::Look,
};
use crate::{link::Link, store::News};
use alacritty_terminal::sync::FairMutex;
use api::{
    Problem,
    accounts::{SignInTerminal, SignInTerminalParams},
    code,
    terminals::{Exited, Open, OpenParams, Printed, TerminalId, TerminalState, Write, WriteParams},
};
use client::{Client, Told};
use egui::mutex::Mutex;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

/// How much is read between two moments when the window may look, which it does several times a frame.
const PIECE: usize = 8 << 10;

pub struct Shell {
    pub live: FairMutex<Live>,
    /// How the window draws it.
    pub look: Mutex<Look>,
    /// Drawn in this frame, and in the last one: only then does its output ask for a frame.
    pub drawn: AtomicBool,
    seen: AtomicBool,
}

#[derive(Clone, Default)]
pub struct Shells(Arc<Mutex<HashMap<TerminalId, Arc<Shell>>>>);

impl Shell {
    fn new(live: Live) -> Self {
        let (drawn, seen) = (AtomicBool::new(false), AtomicBool::new(false));
        Self { live: FairMutex::new(live), look: Mutex::default(), drawn, seen }
    }

    /// Reads what was printed. Says whether how the shell stands changed.
    fn print(&self, text: &str) -> bool {
        let (mut rest, mut marked) = (text.as_bytes(), false);
        while !rest.is_empty() {
            let live = &mut *self.live.lock();
            let (read, mark) = live.marks.next(&rest[..rest.len().min(PIECE)]);
            live.parser.advance(&mut live.screen, &rest[..read]);
            marked |= mark.is_some();
            mark.into_iter().for_each(|mark| live.mark(mark));
            live.version += 1;
            rest = &rest[read..];
        }
        marked
    }
}

impl Shells {
    pub fn get(&self, id: TerminalId) -> Option<Arc<Shell>> {
        self.0.lock().get(&id).cloned()
    }

    fn all(&self) -> Vec<(TerminalId, Arc<Shell>)> {
        self.0.lock().iter().map(|(id, shell)| (*id, shell.clone())).collect()
    }

    /// Makes room for a shell that is about to open.
    pub fn expect(&self, id: TerminalId, (columns, lines): (usize, usize)) -> Arc<Shell> {
        let shell = Arc::new(Shell::new(Live::new(columns, lines)));
        self.0.lock().insert(id, shell.clone());
        shell
    }

    pub fn forget(&self, id: TerminalId) {
        self.0.lock().remove(&id);
    }

    /// They are of a machine that this window is of no more.
    #[cfg(any(test, target_os = "android"))]
    pub fn clear(&self) {
        self.0.lock().clear();
    }

    /// Attaches to a shell, which starts if it does not run.
    pub fn open(&self, link: &Link, id: TerminalId) {
        let Some(shell) = self.get(id) else { return };
        let (cols, rows) = shell.live.lock().size();
        let (cols, rows) = (cols as u16, rows as u16);
        // On the thread of the link, before anything that the shell prints next.
        let then = move |answer: Result<TerminalState, Problem>| match answer {
            Ok(state) => {
                shell.opened(state);
                News::Done
            }
            // It opens again with the core.
            Err(problem) if problem.code == code::UNAVAILABLE => News::Done,
            Err(problem) => {
                shell.live.lock().state = State::Over;
                News::Refused(problem.message)
            }
        };
        match id {
            TerminalId::Beside(thread_id, _) => {
                link.try_ask::<Open>(OpenParams { thread_id, cols, rows, terminal_id: id.key() }, then);
            }
            TerminalId::SignIn(account_id) => {
                link.try_ask::<SignInTerminal>(SignInTerminalParams { account_id, cols, rows }, then);
            }
        }
    }

    /// The core came back.
    pub fn again(&self, link: &Link) {
        for (id, shell) in self.all() {
            if shell.live.lock().state != State::Over {
                self.open(link, id);
            }
        }
    }

    /// Follows an event of the core. `None` when it is about something else, else whether the window has to draw.
    pub fn hear(&self, told: &Told, client: &Client) -> Option<bool> {
        if told.is::<Exited>() {
            if let Some(shell) = told.read::<Exited>().ok().and_then(|exited| self.get(exited.id)) {
                shell.live.lock().state = State::Over;
            }
            return Some(true);
        }
        if !told.is::<Printed>() {
            return None;
        }
        let printed = told.read::<Printed>().ok();
        Some(printed.is_some_and(|printed| self.get(printed.id).is_some_and(|shell| shell.hear(&printed, client))))
    }

    /// A frame ends: a shell that is no longer in it asks for no other.
    pub fn sweep(&self) {
        for (_, shell) in self.all() {
            shell.seen.store(shell.drawn.swap(false, Relaxed), Relaxed);
        }
    }
}

impl Shell {
    fn opened(&self, state: TerminalState) {
        self.live.lock().open(state.shell, state.cwd, state.sequence);
        self.print(&state.output);
        // What a program asked before was answered then.
        self.live.lock().answers();
    }

    fn hear(&self, printed: &Printed, client: &Client) -> bool {
        let known = std::mem::replace(&mut self.live.lock().sequence, printed.sequence);
        if known >= printed.sequence {
            self.live.lock().sequence = known;
            return false;
        }
        let marked = self.print(&printed.data);
        let data = self.live.lock().answers();
        if !data.is_empty() {
            let _ = client.post::<Write>(&WriteParams { id: printed.id, data });
        }
        marked || self.seen.load(Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{HOME, Machines, Shown, View},
        sheet::Setter,
        store::Store,
        terminal::{held, sign_in},
        theme::Theme,
        words::Words,
    };
    use alacritty_terminal::index::{Column, Line};
    use api::terminals::{Shell as Named, ShellKind};
    use egui::{Context, RawInput, Rect, pos2};

    #[test]
    fn a_sign_in_has_the_keyboard_until_it_is_over() {
        let (ctx, store, account) = (Context::default(), Store::default(), api::AccountId::new());
        Theme::install(&ctx);
        // Whether it runs, and what it asks for.
        let draw = || {
            let (mut runs, mut orders) = (false, Vec::new());
            let mut frame = ctx.run_ui(RawInput { focused: true, ..RawInput::default() }, |ui| {
                let set = &Setter { ctx: &ctx, theme: &Theme::of(&ctx), words: Words::of("en") };
                let machines = Machines::alone(&store);
                let view = View { set, store: &store, shown: Shown::Nothing, seat: HOME, machines };
                let place = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 200.0));
                runs = sign_in(ui, &view, account, place, &mut orders);
            });
            frame.textures_delta.clear();
            (runs, orders.len())
        };
        let id = TerminalId::SignIn(account);
        assert_eq!(draw(), (true, 1), "it opens");
        let shell = Named { name: "sh".into(), kind: ShellKind::Posix, integrated: false };
        let output = "\x1b[1mCode?\x1b[0m ".into();
        let state = TerminalState { id, cwd: "/".into(), output, sequence: 1, windows_pty: None, shell };
        store.shells.get(id).unwrap().opened(state);
        assert_eq!((draw().0, held(&ctx)), (true, Some(id)));
        let shell = store.shells.get(id).unwrap();
        assert_eq!(shell.live.lock().screen.grid()[Line(0)][Column(4)].c, '?');
        shell.live.lock().state = State::Over;
        assert_eq!((draw().0, store.shells.get(id).is_none()), (false, true));
    }
}
