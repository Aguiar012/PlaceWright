//! Signatures. An APK has
//! [scheme 2](https://source.android.com/docs/security/features/apksigning/v2) and
//! [scheme 3](https://source.android.com/docs/security/features/apksigning/v3): a block
//! between its entries and its central directory, over all the rest of the file. Android
//! has read scheme 3 from version 9, and it is what lets a key be changed later; scheme 2
//! is for tools that know no other. A bundle is signed as a
//! [JAR](https://docs.oracle.com/en/java/javase/21/docs/specs/jar/jar.html#signed-jar-file),
//! which is how Google Play takes an upload: a list of every entry's SHA-256, a list over
//! that one, and a signature of it.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use placewright_native::files::{cannot_read, cannot_write};
use ring::digest::{digest, Context, SHA256};

use crate::der::{value, Certificate};
use crate::zip::{End, Writer};
use crate::SigningKey;

/// RSA, PKCS#1 version 1.5 with SHA-256, over the digests of chunks of 1 MiB.
const RSA_SHA256: u32 = 0x0103;
const V2: u32 = 0x7109_871a;
const V3: u32 = 0xf053_68c0;
/// The attribute of a scheme 2 signature that says another scheme's is there, so that one
/// taken out is missed.
const STRIPPING: u32 = 0xbeef_f00d;
/// The first Android that reads scheme 3.
const V3_SINCE: u32 = 28;

const CHUNK: usize = 1 << 20;

/// Signs an APK whose entries `file` holds, and writes its end. `path` is what an error
/// calls it.
pub fn apk(mut file: File, end: &End, path: &Path, key: &SigningKey) -> Result<(), String> {
    // The digest is over the end record as it would be with no signature.
    let record = end.record(end.entries)?;
    let sum = content(&mut file, end, &record).map_err(|error| cannot_read(path, &error))?;
    let block = block(&sum, key)?;
    let at = end.entries + block.len() as u64;
    let rest = [&block[..], &end.central, &end.record(at)?].concat();
    file.seek(SeekFrom::Start(end.entries))
        .and_then(|_| file.write_all(&rest))
        .map_err(|error| cannot_write(path, &error))
}

/// The digest of an APK's three parts: its entries, its directory and its end record,
/// each in chunks of 1 MiB with a digest of its own.
fn content(file: &mut File, end: &End, record: &[u8]) -> std::io::Result<[u8; 32]> {
    let mut sums = Vec::new();
    let mut add = |chunk: &[u8]| {
        let mut sum = Context::new(&SHA256);
        sum.update(&[0xa5]);
        sum.update(&(chunk.len() as u32).to_le_bytes());
        sum.update(chunk);
        sums.extend_from_slice(sum.finish().as_ref());
    };
    file.rewind()?;
    let mut chunk = vec![0; CHUNK];
    let mut left = end.entries;
    while left > 0 {
        let want = left.min(CHUNK as u64) as usize;
        file.read_exact(&mut chunk[..want])?;
        add(&chunk[..want]);
        left -= want as u64;
    }
    end.central.chunks(CHUNK).for_each(&mut add);
    add(record);
    let mut sum = Context::new(&SHA256);
    sum.update(&[0x5a]);
    sum.update(&((sums.len() / 32) as u32).to_le_bytes());
    sum.update(&sums);
    Ok(sum
        .finish()
        .as_ref()
        .try_into()
        .expect("SHA-256 is 32 bytes"))
}

/// The signing block: both schemes' signatures over a digest.
fn block(sum: &[u8; 32], key: &SigningKey) -> Result<Vec<u8>, String> {
    let certificate = Certificate::read(key.certificate()).ok_or("the certificate is damaged")?;
    let digests = list(&[&[&RSA_SHA256.to_le_bytes()[..], &long(sum)].concat()]);
    let certificates = list(&[key.certificate()]);
    let signer = |signed: &[u8], sdks: &[u8]| -> Result<Vec<u8>, String> {
        let signature = long(&key.sign(signed)?);
        let signature = [&RSA_SHA256.to_le_bytes()[..], &signature].concat();
        let signer = [
            &long(signed)[..],
            sdks,
            &list(&[&signature]),
            &long(certificate.public_key),
        ]
        .concat();
        Ok(list(&[&signer]))
    };
    let stripping = [STRIPPING.to_le_bytes(), 3u32.to_le_bytes()].concat();
    let v2 = [&digests[..], &certificates, &list(&[&stripping])].concat();
    let v2 = signer(&v2, &[])?;
    let sdks = [V3_SINCE.to_le_bytes(), (i32::MAX as u32).to_le_bytes()].concat();
    let v3 = [&digests[..], &certificates, &sdks, &list(&[])].concat();
    let v3 = signer(&v3, &sdks)?;
    let mut pairs = Vec::new();
    for (id, value) in [(V2, v2), (V3, v3)] {
        pairs.extend_from_slice(&(value.len() as u64 + 4).to_le_bytes());
        pairs.extend_from_slice(&id.to_le_bytes());
        pairs.extend_from_slice(&value);
    }
    // Its length, without the first field that says it, is at both ends.
    let size = (pairs.len() as u64 + 24).to_le_bytes();
    Ok([&size[..], &pairs, &size, b"APK Sig Block 42"].concat())
}

