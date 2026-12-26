//! The folder of a design, `.boite/designs/<slug>/`: `design.json`, a page for each frame, a style, pictures. Each path
//! is looked at anew, and never leaves the folder of the conversation.

use super::document;
use crate::{
    App,
    error::{Result, refuse},
    files::{self, Reader},
    tickets, words,
};
use api::designs::{Document, PAGE, ROOT};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const DOCUMENT: &str = "design.json";
/// What `design.json` may weigh.
const HEAVIEST: u64 = 2 << 20;

/// The core that has the designs, and who looks at them.
type Whose<'a> = (&'static App, &'a Reader);

pub struct Folder {
    app: &'static App,
    reader: Reader,
    cwd: PathBuf,
    pub slug: String,
    pub path: PathBuf,
}

/// Those of a conversation, whatever is in them.
pub fn all(whose: Whose, cwd: &Path) -> Result<Vec<Folder>> {
    let Ok(folders) = fs::read_dir(files::inside(cwd, ROOT)?.absolute) else { return Ok(vec![]) };
    let names = folders.flatten().map(|folder| folder.file_name().to_string_lossy().into_owned());
    names.filter(|name| document::is_slug(name)).map(|name| Folder::new(whose, cwd, &name)).collect()
}

impl Folder {
    pub fn new((app, reader): Whose, cwd: &Path, slug: &str) -> Result<Self> {
        if !document::is_slug(slug) {
            refuse!(
                { "says": "design-slug", "slug": slug },
                "Invalid design slug: {slug}. It takes small letters, digits, - and _."
            );
        }
        let path = files::inside(cwd, &format!("{ROOT}/{slug}"))?.absolute;
        Ok(Self { app, reader: reader.clone(), cwd: cwd.into(), slug: slug.into(), path })
    }

    fn of(&self, file: &str) -> String {
        format!("{ROOT}/{}/{file}", self.slug)
    }

    pub fn has_design(&self) -> bool {
        self.path.join(DOCUMENT).exists()
    }

    /// Where something of the design is changed: a link on the way would lead that elsewhere.
    fn place(&self, file: &str) -> Result<PathBuf> {
        let place = files::inside(&self.cwd, &self.of(file))?.absolute;
        if let Some(link) = place.ancestors().take_while(|path| **path != self.cwd).find(|path| path.is_symlink()) {
            refuse!("{} is a link: a design has its own files only.", link.display());
        }
        Ok(place)
    }

    pub fn read(&self) -> Result<Document> {
        let (found, metadata) = files::existing(&self.cwd, &self.of(DOCUMENT))?;
        self.reader.may(&found.absolute)?;
        if metadata.len() > HEAVIEST {
            refuse!({ "says": "design-large", "name": self.slug }, "The design {} is over 2 MB.", self.slug);
        }
        let mut document: Document = match serde_json::from_slice(&fs::read(&found.absolute)?) {
            Ok(document) => document,
            Err(error) => refuse!("{} cannot be read: {error}.", found.relative),
        };
        document::check(&document)?;
        if document.slug != self.slug {
            refuse!("design.json has the slug {}, in the folder of {}.", document.slug, self.slug);
        }
        // Whoever edits the file by hand leaves the date in it as it was.
        document.updated_at = document.updated_at.max(files::modified(&metadata));
        Ok(document)
    }

    /// Writes the design, and gives it the date that a page reads next.
    pub fn save(&self, document: &mut Document) -> Result<()> {
        document.updated_at.0 = api::Time::now().0.max(document.updated_at.0.saturating_add(1));
        let mut text = serde_json::to_string_pretty(document)?;
        text.push('\n');
        if text.len() as u64 > HEAVIEST {
            refuse!({ "says": "design-larger", "name": self.slug }, "The design {} would be over 2 MB.", self.slug);
        }
        self.put(DOCUMENT, text.as_bytes())?;
        document.updated_at = document.updated_at.max(files::modified(&fs::metadata(self.path.join(DOCUMENT))?));
        Ok(())
    }

    /// The text of a page or of a style.
    pub fn text(&self, file: &str) -> Result<String> {
        let path = self.of(file);
        self.reader.may(&files::existing(&self.cwd, &path)?.0.absolute)?;
        text(&self.cwd, &path)
    }

    /// Writes a page or a style.
    pub fn write(&self, file: &str, bytes: &[u8]) -> Result<()> {
        if !file.starts_with("assets/") && bytes.len() as u64 > PAGE {
            refuse!({ "says": "design-file-larger", "file": file }, "{file} would be over 1 MB.");
        }
        self.put(file, bytes)
    }

    fn put(&self, file: &str, bytes: &[u8]) -> Result<()> {
        let place = self.place(file)?;
        fs::create_dir_all(place.parent().expect("it is in the folder of the design"))?;
        Ok(fs::write(place, bytes)?)
    }

    pub fn remove(&self, file: &str) -> Result<()> {
        let place = self.place(file)?;
        if place.exists() { Ok(fs::remove_file(place)?) } else { Ok(()) }
    }

    /// Removes all of it, and says whether there was something.
    pub fn delete(&self) -> Result<bool> {
        let place = self.place("")?;
        let is_there = place.exists();
        if is_there {
            fs::remove_dir_all(place)?;
        }
        Ok(is_there)
    }

    /// Where to fetch the pictures and fonts that its pages name.
    pub fn assets(&self) -> Result<BTreeMap<String, String>> {
        let mut urls = BTreeMap::new();
        let Ok(folder) = fs::read_dir(files::inside(&self.cwd, &self.of("assets"))?.absolute) else { return Ok(urls) };
        for name in folder.flatten().map(|file| format!("assets/{}", file.file_name().to_string_lossy())) {
            let Ok((found, metadata)) = files::existing(&self.cwd, &self.of(&name)) else { continue };
            if metadata.is_file() && self.reader.may(&found.absolute).is_ok() {
                let extension = words::extension(&name);
                urls.insert(name, tickets::open(self.app, found.absolute, files::mime(&extension)));
            }
        }
        Ok(urls)
    }
}

/// The text of a file of the conversation, when it is one that a design can have.
pub fn text(cwd: &Path, path: &str) -> Result<String> {
    let (found, metadata) = files::existing(cwd, path)?;
    if !metadata.is_file() {
        refuse!("{path} is not a file.");
    }
    if metadata.len() > PAGE {
        refuse!("{path} is over 1 MB.");
    }
    Ok(String::from_utf8_lossy(&fs::read(found.absolute)?).into_owned())
}
