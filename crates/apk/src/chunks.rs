//! Android's binary resource files: the manifest of an APK, and its table of resources.
//! Both are chunks, each with a type, the size of its header and its own size, as
//! [`ResourceTypes.h`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/libs/androidfw/include/androidfw/ResourceTypes.h)
//! of Android's public source describes them. Numbers are little-endian.

use crate::icon::Picture;
use crate::manifest::{Changes, Value};

const STRING_POOL: u16 = 0x0001;
const TABLE: u16 = 0x0002;
const XML: u16 = 0x0003;
const START_ELEMENT: u16 = 0x0102;
const PACKAGE: u16 = 0x0200;
const TYPE: u16 = 0x0201;

// The types of a value.
const REFERENCE: u8 = 0x01;
const STRING: u8 = 0x03;
const DECIMAL: u8 = 0x10;
const HEXADECIMAL: u8 = 0x11;

/// No string, where the index of one may be.
const NONE: u32 = u32::MAX;

/// How many UTF-16 units the table of resources has for a package's name, the zero at its
/// end among them.
const PACKAGE_NAME: usize = 128;

/// An APK's `AndroidManifest.xml` as a game's, and the id of its icon.
pub fn manifest(xml: &[u8], app: &crate::App) -> Result<(Vec<u8>, u32), String> {
    let damaged = || "the template's AndroidManifest.xml is not binary XML".to_owned();
    let root = Chunk::first(xml)
        .filter(|root| root.kind == XML)
        .ok_or_else(damaged)?;
    let chunks = root.inner().ok_or_else(damaged)?;
    let pool = chunks
        .iter()
        .find(|chunk| chunk.kind == STRING_POOL)
        .and_then(|chunk| Pool::read(chunk.bytes))
        .ok_or_else(damaged)?;
    let elements = || chunks.iter().filter(|chunk| chunk.kind == START_ELEMENT);
    let mut placeholder = String::new();
    for element in elements() {
        let element = Element::read(element.bytes, &pool).ok_or_else(damaged)?;
        for attribute in &element.attributes {
            if element.name == "manifest" && attribute.name == "package" {
                if let Value::Text(id) = &attribute.value {
                    placeholder.clone_from(id);
                }
            }
        }
    }
    let mut changes = Changes::new(app, placeholder);
    let mut added: Vec<String> = Vec::new();
    let mut body = Vec::new();
    for chunk in chunks.iter().filter(|chunk| chunk.kind != STRING_POOL) {
        let mut bytes = chunk.bytes.to_vec();
        if chunk.kind == START_ELEMENT {
            let element = Element::read(chunk.bytes, &pool).ok_or_else(damaged)?;
            for attribute in element.attributes {
                let new = changes.attribute(&element.name, &attribute.name, &attribute.value)?;
                let (raw, kind, data) = match new {
                    None => continue,
                    Some(Value::Text(text)) => {
                        let index = (pool.count + added.len()) as u32;
                        added.push(text);
                        (index, STRING, index)
                    }
                    Some(Value::Number(n)) => (NONE, DECIMAL, n),
                    Some(Value::Reference(id)) => (NONE, REFERENCE, id),
                    Some(Value::Other) => continue,
                };
                let at = attribute.at;
                bytes[at + 8..at + 12].copy_from_slice(&raw.to_le_bytes());
                bytes[at + 15] = kind;
                bytes[at + 16..at + 20].copy_from_slice(&data.to_le_bytes());
            }
        }
        body.extend_from_slice(&bytes);
    }
    let icon = changes.finish()?;
    let pool = pool.with(&added).ok_or_else(damaged)?;
    let mut out = xml[..root.header].to_vec();
    let size = (out.len() + pool.len() + body.len()) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&pool);
    out.extend_from_slice(&body);
    Ok((out, icon))
}

/// An APK's `resources.arsc` with the game's app id as its package's name, and the
/// pictures in it that are the icon, whose resource id is `icon`.
pub fn resources(table: &[u8], id: &str, icon: u32) -> Result<(Vec<u8>, Vec<Picture>), String> {
    let damaged = || "the template's resources.arsc is not a table of resources".to_owned();
    let mut found = Vec::new();
    let at = read_table(table, icon, &mut found).ok_or_else(damaged)?;
    let mut out = table.to_vec();
    let mut name = vec![0; PACKAGE_NAME * 2];
    for (place, unit) in name.chunks_exact_mut(2).zip(id.encode_utf16()) {
        place.copy_from_slice(&unit.to_le_bytes());
    }
    out.get_mut(at..at + name.len())
        .ok_or_else(damaged)?
        .copy_from_slice(&name);
    Ok((out, found))
}

