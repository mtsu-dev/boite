//! The files that a browser lets a person choose, drop or paste, as `page/window.html` reads them: it gives what is in
//! them, and no place where they are. A picture comes no larger than an agent needs it.

use crate::{files::Given, shown};
use egui::Context;
use js_sys::{Array, Promise, Uint8Array};
use std::{cell::RefCell, io, path::PathBuf};
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    /// Has a person choose files of these kinds: a list of pairs, each a name and what is in it, or `null`.
    #[wasm_bindgen(js_namespace = ["window", "boite"], js_name = files)]
    fn choose(kinds: &str, several: bool) -> Promise;
    /// Hears such a list for each time that files are dropped or pasted.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    fn gives(hears: &JsValue);
}

thread_local!(static LENT: RefCell<Vec<Given>> = const { RefCell::new(Vec::new()) });

fn all(list: &JsValue) -> Vec<Given> {
    let pairs = list.dyn_ref::<Array>().into_iter().flat_map(Array::iter);
    let pairs = pairs.map(JsCast::unchecked_into::<Array>);
    pairs
        .map(|pair| {
            let (name, bytes) = (pair.get(0).as_string().unwrap_or_default(), pair.get(1));
            if bytes.is_null() { Given::Lost(name) } else { Given::Bytes(name, Uint8Array::new(&bytes).to_vec()) }
        })
        .collect()
}

/// Hears what is dropped or pasted from now on.
pub fn begin(ctx: &Context) {
    let ctx = ctx.clone();
    let hears = Closure::<dyn FnMut(JsValue)>::new(move |list: JsValue| {
        LENT.with_borrow_mut(|lent| lent.extend(all(&list)));
        ctx.request_repaint();
    });
    gives(hears.as_ref());
    // It lives as long as the page does.
    hears.forget();
}

/// What was dropped or pasted since this was asked last.
pub fn lent() -> Vec<Given> {
    LENT.take()
}

fn chosen(kinds: &str, several: bool) -> impl Future<Output = Vec<Given>> + use<> {
    let chosen = JsFuture::from(choose(kinds, several));
    async { chosen.await.map(|list| all(&list)).unwrap_or_default() }
}

/// Whether a folder can be chosen: a page is lent files, not the place they are at.
pub const FOLDERS: bool = false;

pub fn files() -> impl Future<Output = Vec<Given>> {
    chosen("", true)
}

pub fn picture(kinds: &[&str]) -> impl Future<Output = Option<Option<Vec<u8>>>> + use<> {
    let kinds: Vec<_> = kinds.iter().map(|kind| format!(".{kind}")).collect();
    let chosen = chosen(&kinds.join(","), false);
    async {
        chosen.await.into_iter().find_map(|given| match given {
            Given::Bytes(_, bytes) => Some(Some(bytes)),
            _ => None,
        })
    }
}

pub async fn folder() -> Option<PathBuf> {
    None
}

/// Where a browser puts what a person saves.
pub struct Place(String);

pub async fn place(name: String) -> Option<Place> {
    Some(Place(name))
}

impl Place {
    pub async fn write(&self, bytes: &[u8]) -> io::Result<()> {
        shown::put(&self.0, bytes).map(drop)
    }
}
