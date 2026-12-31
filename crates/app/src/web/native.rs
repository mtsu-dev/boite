//! A page that the system draws in our window: WebView2 on Windows, WebKit on macOS.

#[cfg(windows)]
mod sight;

use super::{BLANK, Event, KEYS, Opening, Profile, Room, Source, allows, heard};
use crate::sheet::Setter;
use egui::{Context, Rect, Ui};
#[cfg(windows)]
use sight::Sight;
use std::{cell::Cell, path::PathBuf, time::Duration};
pub use winit::raw_window_handle::HasWindowHandle;
use wry::{NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder};
#[cfg(windows)]
use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
#[cfg(target_os = "macos")]
use {
    block2::RcBlock,
    objc2::MainThreadMarker,
    objc2_foundation::{NSDate, NSUUID},
    objc2_web_kit::WKWebsiteDataStore,
    sha2::{Digest, Sha256},
    wry::{
        WebViewBuilderExtDarwin,
        dpi::{PhysicalPosition, PhysicalSize},
    },
};

/// A page is above all that we draw.
pub const UNDER: bool = false;
/// What goes over a page can be cut out of it.
pub const CUTS: bool = cfg!(windows);

pub const fn is_there() -> bool {
    true
}

/// The system draws it by itself, and says itself what is under the pointer.
pub const fn paint(_: &Ui, _: &str, _: Rect) -> Option<String> {
    None
}

pub fn forget(_: &Context, _: impl Fn(&str) -> bool) {}

/// Those of the shell: the browser of the system asks the network for nothing of its own.
#[cfg(windows)]
const ARGUMENTS: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,HideCursorWhileTyping,Translate,MediaRouter,",
    "OptimizationHints --disable-background-networking --disable-component-update --disable-domain-reliability",
    " --disable-sync --no-first-run --no-default-browser-check",
);

/// Where the pages keep what they keep. It has to live as long as they do.
pub struct Ground(WebContext);

impl Ground {
    pub fn new(folder: PathBuf) -> Self {
        Self(WebContext::new(Some(folder)))
    }

    /// Erases what the pages of a profile kept, once they are closed. Says how it went, for which the page it gives has
    /// to stay: only a page of a profile reaches it.
    #[cfg(windows)]
    pub fn erase(
        &mut self,
        window: &impl HasWindowHandle,
        name: &str,
        tell: impl Fn(Event) + Clone + Send + 'static,
    ) -> Option<View> {
        let what = Opening { source: Source::Address(BLANK.into()), profile: Profile::Named(name.into()) };
        let says = tell.clone();
        let ends = tell.clone();
        let hears = move |event| {
            if event == Event::Broke {
                ends(Event::Erased(Some("what the system erases it with ended".into())));
            }
        };
        let began = View::open(window, self, &what, hears).and_then(|view| {
            empties(&view.view, move |problem| says(Event::Erased(problem))).map_err(|error| error.to_string())?;
            Ok(view)
        });
        began.map_err(|why| tell(Event::Erased(Some(why)))).ok()
    }

    /// Erases what the pages of a profile kept, once they are closed. Says how it went.
    #[cfg(target_os = "macos")]
    pub fn erase(
        &self,
        _: &impl HasWindowHandle,
        name: &str,
        tell: impl Fn(Event) + Clone + Send + 'static,
    ) -> Option<View> {
        // Before this one the system has a single store, and a profile keeps nothing of its own.
        if objc2::available!(macos = 14.0) {
            empties(name, tell);
        } else {
            tell(Event::Erased(None));
        }
        None
    }
}

/// Empties the store of a profile. The system can remove one as well, and says so while it still has its cookies.
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the system erases a profile only behind its C interface")]
fn empties(name: &str, tell: impl Fn(Event) + 'static) {
    let Some(first) = MainThreadMarker::new() else {
        return tell(Event::Erased(Some("the pages are not of this thread".into())));
    };
    // SAFETY: this is the first thread, the name of the store is not zero, and the block holds the store until all that
    // was in it is gone.
    unsafe {
        let store = WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(store(name)), first);
        let all = WKWebsiteDataStore::allWebsiteDataTypes(first);
        let held = store.clone();
        let done = RcBlock::new(move || {
            let _ = &held;
            tell(Event::Erased(None));
        });
        store.removeDataOfTypes_modifiedSince_completionHandler(&all, &NSDate::distantPast(), &done);
    }
}

