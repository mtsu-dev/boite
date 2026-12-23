//! An archive as other programs write it.

use flate2::{Compression, write::DeflateEncoder};
use std::io::Write;

/// A zip of files, each with its mode.
pub fn zip(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let (mut zip, mut list) = (vec![], vec![]);
    for (name, bytes, mode) in files {
        let mut packed = DeflateEncoder::new(vec![], Compression::default());
        packed.write_all(bytes).unwrap();
        let packed = packed.finish().unwrap();
        let at = zip.len() as u32;
        // What both heads say: the version, how it is packed, its date, its digest, its sizes and its name.
        let mut said = [[20, 0], [0, 0], [8, 0], [0, 0], [0, 0], [0, 0], [0, 0]].concat();
        said.extend([packed.len() as u32, bytes.len() as u32].map(u32::to_le_bytes).concat());
        said.extend([name.len() as u16, 0].map(u16::to_le_bytes).concat());
        zip.extend([b"PK\x03\x04", &*said, name.as_bytes(), &packed].concat());
        let place = [[0; 4], [0; 4], (mode << 16).to_le_bytes(), at.to_le_bytes()].concat();
        list.extend([b"PK\x01\x02\x14\x03", &*said, &place[2..], name.as_bytes()].concat());
    }
    let (start, size, count) = (zip.len() as u32, list.len() as u32, files.len() as u16);
    zip.extend(list);
    zip.extend([b"PK\x05\x06\0\0\0\0", &*[count, count].map(u16::to_le_bytes).concat()].concat());
    zip.extend([size.to_le_bytes(), start.to_le_bytes()].concat());
    zip.extend([0, 0]);
    zip
}