/// Finds the icon's pictures in a table of resources; gives where its package's name is.
fn read_table(table: &[u8], icon: u32, found: &mut Vec<Picture>) -> Option<usize> {
    let root = Chunk::first(table).filter(|root| root.kind == TABLE)?;
    let chunks = root.inner()?;
    let strings = chunks.iter().find(|chunk| chunk.kind == STRING_POOL)?;
    let strings = Pool::read(strings.bytes)?;
    let mut packages = chunks.iter().filter(|chunk| chunk.kind == PACKAGE);
    let package = packages.next()?;
    if packages.next().is_some() {
        return None;
    }
    let id = get32(package.bytes, 8)?;
    let keys = get32(package.bytes, 276)? as usize;
    let keys = Pool::read(package.bytes.get(keys..)?)?;
    for kind in package.inner()?.iter().filter(|chunk| chunk.kind == TYPE) {
        let bytes = kind.bytes;
        let kind_id = u32::from(*bytes.get(8)?);
        let flags = *bytes.get(9)?;
        let count = get32(bytes, 12)? as usize;
        let entries = get32(bytes, 16)? as usize;
        let density = get16(bytes, 20 + 14)?;
        for n in 0..count {
            let at = kind.header;
            let (index, offset) = if flags & 1 != 0 {
                // Sparse: each says which entry it is.
                let offset = get16(bytes, at + n * 4 + 2)?;
                (get16(bytes, at + n * 4)?, usize::from(offset) * 4)
            } else if flags & 2 != 0 {
                match get16(bytes, at + n * 2)? {
                    u16::MAX => continue,
                    offset => (n as u16, usize::from(offset) * 4),
                }
            } else {
                match get32(bytes, at + n * 4)? {
                    NONE => continue,
                    offset => (n as u16, offset as usize),
                }
            };
            let entry = bytes.get(entries + offset..)?;
            let flags = get16(entry, 2)?;
            let (key, kind, data) = if flags & 8 != 0 {
                let key = u32::from(get16(entry, 0)?);
                (key, (flags >> 8) as u8, get32(entry, 4)?)
            } else if flags & 1 != 0 {
                continue;
            } else {
                let value = entry.get(usize::from(get16(entry, 0)?)..)?;
                (get32(entry, 4)?, *value.get(3)?, get32(value, 4)?)
            };
            if kind != STRING {
                continue;
            }
            let whole = id << 24 | kind_id << 16 | u32::from(index);
            let key = keys.string(key as usize)?;
            let path = strings.string(data as usize)?;
            found.extend(Picture::of(whole == icon, &key, path, density.into()));
        }
    }
    Some(package.bytes.as_ptr() as usize - table.as_ptr() as usize + 12)
}

/// One chunk: its type, how long its header is, and its bytes with the header.
struct Chunk<'a> {
    kind: u16,
    header: usize,
    bytes: &'a [u8],
}

impl<'a> Chunk<'a> {
    fn first(bytes: &'a [u8]) -> Option<Chunk<'a>> {
        let header = usize::from(get16(bytes, 2)?);
        let size = get32(bytes, 4)? as usize;
        (header >= 8 && size >= header).then_some(())?;
        Some(Chunk {
            kind: get16(bytes, 0)?,
            header,
            bytes: bytes.get(..size)?,
        })
    }

    /// The chunks in this one.
    fn inner(&self) -> Option<Vec<Chunk<'a>>> {
        let mut rest = &self.bytes[self.header..];
        let mut inner = Vec::new();
        while !rest.is_empty() {
            let chunk = Chunk::first(rest)?;
            rest = &rest[chunk.bytes.len()..];
            inner.push(chunk);
        }
        Some(inner)
    }
}

/// An element's start: its name and its attributes.
struct Element {
    name: String,
    attributes: Vec<Attribute>,
}

struct Attribute {
    name: String,
    value: Value,
    /// Where it is in its chunk: 20 bytes, its namespace, name and raw text, then its
    /// value's size, a zero, its type and its data.
    at: usize,
}

