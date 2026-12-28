//! One page: a view of WebKit in a window that no screen shows.

use crate::{around::Around, asks, copies::Copies, hands, picture::Picture, say};
use gtk::{
    gdk::{self, Cursor, CursorType},
    glib::{self, Propagation, WeakRef, prelude::*},
    prelude::*,
};
use page::{Act, Ask, Jar, Line, Said, Source, allows};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    env, fs,
    io::Read,
    path::Path,
    process,
    rc::Rc,
    time::Duration,
};
use webkit2gtk::{HitTestResultExt, OptionMenu, OptionMenuExt, UserContentManagerExt, WebViewExt};
use wry::{NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

const BLANK: &str = "about:blank";
/// What the script of a page says before what it says of what is under the pointer. WebKit keeps that for itself.
const TIP: &str = "tip:";
/// What it says once it drew two frames, where the card draws (`web/linux/card.rs` in the window). With its memory full,
/// or without what WebKit wants of it, the first page stays empty for ever, and nothing else says so.
const DREW: &str = "drew:";
const DRAWS: &str = "
    const frame = requestAnimationFrame.bind(window);
    addEventListener('load', () => frame(() => frame(() => say(WORD))));";
/// How long the first page has for that, once it is there.
const SLOWEST: Duration = Duration::from_secs(5);
/// A drag would take the pointer of the whole screen, for a window that is on none.
const NO_DRAG: &str = "addEventListener('dragstart', (event) => {
    event.preventDefault();
    event.stopImmediatePropagation();
}, true);";
/// Those that a page can give the pointer, beside `default` and `none`.
const POINTERS: [&str; 33] = [
    "pointer",
    "text",
    "vertical-text",
    "wait",
    "progress",
    "help",
    "context-menu",
    "cell",
    "crosshair",
    "alias",
    "copy",
    "move",
    "no-drop",
    "not-allowed",
    "grab",
    "grabbing",
    "all-scroll",
    "zoom-in",
    "zoom-out",
    "col-resize",
    "row-resize",
    "n-resize",
    "e-resize",
    "s-resize",
    "w-resize",
    "ne-resize",
    "nw-resize",
    "se-resize",
    "sw-resize",
    "ew-resize",
    "ns-resize",
    "nesw-resize",
    "nwse-resize",
];

thread_local! {
    /// Those that are kept, by their folders: two of one folder would write over one another.
    static JARS: RefCell<HashMap<String, WebContext>> = RefCell::default();
    /// The private pages, which have one jar together for as long as one of them is there.
    static PRIVATE: RefCell<Vec<WeakRef<webkit2gtk::WebView>>> = RefCell::default();
    /// The card drew a page of this program.
    static HAS_DRAWN: Cell<bool> = const { Cell::new(false) };
}

fn by_card() -> bool {
    env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_some()
}

/// Ends the program if this page, which is there and is seen, never draws. The window then has the processor do it.
fn watch(own: &webkit2gtk::WebView) {
    if by_card() && !HAS_DRAWN.get() {
        let own = own.downgrade();
        glib::timeout_add_local_once(SLOWEST, move || {
            if !HAS_DRAWN.get() && own.upgrade().is_some_and(|own| own.is_mapped()) {
                process::exit(page::STUCK);
            }
        });
    }
}

/// The same for all pages, before the first one.
pub fn settle() {
    // X refuses what GTK asks about a window that no screen has, and GTK would end the program for it.
    gdk::error_trap_push();
    if let Some(settings) = gtk::Settings::default() {
        // The window says how large a page is.
        settings.set_gtk_xft_dpi(96 * 1024);
        // A caret that blinks would draw a page for ever. One that does not has WebKit wake 60 times a second to see
        // whether it does, so ours blinks once in days.
        settings.set_gtk_cursor_blink(true);
        settings.set_gtk_cursor_blink_time(1_000_000_000);
        // Those that fade over the page do so for ever in one that has the keyboard: 30 pictures a second.
        settings.set_property("gtk-overlay-scrolling", false);
    }
}

#[derive(Clone)]
pub struct View(Rc<Held>);

struct Held {
    page: u32,
    around: Around,
    own: webkit2gtk::WebView,
    picture: RefCell<Picture>,
    /// It draws itself for us right now.
    draws: Cell<bool>,
    list: RefCell<Option<OptionMenu>>,
    copies: Copies,
    view: wry::WebView,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.around.close();
    }
}

impl View {
    pub fn open(page: u32, source: &Source, jar: &Jar, keys: &str) -> Option<Self> {
        match jar {
            Jar::Private => Self::with(page, source, None, keys),
            Jar::Kept(folder) => JARS.with_borrow_mut(|jars| {
                let kept = || WebContext::new(Some(Path::new(folder).to_path_buf()));
                Self::with(page, source, Some(jars.entry(folder.clone()).or_insert_with(kept)), keys)
            }),
        }
    }

