//! A window of the system that opens pages and waits for what they say.

use crate::steps::steps;
use app::web::{Event, Ground, Opening, Profile, Room, Source, View, Webs, stand};
use egui::{Context, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

const LONG: Duration = Duration::from_secs(60);
/// One that stands in a frame of ours.
pub const HELD: &str = "view/held";

/// A page with its name, and whether it has the cookie of this program: on a Mac one lasts longer than its program.
fn serve() -> String {
    let mine = format!("who{}=me", std::process::id());
    let door = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let at = format!("http://{}", door.local_addr().unwrap());
    thread::spawn(move || {
        // Each on its own: a browser opens some that say nothing.
        for mut stream in door.incoming().flatten() {
            let mine = mine.clone();
            thread::spawn(move || {
                let mut line = String::new();
                let _ = BufReader::new(&stream).read_line(&mut line);
                let path = line.split(' ').nth(1).unwrap_or_default();
                // What the core puts in a page of an agent: it says that it is there, and how tall.
                let says = "for (const says of [{type:'ready'},{type:'size',height:123}])
                    parent.postMessage({boiteView:1,...says},'*')";
                let body = format!(
                    "<!doctype html><title>page {path}</title><input id=one><script>
                 if (path = location.pathname, path === '/jar') {{
                   document.title = 'jar ' + (document.cookie.includes('{mine}') ? 'mine' : 'empty');
                   document.cookie = '{mine}; max-age=600';
                 }}
                 if (path === '/view') {says}
                 if (path === '/frame') {{
                   const doors = window.webkit?.messageHandlers ?? {{}};
                   for (const name of ['boite', 'ipc']) try {{ doors[name].postMessage('stolen') }} catch {{}}
                   parent.postMessage(1, '*');
                 }}</script>"
                );
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    at
}

pub type Heard = Arc<Mutex<Vec<Event>>>;
pub type Wanted = Box<dyn Fn(&Event) -> bool>;

/// What is done once the page said the thing before it.
pub type Step = (&'static str, Box<dyn Fn(&mut Tried)>, Wanted);

pub struct Tried {
    pub at: String,
    ground: Ground,
    window: Option<Window>,
    pub views: Vec<View>,
    /// The one that erases a profile.
    gone: Option<View>,
    ctx: Context,
    pub webs: Webs,
    pub heard: Heard,
    steps: Vec<Step>,
    waits: Option<(&'static str, Wanted)>,
    since: Instant,
    focused: Vec<bool>,
    begun: bool,
}

impl Tried {
    pub fn open(&mut self, path: &str, profile: Profile) {
        let source = Source::Address(format!("{}{path}", self.at));
        self.show(Opening { source, profile });
    }

    pub fn ours(&mut self, html: Arc<str>) {
        let source = Source::Ours { html, state: "{}".into(), ground: [9; 3] };
        self.show(Opening { source, profile: Profile::Private });
    }

    fn show(&mut self, what: Opening) {
        let (heard, began) = (self.heard.clone(), Instant::now());
        let tell = move |event| heard.lock().unwrap().push(event);
        let window = self.window.as_ref().unwrap();
        let mut view = View::open(window, &mut self.ground, &what, tell).expect("the system draws a page");
        let all = Rect::from_min_size(pos2(200.0, 50.0), vec2(400.0, 300.0));
        view.place(Some(&Room { all, seen: all, over: Vec::new() }), 1.0);
        println!("a page opened in {} ms", began.elapsed().as_millis());
        self.views.push(view);
    }

    /// Draws a frame with a page in it, in which a person may press beside that page.
    pub fn frame(&mut self, presses: bool) {
        let at = pos2(20.0, 20.0);
        let press = [true, false].map(|pressed| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        let events = if presses { press.to_vec() } else { Vec::new() };
        let screen = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0)));
        let input = RawInput { screen_rect: screen, events, ..RawInput::default() };
        let html = "<!doctype html><title>held</title><input>".into();
        let source = Source::Ours { html, state: "{}".into(), ground: [9; 3] };
        let what = Opening { source, profile: Profile::Private };
        let mut output = self.ctx.run_ui(input, |ui| {
            stand(ui, HELD, what.clone(), Rect::from_min_size(pos2(200.0, 50.0), vec2(400.0, 300.0)));
        });
        output.textures_delta.clear();
        let heard = self.heard.clone();
        let tell = move |_, event| heard.lock().unwrap().push(event);
        self.webs.tend(&self.ctx, self.window.as_ref().unwrap(), &[], tell);
    }

    /// Closes the pages, then erases what those of a profile kept.
    pub fn erase(&mut self, name: &str) {
        self.views.clear();
        let heard = self.heard.clone();
        let tell = move |event| heard.lock().unwrap().push(event);
        self.gone = self.ground.erase(self.window.as_ref().unwrap(), name, tell);
    }

    pub fn run(&mut self, script: &str) {
        self.views.last().unwrap().run(script);
    }

    fn next(&mut self, events: &ActiveEventLoop) {
        if let Some((name, wanted)) = &self.waits {
            let heard = self.heard.lock().unwrap().iter().any(wanted);
            if !heard && self.since.elapsed() >= LONG {
                let mut all = std::mem::take(&mut *self.heard.lock().unwrap());
                all.dedup();
                panic!("{name}: heard only {all:?}; the window had the keyboard: {:?}", self.focused);
            }
            if !heard {
                return;
            }
            println!("ok after {} ms: {name}", self.since.elapsed().as_millis());
        }
        if self.steps.is_empty() {
            println!("the window had the keyboard: {:?}", self.focused);
            self.views.clear();
            self.gone = None;
            self.webs.clear();
            return events.exit();
        }
        let (name, does, wanted) = self.steps.remove(0);
        self.heard.lock().unwrap().clear();
        (self.since, self.waits) = (Instant::now(), Some((name, wanted)));
        does(self);
    }
}

impl ApplicationHandler for Tried {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let window = events.create_window(Window::default_attributes().with_title("a page")).unwrap();
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            // As the window does: in the middle of a frame.
            WindowEvent::RedrawRequested => {
                self.begun = true;
                self.next(events);
            }
            WindowEvent::Focused(focused) => self.focused.push(focused),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.begun {
            self.window.as_ref().unwrap().request_redraw();
        }
        assert!(self.begun || self.since.elapsed() < LONG, "the window was never drawn");
        events.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(20)));
    }
}

pub fn run() {
    let folder = env::temp_dir().join(format!("boite-page-{}", std::process::id()));
    // A run that was killed can have had the same number.
    let _ = fs::remove_dir_all(&folder);
    let at = serve();
    let events = EventLoop::new().unwrap();
    #[cfg(not(target_os = "linux"))]
    let all = steps(&at);
    #[cfg(target_os = "linux")]
    let all = if crate::beside::is_one() {
        steps(&at).into_iter().take(1).chain(crate::steps::beside()).collect()
    } else {
        steps(&at).into_iter().chain(crate::steps::beside()).collect()
    };
    let mut tried = Tried {
        steps: all,
        at,
        ground: Ground::new(folder.clone()),
        window: None,
        views: Vec::new(),
        gone: None,
        ctx: Context::default(),
        webs: Webs::new(folder.join("held")),
        heard: Heard::default(),
        waits: None,
        since: Instant::now(),
        focused: Vec::new(),
        begun: false,
    };
    events.run_app(&mut tried).unwrap();
    assert!(tried.steps.is_empty());
    drop(tried);
    let _ = fs::remove_dir_all(folder);
    println!("test result: ok. a page of the system");
}
