//! A page shows no other page inside itself yet: its tabs open in the browser.

use super::{Event, Opening, Room};
use crate::sheet::Setter;
use egui::{Context, Rect, Ui};
use std::{path::PathBuf, time::Duration};

/// A canvas has no handle to give.
pub trait HasWindowHandle {}
impl<T> HasWindowHandle for T {}

pub const UNDER: bool = false;
pub const CUTS: bool = false;

pub const fn is_there() -> bool {
    false
}

pub const fn paint(_: &Ui, _: &str, _: Rect) -> Option<String> {
    None
}

pub fn forget(_: &Context, _: impl Fn(&str) -> bool) {}

pub struct Ground;

impl Ground {
    pub fn new(_: PathBuf) -> Self {
        Self
    }

    /// No page kept anything here.
    pub fn erase(
        &self,
        _: &impl HasWindowHandle,
        _: &str,
        tell: impl Fn(Event) + Clone + Send + 'static,
    ) -> Option<View> {
        tell(Event::Erased(None));
        None
    }
}

pub enum View {}

impl View {
    pub fn open(
        _: &impl HasWindowHandle,
        _: &mut Ground,
        _: &Opening,
        _: impl Fn(Event) + Clone + Send + 'static,
    ) -> Result<Self, String> {
        Err(String::new())
    }

    pub fn place(&mut self, _: Option<&Room>, _: f32) -> Option<Duration> {
        match *self {}
    }

    pub fn begins(&mut self) {
        match *self {}
    }

    pub fn drew(&mut self) {
        match *self {}
    }

    pub fn follow(&mut self, _: &Context, _: &str, _: Rect) -> Option<bool> {
        match *self {}
    }

    pub fn types(&mut self, _: &Context, _: &str) {
        match *self {}
    }

    pub fn lists(&self, _: &Context, _: &Setter, _: &str) {
        match *self {}
    }

    pub fn go(&self, _: &str) {
        match *self {}
    }

    pub fn step(&self, _: bool) {
        match *self {}
    }

    pub fn ways(&self) -> (bool, bool) {
        match *self {}
    }

    pub fn reload(&self) {
        match *self {}
    }

    pub fn zoom(&self, _: f32) {
        match *self {}
    }

    pub fn run(&self, _: &str) {
        match *self {}
    }

    pub fn hold(&self, _: bool) {
        match *self {}
    }
}
