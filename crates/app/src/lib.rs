//! Boite as a native window: a client of a core that runs, drawn by egui. The look is that of `packages/ui`.

mod agents;
mod app;
mod asks;
mod back;
mod changes;
mod composer;
mod conversation;
mod diff;
mod edits;
mod experiments;
mod files;
mod link;
mod mail;
mod markdown;
mod pictures;
mod runs;
mod said;
mod score;
mod sheet;
mod sidebar;
mod steps;
mod store;
mod strip;
mod team;
mod theme;
mod tiles;
mod tool;
mod wave;
mod words;
mod work;

pub use app::App;
pub use link::folder;
pub use words::Words;
