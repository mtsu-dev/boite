//! The films of a page stay with the core: the browser reads each as it plays, from its address.

use super::Which;
use crate::{browser::origin, shown::Source};
use base64::{Engine, prelude::BASE64_STANDARD};
use js_sys::{Array, Uint8Array};
use std::{
    io,
    path::{Path, PathBuf},
};
use web_sys::{Blob, BlobPropertyBag, Url};

pub fn folder(data: &Path) -> PathBuf {
    data.into()
}

/// An address is good for a while only.
pub const fn there(_: &Path, _: Which, _: &str) -> Option<PathBuf> {
    None
}

/// Where the browser finds it.
pub async fn brought(
    _: &Path,
    (_, kind): (Which, &str),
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
            // It goes with the page.
            let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &about);
            let address = blob.and_then(|blob| Url::create_object_url_with_blob(&blob));
            address.map(Into::into).map_err(|_| io::ErrorKind::InvalidData.into())
        }
    }
}
