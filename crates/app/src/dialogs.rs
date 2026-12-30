//! The windows that a system has for a person to choose files in. Some systems only show one from the thread of the
//! window, so each is made there, and waited for elsewhere. `browser/dialogs.rs` has those of a page.

use crate::files::Given;
use rfd::{AsyncFileDialog, FileHandle};
use std::{fs, io, path::PathBuf};

/// Whether a folder can be chosen.
pub const FOLDERS: bool = true;

pub fn files() -> impl Future<Output = Vec<Given>> {
    let chosen = AsyncFileDialog::new().pick_files();
    async { chosen.await.unwrap_or_default().iter().map(|file| Given::Path(file.path().into())).collect() }
}

pub fn folder() -> impl Future<Output = Option<PathBuf>> {
    let chosen = AsyncFileDialog::new().pick_folder();
    async { chosen.await.map(|folder| folder.path().into()) }
}

/// All of a file of one of these kinds, if one is chosen, or nothing in it when it could not be read.
pub fn picture(kinds: &[&str]) -> impl Future<Output = Option<Option<Vec<u8>>>> + use<> {
    let chosen = AsyncFileDialog::new().add_filter("PNG, JPEG, WebP, GIF", kinds).pick_file();
    async { chosen.await.map(|file| fs::read(file.path()).ok()) }
}

/// Where a person wants a file.
pub struct Place(FileHandle);

pub fn place(name: String) -> impl Future<Output = Option<Place>> {
    let chosen = AsyncFileDialog::new().set_file_name(name).save_file();
    async { chosen.await.map(Place) }
}

impl Place {
    pub fn path(&self) -> &std::path::Path {
        self.0.path()
    }

    pub async fn write(&self, bytes: &[u8]) -> io::Result<()> {
        self.0.write(bytes).await
    }
}

/// The system says itself what is dropped or pasted.
pub fn lent() -> Vec<Given> {
    Vec::new()
}
