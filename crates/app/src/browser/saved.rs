//! A file of a conversation on its way to a page. What is kept goes to its browser, which puts it where a person finds
//! what they save; only what is heard or shown here stays in memory.

use super::{HEAVIEST, Piece, Source, Step, Want};
use crate::{browser::origin, link::Link, store::News, tasks};
use base64::{Engine, prelude::BASE64_STANDARD};
use js_sys::{Array, Reflect, Uint8Array};
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::mpsc::UnboundedReceiver;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, HtmlAnchorElement, ReadableStreamDefaultReader, Response, Url};

/// How long a browser may take to begin with what it is given.
const READS: Duration = Duration::from_secs(60);

fn failed(why: JsValue) -> io::Error {
    let said = Reflect::get(&why, &"message".into()).ok().and_then(|said| said.as_string());
    said.map_or_else(|| io::ErrorKind::Other.into(), io::Error::other)
}

/// A page is read in a tab, from the core itself: nothing opens a file that was saved.
pub const VIEWS: bool = true;

/// Has a file here, as what is wanted of it needs it.
pub async fn fetched(_: &str, source: &Source, name: &str, want: Want, told: &dyn Fn(u64)) -> io::Result<Step> {
    match source {
        Source::Address(address) | Source::Page(address) => {
            let address = origin() + address;
            if want.heard() {
                return fetch(&address, told).await.map(Step::Sound);
            }
            hand(&address, name)?;
            Ok(Step::There(name.into()))
        }
        Source::Whole(data) => {
            let data = data.rsplit(',').next().unwrap_or_default();
            let bytes = BASE64_STANDARD.decode(data).map_err(io::Error::other)?;
            if want.heard() { Ok(Step::Sound(bytes)) } else { put(name, &bytes).map(Step::There) }
        }
    }
}

/// All of what the core gives at this address, in memory.
pub async fn brought(core: &str, source: &Source) -> io::Result<Vec<u8>> {
    match fetched(core, source, "", Want::Play, &|_| {}).await? {
        Step::Sound(bytes) => Ok(bytes),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

async fn fetch(address: &str, told: &dyn Fn(u64)) -> io::Result<Vec<u8>> {
    let window = web_sys::window().ok_or(io::ErrorKind::Unsupported)?;
    let answer = JsFuture::from(window.fetch_with_str(address)).await.map_err(failed)?;
    let answer: Response = answer.unchecked_into();
    if !answer.ok() {
        return Err(io::Error::other(format!("HTTP {}", answer.status())));
    }
    let mut all = Vec::new();
    let Some(body) = answer.body() else { return Ok(all) };
    let reader: ReadableStreamDefaultReader = body.get_reader().unchecked_into();
    loop {
        let piece: JsValue = JsFuture::from(reader.read()).await.map_err(failed)?;
        let part = |name: &str| Reflect::get(&piece, &name.into()).unwrap_or(JsValue::UNDEFINED);
        if part("done").is_truthy() {
            return Ok(all);
        }
        all.extend(Uint8Array::new(&part("value")).to_vec());
        if all.len() > HEAVIEST {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        told(all.len() as u64);
    }
}

/// Has the browser save what is at this address.
fn hand(address: &str, name: &str) -> io::Result<()> {
    let document = web_sys::window().and_then(|window| window.document()).ok_or(io::ErrorKind::Unsupported)?;
    let link: HtmlAnchorElement = document.create_element("a").map_err(failed)?.unchecked_into();
    link.set_href(address);
    link.set_download(name);
    link.click();
    Ok(())
}

/// Puts what is in memory among the downloads.
pub fn put(name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let parts = Array::of1(&Uint8Array::from(bytes));
    let address = Url::create_object_url_with_blob(&Blob::new_with_u8_array_sequence(&parts).map_err(failed)?);
    let address = address.map_err(failed)?;
    hand(&address, name)?;
    // The browser reads it after this returns.
    tasks::later(move || async move {
        tasks::sleep(READS).await;
        let _ = Url::revoke_object_url(&address);
    });
    Ok(name.into())
}

/// Puts there what comes in pieces, `whole` bytes in all, and tells where it is. A page has no file to write into as it
/// comes: all of it is held until then.
pub fn gather(
    link: &Link,
    (name, whole): (String, u64),
    mut pieces: UnboundedReceiver<Piece>,
    then: impl FnOnce(io::Result<PathBuf>) -> News + 'static,
) {
    link.later(move || async move {
        if whole > HEAVIEST as u64 {
            return then(Err(io::ErrorKind::FileTooLarge.into()));
        }
        let mut all = Vec::new();
        while (all.len() as u64) < whole {
            match pieces.recv().await {
                Some(Ok(piece)) => all.extend(piece),
                Some(Err(why)) => return then(Err(io::Error::other(why))),
                None => return then(Err(io::ErrorKind::UnexpectedEof.into())),
            }
        }
        then(put(&name, &all))
    });
}

pub fn read(_: &Path) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::NotFound.into())
}
