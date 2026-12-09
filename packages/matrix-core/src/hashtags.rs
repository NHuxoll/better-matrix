//! Hashtags: words a message marks with `#` (`#release`, `#urgent`) so they can be found again.
//! Matrix has no event for them: a hashtag is the text itself, so every client sees the same
//! words and a search for `#release` finds them. The desktop draws them as links that search
//! for them, and offers the ones it has seen while a `#` word is typed.
//!
//! A hashtag starts at `#` where a word could start (the text's start, a space, an opening
//! bracket or quote, Markdown emphasis) and runs over letters, digits, `_` and `-`, the first
//! after `#` a letter: `#1` and `#` alone are not tags. A room address (`#rust:matrix.org`) is
//! not one either.

use std::ops::Range;

/// The characters that may come right before a hashtag's `#`, besides spaces.
const OPENERS: &[char] = &['(', '[', '{', '"', '\'', '\u{201c}', '\u{2018}', '«', '*', '_', '~', '>'];

/// A hashtag found in text: where it is, `#` included, and the tag without its `#`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hashtag {
    /// Its byte range in the text scanned, `#` (or its escape) included.
    pub range: Range<usize>,
    /// The tag as it reads, without `#`.
    pub tag: String,
}

/// The byte ranges of `text`'s hashtags, `#` included, in order.
///
/// ```
/// use matrix_core::hashtags::ranges;
/// let text = "ship it #release-2, see #rust:matrix.org and issue #12";
/// let tags: Vec<&str> = ranges(text).map(|range| &text[range]).collect();
/// assert_eq!(tags, ["#release-2"]);
/// ```
pub fn ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let chars: Vec<(char, Range<usize>)> = text.char_indices().map(|(at, c)| (c, at..at + c.len_utf8())).collect();
    scan(&chars).into_iter().map(|found| found.range)
}

/// `text`'s hashtags as Markdown reads them: a backslash escape (`\#release`, `release\_notes`,
/// as Matrix HTML read back as Markdown writes them) counts as the character it escapes.
///
/// ```
/// use matrix_core::hashtags::in_markdown;
/// let found = in_markdown("\\#release\\_notes");
/// assert_eq!((found[0].range.clone(), found[0].tag.as_str()), (0..16, "release_notes"));
/// ```
pub fn in_markdown(text: &str) -> Vec<Hashtag> {
    let mut chars = Vec::new();
    let mut iter = text.char_indices().peekable();
    while let Some((at, c)) = iter.next() {
        match iter.peek() {
            Some(&(next_at, next)) if c == '\\' && next.is_ascii_punctuation() => {
                iter.next();
                chars.push((next, at..next_at + next.len_utf8()));
            }
            _ => chars.push((c, at..at + c.len_utf8())),
        }
    }
    scan(&chars)
}

/// The hashtags in `chars`: each character as it reads, with the bytes it takes in the text.
fn scan(chars: &[(char, Range<usize>)]) -> Vec<Hashtag> {
    let mut found = Vec::new();
    for (at, (c, range)) in chars.iter().enumerate() {
        if *c != '#' {
            continue;
        }
        let before = at.checked_sub(1).map(|before| chars[before].0);
        if before.is_some_and(|c| !c.is_whitespace() && !OPENERS.contains(&c)) {
            continue;
        }
        let rest = &chars[at + 1..];
        // A letter, not a mark Rust counts as alphabetic (a lone Hebrew vowel point).
        if !rest.first().is_some_and(|(c, _)| c.is_alphabetic() && !unicode_normalization::char::is_combining_mark(*c))
        {
            continue;
        }
        // A room's address (`#team.ops:example.org`): the word runs on to a `:` and a server.
        let word = rest.iter().take_while(|(c, _)| !c.is_whitespace());
        let mut word = word.map(|(c, _)| *c).skip_while(|c| *c != ':');
        // An IPv6 server is bracketed: `#team.ops:[::1]`.
        if word.next() == Some(':') && word.next().is_some_and(|c| c.is_alphanumeric() || c == '[') {
            continue;
        }
        let len = rest.iter().take_while(|(c, _)| in_tag(*c)).count();
        // A dash or underscore ending it is the sentence's, not the tag's.
        let len = len - rest[..len].iter().rev().take_while(|(c, _)| matches!(c, '-' | '_')).count();
        let tag: String = rest[..len].iter().map(|(c, _)| *c).collect();
        found.push(Hashtag { range: range.start..rest[len - 1].1.end, tag });
    }
    found
}

/// Whether `c` can be part of a hashtag after its first letter: an accent written apart from
/// its letter (`e` and U+0301) is as much the word's as one written together (`é`).
fn in_tag(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || unicode_normalization::char::is_combining_mark(c)
}

/// Whether `word` (without `#`) is a whole hashtag: what a typed `#` word may become.
pub fn is_tag(word: &str) -> bool {
    let text = format!("#{word}");
    ranges(&text).next().is_some_and(|range| range.len() == text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(text: &str) -> Vec<&str> {
        ranges(text).map(|range| &text[range]).collect()
    }

    #[test]
    fn a_word_after_a_hash_should_be_a_tag() {
        assert_eq!(tags("#urgent fix the build"), ["#urgent"]);
    }

    #[test]
    fn a_tag_should_take_letters_from_any_language() {
        assert_eq!(tags("heute #Übergabe und #café"), ["#Übergabe", "#café"]);
    }

    #[test]
    fn an_accent_written_apart_should_stay_in_its_tag() {
        assert_eq!(tags("#cafe\u{301}-team now"), ["#cafe\u{301}-team"]);
    }

    #[test]
    fn a_lone_mark_after_a_hash_should_be_no_tag() {
        assert!(!is_tag("\u{5b0}"));
    }

    #[test]
    fn a_hash_inside_a_word_or_link_should_be_no_tag() {
        assert_eq!(tags("C# and https://x.org/page#section and a#b"), Vec::<&str>::new());
    }

    #[test]
    fn a_number_should_be_no_tag() {
        assert_eq!(tags("fixed in #42"), Vec::<&str>::new());
    }

    #[test]
    fn a_room_address_should_be_no_tag() {
        assert_eq!(tags("join #rust:matrix.org, #team.ops:example.org or #lab:[::1]."), Vec::<&str>::new());
    }

    #[test]
    fn an_escaped_hash_and_underscore_should_read_as_written() {
        let found = in_markdown("\\#release and #release\\_notes");
        let tags: Vec<&str> = found.iter().map(|found| found.tag.as_str()).collect();
        assert_eq!(tags, ["release", "release_notes"]);
        assert_eq!(found[1].range, 14..29);
    }

    #[test]
    fn punctuation_after_a_tag_should_stay_out_of_it() {
        assert_eq!(tags("done (#release), then #next: more, #last-."), ["#release", "#next", "#last"]);
    }

    #[test]
    fn a_tag_in_emphasis_should_count() {
        assert_eq!(tags("**#important**"), ["#important"]);
    }

    #[test]
    fn a_whole_tag_should_be_recognised() {
        assert!(is_tag("release-2"));
        assert!(!is_tag("12"));
        assert!(!is_tag("two words"));
    }
}
