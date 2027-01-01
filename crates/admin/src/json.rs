//! Saved values as JSON text: written out to be read by a person, and looked at before one
//! typed by a person is saved. The text itself is kept, so a number or a key is never
//! turned into another on the way.

use std::collections::HashSet;

/// The most bytes a saved value may have, as in Roblox's data stores: 4 MB.
pub(crate) const MOST_VALUE: usize = 4_194_304;

/// How deep the tables of a saved value may nest, as in Roblox's data stores.
const MOST_DEPTH: usize = 400;

/// The most that a value may take with a line for each part of it. A longer one is shown as
/// it is kept.
const MOST_SHOWN: usize = 4 * MOST_VALUE;

/// A value with a line for each part of it, or `None` if it is not JSON.
pub(crate) fn readable(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut shown = Reader::new(text, false, MOST_SHOWN);
    match shown.whole() {
        Ok(()) => Some(shown.out),
        Err(Wrong::TooLong) => Some(text.to_owned()),
        Err(Wrong::At(..)) => None,
    }
}

/// The value as a data store keeps it, or what is wrong with it: it must be what a script
/// could have saved.
pub(crate) fn to_keep(text: &str) -> Result<String, String> {
    let mut kept = Reader::new(text, true, MOST_VALUE);
    match kept.whole() {
        Ok(()) => Ok(kept.out),
        Err(Wrong::TooLong) => Err("The value is over the 4 MB that an entry may have.".to_owned()),
        Err(Wrong::At(at, why)) => {
            let before = &text.as_bytes()[..at.min(text.len())];
            let line = before.iter().filter(|byte| **byte == b'\n').count() + 1;
            Err(format!("Line {line}: {why}."))
        }
    }
}

#[derive(Debug)]
enum Wrong {
    TooLong,
    /// Where, and why.
    At(usize, String),
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    depth: usize,
    /// Whether it is to be kept: then it is written with no spaces, and refused if a script
    /// would not find all of it.
    keep: bool,
    out: String,
    most: usize,
}

type Read<T = ()> = Result<T, Wrong>;

