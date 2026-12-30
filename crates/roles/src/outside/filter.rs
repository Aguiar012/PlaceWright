//! The moderation hook: what says how a text a player wrote may be shown to others.

use std::collections::HashSet;

use crate::{RequestId, UserId};

/// Where a text is to be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextContext {
    /// To everyone, such as on a sign.
    Public,
    /// To the few who are part of a conversation.
    Private,
}

impl TextContext {
    pub fn name(self) -> &'static str {
        match self {
            TextContext::Public => "public",
            TextContext::Private => "private",
        }
    }
}

/// A text to be filtered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterRequest {
    pub text: String,
    /// Who wrote it.
    pub from: UserId,
    /// Who will read it, or `None` for everyone.
    pub to: Option<UserId>,
    pub context: TextContext,
}

/// Filters texts for one game server. Asked, then polled, as the stores are: neither
/// call waits.
pub trait TextFilter {
    /// Begins a request. Every one is answered once, in any order.
    fn request(&mut self, request: FilterRequest) -> RequestId;

    /// The texts as they may be shown, or why one could not be filtered, in which case it
    /// must not be shown.
    fn poll(&mut self) -> Vec<(RequestId, Result<String, String>)>;
}

/// The filter of a list of words: each is shown as as many `#` as it has characters,
/// wherever it stands as a word, in capitals or not, and through the plainest disguises: a
/// letter written as a figure or a sign (`w0rd`), one said longer (`wooord`), and a mark
/// between each two (`w.o.r.d`).
#[derive(Clone, Debug, Default)]
pub struct WordFilter {
    /// In lower case, each with no space around it.
    words: Vec<Vec<char>>,
    last: u64,
    answers: Vec<(RequestId, Result<String, String>)>,
}

impl WordFilter {
    /// A filter of the words of a text, one a line. An empty line, and one that starts
    /// with `//`, is skipped. A line may be several words. One that starts with `-` lets
    /// the rest of it through, where another line lists it.
    pub fn new(list: &str) -> WordFilter {
        let lines = list.lines().map(str::trim);
        let lines = lines.filter(|line| !line.is_empty() && !line.starts_with("//"));
        let read = |word: &str| word.trim().chars().map(plain).collect::<Vec<_>>();
        let (through, words): (Vec<_>, Vec<_>) = lines.partition(|line| line.starts_with('-'));
        let through: HashSet<_> = through.iter().map(|line| read(&line[1..])).collect();
        let words = words.into_iter().map(read);
        WordFilter {
            words: words.filter(|word| !through.contains(word)).collect(),
            ..WordFilter::default()
        }
    }

    /// The text as it may be shown.
    pub fn filter(&self, text: &str) -> String {
        let mut shown: Vec<char> = text.chars().collect();
        let read: Vec<char> = shown.iter().copied().map(plain).collect();
        let in_word = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
        for word in &self.words {
            for start in 0..read.len() {
                if start > 0 && in_word(read.get(start - 1)) {
                    continue;
                }
                let ends = [false, true].map(|apart| end_of(word, &read[start..], apart));
                let whole = |end: &usize| !in_word(read.get(start + end));
                let Some(end) = ends.into_iter().flatten().find(whole) else {
                    continue;
                };
                let end = start + end;
                for c in &mut shown[start..end] {
                    if !c.is_whitespace() {
                        *c = '#';
                    }
                }
            }
        }
        shown.into_iter().collect()
    }
}

/// How many characters of `text`, from its first, are this word, plainly or disguised.
/// With `apart` there is a mark between each two of its letters. `None` if they are not it.
fn end_of(word: &[char], text: &[char], apart: bool) -> Option<usize> {
    if apart && (word.len() < 3 || !word.iter().all(|c| c.is_alphabetic())) {
        return None;
    }
    let is = |at: usize, c: char| text.get(at).is_some_and(|&t| t == c || stands_for(t) == c);
    let mut at = 0;
    for same in word.chunk_by(|a, b| a == b) {
        let c = same[0];
        let mut found = 0;
        // A letter may be said longer than it is, and never shorter: `as` is no swear word.
        while found < same.len() || c.is_alphabetic() {
            let mark = apart && at > 0;
            if mark && !text.get(at).is_some_and(|mark| MARKS.contains(mark)) {
                break;
            }
            if !is(at + usize::from(mark), c) {
                break;
            }
            at += 1 + usize::from(mark);
            found += 1;
        }
        if found < same.len() {
            return None;
        }
    }
    // A number is a number, whatever its figures look like.
    let plainly = text[..at] == *word;
    (plainly || text[..at].iter().any(|c| c.is_alphabetic())).then_some(at)
}

/// What may stand between the letters of a word to hide it.
const MARKS: [char; 4] = ['.', '-', '_', '*'];

/// The letter a figure or a sign is written for.
fn stands_for(c: char) -> char {
    match c {
        '0' => 'o',
        '1' | '!' => 'i',
        '3' => 'e',
        '4' | '@' => 'a',
        '5' | '$' => 's',
        '7' => 't',
        _ => c,
    }
}

/// A character as it is compared: in lower case, if that is one character.
fn plain(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => c,
    }
}

impl TextFilter for WordFilter {
    fn request(&mut self, request: FilterRequest) -> RequestId {
        self.last += 1;
        let id = RequestId(self.last);
        self.answers.push((id, Ok(self.filter(&request.text))));
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, Result<String, String>)> {
        std::mem::take(&mut self.answers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listed_word_is_hidden_where_it_stands_alone() {
        let filter = WordFilter::new("// not for children\ndarn\n\n  Two Words \nÉté\n");
        for (text, shown) in [
            ("oh darn it", "oh #### it"),
            ("DARN, Darn!", "####, ####!"),
            ("darning and undarn", "darning and undarn"),
            ("my two words here", "my ### ##### here"),
            ("l'été", "l'###"),
            ("", ""),
            ("not for children", "not for children"),
        ] {
            assert_eq!(filter.filter(text), shown);
        }
    }

    #[test]
    fn a_plain_disguise_hides_no_word() {
        let filter = WordFilter::new("bass\ntoast\ntwo words\n42");
        for (text, shown) in [
            ("b@s$ B455 t0a5t", "#### #### #####"),
            ("baaassss toooast", "######## #######"),
            ("b.a.s.s, t-o-a-s-t", "#######, #########"),
            ("b.a.sss", "b.a.sss"),
            ("bas toas t.oast", "bas toas t.oast"),
            ("basses 8455 42 422 4.2", "basses 8455 ## 422 4.2"),
            ("t.w.o words", "t.w.o words"),
            ("bass! (toast)", "####! (#####)"),
        ] {
            assert_eq!(filter.filter(text), shown, "{text}");
        }
        // A number that looks like a word is a number.
        assert_eq!(WordFilter::new("ass").filter("455 a55"), "455 ###");
    }

    #[test]
    fn a_line_lets_a_listed_word_through() {
        let filter = WordFilter::new("darn\nheck\n- Darn\n-never listed");
        assert_eq!(filter.filter("darn heck"), "darn ####");
    }

    #[test]
    fn each_request_is_answered_once() {
        let mut filter = WordFilter::new("bad");
        let request = FilterRequest {
            text: "bad day".to_owned(),
            from: UserId(1),
            to: None,
            context: TextContext::Public,
        };
        let id = filter.request(request);
        assert_eq!(filter.poll(), [(id, Ok("### day".to_owned()))]);
        assert_eq!(filter.poll(), []);
    }
}
