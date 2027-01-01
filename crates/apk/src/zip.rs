//! Zips as Android wants them: what is stored starts on the boundary asked for, every
//! entry is dated 1980-01-01, and nothing needs the 64-bit extension, which Android's
//! signatures cannot be made over. The template is read an entry at a time.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use placewright_native::files::{cannot_read, cannot_write};
use ring::digest::{Context, SHA256};

/// How much of a file is read at a time.
const CHUNK: usize = 256 * 1024;

const STORED: u16 = 0;
const DEFLATED: u16 = 8;

/// The id of the extra field that pads an entry, as Android's own tools write it.
const ALIGNMENT: u16 = 0xd935;

/// The largest entry of a template that is read, so that a damaged one cannot ask for
/// more memory than there is.
const LARGEST: u32 = 1 << 30;

/// The template: a zip, and what it holds.
pub struct Template {
    path: PathBuf,
    file: BufReader<File>,
    entries: Vec<Record>,
}

/// An entry of the template as its central directory has it.
#[derive(Clone)]
pub struct Record {
    pub name: String,
    method: u16,
    crc: u32,
    /// How long it is in the zip, and unpacked.
    pub packed: u32,
    len: u32,
    at: u32,
}

/// An entry of the template, read.
pub struct Entry {
    method: u16,
    crc: u32,
    packed: Vec<u8>,
    pub bytes: Vec<u8>,
}

impl Template {
    pub fn open(path: &Path) -> Result<Template, String> {
        let file = File::open(path).map_err(|error| cannot_read(path, &error))?;
        let mut file = BufReader::new(file);
        let entries = directory(&mut file)
            .map_err(|error| cannot_read(path, &error))?
            .ok_or_else(|| format!("the template `{}` is not a zip", path.display()))?;
        Ok(Template {
            path: path.to_owned(),
            file,
            entries,
        })
    }

    /// The entries in a folder, `/` at its end, in order of name, each with its name
    /// from there.
    pub fn under(&self, folder: &str) -> Vec<(String, Record)> {
        let mut found: Vec<(String, Record)> = self
            .entries
            .iter()
            .filter(|entry| !entry.name.ends_with('/'))
            .filter_map(|entry| Some((entry.name.strip_prefix(folder)?.to_owned(), entry.clone())))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    }

    /// The bytes of the entry of this name.
    pub fn need(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let found = self.entries.iter().find(|entry| entry.name == name);
        let record = found
            .cloned()
            .ok_or_else(|| format!("the template `{}` has no `{name}`", self.path.display()))?;
        Ok(self.read(&record)?.bytes)
    }

    pub fn read(&mut self, record: &Record) -> Result<Entry, String> {
        let packed = self.packed(record);
        let packed = packed.map_err(|error| cannot_read(&self.path, &error))?;
        let bytes = match record.method {
            STORED => Some(packed.clone()),
            DEFLATED => miniz_oxide::inflate::decompress_to_vec_with_limit(
                &packed,
                record.len.min(LARGEST) as usize,
            )
            .ok(),
            _ => None,
        };
        let bytes = bytes
            .filter(|bytes| crc32fast::hash(bytes) == record.crc)
            .ok_or_else(|| {
                format!(
                    "`{}` in the template `{}` is damaged",
                    record.name,
                    self.path.display()
                )
            })?;
        Ok(Entry {
            method: record.method,
            crc: record.crc,
            packed,
            bytes,
        })
    }

    /// The first bytes of an entry, as many as there are up to `most`, without the rest being
    /// read.
    pub fn start(&mut self, record: &Record, most: u32) -> Result<Vec<u8>, String> {
        let part = Record {
            packed: record.packed.min(most),
            ..record.clone()
        };
        let packed = self.packed(&part);
        let packed = packed.map_err(|error| cannot_read(&self.path, &error))?;
        if record.method == STORED {
            return Ok(packed);
        }
        let most = most.min(record.len) as usize;
        let unpacked = miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, most);
        // It ends before its end, which is what was asked for.
        Ok(unpacked.unwrap_or_else(|ended| ended.output))
    }

    fn packed(&mut self, record: &Record) -> io::Result<Vec<u8>> {
        // The local header's name and extra field may be longer than the directory's.
        self.file.seek(SeekFrom::Start(u64::from(record.at) + 26))?;
        let mut lens = [0; 4];
        self.file.read_exact(&mut lens)?;
        let skip = get16(&lens, 0) + get16(&lens, 2);
        self.file.seek_relative(skip as i64)?;
        let mut packed = Vec::new();
        let len = u64::from(record.packed);
        self.file.by_ref().take(len).read_to_end(&mut packed)?;
        if packed.len() as u64 != len {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(packed)
    }
}

