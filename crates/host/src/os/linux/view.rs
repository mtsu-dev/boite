//! The windows of an X11 session. A list and a view each have a connection of their own, so whatever becomes of one,
//! and all it changed on the server, ends with it.

use crate::windows::{Picture, Trouble, Window};
use std::{env, fs, thread, time::Duration};
use x11rb::{
    connection::{Connection as _, RequestConnection as _},
    errors::{ConnectionError, ReplyError},
    image::{BitsPerPixel, Image, ImageOrder, PixelLayout},
    protocol::{
        composite::{self, ConnectionExt as _, Redirect},
        res::{self, ClientIdMask, ClientIdSpec, ConnectionExt as _},
        xproto::{
            Atom, AtomEnum, ConnectionExt as _, GetPropertyReply, GetWindowAttributesReply, MapState, WindowClass,
        },
    },
    rust_connection::RustConnection,
};

/// How long a program has to draw what of its window was covered.
const DRAWS: Duration = Duration::from_millis(100);
/// Where `WM_STATE` says that a window is an icon.
const ICONIC: u32 = 3;

x11rb::atom_manager! {
    Names: NamesCookie {
        UTF8_STRING,
        WM_STATE,
        _NET_CLIENT_LIST,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
    }
}

struct Session {
    x: RustConnection,
    root: u32,
    names: Names,
}

impl From<ConnectionError> for Trouble {
    fn from(error: ConnectionError) -> Self {
        Self::Failed(format!("the connection to the X server was lost: {error}"))
    }
}

/// What the server refuses to say of a window is about one that closed.
impl From<ReplyError> for Trouble {
    fn from(error: ReplyError) -> Self {
        match error {
            ReplyError::ConnectionError(error) => error.into(),
            ReplyError::X11Error(_) => Self::Gone,
        }
    }
}

/// The windows a person sees or has minimized.
pub fn list() -> Result<Vec<Window>, Trouble> {
    let session = Session::open()?;
    let managed = session.numbers(session.root, session.names._NET_CLIENT_LIST, AtomEnum::WINDOW)?;
    let is_managed = managed.is_some();
    let ids = match managed {
        Some(ids) => ids,
        None => session.x.query_tree(session.root)?.reply()?.children,
    };
    let known = ids.into_iter().filter_map(|id| match session.window(id, is_managed) {
        // It closed since.
        Err(Trouble::Gone) => None,
        window => window.transpose(),
    });
    known.collect()
}

impl Session {
    fn open() -> Result<Self, Trouble> {
        if let Some(why) = refusal() {
            return Err(Trouble::Unavailable(why));
        }
        let (x, screen) = x11rb::connect(None).map_err(|error| {
            let display = env::var("DISPLAY").unwrap_or_default();
            Trouble::Unavailable(format!("the X server of {display} does not run or refuses this user: {error}"))
        })?;
        let names = Names::new(&x)?.reply()?;
        Ok(Self { root: x.setup().roots[screen].root, x, names })
    }

    /// Without a window manager, what a person sees is each window of the root but its menus.
    fn window(&self, id: u32, is_managed: bool) -> Result<Option<Window>, Trouble> {
        let about = self.x.get_window_attributes(id)?.reply()?;
        let is_seen = about.map_state == MapState::VIEWABLE;
        if !is_managed && (!is_seen || about.override_redirect || about.class != WindowClass::INPUT_OUTPUT) {
            return Ok(None);
        }
        let size = self.x.get_geometry(id)?.reply()?;
        let pid = self.pid(id)?;
        let path = pid.and_then(|pid| fs::read_link(format!("/proc/{pid}/exe")).ok());
        let title = match self.text(id, self.names._NET_WM_NAME)? {
            None => self.text(id, AtomEnum::WM_NAME.into())?,
            title => title,
        };
        Ok(Some(Window {
            id: id.into(),
            pid: pid.unwrap_or(0),
            path: path.map_or(String::new(), |path| path.to_string_lossy().trim_end_matches(" (deleted)").into()),
            title: title.unwrap_or_default(),
            width: size.width.into(),
            height: size.height.into(),
            // A window manager unmaps what it minimizes, and what is on another desktop.
            is_minimized: !is_seen || self.is_hidden(id)?,
        }))
    }

    /// The server knows who holds the other end of a connection. What a window says of itself is asked for only where
    /// the server does not tell, for a program in a container knows itself by another number.
    fn pid(&self, id: u32) -> Result<Option<u32>, Trouble> {
        // The program can run on another machine, through `ssh -X`: a number would be that of its way here.
        let machine = self.text(id, AtomEnum::WM_CLIENT_MACHINE.into())?;
        if machine.is_some_and(|machine| !is_here(&machine)) {
            return Ok(None);
        }
        if self.x.extension_information(res::X11_EXTENSION_NAME)?.is_some() {
            let asked = ClientIdSpec { client: id, mask: ClientIdMask::LOCAL_CLIENT_PID };
            let known = self.x.res_query_client_ids(&[asked])?.reply()?;
            if let Some(pid) = known.ids.iter().find_map(|known| known.value.first()) {
                return Ok(Some(*pid));
            }
        }
        Ok(self.numbers(id, self.names._NET_WM_PID, AtomEnum::CARDINAL)?.and_then(|pid| pid.first().copied()))
    }

    fn is_hidden(&self, id: u32) -> Result<bool, Trouble> {
        let state = self.numbers(id, self.names._NET_WM_STATE, AtomEnum::ATOM)?.unwrap_or_default();
        let old = self.numbers(id, self.names.WM_STATE, self.names.WM_STATE)?.unwrap_or_default();
        Ok(state.contains(&self.names._NET_WM_STATE_HIDDEN) || old.first() == Some(&ICONIC))
    }

