//! The films of a page stay with the core: the browser reads each as it plays, from its address.

use super::Which;
use crate::{browser::origin, shown::Source};
use base64::{Engine, prelude::BASE64_STANDARD};
use js_sys::{Array, Uint8Array};
use std::{
    cell::RefCell,
    collections::HashMap,
    io,
    path::{Path, PathBuf},
};
use web_sys::{Blob, BlobPropertyBag, Url};

pub fn folder(data: &Path) -> PathBuf {
    data.into()
}

thread_local! {
    /// The films that came whole, which the browser holds until their conversation is left: one address each.
    static WHOLE: RefCell<HashMap<Which, PathBuf>> = RefCell::default();
}

/// One that came whole. An address of the core is good for a while only.
pub fn there(_: &Path, of: Which, _: &str) -> Option<PathBuf> {
    WHOLE.with_borrow(|whole| whole.get(&of).cloned())
}

/// Has the browser let go of those that came whole. One that comes after its conversation was left goes with the next.
pub fn leave() {
    for address in WHOLE.take().into_values() {
        let _ = Url::revoke_object_url(&address.to_string_lossy());
    }
}

/// Where the browser finds it.
pub async fn brought(
    _: &Path,
    (of, kind): (Which, &str),
    (_, source): (&str, &Source),
    _: &dyn Fn(u64),
) -> io::Result<PathBuf> {
    match source {
        Source::Address(address) | Source::Page(address) => Ok((origin() + address).into()),
        Source::Whole(data) => {
            let data = data.rsplit(',').next().unwrap_or_default();
            let bytes = BASE64_STANDARD.decode(data).map_err(io::Error::other)?;
            let about = BlobPropertyBag::new();
            about.set_type(kind);
            let parts = Array::of1(&Uint8Array::from(&*bytes));
            let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &about);
            let address = blob.and_then(|blob| Url::create_object_url_with_blob(&blob));
            let address = PathBuf::from(address.map_err(|_| io::ErrorKind::InvalidData)?);
            WHOLE.with_borrow_mut(|whole| whole.insert(of, address.clone()));
            Ok(address)
        }
    }
}