impl<'a> Reader<'a> {
    fn new(text: &'a str, keep: bool, most: usize) -> Reader<'a> {
        Reader {
            text,
            at: 0,
            depth: 0,
            keep,
            out: String::new(),
            most,
        }
    }

    fn whole(&mut self) -> Read {
        self.space();
        if self.peek().is_none() {
            return self.wrong("there is no value");
        }
        if self.value()? && self.keep {
            return self.wrong("null is no value: a data store keeps nothing for it");
        }
        self.space();
        match self.peek() {
            Some(_) => self.wrong("there is more after the end of the value"),
            None => Ok(()),
        }
    }

    fn wrong<T>(&self, why: impl Into<String>) -> Read<T> {
        Err(Wrong::At(self.at, why.into()))
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn write(&mut self, text: &str) -> Read {
        if self.out.len() + text.len() > self.most {
            return Err(Wrong::TooLong);
        }
        self.out.push_str(text);
        Ok(())
    }

    /// A new line of a value that is to be read.
    fn line(&mut self) -> Read {
        if self.keep {
            return Ok(());
        }
        self.write("\n")?;
        (0..self.depth).try_for_each(|_| self.write("  "))
    }

    /// Reads a value. `true` if it is `null`.
    fn value(&mut self) -> Read<bool> {
        self.space();
        match self.peek() {
            Some(b'{') => self.nested(b'}'),
            Some(b'[') => self.nested(b']'),
            Some(b'"') => self.string().map(drop),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => {
                let rest = &self.text[self.at..];
                let words = ["null", "true", "false"];
                let Some(word) = words.into_iter().find(|word| rest.starts_with(word)) else {
                    return self.wrong("a value is expected: text goes in \"quotes\"");
                };
                self.at += word.len();
                self.write(word)?;
                return Ok(word == "null");
            }
        }?;
        Ok(false)
    }

    fn nested(&mut self, end: u8) -> Read {
        if self.depth == MOST_DEPTH {
            return self.wrong(format!("the value nests deeper than {MOST_DEPTH}"));
        }
        let (open, close) = if end == b'}' { ("{", "}") } else { ("[", "]") };
        self.at += 1;
        self.write(open)?;
        self.space();
        if self.peek() == Some(end) {
            self.at += 1;
            return self.write(close);
        }
        self.depth += 1;
        let mut names = HashSet::new();
        let mut nulls = Vec::new();
        loop {
            self.line()?;
            if end == b'}' {
                self.member(&mut names, &mut nulls)?;
            } else {
                self.value()?;
            }
            self.space();
            match self.peek() {
                Some(b',') => self.write(",")?,
                Some(byte) if byte == end => break,
                _ => return self.wrong(format!("`,` or `{close}` is expected")),
            }
            self.at += 1;
        }
        self.at += 1;
        // An infinity, what is not a number and a buffer are kept as an object of three, one
        // of them null.
        let stands_for = names.len() == 3 && names.contains("t") && nulls == ["m"];
        if let Some(name) = nulls.first().filter(|_| !stands_for) {
            return self.wrong(format!(
                "`{name}` is null, which a data store does not keep: leave it out"
            ));
        }
        self.depth -= 1;
        self.line()?;
        self.write(close)
    }

    /// Reads a name and its value. Only what is to be kept has its names looked at.
    fn member(&mut self, names: &mut HashSet<String>, nulls: &mut Vec<String>) -> Read {
        self.space();
        if self.peek() != Some(b'"') {
            return self.wrong("a name in \"quotes\" is expected");
        }
        let name = self.string()?;
        self.space();
        if self.peek() != Some(b':') {
            return self.wrong("`:` is expected after a name");
        }
        self.at += 1;
        self.write(if self.keep { ":" } else { ": " })?;
        let is_null = self.value()?;
        if !self.keep {
            return Ok(());
        }
        if is_null {
            nulls.push(name.clone());
        }
        if names.contains(&name) {
            return self.wrong(format!("`{name}` is there twice"));
        }
        names.insert(name);
        Ok(())
    }

    /// The text from here to `end`, read by `serde_json` and written as it is.
    fn token<T: serde::de::DeserializeOwned>(&mut self, end: usize, why: &str) -> Read<T> {
        let token = &self.text[self.at..end];
        let Ok(read) = serde_json::from_str(token) else {
            return self.wrong(why);
        };
        self.write(token)?;
        self.at = end;
        Ok(read)
    }

    fn string(&mut self) -> Read<String> {
        let bytes = self.text.as_bytes();
        let mut end = self.at + 1;
        loop {
            match bytes.get(end) {
                Some(b'"') => break,
                Some(b'\\') => end += 2,
                Some(b'\n') | None => return self.wrong("a text has no closing quote"),
                Some(_) => end += 1,
            }
        }
        self.token(
            end + 1,
            "a text has a character that must be written as \\n or the like",
        )
    }

    fn number(&mut self) -> Read {
        let rest = self.text.as_bytes()[self.at..].iter();
        let is_part = |byte: &&u8| matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9');
        let end = self.at + rest.take_while(is_part).count();
        self.token::<f64>(end, "that is no number a script can hold")
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_shown_a_line_for_each_part_and_kept_as_it_was() {
        let kept = r#"{"10":1,"2":[1,-0,2.50,1e21],"a":{"b":"<b>\"\u00e9 }"},"e":[],"n":null}"#;
        let shown = readable(kept.as_bytes()).unwrap();
        let lines = [
            "{",
            r#"  "10": 1,"#,
            r#"  "2": ["#,
            "    1,",
            "    -0,",
            "    2.50,",
            "    1e21",
            "  ],",
            r#"  "a": {"#,
            r#"    "b": "<b>\"\u00e9 }""#,
            "  },",
            r#"  "e": [],"#,
            r#"  "n": null"#,
            "}",
        ];
        assert_eq!(shown, lines.join("\n"));
        let typed = shown.replace(",\n  \"n\": null", "");
        assert_eq!(to_keep(&typed).unwrap(), kept.replace(r#","n":null"#, ""));
        for plain in ["12", "\"a\"", "true", "[]"] {
            assert_eq!(readable(plain.as_bytes()).as_deref(), Some(plain));
            assert_eq!(to_keep(&format!(" {plain}\n")).as_deref(), Ok(plain));
        }
        assert_eq!(readable(b"\xff"), None);
        assert_eq!(readable(b"{"), None);
    }

    #[test]
    fn only_what_a_script_could_have_saved_is_kept() {
        for (wrong, why) in [
            ("", "no value"),
            ("null", "null is no value"),
            ("{\n\"a\": 1,\n\"a\": 2\n}", "Line 3: `a` is there twice"),
            ("{\"a\": null}", "`a` is null"),
            ("{a: 1}", "a name in"),
            ("{\"a\" 1}", "`:`"),
            ("[1,]", "a value is expected"),
            ("[1 2]", "`,` or `]`"),
            ("[1] 2", "more after the end"),
            ("01", "no number"),
            ("1e999", "no number"),
            ("NaN", "a value is expected"),
            ("\"a\tb\"", "a character"),
            (r#""\ud800""#, "a character"),
            ("\"a", "no closing quote"),
            ("\"\\", "no closing quote"),
        ] {
            let said = to_keep(wrong).unwrap_err();
            assert!(said.contains(why), "{wrong}: {said}");
        }
        // What JSON has no way to say, as the store services write it.
        for stands in [
            r#"{"m":null,"t":"numeric","v":"inf"}"#,
            r#"[{"m":null,"t":"buffer","base64":"AA=="}]"#,
        ] {
            assert_eq!(to_keep(stands).as_deref(), Ok(stands));
        }
    }

    #[test]
    fn a_value_has_bounds() {
        let nested = |depth: usize| "[".repeat(depth) + &"]".repeat(depth);
        assert!(to_keep(&nested(MOST_DEPTH)).is_ok());
        assert!(to_keep(&nested(MOST_DEPTH + 1)).is_err());
        let text = |len: usize| format!("\"{}\"", "a".repeat(len - 2));
        assert!(to_keep(&text(MOST_VALUE)).is_ok());
        assert!(to_keep(&text(MOST_VALUE + 1)).unwrap_err().contains("4 MB"));
        // One that lines would make far longer is shown as it is.
        let deep = format!(
            "{}1{}{}",
            "[".repeat(300),
            ",1".repeat(60_000),
            "]".repeat(300)
        );
        assert_eq!(readable(deep.as_bytes()), Some(deep));
    }
}