/// Bytes with their length before them.
fn long(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_le_bytes()[..], bytes].concat()
}

/// Several, each with its length before it, and the length of all before them.
fn list(items: &[&[u8]]) -> Vec<u8> {
    let items: Vec<Vec<u8>> = items.iter().map(|item| long(item)).collect();
    long(&items.concat())
}

/// Adds a JAR's signature over all a zip holds so far.
pub fn jar(zip: &mut Writer, key: &SigningKey) -> Result<(), String> {
    let sum = |bytes: &[u8]| STANDARD.encode(digest(&SHA256, bytes));
    let mut manifest = "Manifest-Version: 1.0\r\nCreated-By: PlaceWright\r\n\r\n".to_owned();
    let mut sections = String::new();
    for (name, of) in &zip.sums {
        let name = line(&format!("Name: {name}"));
        let section = format!("{name}SHA-256-Digest: {}\r\n\r\n", STANDARD.encode(of));
        sections += &format!("{name}SHA-256-Digest: {}\r\n\r\n", sum(section.as_bytes()));
        manifest += &section;
    }
    let signed = format!(
        "Signature-Version: 1.0\r\nCreated-By: PlaceWright\r\n\
         SHA-256-Digest-Manifest: {}\r\n\r\n{sections}",
        sum(manifest.as_bytes())
    );
    zip.deflate("META-INF/MANIFEST.MF", manifest.as_bytes())?;
    zip.deflate("META-INF/UPLOAD.SF", signed.as_bytes())?;
    zip.deflate("META-INF/UPLOAD.RSA", &pkcs7(signed.as_bytes(), key)?)
}

/// A line of a JAR's list: of at most 72 bytes with its end, and what is over in lines
/// that start with a space.
fn line(text: &str) -> String {
    let mut out = String::new();
    let mut len = 0;
    for c in text.chars() {
        if len + c.len_utf8() > 70 {
            out.push_str("\r\n ");
            len = 1;
        }
        out.push(c);
        len += c.len_utf8();
    }
    out + "\r\n"
}

/// A PKCS#7 signature of bytes it does not hold, with the certificate.
fn pkcs7(signed: &[u8], key: &SigningKey) -> Result<Vec<u8>, String> {
    const SEQUENCE: u8 = 0x30;
    const SET: u8 = 0x31;
    const INSIDE: u8 = 0xa0;
    const ONE: &[u8] = &[2, 1, 1];
    const NULL: &[u8] = &[5, 0];
    // Object identifiers: 1.2.840.113549.1.7.2 and .1, 2.16.840.1.101.3.4.2.1, and
    // 1.2.840.113549.1.1.1.
    const SIGNED_DATA: &[u8] = b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x07\x02";
    const DATA: &[u8] = b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x07\x01";
    const SHA_256: &[u8] = b"\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x01";
    const RSA: &[u8] = b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01";
    let certificate = Certificate::read(key.certificate()).ok_or("the certificate is damaged")?;
    let hash = value(SEQUENCE, &[SHA_256, NULL]);
    let signer = value(
        SEQUENCE,
        &[
            ONE,
            &value(SEQUENCE, &[certificate.issuer, certificate.serial]),
            &hash,
            &value(SEQUENCE, &[RSA, NULL]),
            &value(4, &[&key.sign(signed)?]),
        ],
    );
    let data = value(
        SEQUENCE,
        &[
            ONE,
            &value(SET, &[&hash]),
            &value(SEQUENCE, &[DATA]),
            &value(INSIDE, &[key.certificate()]),
            &value(SET, &[&signer]),
        ],
    );
    Ok(value(SEQUENCE, &[SIGNED_DATA, &value(INSIDE, &[&data])]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_name_goes_over_lines_of_72_bytes() {
        let name = format!("Name: base/assets/{}é.txt", "long/".repeat(40));
        let lines = super::line(&name);
        assert!(lines.split_inclusive("\r\n").all(|line| line.len() <= 72));
        assert_eq!(lines.replace("\r\n ", "").trim_end(), name);
    }
}
