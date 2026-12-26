//! The dictionaries that a Linux system keeps for all its programs, in the files of Hunspell.

use encoding_rs::Encoding;
use spellbook::Dictionary;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub(super) struct Book(Dictionary);

impl Book {
    pub fn open(language: &str) -> Option<Self> {
        Self::among(&folders(|name| env::var(name).ok()), language)
    }

    fn among(folders: &[PathBuf], language: &str) -> Option<Self> {
        let rules = find(folders, &language.replace('-', "_"))?;
        let (rules, words) = (fs::read(&rules).ok()?, fs::read(rules.with_extension("dic")).ok()?);
        let encoding = encoding(&rules)?;
        let read = |bytes| encoding.decode(bytes).0;
        Dictionary::new(&read(&rules), &read(&words)).ok().map(Self)
    }

    pub fn has(&self, word: &str) -> bool {
        self.0.check(word)
    }

    pub fn ideas(&self, word: &str) -> Vec<String> {
        let mut ideas = Vec::new();
        self.0.suggest(word, &mut ideas);
        ideas
    }
}

/// Where Hunspell looks.
fn folders(named: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let named = |name| named(name).filter(|value| !value.is_empty());
    let mut folders: Vec<PathBuf> = named("DICPATH").iter().flat_map(env::split_paths).collect();
    let own = named("XDG_DATA_HOME").map(PathBuf::from);
    folders
        .extend(own.or_else(|| Some(Path::new(&named("HOME")?).join(".local/share"))).map(|own| own.join("hunspell")));
    let shared = named("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for shared in env::split_paths(&shared).chain(["/usr/share".into()]) {
        folders.extend(["hunspell", "myspell/dicts", "myspell"].map(|folder| shared.join(folder)));
    }
    folders
}

/// The rules of the dictionary of this language and country, or of this language elsewhere, that has its words beside.
fn find(folders: &[PathBuf], name: &str) -> Option<PathBuf> {
    let whole = |rules: &PathBuf| rules.is_file() && rules.with_extension("dic").is_file();
    let language = name.split('_').next().unwrap_or(name);
    for name in [name, language] {
        let exact = folders.iter().map(|folder| folder.join(format!("{name}.aff"))).find(whole);
        if exact.is_some() {
            return exact;
        }
    }
    let of_it = |path: &PathBuf| {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let rest = name.strip_prefix(language).and_then(|rest| rest.strip_suffix(".aff"));
        rest.is_some_and(|rest| rest.starts_with(['_', '-']))
    };
    folders.iter().find_map(|folder| {
        let files = fs::read_dir(folder).ok()?.flatten().map(|file| file.path());
        files.filter(of_it).filter(whole).min()
    })
}

/// How its files are written, which their rules say.
fn encoding(rules: &[u8]) -> Option<&'static Encoding> {
    let said = rules.split(|byte| *byte == b'\n').find_map(|line| line.strip_prefix(b"SET "));
    let Some(said) = said else { return Some(encoding_rs::WINDOWS_1252) };
    Encoding::for_label(said).or_else(|| Encoding::for_label(said.strip_prefix(b"microsoft-")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dictionary_is_found_by_its_language_and_read_as_it_is_written() {
        let folder = env::temp_dir().join(format!("boite-app-dictionaries-{}", std::process::id()));
        let write = |name: &str, rules: &str, words: &[u8]| {
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(format!("{name}.aff")), rules).unwrap();
            fs::write(folder.join(format!("{name}.dic")), words).unwrap();
        };
        write("fr_CH", "SET ISO8859-1\n", b"1\n\xe9t\xe9\n");
        write("en_US", "SET UTF-8\n", "2\ncafé\nsea\n".as_bytes());
        fs::write(folder.join("de_DE.aff"), "SET UTF-8\n").unwrap();
        let folders = [folder.join("none"), folder.clone()];
        let french = Book::among(&folders, "fr-FR").unwrap();
        let english = Book::among(&folders, "en-US").unwrap();
        assert!(french.has("été") && french.has("Été") && !french.has("sea"));
        assert!(english.has("café") && !english.has("seaa"));
        assert_eq!(english.ideas("seaa"), ["sea"]);
        assert!(Book::among(&folders, "de-DE").is_none(), "its words are missing");
        assert!(Book::among(&folders, "e").is_none());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_person_and_a_system_can_name_other_folders() {
        let named = |name: &str| match name {
            "DICPATH" => Some("/one:/two".into()),
            "HOME" => Some("/home/somebody".into()),
            _ => None,
        };
        let folders = folders(named);
        assert_eq!(folders[..3], ["/one", "/two", "/home/somebody/.local/share/hunspell"].map(PathBuf::from));
        assert!(
            folders.contains(&"/usr/share/hunspell".into()) && folders.contains(&"/usr/share/myspell/dicts".into())
        );
    }
}