    fn property(&self, id: u32, name: Atom, kind: impl Into<Atom>) -> Result<Option<GetPropertyReply>, Trouble> {
        const LONGEST: u32 = 65_536;
        let found = self.x.get_property(false, id, name, kind, 0, LONGEST)?.reply()?;
        Ok(Some(found).filter(|found| found.type_ != x11rb::NONE))
    }

    fn numbers(&self, id: u32, name: Atom, kind: impl Into<Atom>) -> Result<Option<Vec<u32>>, Trouble> {
        Ok(self.property(id, name, kind)?.and_then(|found| Some(found.value32()?.collect())))
    }

    fn text(&self, id: u32, name: Atom) -> Result<Option<String>, Trouble> {
        let Some(found) = self.property(id, name, AtomEnum::ANY)? else { return Ok(None) };
        let text = if found.type_ == self.names.UTF8_STRING {
            String::from_utf8_lossy(&found.value).into_owned()
        } else {
            found.value.iter().copied().map(char::from).collect()
        };
        Ok(Some(text.trim_end_matches('\0').into()))
    }
}

/// Why there is nothing to see from here, if so.
fn refusal() -> Option<String> {
    let given = |name| env::var(name).is_ok_and(|value| !value.is_empty());
    if env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland") || given("WAYLAND_DISPLAY") {
        return Some(
            "this is a Wayland session, which gives one app no other app's window except through a picker of its own; \
             an X11 session works"
                .into(),
        );
    }
    (!given("DISPLAY")).then(|| {
        "no display: DISPLAY is not set, as on a server or in a container, so there is no desktop to capture".into()
    })
}

/// Whether a name, short or whole, is that of this machine.
fn is_here(machine: &str) -> bool {
    let own = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let short = |name: &str| name.trim().split('.').next().unwrap_or_default().to_lowercase();
    short(machine) == short(&own)
}

/// A window that is looked at.
pub struct View {
    session: Session,
    id: u32,
}

impl View {
    /// The server keeps the pixels of the window apart from now on, those under another window too.
    pub fn open(id: u64) -> Result<Self, Trouble> {
        let (session, id) = (Session::open()?, u32::try_from(id).map_err(|_| Trouble::Gone)?);
        let view = Self { session, id };
        view.look()?;
        let x = &view.session.x;
        // What is on the screen in its place can belong to another window, which nobody asked for.
        if x.extension_information(composite::X11_EXTENSION_NAME)?.is_none() {
            return Err(Trouble::Unavailable(
                "this X server has no Composite extension to capture a window with".into(),
            ));
        }
        x.composite_query_version(0, 4)?.reply()?;
        x.composite_redirect_window(id, Redirect::AUTOMATIC)?.check()?;
        // Nobody drew what was covered yet, and the server asks for it only so.
        x.clear_area(true, id, 0, 0, 0, 0)?.check()?;
        thread::sleep(DRAWS);
        Ok(view)
    }

    fn look(&self) -> Result<GetWindowAttributesReply, Trouble> {
        let about = self.session.x.get_window_attributes(self.id)?.reply()?;
        if about.map_state != MapState::VIEWABLE || self.session.is_hidden(self.id)? {
            return Err(Trouble::Minimized);
        }
        Ok(about)
    }

    /// What it shows now.
    pub fn picture(&mut self) -> Result<Picture, Trouble> {
        let (about, x) = (self.look()?, &self.session.x);
        let size = x.get_geometry(self.id)?.reply()?;
        let pixels = x.generate_id().map_err(|error| Trouble::Failed(error.to_string()))?;
        x.composite_name_window_pixmap(self.id, pixels)?.check()?;
        // They begin with the border.
        let border = size.border_width.cast_signed();
        let image = Image::get(x, pixels, border, border, size.width, size.height);
        x.free_pixmap(pixels)?;
        let (image, _) = image?;
        let pixels = colors(x, &image, about.visual);
        let pixels = pixels.ok_or_else(|| Trouble::Failed("this window has colors that cannot be read".into()))?;
        Ok(Picture { width: size.width.into(), height: size.height.into(), pixels })
    }
}

/// What an image shows, where its colors are laid out as `visual` says.
pub fn colors(x: &RustConnection, image: &Image, visual: u32) -> Option<Vec<u8>> {
    let mut visuals = x.setup().roots.iter().flat_map(|root| &root.allowed_depths).flat_map(|depth| &depth.visuals);
    let layout = PixelLayout::from_visual_type(*visuals.find(|known| known.visual_id == visual)?).ok()?;
    let usual = image.bits_per_pixel() == BitsPerPixel::B32 && image.byte_order() == ImageOrder::LsbFirst;
    if usual && layout.encode((0xffff, 0, 0)) == 0xff_0000 && layout.encode((0, 0xffff, 0)) == 0xff00 {
        let pixels = image.data().as_chunks::<4>().0.iter();
        return Some(pixels.flat_map(|&[blue, green, red, _]| [red, green, blue]).collect());
    }
    let places = (0..image.height()).flat_map(|y| (0..image.width()).map(move |x| (x, y)));
    let color = |(x, y)| {
        let (red, green, blue) = layout.decode(image.get_pixel(x, y));
        [red, green, blue].map(|part| (part >> 8) as u8)
    };
    Some(places.flat_map(color).collect())
}
