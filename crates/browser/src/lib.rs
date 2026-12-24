//! A Chrome of our own on this machine: started with a pipe and no window, its tabs, what is done in them, and
//! pictures of them. It knows nothing of conversations: whoever uses it says who may do what.

mod act;
mod challenge;
mod chrome;
mod console;
mod dialogs;
mod gesture;
mod go;
mod hand;
mod hears;
mod hosted;
mod input;
mod kit;
mod masks;
mod nap;
mod net;
mod passkeys;
mod program;
mod record;
mod room;
mod screen;
mod snapshot;
mod tab;
mod wait;
mod wire;

pub use act::act;
pub use chrome::{Begun, Chrome, Progress, Told};
pub use masks::masked_body;
pub use program::{Named, VARIABLE, find};
pub use record::Take;
pub use room::Room;
pub use screen::{Picture, Screen};
pub use tab::{Page, Past, Tab};
