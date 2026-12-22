//! Boite as a native window: a client of a core that runs, drawn by egui. The look is that of `packages/ui`.

mod app;
mod asks;
mod composer;
mod conversation;
mod link;
mod markdown;
mod sheet;
mod sidebar;
mod store;
mod theme;
mod tool;
#[allow(dead_code, reason = "the conversation draws it next")]
mod wave;
mod words;

pub use app::App;
pub use link::folder;
pub use words::Words;
