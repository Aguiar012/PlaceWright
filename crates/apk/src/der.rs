//! DER, as little of it as signing needs: values written, and a certificate read for the
//! parts of it that a signature names.

/// A value of DER: its tag, its length and what it holds.
pub fn value(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let len: usize = parts.iter().map(|part| part.len()).sum();
    let mut out = vec![tag];
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes = len.to_be_bytes();
        let bytes = &bytes[bytes.iter().position(|b| *b != 0).unwrap_or(0)..];
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(bytes);
    }
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

/// The parts of a certificate that a signature names, each a whole value.
#[derive(Debug)]
pub struct Certificate<'a> {
    pub serial: &'a [u8],
    pub issuer: &'a [u8],
    /// Its `SubjectPublicKeyInfo`.
    pub public_key: &'a [u8],
}

impl<'a> Certificate<'a> {
    /// Reads a certificate of X.509 version 3. `None` if it is not one.
    pub fn read(der: &'a [u8]) -> Option<Certificate<'a>> {
        let (certificate, _) = take(der)?;
        let (signed, _) = take(certificate.inner)?;
        let mut rest = signed.inner;
        let mut next = || {
            let (value, after) = take(rest)?;
            rest = after;
            Some(value)
        };
        let version = next()?;
        (version.whole[0] == 0xa0).then_some(())?;
        let serial = next()?.whole;
        let _algorithm = next()?;
        let issuer = next()?.whole;
        let _validity = next()?;
        let _subject = next()?;
        let public_key = next()?.whole;
        Some(Certificate {
            serial,
            issuer,
            public_key,
        })
    }
}

/// The key in a `SubjectPublicKeyInfo`, as its bit string holds it.
pub fn key_bits(public_key: &[u8]) -> Option<&[u8]> {
    let (whole, _) = take(public_key)?;
    let (_algorithm, rest) = take(whole.inner)?;
    let (bits, _) = take(rest)?;
    // The first byte says how many bits at the end are not of it: none.
    bits.inner.strip_prefix(&[0])
}

struct Value<'a> {
    whole: &'a [u8],
    inner: &'a [u8],
}

/// The value at the start of the bytes, and what is after it.
fn take(bytes: &[u8]) -> Option<(Value<'_>, &[u8])> {
    let first = usize::from(*bytes.get(1)?);
    let (len, head) = if first < 0x80 {
        (first, 2)
    } else {
        let count = first & 0x7f;
        (1..=4).contains(&count).then_some(())?;
        let bytes = bytes.get(2..2 + count)?;
        let len = bytes.iter().fold(0, |len, b| len << 8 | usize::from(*b));
        (len, 2 + count)
    };
    let (whole, rest) = bytes.split_at_checked(head + len)?;
    let inner = &whole[head..];
    Some((Value { whole, inner }, rest))
}
