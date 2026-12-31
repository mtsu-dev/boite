//! Pages of the web in our window. The system draws them, above all that we draw: what comes over one is cut out of it on
//! Windows, and hides it on macOS. On Linux it draws them elsewhere, and what they look like comes here as pictures,
//! which hide nothing.
//!
//! A page is of somebody else. It goes to http, https and about, and nowhere else: its address is looked at before there
//! is a page, and again at each of its own moves. It never reaches an order of ours nor the key of the core: all it can
//! say is whether it has the keyboard, and that it lets go of it. A new window it wants is a tab.

#[cfg(not(any(windows, target_os = "macos", afar)))]
mod linux;
#[cfg(any(windows, target_os = "macos", afar))]
#[cfg_attr(afar, path = "browser/web.rs")]
mod native;
#[cfg(not(any(windows, target_os = "macos", afar)))]
use linux as native;

mod cover;
mod held;
pub mod pick;
pub mod points;
mod sites;

pub use cover::Room;
pub use held::Webs;
pub use native::{Ground, View};
pub use sites::{PRIVATE, Site, profile, public};

use crate::{app::Order, texts::Text, theme::Theme};
use egui::{Context, Id, LayerId, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo};
use std::{collections::HashMap, sync::Arc};

/// Whether the system draws pages in a window here. On Linux, whether WebKitGTK is there.
pub fn draws() -> bool {
    native::is_there()
}

/// What the place of a page says where none can be drawn.
pub const MISSING: Text = Text(
    "WebKitGTK is missing. Install libwebkit2gtk-4.1 with your package manager, then restart Boite.",
    "WebKitGTK manque. Installez libwebkit2gtk-4.1 avec votre gestionnaire de paquets, puis redémarrez Boite.",
);
/// Where the keyboard of a page goes back to us.
const KEYS: &str = include_str!("web/keys.js");
/// The page that has none.
const BLANK: &str = "about:blank";
/// What the name of a page of ours begins with. No profile has it.
pub const OURS: &str = "view/";
/// The same for those of the apps of the panel.
pub const APPS: &str = "view/app/";
/// The same for the canvas of designs. What a person writes there is in the page alone.
pub const DESIGNS: &str = "view/app/design/";
/// What a page of ours says when it did not open, or when what it ran in is gone.
pub const FAILED: &str = "\"failed\"";
/// The most that a page of ours says at once: a file of 25 MB that the canvas brings in.
const MOST: usize = 36 << 20;

/// Whose cookies and sign-ins a page has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Default,
    /// Those of nobody, which go with the last page that has them.
    Private,
    Named(String),
}

/// What a page shows first.
#[derive(Clone, Debug)]
pub enum Source {
    Address(String),
    /// Written by us, around what an agent wrote. It is told its state each time that changes, and its ground is there
    /// before it.
    Ours {
        html: Arc<str>,
        state: Arc<str>,
        ground: [u8; 3],
    },
}

#[derive(Clone, Debug)]
pub struct Opening {
    pub source: Source,
    pub profile: Profile,
}

/// What a page did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// It is about to go there.
    Goes(String),
    /// It wanted to go where a page does not.
    Refused(String),
    Began(String),
    Done(String),
    Title(String),
    /// It wants another window.
    Window(String),
    Leaves(Way),
    /// The keyboard is in it, or no longer.
    Holds(bool),
    /// Only one of ours says something.
    Said(String),
    /// It looks otherwise, or the pointer does.
    Changed,
    /// It drew, after it was hidden.
    Drawn,
    /// What a frame in it ran in is gone.
    Unframed,
    /// What it ran in itself is gone.
    Broke,
    /// The same, for a reason that the next one will not have: it is made again by itself.
    Again,
    /// What a profile kept is gone, or why it is not. It is said of the profile and not of a page.
    Erased(Option<String>),
}

/// How the keyboard leaves a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Out,
    Before,
    After,
}

/// What a person does to a page.
#[derive(Clone, Debug)]
pub enum Deed {
    /// Opens a tab beside it, with the sign-ins of this profile.
    Tab(String, String),
    Go(String),
    /// Back or forward.
    Step(bool),
    Reload,
    Zoom(f32),
    /// Goes in it with the keyboard.
    Enter,
    /// Only one of ours is told something.
    Run(String),
    /// Has the person point at something in it, or no longer.
    Pick,
    /// Said of a profile, which is deleted: what its pages kept goes too.
    Erase,
}

impl Deed {
    pub fn to(self, page: &str) -> Order {
        Order::Web(page.into(), self)
    }
}

/// What is known of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub site: Site,
    pub loads: bool,
    /// Whether it goes back, and forward.
    pub ways: (bool, bool),
    /// It has the keyboard.
    pub holds: bool,
    /// The person is to point at something in it, and what became of that.
    pub picks: bool,
    pub notice: Option<Text>,
    /// Why it did not open, with nothing in it when nobody says.
    pub problem: Option<String>,
}

/// A page that a surface shows in this frame, and where.
#[derive(Clone)]
struct Stand {
    page: String,
    what: Opening,
    /// All of it, and what of that is in view.
    whole: Rect,
    place: Rect,
    layer: LayerId,
}

type Stands = Vec<Stand>;
/// What we draw on a layer over the pages without hiding them: they end there.
type Spared = Vec<(LayerId, Rect)>;
type Known = Arc<HashMap<String, Seen>>;

