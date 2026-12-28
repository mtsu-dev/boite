//! What the window and the program that draws its pages on Linux say to one another: a line of JSON each, over the two
//! ends of a pipe that nobody else holds. The pictures go through memory that both see.

use serde::{Deserialize, Serialize};

/// Whose cookies and sign-ins a page has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Jar {
    /// Kept in this folder.
    Kept(String),
    /// Those of nobody, which go with the page.
    Private,
}

/// What a page shows first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Source {
    Address(String),
    /// Written by the window, on this ground.
    Ours {
        html: String,
        ground: [u8; 3],
    },
}

/// What the window wants of a page. Places are in the points of its picture.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Ask {
    Open(Source, Jar),
    Close,
    /// It is seen, and this large.
    Show([u32; 2]),
    Hide,
    /// Its last picture was taken: the next one can come.
    Took,
    Go(String),
    /// Back or forward.
    Step(bool),
    Reload,
    Zoom(f64),
    Run(String),
    /// The keyboard goes to it, or away from it.
    Hold(bool),
    Move([f32; 2], u32),
    Leave,
    /// Which button, whether it goes down, and what else is held.
    Press([f32; 2], u32, bool, u32),
    /// By how many notches.
    Wheel([f32; 2], [f32; 2], u32),
    /// As X names it, where it is on the keyboard, whether it goes down, and what else is held.
    Key(u32, u16, bool, u32),
    /// What several keys, or a method of input, wrote.
    Write(String),
    /// What there is to paste, before the keys for it: some desktops only tell the program in front.
    Paste(String),
    /// Which line of the list it showed, or none.
    Choose(Option<u32>),
}

/// How the program ends when the graphics card gives no picture of a page.
pub const STUCK: i32 = 3;

/// What a page did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Said {
    /// It wanted to go where a page does not.
    Refused(String),
    Began(String),
    Done(String),
    Title(String),
    /// It wants another window.
    Window(String),
    /// Whether it goes back, and forward.
    Ways(bool, bool),
    /// What it says itself.
    Says(String),
    /// Its picture is this large, and changed there: left, top, width and height. The file of this program with this
    /// number has all of it, four bytes a point.
    Drawn {
        size: [u32; 2],
        file: i32,
        at: [u32; 4],
    },
    /// What the pointer looks like, as CSS calls it.
    Pointer(String),
    /// A list to choose from, under this place.
    List([i32; 4], Vec<Line>),
    /// What can be done where the second button was pressed.
    Menu([i32; 2], Vec<Act>),
    /// What it says of what is under the pointer. Nothing once the pointer left that.
    Tip(String),
    /// It copied this. The window keeps it, and has it still when the page is gone.
    Copied(String),
    /// What it ran in is gone.
    Broke,
}

/// What a page offers where the second button was pressed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    /// Opens this in another tab.
    Tab(String),
    /// Copies this address.
    Link(String),
    Cut,
    Copy,
    Paste,
    All,
}

/// A line of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub name: String,
    /// Whether it can be chosen, and is.
    pub on: bool,
    pub chosen: bool,
    /// The name of those after it.
    pub heads: bool,
}

/// Whether a page goes there.
pub fn allows(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "about"))
}
