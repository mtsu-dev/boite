//! Kiwi, the binary form of what Figma saves and copies. The shapes of its messages come first, then one message.
//!
//! Such a file is a stranger's. It can say of a few bytes that they are a million things, so what may come out of them
//! is counted.

use anyhow::{Context, Result, bail, ensure};
use flate2::read::DeflateDecoder;
use serde_json::{Map, Value, json};
use std::io::Read;

const DEEPEST: usize = 48;
/// How many values a message may have, and how many shapes and fields the list of them.
const VALUES: usize = 500_000;
const SHAPES: u32 = 4096;
/// A list of bytes that is longer is a drawing or a picture, which nobody here reads.
const NAME: usize = 64;

struct Shape {
    name: String,
    kind: Kind,
    fields: Vec<Field>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Choice,
    /// All of its fields, one after the other.
    Struct,
    /// Those of its fields that it names.
    Message,
}

struct Field {
    name: String,
    /// The place of a shape, or below zero one of the plain values.
    is: i32,
    is_list: bool,
    tag: u32,
}

/// The message of a file. A list of bytes is written in it as the letters of their digits.
pub fn read(file: &[u8], most: u64) -> Result<Value> {
    ensure!(file.starts_with(b"fig-kiwi") || file.starts_with(b"fig-jam."), "it does not begin as a file of Figma");
    let (mut rest, mut parts) = (file.get(12..).unwrap_or_default(), vec![]);
    while parts.len() < 2 {
        let (length, after) = rest.split_first_chunk().context("it ends too early")?;
        let (part, next) = after.split_at_checked(u32::from_le_bytes(*length) as usize).context("it ends too early")?;
        parts.push(unpacked(part, most)?);
        rest = next;
    }
    let shapes = shapes(&mut Bytes(&parts[0]))?;
    let first = shapes.iter().position(|shape| shape.name == "Message").context("it has no message")?;
    let mut reader = Reader { bytes: Bytes(&parts[1]), shapes: &shapes, left: VALUES };
    reader.value(i32::try_from(first)?, 0)
}

fn unpacked(part: &[u8], most: u64) -> Result<Vec<u8>> {
    let mut whole = vec![];
    let read = if part.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        zstd::Decoder::new(part)?.take(most + 1).read_to_end(&mut whole)
    } else {
        DeflateDecoder::new(part).take(most + 1).read_to_end(&mut whole)
    };
    ensure!(whole.len() as u64 <= most, "a part of it is larger than {most} bytes");
    // One that is not packed is taken as it is.
    Ok(if read.is_ok() { whole } else { part.into() })
}

fn shapes(bytes: &mut Bytes) -> Result<Vec<Shape>> {
    let count = bytes.number()?;
    ensure!(count <= SHAPES, "it has more shapes than the limit");
    let mut left = VALUES / 10;
    let mut shape = || {
        let name = bytes.text()?;
        let kind = match bytes.byte()? {
            0 => Kind::Choice,
            1 => Kind::Struct,
            2 => Kind::Message,
            other => bail!("it has a shape of an unknown kind ({other})"),
        };
        let fields = bytes.number()? as usize;
        left = left.checked_sub(fields).context("it has more fields than the limit")?;
        let field = |_| {
            let (name, is) = (bytes.text()?, bytes.signed()?);
            Ok(Field { name, is, is_list: bytes.byte()? & 1 == 1, tag: bytes.number()? })
        };
        Ok(Shape { name, kind, fields: (0..fields).map(field).collect::<Result<_>>()? })
    };
    (0..count).map(|_| shape()).collect()
}

struct Reader<'a> {
    bytes: Bytes<'a>,
    shapes: &'a [Shape],
    left: usize,
}

impl Reader<'_> {
    fn value(&mut self, is: i32, depth: usize) -> Result<Value> {
        ensure!(depth <= DEEPEST, "its values are nested deeper than the limit");
        self.left = self.left.checked_sub(1).context("it has more values than the limit")?;
        let shape = match is {
            -1 => return Ok(json!(self.bytes.byte()? != 0)),
            -2 => return Ok(json!(self.bytes.byte()?)),
            -3 => return Ok(json!(self.bytes.signed()?)),
            -4 => return Ok(json!(self.bytes.number()?)),
            -5 => return Ok(json!(self.bytes.float()?)),
            -6 => return Ok(json!(self.bytes.text()?)),
            _ => usize::try_from(is).ok().and_then(|at| self.shapes.get(at)),
        };
        let shape = shape.with_context(|| format!("it has a value of an unknown shape ({is})"))?;
        let mut fields = Map::new();
        match shape.kind {
            Kind::Choice => {
                let chosen = self.bytes.number()?;
                let name = shape.fields.iter().find(|field| field.tag == chosen).map(|field| json!(field.name));
                return Ok(name.unwrap_or_else(|| json!(chosen)));
            }
            Kind::Struct => {
                for field in &shape.fields {
                    fields.insert(field.name.clone(), self.field(field, depth + 1)?);
                }
            }
            Kind::Message => loop {
                let tag = self.bytes.number()?;
                if tag == 0 {
                    break;
                }
                let field = shape.fields.iter().find(|field| field.tag == tag);
                let field = field.with_context(|| format!("{} has an unknown field ({tag})", shape.name))?;
                fields.insert(field.name.clone(), self.field(field, depth + 1)?);
            },
        }
        Ok(Value::Object(fields))
    }

    fn field(&mut self, field: &Field, depth: usize) -> Result<Value> {
        if !field.is_list {
            return self.value(field.is, depth);
        }
        let count = self.bytes.number()? as usize;
        if field.is == -2 {
            let bytes = self.bytes.take(count)?;
            return Ok(if count > NAME { Value::Null } else { json!(hex(bytes)) });
        }
        ensure!(count <= self.left, "it has a longer list than the limit");
        (0..count).map(|_| self.value(field.is, depth)).collect::<Result<_>>().map(Value::Array)
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What is not read yet.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).context("it ends too early")?;
        self.0 = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// Seven bits in each byte, the lowest first. The eighth says that more come.
    fn number(&mut self) -> Result<u32> {
        let (mut number, mut shift) = (0, 0);
        loop {
            let byte = self.byte()?;
            number |= u32::from(byte & 0x7f).checked_shl(shift).unwrap_or(0);
            if byte & 0x80 == 0 || shift >= 35 {
                return Ok(number);
            }
            shift += 7;
        }
    }

    fn signed(&mut self) -> Result<i32> {
        let number = self.number()?;
        Ok((number >> 1) as i32 ^ -((number & 1) as i32))
    }

    /// Zero is one byte. Any other has the byte of its exponent first.
    fn float(&mut self) -> Result<f32> {
        if self.0.first() == Some(&0) {
            self.take(1)?;
            return Ok(0.0);
        }
        let bytes = self.take(4)?;
        Ok(f32::from_bits(u32::from_le_bytes(bytes.try_into()?).rotate_left(23)))
    }

    fn text(&mut self) -> Result<String> {
        let end = self.0.iter().position(|byte| *byte == 0).context("it ends too early")?;
        let text = self.take(end + 1)?;
        Ok(String::from_utf8_lossy(&text[..end]).into_owned())
    }
}