fn stands() -> Id {
    Id::unique("web stands")
}

fn spared() -> Id {
    Id::unique("web spared")
}

fn known() -> Id {
    Id::unique("web known")
}

/// Has the system draw a page there, once all of the frame is.
pub fn stand(ui: &Ui, page: &str, what: Opening, whole: Rect) {
    let place = whole.intersect(ui.clip_rect());
    let stand = Stand { page: page.into(), what, whole, place, layer: ui.layer_id() };
    ui.data_mut(|data| data.get_temp_mut_or_default::<Stands>(stands()).push(stand));
}

/// Keeps the pages of this layer and of those below out of there, in this frame.
pub fn spare(ui: &Ui, place: Rect) {
    ui.data_mut(|data| data.get_temp_mut_or_default::<Spared>(spared()).push((ui.layer_id(), place)));
}

/// What has the keyboard before a page does. Returns the room that its ring leaves.
pub fn floor(ui: &Ui, page: &str, name: &str, room: Rect, theme: &Theme, orders: &mut Vec<Order>) -> Rect {
    let floor = ui.interact(room, ground(page), Sense::click());
    floor.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if floor.clicked() {
        orders.push(Deed::Enter.to(page));
    }
    let tip = native::paint(ui, page, room);
    let is_in =
        native::UNDER && (seen(ui.ctx(), page).is_some_and(|seen| seen.holds) || !ui.input(|input| input.focused));
    let has_ring = floor.has_focus() && !is_in;
    if let Some(tip) = tip {
        floor.on_hover_text(tip);
    }
    if !has_ring {
        return room;
    }
    ui.painter().rect_stroke(room, 0, Stroke::new(2.0, theme.accent), StrokeKind::Inside);
    // Where the page is above it, it would cover it.
    if native::UNDER { room } else { room.shrink(2.0) }
}

/// What is known of a page that is open.
pub fn seen(ctx: &Context, page: &str) -> Option<Seen> {
    ctx.data(|data| data.get_temp::<Known>(known()))?.get(page).cloned()
}

/// Whether a page has the keyboard: the window is then in front, although the system says that it has none.
pub fn holds(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<Known>(known())).is_some_and(|known| known.values().any(|page| page.holds))
}

/// What a Mac says to the window once the page that has the keyboard did nothing of it: a letter pressed there would be
/// written in the message box. The chords of the window go on.
#[cfg(any(target_os = "macos", test))]
pub fn is_of_page(event: &egui::Event) -> bool {
    use crate::chords::Chord;
    use egui::Event;
    match event {
        Event::Key { key, pressed, modifiers, .. } => {
            // With Alt these two take a word out of what is written.
            let erases = matches!(key, egui::Key::Backspace | egui::Key::Delete);
            *pressed && (erases || !Chord::heard(event, *modifiers).is_some_and(Chord::is_free))
        }
        Event::Text(_) | Event::Ime(_) | Event::Copy | Event::Cut | Event::Paste(_) => true,
        _ => false,
    }
}

/// What the keyboard is on when it is on a page and not in it.
pub fn ground(page: &str) -> Id {
    Id::unique(("web page", page))
}

/// Whether a page goes there.
pub fn allows(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "about"))
}

/// What a page said, if it is one of the words it has.
fn heard(said: String, is_ours: bool) -> Option<Event> {
    Some(match &*said {
        "escape" => Event::Leaves(Way::Out),
        "before" => Event::Leaves(Way::Before),
        "after" => Event::Leaves(Way::After),
        "in" => Event::Holds(true),
        "out" => Event::Holds(false),
        "drawn" => Event::Drawn,
        _ if is_ours && said.len() <= MOST => Event::Said(said),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_that_a_page_left_is_not_written_in_the_window() {
        let press =
            |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let (none, alt) = (egui::Modifiers::NONE, egui::Modifiers::ALT);
        assert!(is_of_page(&egui::Event::Text("z".into())) && is_of_page(&press(egui::Key::Enter, none)));
        assert!(is_of_page(&press(egui::Key::Backspace, alt)));
        let chords = [(egui::Key::Enter, egui::Modifiers::COMMAND), (egui::Key::F6, none), (egui::Key::ArrowUp, alt)];
        for (key, held) in chords {
            assert!(!is_of_page(&press(key, held)), "a chord is for the window");
        }
        assert!(!is_of_page(&egui::Event::PointerGone));
    }

    #[test]
    fn a_page_goes_to_the_web_and_nowhere_else() {
        for url in ["http://a.b/", "HTTPS://a.b", "about:blank", "about:srcdoc"] {
            assert!(allows(url), "{url}");
        }
        for url in
            ["file:///etc/hosts", "javascript:alert(1)", "data:text/html,a", "boite://a", " http://a.b", "a.b", ""]
        {
            assert!(!allows(url), "{url}");
        }
    }

    #[test]
    fn a_page_of_somebody_else_speaks_of_the_keyboard_alone() {
        assert_eq!(heard("escape".into(), false), Some(Event::Leaves(Way::Out)));
        assert_eq!(heard("{\"run\":\"stop\"}".into(), false), None);
        assert_eq!(heard("ready".into(), true), Some(Event::Said("ready".into())));
        assert_eq!(heard("a".repeat(MOST + 1), true), None);
    }
}