/// The central directory of a zip. `None` if the file is not one.
fn directory(file: &mut (impl Read + Seek)) -> io::Result<Option<Vec<Record>>> {
    let len = file.seek(SeekFrom::End(0))?;
    // The end record is last, before a comment of up to 64 KiB.
    let tail = len.min(22 + 0xffff);
    file.seek(SeekFrom::Start(len - tail))?;
    let mut end = Vec::new();
    file.take(tail).read_to_end(&mut end)?;
    let Some(at) = end
        .windows(22)
        .rposition(|at| at.starts_with(b"PK\x05\x06"))
    else {
        return Ok(None);
    };
    let end = &end[at..];
    let (count, size, start) = (get16(end, 10), get32(end, 12), get32(end, 16));
    file.seek(SeekFrom::Start(start.into()))?;
    let mut central = Vec::new();
    file.take(size.into()).read_to_end(&mut central)?;
    Ok(records(&central, count))
}

fn records(mut central: &[u8], count: usize) -> Option<Vec<Record>> {
    let mut records = Vec::new();
    for _ in 0..count {
        let (head, rest) = central.split_at_checked(46)?;
        head.starts_with(b"PK\x01\x02").then_some(())?;
        let (name, rest) = rest.split_at_checked(get16(head, 28))?;
        central = rest.get(get16(head, 30) + get16(head, 32)..)?;
        records.push(Record {
            name: String::from_utf8(name.to_vec()).ok()?,
            method: get16(head, 10) as u16,
            crc: get32(head, 16),
            packed: get32(head, 20),
            len: get32(head, 24),
            at: get32(head, 42),
        });
    }
    Some(records)
}

fn get16(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn get32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// A zip being written. Files go in a piece at a time.
pub struct Writer<'a> {
    /// What an error calls it.
    path: &'a Path,
    out: BufWriter<File>,
    at: u64,
    central: Vec<u8>,
    /// Each entry's name and the SHA-256 of its bytes.
    pub sums: Vec<(String, [u8; 32])>,
}

/// What a zip ends with, after its entries.
pub struct End {
    /// How long the entries are, which is where the rest starts.
    pub entries: u64,
    pub central: Vec<u8>,
    count: u16,
}

