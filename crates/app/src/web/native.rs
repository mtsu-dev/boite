//! A page that the system draws in our window: WebView2 on Windows, WebKit on macOS.

use super::{BLANK, Event, KEYS, Opening, Profile, Source, allows, heard};
use crate::sheet::Setter;
use egui::{Context, Rect, Ui};
use std::{cell::Cell, path::PathBuf};
use winit::raw_window_handle::HasWindowHandle;
#[cfg(windows)]
use wry::WebViewBuilderExtWindows;
use wry::{
    NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder,
    dpi::{PhysicalPosition, PhysicalSize},
};
#[cfg(target_os = "macos")]
use {
    sha2::{Digest, Sha256},
    wry::WebViewBuilderExtDarwin,
};

/// A page is above all that we draw.
pub const UNDER: bool = false;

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
}

pub struct View {
    view: WebView,
    place: Option<[i32; 4]>,
    shows: bool,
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
        let builder = kept(builder, &what.profile);
        let builder = match &what.source {
            Source::Address(url) if allows(url) => builder.with_url(url),
            Source::Address(_) => builder.with_url(BLANK),
            Source::Ours { html, ground: [red, green, blue], .. } => {
                builder.with_background_color((*red, *green, *blue, 255)).with_html(&**html)
            }
        };
        let view = builder.build_as_child(window).map_err(|error| error.to_string())?;
        Ok(Self { view, place: None, shows: false })
    }

    /// Puts it there, in the pixels of the window, or out of sight.
    pub fn place(&mut self, at: Option<Rect>) {
        if let Some(at) = at {
            let place = [at.left(), at.top(), at.width(), at.height()].map(|side| side.round() as i32);
            if self.place != Some(place) {
                let [x, y, wide, tall] = place;
                let bounds = wry::Rect {
                    position: PhysicalPosition::new(x, y).into(),
                    size: PhysicalSize::new(wide.max(1) as u32, tall.max(1) as u32).into(),
                };
                self.place = self.view.set_bounds(bounds).is_ok().then_some(place);
            }
        }
        if self.shows != at.is_some() && self.view.set_visible(at.is_some()).is_ok() {
            self.shows = at.is_some();
        }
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
    let mut store = [0; 16];
    store.copy_from_slice(&Sha256::digest(format!("boite-browser-profile:{name}"))[..16]);
    builder.with_data_store_identifier(store)
}