/// Empties the profile of a page now. Its folder goes when the last page of this window does: until then the system
/// holds the files.
#[cfg(windows)]
#[expect(unsafe_code, reason = "the system erases a profile only behind its C interface")]
fn empties(view: &WebView, tell: impl Fn(Option<String>) + 'static) -> windows::core::Result<()> {
    use webview2_com::{
        ClearBrowsingDataCompletedHandler,
        Microsoft::Web::WebView2::Win32::{ICoreWebView2_13, ICoreWebView2Profile2, ICoreWebView2Profile8},
    };
    use windows::core::Interface;
    // SAFETY: this is the thread that made the page, which is also the one that the system answers on.
    unsafe {
        let profile = view.webview().cast::<ICoreWebView2_13>()?.Profile()?;
        let all = profile.cast::<ICoreWebView2Profile2>()?;
        all.ClearBrowsingDataAll(&ClearBrowsingDataCompletedHandler::create(Box::new(move |cleared| {
            let done = cleared.and_then(|()| profile.cast::<ICoreWebView2Profile8>()?.Delete());
            tell(done.err().map(|error| error.to_string()));
            Ok(())
        })))
    }
}

pub struct View {
    view: WebView,
    sight: Sight,
}

/// Where a page is. One that is hidden keeps its picture there.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct Sight {
    place: Option<[i32; 4]>,
    shows: bool,
}

#[cfg(target_os = "macos")]
impl Sight {
    fn place(&mut self, view: &WebView, room: Option<&Room>, scale: f32) -> Option<Duration> {
        if let Some(Room { seen, .. }) = room {
            let place =
                [seen.left(), seen.top(), seen.width(), seen.height()].map(|side| (side * scale).round() as i32);
            if self.place != Some(place) {
                let [x, y, wide, tall] = place;
                let bounds = wry::Rect {
                    position: PhysicalPosition::new(x, y).into(),
                    size: PhysicalSize::new(wide.max(1) as u32, tall.max(1) as u32).into(),
                };
                self.place = view.set_bounds(bounds).is_ok().then_some(place);
            }
        }
        if self.shows != room.is_some() && view.set_visible(room.is_some()).is_ok() {
            self.shows = room.is_some();
        }
        None
    }

    const fn begins(&mut self, _: &WebView) {}

    const fn drew(&mut self) {}
}

impl View {
    /// Opens a page, which nobody sees before it has its place.
    pub fn open(
        window: &impl HasWindowHandle,
        ground: &mut Ground,
        what: &Opening,
        tell: impl Fn(Event) + Clone + 'static,
    ) -> Result<Self, String> {
        let [moves, windows, names, loads, says] = [(); 5].map(|()| tell.clone());
        let is_ours = matches!(what.source, Source::Ours { .. });
        let began = Cell::new(false);
        let builder = WebViewBuilder::new_with_web_context(&mut ground.0)
            .with_visible(false)
            .with_focused(false)
            .with_devtools(false)
            .with_incognito(what.profile == Profile::Private)
            .with_initialization_script_for_main_only(KEYS, true)
            .with_navigation_handler(move |url| {
                // On Windows what we wrote is a page of data, and only the first one is ours.
                if is_ours && !began.replace(true) && url.starts_with("data:text/html") {
                    return true;
                }
                let goes = allows(&url);
                match goes {
                    false => moves(Event::Refused(url)),
                    // On macOS it may be that of a frame, and nothing says that such a one is there.
                    true if cfg!(windows) => moves(Event::Goes(url)),
                    true => {}
                }
                goes
            })
            .with_new_window_req_handler(move |url, _| {
                windows(if allows(&url) { Event::Window(url) } else { Event::Refused(url) });
                NewWindowResponse::Deny
            })
            .with_document_title_changed_handler(move |title| names(Event::Title(title)))
            .with_on_page_load_handler(move |when, url| {
                loads(match when {
                    PageLoadEvent::Started => Event::Began(url),
                    PageLoadEvent::Finished => Event::Done(url),
                });
            })
            .with_ipc_handler(move |request| {
                // A frame in a page of ours can speak on macOS, under its own address: it is not ours.
                let is_framed = is_ours && matches!(request.uri().scheme_str(), Some("http" | "https"));
                if let Some(event) = heard(request.into_body(), is_ours).filter(|_| !is_framed) {
                    says(event);
                }
            });
        #[cfg(target_os = "macos")]
        let builder = {
            let breaks = tell.clone();
            builder.with_on_web_content_process_terminate_handler(move || breaks(Event::Broke))
        };
        let builder = kept(builder, &what.profile);
        let builder = match &what.source {
            Source::Address(url) if allows(url) => builder.with_url(url),
            Source::Address(_) => builder.with_url(BLANK),
            Source::Ours { html, ground: [red, green, blue], .. } => {
                builder.with_background_color((*red, *green, *blue, 255)).with_html(&**html)
            }
        };
        let view = builder.build_as_child(window).map_err(|error| error.to_string())?;
        #[cfg(windows)]
        heeds(&view, &tell);
        Ok(Self { view, sight: Sight::default() })
    }