impl End {
    /// The last record, for a central directory that starts at `at`.
    pub fn record(&self, at: u64) -> Result<Vec<u8>, String> {
        let mut out = b"PK\x05\x06\0\0\0\0".to_vec();
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(&(self.central.len() as u32).to_le_bytes());
        out.extend_from_slice(&small(at)?.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        Ok(out)
    }
}

impl<'a> Writer<'a> {
    /// Writes to `file`, which is called `path`.
    pub fn new(path: &'a Path, file: File) -> Writer<'a> {
        Writer {
            path,
            out: BufWriter::with_capacity(CHUNK, file),
            at: 0,
            central: Vec::new(),
            sums: Vec::new(),
        }
    }

    /// Adds an entry of the template, packed as it is there.
    pub fn keep(&mut self, name: &str, entry: &Entry) -> Result<(), String> {
        if entry.method == STORED {
            return self.store(name, &entry.bytes, 4);
        }
        self.whole(
            name,
            entry.method,
            entry.crc,
            &entry.packed,
            &entry.bytes,
            1,
        )
    }

    /// Adds bytes as they are, starting on a multiple of `align`.
    pub fn store(&mut self, name: &str, bytes: &[u8], align: u16) -> Result<(), String> {
        self.whole(name, STORED, crc32fast::hash(bytes), bytes, bytes, align)
    }

    /// Adds bytes, compressed.
    pub fn deflate(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let packed = miniz_oxide::deflate::compress_to_vec(bytes, 9);
        self.whole(name, DEFLATED, crc32fast::hash(bytes), &packed, bytes, 1)
    }

    fn whole(
        &mut self,
        name: &str,
        method: u16,
        crc: u32,
        packed: &[u8],
        bytes: &[u8],
        align: u16,
    ) -> Result<(), String> {
        let sizes = [small(packed.len() as u64)?, small(bytes.len() as u64)?];
        let sum = ring::digest::digest(&SHA256, bytes);
        self.head(name, method, [crc, sizes[0], sizes[1]], align)?;
        self.put(packed)?;
        self.sum(name, sum);
        Ok(())
    }

    /// Adds `len` bytes of a file from where it stands, as they are, starting on a
    /// multiple of `align`. `from` is what an error calls the file.
    pub fn copy(
        &mut self,
        name: &str,
        file: &mut File,
        from: &Path,
        len: u64,
        align: u16,
    ) -> Result<(), String> {
        let size = small(len)?;
        // Its checksum is known once it is through.
        let crc_at = self.at + 14;
        let record = self.central.len() + 16;
        self.head(name, STORED, [0, size, size], align)?;
        let mut crc = crc32fast::Hasher::new();
        let mut sum = Context::new(&SHA256);
        let mut chunk = vec![0; CHUNK];
        let mut left = len;
        while left > 0 {
            let want = left.min(CHUNK as u64) as usize;
            file.read_exact(&mut chunk[..want])
                .map_err(|error| cannot_read(from, &error))?;
            crc.update(&chunk[..want]);
            sum.update(&chunk[..want]);
            self.put(&chunk[..want])?;
            left -= want as u64;
        }
        let crc = crc.finalize().to_le_bytes();
        self.central[record..record + 4].copy_from_slice(&crc);
        let wrong = |error: io::Error| cannot_write(self.path, &error);
        self.out.seek(SeekFrom::Start(crc_at)).map_err(wrong)?;
        self.out.write_all(&crc).map_err(wrong)?;
        self.out.seek(SeekFrom::Start(self.at)).map_err(wrong)?;
        self.sum(name, sum.finish());
        Ok(())
    }

    fn sum(&mut self, name: &str, sum: ring::digest::Digest) {
        let sum = sum.as_ref().try_into().expect("SHA-256 is 32 bytes");
        self.sums.push((name.to_owned(), sum));
    }

    /// Writes an entry's local header, and its record. `sizes` is its checksum, its
    /// length in the zip and its length.
    fn head(&mut self, name: &str, method: u16, sizes: [u32; 3], align: u16) -> Result<(), String> {
        if self.sums.iter().any(|(there, _)| there == name) {
            return Err(format!("`{name}` is there twice"));
        }
        let offset = small(self.at)?;
        let version: u16 = if method == STORED { 10 } else { 20 };
        let mut shared = version.to_le_bytes().to_vec();
        shared.extend_from_slice(&0x0800u16.to_le_bytes()); // the name is UTF-8
        shared.extend_from_slice(&method.to_le_bytes());
        shared.extend_from_slice(&[0, 0, 0x21, 0]); // 1980-01-01
        for n in sizes {
            shared.extend_from_slice(&n.to_le_bytes());
        }
        shared.extend_from_slice(&(name.len() as u16).to_le_bytes());
        let mut extra = Vec::new();
        if align > 1 {
            // The id, the field's length, the alignment, then zeros up to the boundary.
            let least = self.at + 30 + name.len() as u64 + 6;
            let pad = (least.next_multiple_of(align.into()) - least) as u16;
            for n in [ALIGNMENT, 2 + pad, align] {
                extra.extend_from_slice(&n.to_le_bytes());
            }
            extra.resize(6 + usize::from(pad), 0);
        }
        let mut local = b"PK\x03\x04".to_vec();
        local.extend_from_slice(&shared);
        local.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        local.extend_from_slice(name.as_bytes());
        local.extend_from_slice(&extra);
        self.put(&local)?;
        self.central.extend_from_slice(b"PK\x01\x02");
        self.central.extend_from_slice(&version.to_le_bytes());
        self.central.extend_from_slice(&shared);
        // No extra field or comment, the first disk, and no attributes.
        self.central.extend_from_slice(&[0; 12]);
        self.central.extend_from_slice(&offset.to_le_bytes());
        self.central.extend_from_slice(name.as_bytes());
        Ok(())
    }

    fn put(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.at += bytes.len() as u64;
        self.out
            .write_all(bytes)
            .map_err(|error| cannot_write(self.path, &error))
    }

    /// Ends the entries; gives the file, at their end, and what comes after them.
    pub fn finish(self) -> Result<(File, End), String> {
        let count = u16::try_from(self.sums.len()).map_err(|_| "too many files".to_owned())?;
        let path = self.path;
        let file = self
            .out
            .into_inner()
            .map_err(|error| cannot_write(path, error.error()))?;
        let end = End {
            entries: self.at,
            central: self.central,
            count,
        };
        Ok((file, end))
    }
}

/// A size or a place in a file that Android can sign.
fn small(n: u64) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| "the game is over 4 GiB, more than an Android app can be".into())
}
