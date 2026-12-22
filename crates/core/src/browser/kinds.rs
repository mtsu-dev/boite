//! What a downloaded file is, from its name and its first bytes, and what to beware of.

use api::browser::DownloadKind;

const NAMES: [(DownloadKind, &str); 7] = [
    (
        DownloadKind::Executable,
        "exe msi msix msixbundle appx appxbundle com scr dll sys cpl ocx so dylib app dmg pkg mpkg deb rpm apk aab \
         xapk jar war appimage run bin elf xpi crx iso img vhd vhdx lnk",
    ),
    (
        DownloadKind::Script,
        "sh bash zsh fish ps1 psm1 psd1 bat cmd vbs vbe js mjs cjs jse wsf wsh hta py pyw rb pl php applescript scpt \
         reg desktop command",
    ),
    (DownloadKind::Archive, "zip 7z rar tar gz tgz bz2 tbz2 xz txz zst lz lzma cab"),
    (DownloadKind::Document, "pdf doc docx docm xls xlsx xlsm ppt pptx pptm odt ods odp rtf epub"),
    (DownloadKind::Image, "png jpg jpeg gif webp avif svg bmp ico tif tiff heic"),
    (DownloadKind::Media, "mp3 mp4 m4a wav ogg oga opus flac webm mkv mov avi"),
    (DownloadKind::Text, "txt md csv tsv json xml yaml yml html htm css log ini toml"),
];

/// How a file begins, at a place in it.
const BYTES: [(DownloadKind, usize, &[u8]); 34] = [
    (DownloadKind::Executable, 0, b"MZ"),
    (DownloadKind::Executable, 0, b"\x7fELF"),
    (DownloadKind::Executable, 0, b"\xfe\xed\xfa\xce"),
    (DownloadKind::Executable, 0, b"\xfe\xed\xfa\xcf"),
    (DownloadKind::Executable, 0, b"\xce\xfa\xed\xfe"),
    (DownloadKind::Executable, 0, b"\xcf\xfa\xed\xfe"),
    (DownloadKind::Executable, 0, b"\xca\xfe\xba\xbe"),
    (DownloadKind::Executable, 0, b"xar!"),
    (DownloadKind::Executable, 0, b"\0asm"),
    (DownloadKind::Script, 0, b"#!"),
    (DownloadKind::Archive, 0, b"PK\x03\x04"),
    (DownloadKind::Archive, 0, b"7z\xbc\xaf\x27\x1c"),
    (DownloadKind::Archive, 0, b"Rar!"),
    (DownloadKind::Archive, 0, b"\x1f\x8b"),
    (DownloadKind::Archive, 0, b"BZh"),
    (DownloadKind::Archive, 0, b"\xfd7zXZ"),
    (DownloadKind::Archive, 0, b"\x28\xb5\x2f\xfd"),
    (DownloadKind::Archive, 0, b"MSCF"),
    (DownloadKind::Archive, 257, b"ustar"),
    (DownloadKind::Document, 0, b"%PDF"),
    (DownloadKind::Document, 0, b"\xd0\xcf\x11\xe0"),
    (DownloadKind::Image, 0, b"\x89PNG"),
    (DownloadKind::Image, 0, b"\xff\xd8\xff"),
    (DownloadKind::Image, 0, b"GIF8"),
    (DownloadKind::Image, 8, b"WEBP"),
    (DownloadKind::Media, 4, b"ftyp"),
    (DownloadKind::Media, 0, b"\x1a\x45\xdf\xa3"),
    (DownloadKind::Media, 0, b"OggS"),
    (DownloadKind::Media, 0, b"ID3"),
    (DownloadKind::Media, 0, b"fLaC"),
    (DownloadKind::Media, 8, b"WAVE"),
    (DownloadKind::Text, 0, b"\xef\xbb\xbf"),
    (DownloadKind::Text, 0, b"{"),
    (DownloadKind::Text, 0, b"<"),
];

/// The worse of what its name and its bytes say, and what to know before using it.
pub fn classify(name: &str, head: &[u8]) -> (DownloadKind, Option<String>) {
    let end = name.rsplit_once('.').map(|(_, end)| end.to_lowercase()).unwrap_or_default();
    let by_name = NAMES.iter().find(|(_, ends)| ends.split(' ').any(|known| known == end)).map(|(kind, _)| *kind);
    let begins =
        |(_, at, bytes): &&(DownloadKind, usize, &[u8])| head.get(*at..).is_some_and(|head| head.starts_with(bytes));
    let by_bytes = BYTES.iter().find(begins).map(|(kind, ..)| *kind);
    let kind = by_name.max(by_bytes).unwrap_or(DownloadKind::Other);
    let is_hidden = by_name.is_some_and(|by_name| by_name < DownloadKind::Archive) && kind >= DownloadKind::Script;
    let warning = match kind {
        DownloadKind::Executable | DownloadKind::Script if is_hidden => {
            let is = if kind == DownloadKind::Script { "a script" } else { "a program" };
            format!("its name says .{end} but its bytes are {is}: do not open or run it")
        }
        DownloadKind::Executable | DownloadKind::Script => {
            "a program or a script: never run it unless the user asked for this exact file from this source".into()
        }
        DownloadKind::Archive => {
            "an archive: unpack it into its own empty folder and check what it holds before using any of it".into()
        }
        DownloadKind::Document if ["docm", "xlsm", "pptm"].contains(&end.as_str()) => {
            "a document with macros: never enable them".into()
        }
        DownloadKind::Document
        | DownloadKind::Text
        | DownloadKind::Image
        | DownloadKind::Media
        | DownloadKind::Other => return (kind, None),
    };
    (kind, Some(warning))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_the_worse_of_what_its_name_and_its_bytes_say() {
        for (name, head, kind, warned) in [
            ("notes.txt", &b"hello"[..], DownloadKind::Text, ""),
            ("photo.png", b"MZ\x90", DownloadKind::Executable, "its name says .png"),
            ("tool.jar", b"PK\x03\x04", DownloadKind::Executable, "a program"),
            ("page.txt", b"#!/bin/sh", DownloadKind::Script, "its bytes are a script"),
            ("files.zip", b"PK\x03\x04", DownloadKind::Archive, "an archive"),
            ("sheet.xlsm", b"PK\x03\x04", DownloadKind::Archive, "an archive"),
            ("what", b"\0\0", DownloadKind::Other, ""),
        ] {
            let (is, warning) = classify(name, head);
            assert_eq!(is, kind, "{name}");
            assert!(warning.unwrap_or_default().contains(warned), "{name}");
        }
    }
}
