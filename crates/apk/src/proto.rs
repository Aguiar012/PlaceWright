//! Protocol buffers, as little of them as the bundle needs: a message read as its fields
//! in order, so that one field is changed and all the others, known or not, are written
//! back as they were.

/// A message: each field's number and what it holds, in the order written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message(pub Vec<(u32, Field)>);

/// What a field holds, by how it is written.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Varint(u64),
    Fixed64([u8; 8]),
    /// Text, bytes or a message.
    Bytes(Vec<u8>),
    Fixed32([u8; 4]),
}

impl Message {
    /// Reads a message. `None` if the bytes are not one.
    pub fn read(mut bytes: &[u8]) -> Option<Message> {
        let mut fields = Vec::new();
        while !bytes.is_empty() {
            let key = take_varint(&mut bytes)?;
            let field = match key & 7 {
                0 => Field::Varint(take_varint(&mut bytes)?),
                1 => Field::Fixed64(take(&mut bytes, 8)?.try_into().ok()?),
                2 => {
                    let len = usize::try_from(take_varint(&mut bytes)?).ok()?;
                    Field::Bytes(take(&mut bytes, len)?.to_vec())
                }
                5 => Field::Fixed32(take(&mut bytes, 4)?.try_into().ok()?),
                _ => return None,
            };
            fields.push((u32::try_from(key >> 3).ok()?, field));
        }
        Some(Message(fields))
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (number, field) in &self.0 {
            let (wire, bytes) = match field {
                Field::Varint(n) => {
                    put_varint(&mut out, u64::from(*number) << 3);
                    put_varint(&mut out, *n);
                    continue;
                }
                Field::Fixed64(bytes) => (1, &bytes[..]),
                Field::Bytes(bytes) => (2, &bytes[..]),
                Field::Fixed32(bytes) => (5, &bytes[..]),
            };
            put_varint(&mut out, u64::from(*number) << 3 | wire);
            if wire == 2 {
                put_varint(&mut out, bytes.len() as u64);
            }
            out.extend_from_slice(bytes);
        }
        out
    }

    /// The message with a number added.
    pub fn number(mut self, field: u32, n: u64) -> Message {
        self.0.push((field, Field::Varint(n)));
        self
    }

    /// The message with text added.
    pub fn text(mut self, field: u32, text: &str) -> Message {
        self.0.push((field, Field::Bytes(text.into())));
        self
    }

    /// The message with another added in it.
    pub fn message(mut self, field: u32, inner: &Message) -> Message {
        self.0.push((field, Field::Bytes(inner.write())));
        self
    }

    /// The message without a field.
    pub fn without(mut self, field: u32) -> Message {
        self.0.retain(|(number, _)| *number != field);
        self
    }

    /// Everything a field that may be repeated holds.
    pub fn all(&self, field: u32) -> impl Iterator<Item = &[u8]> {
        self.0.iter().filter_map(move |(number, held)| match held {
            Field::Bytes(bytes) if *number == field => Some(&bytes[..]),
            _ => None,
        })
    }

    /// The bytes of a field, the last where it is there more than once.
    pub fn bytes(&self, field: u32) -> Option<&[u8]> {
        self.all(field).last()
    }

    /// The text of a field, empty if it is not there, as its default is.
    pub fn get_text(&self, field: u32) -> String {
        String::from_utf8_lossy(self.bytes(field).unwrap_or_default()).into_owned()
    }

    /// The message a field holds.
    pub fn get(&self, field: u32) -> Option<Message> {
        Message::read(self.bytes(field)?)
    }

    /// The number of a field, if it is there.
    pub fn get_number(&self, field: u32) -> Option<u64> {
        self.0.iter().rev().find_map(|(number, held)| match held {
            Field::Varint(n) if *number == field => Some(*n),
            _ => None,
        })
    }
}

fn take<'a>(bytes: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    let (taken, rest) = bytes.split_at_checked(len)?;
    *bytes = rest;
    Some(taken)
}

fn take_varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let byte = take(bytes, 1)?[0];
        n |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

fn put_varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_written_back_as_it_was_read() {
        let inner = Message::default().number(1, 300).text(2, "inner");
        let mut message = Message::default()
            .number(1, u64::MAX)
            .message(900, &inner)
            .text(3, "first")
            .text(3, "last");
        message.0.push((4, Field::Fixed32([1, 2, 3, 4])));
        message.0.push((5, Field::Fixed64([9; 8])));
        let bytes = message.write();
        let read = Message::read(&bytes).unwrap();
        assert_eq!(read, message);
        assert_eq!(read.get(900).unwrap(), inner);
        assert_eq!(read.get_text(3), "last");
        assert_eq!(read.get_number(1), Some(u64::MAX));
        assert!(Message::read(&bytes[..bytes.len() - 1]).is_none());
        assert!(read.without(3).bytes(3).is_none());
    }
}