    /// Puts it there, on a screen of so many pixels in a point, or out of sight. Gives how long until that is to be asked
    /// again.
    pub fn place(&mut self, room: Option<&Room>, scale: f32) -> Option<Duration> {
        self.sight.place(&self.view, room, scale)
    }

    /// It shows something else.
    pub fn begins(&mut self) {
        self.sight.begins(&self.view);
    }

    /// It said that it drew.
    pub const fn drew(&mut self) {
        self.sight.drew();
    }

    /// The page hears the pointer and the keys by itself.
    pub fn follow(&mut self, _: &Context, _: &str, _: Rect) -> Option<bool> {
        None
    }

    pub fn types(&mut self, _: &Context, _: &str) {}

    pub fn lists(&self, _: &Context, _: &Setter, _: &str) {}

    pub fn go(&self, url: &str) {
        if allows(url) {
            let _ = self.view.load_url(url);
        }
    }

    /// Back or forward in what it showed.
    pub fn step(&self, forward: bool) {
        let _ = if forward { self.view.go_forward() } else { self.view.go_back() };
    }

    /// Whether it can go back, and forward.
    pub fn ways(&self) -> (bool, bool) {
        (self.view.can_go_back().unwrap_or_default(), self.view.can_go_forward().unwrap_or_default())
    }

    pub fn reload(&self) {
        let _ = self.view.reload();
    }

    pub fn zoom(&self, by: f32) {
        let _ = self.view.zoom(by.into());
    }

    pub fn run(&self, script: &str) {
        let _ = self.view.evaluate_script(script);
    }

    /// Gives the keyboard to the page, or takes it back.
    pub fn hold(&self, holds: bool) {
        let _ = if holds { self.view.focus() } else { self.view.focus_parent() };
    }
}

/// Has the system say when a page takes the keyboard and when it leaves it, as a frame in it takes it unsaid, and when
/// what a page runs in is gone.
#[cfg(windows)]
#[expect(unsafe_code, reason = "the system tells of these only behind its C interface")]
fn heeds(view: &WebView, tell: &(impl Fn(Event) + Clone + 'static)) {
    use webview2_com::{
        FocusChangedEventHandler,
        Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        },
        ProcessFailedEventHandler,
    };
    let says = |holds| {
        let tell = tell.clone();
        FocusChangedEventHandler::create(Box::new(move |_, _| {
            tell(Event::Holds(holds));
            Ok(())
        }))
    };
    let breaks = tell.clone();
    let ends = ProcessFailedEventHandler::create(Box::new(move |_, given| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
        if let Some(given) = given {
            // One that does not say what ended counts as all of it.
            // SAFETY: it is there for as long as this call, and writes one number.
            let _ = unsafe { given.ProcessFailedKind(&raw mut kind) };
        }
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
            | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => breaks(Event::Broke),
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => breaks(Event::Unframed),
            // What draws or loads for it can end too: the system starts that again by itself.
            _ => {}
        }
        Ok(())
    }));
    let (controller, mut token) = (view.controller(), 0);
    // SAFETY: this is the thread that made the page, which holds them for as long as it is there.
    unsafe {
        let _ = controller.add_GotFocus(&says(true), &raw mut token);
        let _ = controller.add_LostFocus(&says(false), &raw mut token);
        let _ = view.webview().add_ProcessFailed(&ends, &raw mut token);
    }
}

/// With the sign-ins of its profile.
#[cfg(windows)]
fn kept<'a>(builder: WebViewBuilder<'a>, profile: &Profile) -> WebViewBuilder<'a> {
    let builder = builder.with_additional_browser_args(ARGUMENTS);
    match profile {
        Profile::Default => builder,
        Profile::Private => builder.with_profile_name("boite_private"),
        Profile::Named(name) => builder.with_profile_name(name),
    }
}

#[cfg(target_os = "macos")]
fn kept<'a>(builder: WebViewBuilder<'a>, profile: &Profile) -> WebViewBuilder<'a> {
    let Profile::Named(name) = profile else { return builder };
    builder.with_data_store_identifier(store(name))
}

/// What the system calls the store of a profile.
#[cfg(target_os = "macos")]
fn store(name: &str) -> [u8; 16] {
    let mut store = [0; 16];
    store.copy_from_slice(&Sha256::digest(format!("boite-browser-profile:{name}"))[..16]);
    store
}