    fn with(page: u32, source: &Source, jar: Option<&mut WebContext>, keys: &str) -> Option<Self> {
        let around = Around::new();
        let is_private = jar.is_none();
        let word = word()?;
        let builder = match jar {
            Some(jar) => WebViewBuilder::new_with_web_context(jar),
            None => WebViewBuilder::new().with_incognito(true),
        };
        let builder = builder
            .with_visible(true)
            .with_focused(false)
            .with_devtools(false)
            .with_initialization_script_for_main_only(speaks(&word), true)
            .with_initialization_script_for_main_only(keys, true)
            .with_initialization_script_for_main_only(NO_DRAG, false)
            .with_navigation_handler(move |url| {
                let goes = allows(&url);
                if !goes {
                    say(page, &Said::Refused(url));
                }
                goes
            })
            .with_new_window_req_handler(move |url, _| {
                say(page, &if allows(&url) { Said::Window(url) } else { Said::Refused(url) });
                NewWindowResponse::Deny
            });
        let is_shared = is_private && matches!(source, Source::Address(_));
        let related = PRIVATE.with_borrow_mut(|all| {
            all.retain(|one| one.upgrade().is_some());
            all.iter().find_map(WeakRef::upgrade).filter(|_| is_shared)
        });
        let builder = match related {
            Some(related) => builder.with_related_view(related),
            None => builder,
        };
        let builder = match source {
            Source::Address(url) if allows(url) => builder.with_url(url),
            Source::Address(_) => builder.with_url(BLANK),
            Source::Ours { html, ground: [red, green, blue] } => {
                builder.with_background_color((*red, *green, *blue, 255)).with_html(html)
            }
        };
        let view = builder.build_gtk(&around).ok()?;
        let own = view.webview();
        if is_shared {
            PRIVATE.with_borrow_mut(|all| all.push(own.downgrade()));
        }
        hears(page, &own, word);
        let held = Rc::new(Held {
            page,
            around,
            own,
            picture: RefCell::new(Picture::new(page)),
            draws: Cell::default(),
            list: RefCell::default(),
            copies: Copies::new(page),
            view,
        });
        held.hears();
        Some(Self(held))
    }

    pub fn does(&self, ask: Ask) {
        let (held, own) = (&*self.0, &self.0.own);
        match ask {
            Ask::Open(..) | Ask::Close => {}
            Ask::Show(size) => held.around.shows(size),
            Ask::Hide => held.around.hide(),
            Ask::Took => held.picture.borrow_mut().took(),
            Ask::Go(url) if allows(&url) => own.load_uri(&url),
            Ask::Go(_) => {}
            Ask::Step(true) => own.go_forward(),
            Ask::Step(false) => own.go_back(),
            Ask::Reload => own.reload(),
            Ask::Zoom(by) => own.set_zoom_level(by),
            Ask::Run(script) => drop(held.view.evaluate_script(&script)),
            Ask::Hold(holds) => {
                if holds {
                    own.grab_focus();
                }
                hands::holds(own, &held.around, holds);
            }
            Ask::Move(at, held) => hands::moves(own, at, held),
            Ask::Leave => hands::leaves(own),
            Ask::Press(at, button, down, held) => {
                hands::presses(own, at, button, down, held);
                self.0.copies.look();
            }
            Ask::Wheel(at, by, held) => hands::rolls(own, at, by, held),
            Ask::Key(key, code, down, held) => {
                hands::types(own, key, code, down, held);
                self.0.copies.look();
            }
            Ask::Write(text) => {
                if let Some(input) = own.input_method_context() {
                    input.emit_by_name::<()>("committed", &[&text]);
                }
            }
            Ask::Paste(text) => self.0.copies.lends(&text),
            Ask::Choose(line) => {
                if let Some(list) = held.list.take() {
                    if let Some(line) = line {
                        list.activate_item(line);
                    }
                    OptionMenuExt::close(&list);
                }
            }
        }
    }
}