impl Element {
    fn read(chunk: &[u8], pool: &Pool) -> Option<Element> {
        let name = pool.string(get32(chunk, 20)? as usize)?;
        let start = usize::from(get16(chunk, 24)?);
        let size = usize::from(get16(chunk, 26)?);
        let count = usize::from(get16(chunk, 28)?);
        let mut attributes = Vec::new();
        for n in 0..count {
            let at = 16 + start + n * size;
            let data = get32(chunk, at + 16)?;
            let value = match *chunk.get(at + 15)? {
                STRING => Value::Text(pool.string(data as usize)?),
                REFERENCE => Value::Reference(data),
                DECIMAL | HEXADECIMAL => Value::Number(data),
                _ => Value::Other,
            };
            attributes.push(Attribute {
                name: pool.string(get32(chunk, at + 4)? as usize)?,
                value,
                at,
            });
        }
        Some(Element { name, attributes })
    }
}

/// A pool of strings, in UTF-8 or UTF-16.
struct Pool<'a> {
    bytes: &'a [u8],
    header: usize,
    count: usize,
    utf8: bool,
    /// Where the strings start, which their offsets count from.
    strings: usize,
}

impl<'a> Pool<'a> {
    fn read(bytes: &'a [u8]) -> Option<Pool<'a>> {
        let chunk = Chunk::first(bytes).filter(|chunk| chunk.kind == STRING_POOL)?;
        Some(Pool {
            bytes: chunk.bytes,
            header: chunk.header,
            count: get32(bytes, 8)? as usize,
            utf8: get32(bytes, 16)? & 1 << 8 != 0,
            strings: get32(bytes, 20)? as usize,
        })
    }

    fn string(&self, index: usize) -> Option<String> {
        if index >= self.count {
            return None;
        }
        let offset = get32(self.bytes, self.header + index * 4)? as usize;
        let at = self.bytes.get(self.strings + offset..)?;
        if self.utf8 {
            // Its length in UTF-16 units, then in bytes; each in two bytes if it is long.
            let skip = if *at.first()? & 0x80 != 0 { 2 } else { 1 };
            let at = &at[skip..];
            let first = usize::from(*at.first()?);
            let (len, from) = match first & 0x80 {
                0 => (first, 1),
                _ => ((first & 0x7f) << 8 | usize::from(*at.get(1)?), 2),
            };
            String::from_utf8(at.get(from..from + len)?.to_vec()).ok()
        } else {
            let first = usize::from(get16(at, 0)?);
            let (len, from) = match first & 0x8000 {
                0 => (first, 2),
                _ => ((first & 0x7fff) << 16 | usize::from(get16(at, 2)?), 4),
            };
            let units = at.get(from..from + len * 2)?.chunks_exact(2);
            let units: Vec<u16> = units.map(|u| u16::from_le_bytes([u[0], u[1]])).collect();
            String::from_utf16(&units).ok()
        }
    }

    /// The pool with strings added after its own, which keep their places. `None` if it
    /// has styled text, which no manifest has.
    fn with(&self, added: &[String]) -> Option<Vec<u8>> {
        if get32(self.bytes, 12)? != 0 {
            return None;
        }
        let offsets = self.header + self.count * 4;
        let mut strings = self.bytes.get(self.strings..)?.to_vec();
        let mut out = self.bytes.get(..offsets)?.to_vec();
        for text in added {
            out.extend_from_slice(&(strings.len() as u32).to_le_bytes());
            let units = text.encode_utf16().count();
            if self.utf8 {
                for len in [units, text.len()] {
                    if len > 0x7f {
                        strings.push((len >> 8) as u8 | 0x80);
                    }
                    strings.push(len as u8);
                }
                strings.extend_from_slice(text.as_bytes());
                strings.push(0);
            } else {
                strings.extend_from_slice(&(units as u16).to_le_bytes());
                strings.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
                strings.extend_from_slice(&[0, 0]);
            }
        }
        strings.resize(strings.len().next_multiple_of(4), 0);
        let start = out.len() as u32;
        let size = start + strings.len() as u32;
        let count = (self.count + added.len()) as u32;
        // Strings are no longer in order, if they were.
        let flags = get32(self.bytes, 16)? & !1;
        for (at, n) in [(4, size), (8, count), (16, flags), (20, start)] {
            out[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        out.extend_from_slice(&strings);
        Some(out)
    }
}

fn get16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn get32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}