impl Held {
    fn hears(self: &Rc<Self>) {
        let page = self.page;
        let weak = Rc::downgrade(self);
        self.own.connect_draw(move |own, context| {
            let Some(held) = weak.upgrade().filter(|held| !held.draws.get()) else { return Propagation::Proceed };
            let parts = context.copy_clip_rectangle_list().map(|parts| parts.iter().copied().collect::<Vec<_>>());
            let whole = own.allocation();
            let ours = held.picture.borrow_mut().draws([whole.width(), whole.height()], &parts.unwrap_or_default());
            if let Some(ours) = ours {
                held.draws.set(true);
                own.draw(&ours);
                held.draws.set(false);
            }
            held.picture.borrow_mut().send();
            Propagation::Stop
        });
        self.own.connect_title_notify(move |own| {
            ways(page, own);
            say(page, &Said::Title(own.title().map(Into::into).unwrap_or_default()));
        });
        self.own.connect_load_changed(move |own, when| {
            let url = own.uri().map(String::from).unwrap_or_default();
            ways(page, own);
            match when {
                webkit2gtk::LoadEvent::Committed => say(page, &Said::Began(url)),
                webkit2gtk::LoadEvent::Finished => {
                    watch(own);
                    say(page, &Said::Done(url));
                }
                _ => {}
            }
        });
        self.own.connect_web_process_terminated(move |_, _| say(page, &Said::Broke));
        self.own.connect_context_menu(move |_, _, event, hit| {
            let mut acts = Vec::new();
            if let Some(link) = hit.link_uri().filter(|link| allows(link)) {
                acts.extend([Act::Tab(link.to_string()), Act::Link(link.into())]);
            }
            match (hit.context_is_editable(), hit.context_is_selection()) {
                (true, _) => acts.extend([Act::Cut, Act::Copy, Act::Paste, Act::All]),
                (_, true) => acts.push(Act::Copy),
                _ => {}
            }
            if !acts.is_empty() {
                let (x, y) = event.coords().unwrap_or_default();
                say(page, &Said::Menu([x as i32, y as i32], acts));
            }
            true
        });
        // What wants the whole screen has the whole of its place: there is no screen here.
        self.own.connect_enter_fullscreen(|_| true);
        self.own.connect_leave_fullscreen(|_| true);
        asks::hears(&self.own);
        let weak = Rc::downgrade(self);
        self.own.connect_show_option_menu(move |_, list, _, at| {
            let Some(held) = weak.upgrade() else { return false };
            let lines = (0..list.n_items()).filter_map(|nth| list.item(nth)).map(|mut line| Line {
                name: line.label().map(Into::into).unwrap_or_default(),
                on: line.is_enabled(),
                chosen: line.is_selected(),
                heads: line.is_group_label(),
            });
            say(page, &Said::List([at.x(), at.y(), at.width(), at.height()], lines.collect()));
            held.list.replace(Some(list.clone()));
            true
        });
        self.own.connect_realize(move |own| {
            let Some(window) = own.window() else { return };
            window.connect_cursor_notify(move |window| say(page, &Said::Pointer(pointer(window.cursor()))));
        });
        if let Some(window) = self.own.window() {
            window.connect_cursor_notify(move |window| say(page, &Said::Pointer(pointer(window.cursor()))));
        }
    }
}

/// A word that only the script of the page itself knows: a frame in it has the same door to us, and is not heard there.
fn word() -> Option<String> {
    let mut any = [0; 16];
    fs::File::open("/dev/urandom").ok()?.read_exact(&mut any).ok()?;
    Some(any.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn speaks(word: &str) -> String {
    let draws = if by_card() { DRAWS.replace("WORD", &format!("'{word}{DREW}'")) } else { String::new() };
    format!(
        "(() => {{
    const door = window.webkit.messageHandlers.boite;
    const say = door.postMessage.bind(door);
    const ipc = Object.freeze({{ postMessage: (said) => say('{word}' + said) }});
    Object.defineProperty(window, 'ipc', {{ value: ipc }});
    let tip = '';
    addEventListener('mouseover', ({{ target }}) => {{
        const next = target?.closest?.('[title]')?.title ?? '';
        if (next !== tip) say('{word}{TIP}' + (tip = next));
    }}, true);
    {draws}
}})();"
    )
}

fn hears(page: u32, own: &webkit2gtk::WebView, word: String) {
    let Some(door) = own.user_content_manager() else { return };
    door.connect_script_message_received(Some("boite"), move |_, said| {
        let said = said.js_value().map(|said| said.to_string()).unwrap_or_default();
        let Some(said) = said.strip_prefix(&word) else { return };
        if said == DREW {
            return HAS_DRAWN.set(true);
        }
        say(
            page,
            &match said.strip_prefix(TIP) {
                Some(tip) => Said::Tip(tip.into()),
                None => Said::Says(said.into()),
            },
        );
    });
    door.register_script_message_handler("boite");
}

fn ways(page: u32, own: &webkit2gtk::WebView) {
    say(page, &Said::Ways(own.can_go_back(), own.can_go_forward()));
}

/// The name of a pointer. GTK does not say it, but gives the same one for the same name.
fn pointer(cursor: Option<Cursor>) -> String {
    let Some(cursor) = cursor else { return "default".into() };
    if cursor.cursor_type() == CursorType::BlankCursor {
        return "none".into();
    }
    let display = cursor.display();
    let is_it = |name: &&&str| Cursor::from_name(&display, name).is_some_and(|one| one == cursor);
    POINTERS.iter().find(is_it).copied().unwrap_or("default").into()
}
