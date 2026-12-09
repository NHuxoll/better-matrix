//! Markdown: what the app reads as Markdown, how the composer previews it, and the Matrix HTML
//! sent beside it.
//!
//! Markdown is how the app writes and shows messages (ADR 0007): the composer styles it in place
//! ([`styles`]), a message's body keeps it as typed and its HTML is made from it ([`to_html`]) for
//! every other client, and the timeline draws it with rune-kit's renderer (other clients' HTML
//! read back as Markdown, [`crate::html::to_markdown`]). All of them read CommonMark with
//! strikethrough, tables and task lists, as rune-kit reads it.
//!
//! [`to_html`] turns Markdown into Matrix HTML. Raw HTML in the text shows as typed, never as
//! markup, and every line break stays one: chat text isn't wrapped by hand the way Markdown
//! files are. Text without Markdown formatting gives `None`, so callers keep it exactly as
//! written.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

/// How the app reads Markdown: CommonMark with strikethrough, tables and task lists, as
/// rune-kit's renderer does, so what the composer previews is what the timeline draws.
pub(crate) const OPTIONS: Options =
    Options::ENABLE_STRIKETHROUGH.union(Options::ENABLE_TABLES).union(Options::ENABLE_TASKLISTS);

/// Whether `text` uses Markdown: anything beyond plain paragraphs (emphasis, code, a list, a
/// table, a link written as one). A bare web address doesn't count.
///
/// ```
/// use matrix_core::markdown::is_formatted;
/// assert!(is_formatted("| a | b |\n| - | - |\n| 1 | 2 |"));
/// assert!(!is_formatted("see https://matrix.org, 5 * 3 = 15"));
/// ```
pub fn is_formatted(text: &str) -> bool {
    Parser::new_ext(&as_typed(text, false), OPTIONS).any(|event| match event {
        Event::Start(tag) => !matches!(tag, Tag::Paragraph | Tag::HtmlBlock),
        Event::Code(_) | Event::Rule | Event::TaskListMarker(_) => true,
        _ => false,
    })
}

/// Whether `text` writes a character with a backslash or an entity (`\*`, `&amp;`), which only
/// Markdown reads away.
///
/// ```
/// use matrix_core::markdown::has_escapes;
/// assert!(has_escapes("\\*not italic\\*"));
/// assert!(!has_escapes("C:\\Users and a & b"));
/// ```
pub fn has_escapes(text: &str) -> bool {
    if !text.contains(['\\', '&']) {
        return false;
    }
    // Read as sent (a `<div>` line above holds no escape); the backslashes put before typed
    // HTML aren't the writer's.
    let (typed, put) = as_sent(text);
    let text = &*typed;
    // An escaped character's words start right after a backslash no other words hold.
    let mut written = 0;
    Parser::new_ext(text, OPTIONS).into_offset_iter().any(|(event, range)| {
        // A backslash ending a line breaks it.
        if event == Event::HardBreak {
            return text[range].starts_with('\\');
        }
        let Event::Text(words) = event else { return false };
        let escaped = range.start > written
            && text[..range.start].ends_with('\\')
            && put.binary_search(&(range.start - 1)).is_err();
        written = range.end;
        escaped || text.get(range) != Some(&*words)
    })
}

/// `url` as a Markdown link destination that reads back as `url`: as it is when nothing in it
/// means anything there, else between angle brackets with what would end or change it escaped
/// (`Rust_(language)`, `a&copy;b`).
///
/// ```
/// use matrix_core::markdown::destination;
/// assert_eq!(destination("https://x.org/a"), "https://x.org/a");
/// assert_eq!(destination("https://x.org/a_(b)?c&copy=1"), "<https://x.org/a_(b)?c\\&copy=1>");
/// ```
pub fn destination(url: &str) -> String {
    if !url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '(' | ')' | '<' | '>' | '\\' | '&')) {
        return url.to_owned();
    }
    let mut out = String::from("<");
    for c in url.chars() {
        match c {
            '<' | '>' | '\\' | '&' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push_str(&format!("%{:02X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('>');
    out
}

/// Where each of `text`'s top-level blocks starts: the byte offset of its first line, as
/// rune-kit's `Markdown::block_keys` takes them.
///
/// ```
/// use matrix_core::markdown::block_starts;
/// assert_eq!(block_starts("Hi\n\n  - a\n- b\n\n```\nx\n```"), vec![0, 4, 15]);
/// ```
pub fn block_starts(text: &str) -> Vec<usize> {
    let mut depth = 0usize;
    let mut starts = Vec::new();
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        let top = depth == 0;
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
        if top && matches!(event, Event::Start(_) | Event::Rule) {
            starts.push(text[..range.start].rfind('\n').map_or(0, |line| line + 1));
        }
    }
    starts
}

/// The language of the code block `text` opens with (empty for none), or `None` when its first
/// block isn't code.
///
/// ```
/// use matrix_core::markdown::opening_code;
/// assert_eq!(opening_code("```DIFF,ignore\n-a\n```\nafter").as_deref(), Some("diff"));
/// assert_eq!(opening_code("    indented").as_deref(), Some(""));
/// assert_eq!(opening_code("see:\n```\nls\n```"), None);
/// ```
pub fn opening_code(text: &str) -> Option<String> {
    // Code opening a quote or a list opens the text too.
    let first = Parser::new_ext(text, OPTIONS)
        .find(|event| !matches!(event, Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::Item)))?;
    match first {
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => Some(language(&info)),
        Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) => Some(String::new()),
        _ => None,
    }
}

/// The language of each of `text`'s fenced code blocks, in order, as [`opening_code`] reads it,
/// and where its fence writes it.
///
/// ```
/// use matrix_core::markdown::fence_languages;
/// let languages = fence_languages("```rust\na\n```\n> ```Patch\n> -b\n> ```");
/// assert_eq!(languages, [(3..7, "rust".to_owned()), (19..24, "patch".to_owned())]);
/// ```
pub fn fence_languages(text: &str) -> Vec<(Range<usize>, String)> {
    Parser::new_ext(text, OPTIONS)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) = event else { return None };
            let language = language(&info);
            let line = text.get(range.start..)?;
            let at = range.start + line.find(|c: char| !matches!(c, '`' | '~' | ' ' | '\t'))?;
            Some((at..at + language.len(), language))
        })
        .collect()
}

/// Where each of `text`'s thematic breaks (`---`, `***`, `___`) is written: from its first mark
/// to the end of its line. A setext heading's underline isn't one.
///
/// ```
/// use matrix_core::markdown::rules;
/// assert_eq!(rules("a\n\n---\n> * * *\nTitle\n---"), [3..6, 9..14]);
/// ```
pub fn rules(text: &str) -> Vec<Range<usize>> {
    // A break takes three of one mark: most messages have none to parse for.
    if !['-', '*', '_'].into_iter().any(|mark| text.matches(mark).nth(2).is_some()) {
        return Vec::new();
    }
    Parser::new_ext(text, OPTIONS)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            let Event::Rule = event else { return None };
            let line = text.get(range.start..)?;
            let start = range.start + line.find(|c: char| !matches!(c, ' ' | '\t'))?;
            let rest = &text[start..];
            Some(start..start + rest.find(['\n', '\r']).unwrap_or(rest.len()))
        })
        .collect()
}

/// Each person or room `text`'s links mention (`[words](https://matrix.to/#/@id)`, written
/// inline; a link to a message is no mention): the byte range of the link's words in `text`, and
/// the person's ID or the room's ID or alias. Links in code aren't links.
///
/// ```
/// use matrix_core::markdown::mentions;
/// let text = "hi [Ada](https://matrix.to/#/@ada:x.org) `[B](https://matrix.to/#/@b:x.org)`";
/// assert_eq!(mentions(text), [(4..7, "@ada:x.org".to_owned())]);
/// let room = "see [Ops](https://matrix.to/#/#ops:x.org)";
/// assert_eq!(mentions(room), [(5..8, "#ops:x.org".to_owned())]);
/// ```
pub fn mentions(text: &str) -> Vec<(Range<usize>, String)> {
    // Both permalink forms: `https://matrix.to/#/…` and `matrix:…`.
    if !text.contains("matrix") {
        return Vec::new();
    }
    let mut found = Vec::new();
    // The person a link being read mentions, where its words start, and where they end so far.
    let mut open: Option<(String, usize, usize)> = None;
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { link_type: LinkType::Inline, dest_url, .. }) if open.is_none() => {
                if let Some(crate::LinkTarget::User(id) | crate::LinkTarget::Room { room: id, event: None }) =
                    crate::Permalink::parse(&dest_url).map(|link| link.target)
                {
                    open = Some((id, range.start + 1, range.start + 1));
                }
            }
            Event::End(TagEnd::Link) => found.extend(open.take().map(|(id, start, end)| (start..end, id))),
            _ => {
                if let Some((_, _, end)) = &mut open {
                    *end = range.end;
                }
            }
        }
    }
    found
}

/// `text`'s hashtags ([`crate::hashtags::in_markdown`]) that Markdown shows as words: none in
/// code, in a link's words or address, or in raw HTML.
///
/// ```
/// use matrix_core::markdown::hashtags;
/// let found = hashtags("**#news** and `#code`");
/// assert_eq!((found[0].range.clone(), found.len()), (2..7, 1));
/// ```
pub fn hashtags(text: &str) -> Vec<crate::hashtags::Hashtag> {
    if !text.contains('#') {
        return Vec::new();
    }
    // Where Markdown reads plain words: text outside code, links and images.
    let mut words = Vec::new();
    let mut inside = 0usize;
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) => inside += 1,
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => inside = inside.saturating_sub(1),
            Event::Text(_) if inside == 0 => words.push(range),
            _ => {}
        }
    }
    crate::hashtags::in_markdown(text)
        .into_iter()
        // An escape's backslash lies before the words it escapes: overlapping them is enough.
        .filter(|found| words.iter().any(|range| range.start < found.range.end && found.range.start < range.end))
        .collect()
}

/// A fenced code block's lines in a text: the line opening it, and the line closing it (its
/// closing fence, or the first line after its quote or list item ends), `None` while it runs to
/// the end. Lines are the text's `\n`-separated lines, counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fence {
    /// The line its opening fence is on.
    pub open: usize,
    /// The line closing it, `None` while it runs to the end.
    pub close: Option<usize>,
}

/// `text`'s fenced code blocks, as Markdown reads them: in quotes and list items too.
///
/// ```
/// use matrix_core::markdown::{fences, Fence};
/// assert_eq!(fences("a\n```\nb\n```"), [Fence { open: 1, close: Some(3) }]);
/// assert_eq!(fences("```\n> ```"), [Fence { open: 0, close: None }]);
/// ```
pub fn fences(text: &str) -> Vec<Fence> {
    // Raw HTML reads as typed, as it's sent: a `<div>` line opens no HTML block.
    let text = &*markup_as_typed(text, false);
    let line_of = |at: usize| text[..at].matches('\n').count();
    let mut fences = Vec::new();
    // The block being read: where it starts and ends, and where its code ends so far.
    let mut open: Option<(Range<usize>, usize)> = None;
    // The quotes and list items the text is in at this point: whether each is a quote.
    let mut containers: Vec<bool> = Vec::new();
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => containers.push(true),
            Event::Start(Tag::Item) => containers.push(false),
            Event::End(TagEnd::BlockQuote(_) | TagEnd::Item) => {
                containers.pop();
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => open = Some((range.clone(), range.start)),
            Event::Text(_) => {
                if let Some((_, code)) = &mut open {
                    *code = range.end;
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                let Some((block, code)) = open.take() else { continue };
                let source = text[block.clone()].trim_end_matches('\n');
                let first = line_of(block.start);
                let last = first + source.matches('\n').count();
                let last_start = block.start + source.rfind('\n').map_or(0, |at| at + 1);
                // Its last line closes it when it's a fence, not code (a fence indented into the
                // code) nor a blank line it runs out on.
                let mark = source.trim_start().chars().next().unwrap_or('`');
                let fenced = text[last_start..block.start + source.len()].contains(mark);
                // What follows is blank, and in a quote's fence each line (a last empty one too)
                // a blank line of each of its quotes: one with fewer `>`s is past a quote's end,
                // and so the fence's.
                let rest = &text[block.start + source.len()..];
                let quotes = containers.iter().filter(|quote| **quote).count();
                let runs_on = match quotes {
                    0 => rest.trim().is_empty(),
                    _ => rest
                        .strip_prefix('\n')
                        .is_none_or(|rest| rest.split('\n').all(|line| quoted_blank(line, quotes))),
                };
                let close = match last > first && code <= last_start && fenced {
                    true => Some(last),
                    false if runs_on => None,
                    false => Some(last + 1),
                };
                fences.push(Fence { open: first, close });
            }
            _ => {}
        }
    }
    fences
}

/// Whether `line` holds only the markers of `quotes` nested quotes, each read as pulldown reads
/// a quote's next line: at most three spaces in (a tab counting as one), `>` and one space.
fn quoted_blank(line: &str, quotes: usize) -> bool {
    let mut rest = line;
    for _ in 0..quotes {
        let lead = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        match rest[lead..].strip_prefix('>') {
            Some(after) if lead < 4 => rest = after.strip_prefix(' ').unwrap_or(after),
            _ => return false,
        }
    }
    rest.trim().is_empty()
}

/// A fence's language as renderers read it: its first word, lowercase (`rust,ignore` is `rust`).
fn language(info: &str) -> String {
    info.split(|c: char| c.is_whitespace() || c == ',').next().unwrap_or_default().to_ascii_lowercase()
}

/// `text` with its bare web addresses and raw HTML as typed: chat text holds no markup, and a
/// renderer would otherwise drop it (a bridged `<alice> hi`); an address's underscores are
/// part of it ([`addresses_as_typed`]).
///
/// ```
/// use matrix_core::markdown::html_as_typed;
/// assert_eq!(html_as_typed("<alice> **hi**"), "\\<alice> **hi**");
/// assert_eq!(html_as_typed("see <https://x.org>"), "see <https://x.org>");
/// assert_eq!(html_as_typed("https://x.org/__init__"), "https://x.org/\\_\\_init\\_\\_");
/// assert_eq!(html_as_typed("![cat](https://x.org/c.png)"), "[cat](https://x.org/c.png)");
/// ```
pub fn html_as_typed(text: &str) -> std::borrow::Cow<'_, str> {
    as_typed(text, true)
}

/// `text` with its raw HTML, then its bare web addresses, as typed, and when `shown` by the
/// timeline, its images as links and numbers going on a paragraph as words. Markup goes first:
/// an address an HTML block held is Markdown's once the block is escaped (`<div>` above
/// `https://x.org/__init__`).
fn as_typed(text: &str, shown: bool) -> std::borrow::Cow<'_, str> {
    let marked = markup_as_typed(text, shown);
    match addresses_as_typed(&marked) {
        std::borrow::Cow::Borrowed(_) => marked,
        std::borrow::Cow::Owned(addressed) => std::borrow::Cow::Owned(addressed),
    }
}

/// `text` with the emphasis characters (`*`, `_`, `~`) in its bare web addresses escaped, so an
/// address reads as written (`…/src/__tests__/…`), not as emphasis. Addresses in code, links
/// written between angle brackets and raw HTML are left as they are.
///
/// ```
/// use matrix_core::markdown::addresses_as_typed;
/// assert_eq!(addresses_as_typed("see https://x.org/a_b_c"), "see https://x.org/a\\_b\\_c");
/// assert_eq!(addresses_as_typed("`https://x.org/a_b_c`"), "`https://x.org/a_b_c`");
/// ```
pub fn addresses_as_typed(text: &str) -> std::borrow::Cow<'_, str> {
    let escapes = address_escapes(text);
    if escapes.is_empty() {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + escapes.len());
    let mut at = 0;
    for escape in escapes {
        out.push_str(&text[at..escape]);
        out.push('\\');
        at = escape;
    }
    out.push_str(&text[at..]);
    std::borrow::Cow::Owned(out)
}

/// Where [`addresses_as_typed`] puts a backslash in `text`, in order: before each `*`, `_`, `~`
/// and `&` of a bare web address that isn't escaped already, its raw HTML read as typed (an
/// address below a `<div>` line is one).
pub fn address_escapes(text: &str) -> Vec<usize> {
    if !text.contains("http") || !text.contains(['*', '_', '~', '&']) {
        return Vec::new();
    }
    let (typed, put) = as_sent(text);
    typed_address_escapes(&typed).into_iter().map(|at| back(&put, at)).collect()
}

/// `text` as the send path reads it, its raw HTML escaped ([`markup_as_typed`]), and where in
/// it the backslashes before markup went, in order, for [`back`].
fn as_sent(text: &str) -> (std::borrow::Cow<'_, str>, Vec<usize>) {
    let typed = markup_as_typed(text, false);
    let mut put = Vec::new();
    if let std::borrow::Cow::Owned(typed) = &typed {
        let mut written = text.chars().peekable();
        for (at, c) in typed.char_indices() {
            if written.peek() == Some(&c) {
                written.next();
            } else {
                put.push(at);
            }
        }
    }
    (typed, put)
}

/// An offset in text read [`as_sent`] as an offset in the text as written.
fn back(put: &[usize], offset: usize) -> usize {
    offset - put.partition_point(|backslash| *backslash < offset)
}

/// [`address_escapes`] of text whose raw HTML is escaped already.
fn typed_address_escapes(text: &str) -> Vec<usize> {
    let mut kept: Vec<Range<usize>> = Vec::new();
    let mut closes: Vec<(Range<usize>, usize)> = Vec::new();
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        match event {
            Event::Code(_) | Event::Html(_) | Event::InlineHtml(_) | Event::Start(Tag::CodeBlock(_)) => {
                kept.push(range)
            }
            Event::Start(Tag::Link { link_type: LinkType::Autolink | LinkType::Email, .. }) => kept.push(range),
            _ => closes.extend(closing(text, &event, &range)),
        }
    }
    let mut escapes = Vec::new();
    for link in addresses(text, &closes) {
        if kept.iter().any(|kept| kept.start < link.end && link.start < kept.end) {
            continue;
        }
        let mut escaped = false;
        for (at, c) in text[link.clone()].char_indices() {
            if matches!(c, '*' | '_' | '~' | '&') && !escaped {
                escapes.push(link.start + at);
            }
            escaped = c == '\\' && !escaped;
        }
    }
    escapes
}

/// An emphasis element and how many characters close it.
fn closing(text: &str, event: &Event, range: &Range<usize>) -> Option<(Range<usize>, usize)> {
    let length = match event {
        Event::Start(Tag::Strong) => 2,
        Event::Start(Tag::Emphasis) => 1,
        Event::Start(Tag::Strikethrough) => {
            let source = text.get(range.clone())?;
            source.len() - source.trim_start_matches('~').len()
        }
        _ => return None,
    };
    Some((range.clone(), length))
}

/// `text`'s bare web addresses, without the emphasis that closes on their last characters
/// (`**see https://x.org**`); `closes` holds each emphasis element and its closing length.
fn addresses<'a>(text: &'a str, closes: &'a [(Range<usize>, usize)]) -> impl Iterator<Item = Range<usize>> + 'a {
    // An address may open a word after emphasis or other punctuation (`(**https://x.org**)`).
    let links = text.split_whitespace().flat_map(move |word| {
        let address = word.trim_start_matches(|c: char| !c.is_alphanumeric());
        let at = address.as_ptr() as usize - text.as_ptr() as usize;
        crate::links::link_ranges(address).map(move |link| at + link.start..at + link.end)
    });
    links.map(|link| {
        let words = text[link.clone()].trim_end_matches(['*', '_', '~']).len();
        // Elements close one inside the other (`***see https://x.org***`).
        let mut end = link.end;
        loop {
            let closing: usize = closes
                .iter()
                .filter(|(element, _)| element.end == end && element.start < link.start)
                .map(|(_, length)| length)
                .sum();
            if closing == 0 || end - closing < link.start + words {
                break;
            }
            end -= closing;
        }
        link.start..end
    })
}

/// `text` with its raw HTML escaped, so it shows as typed, a lone `-` under a line kept from
/// making the line a heading ([`lone_dash_underline`]), and when `shown`, its images as links
/// and the `.` after a number starting a paragraph's line escaped: Markdown reads those as words
/// (only `1.` opens a list in a paragraph), which the timeline's renderer would number.
fn markup_as_typed(text: &str, shown: bool) -> std::borrow::Cow<'_, str> {
    if !text.contains('<') && !text.contains('-') && !shown {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut text = std::borrow::Cow::Borrowed(text);
    // Each pass escapes what starts markup: what an HTML block held reads as Markdown once its
    // tags are escaped, and may hold more (its code keeps its `<`). Past the last pass, every
    // `<` of what's still markup is escaped, code or not.
    for pass in 0..=16 {
        let edits = markup_edits(&text, shown, pass == 16);
        if edits.is_empty() {
            break;
        }
        let mut out = String::with_capacity(text.len() + edits.len());
        let mut at = 0;
        for (range, with) in edits {
            if range.start < at {
                continue;
            }
            out.push_str(&text[at..range.start]);
            out.push_str(&with);
            at = range.end;
        }
        out.push_str(&text[at..]);
        text = std::borrow::Cow::Owned(out);
    }
    text
}

/// One pass of [`markup_as_typed`]: what to write in place of each stretch, in order. An HTML
/// block's tag lines are escaped up to its first blank line or fence, which may start code once
/// the block reads as Markdown; with `all`, every `<` of its markup is.
fn markup_edits(text: &str, shown: bool, all: bool) -> Vec<(Range<usize>, String)> {
    let mut edits = Vec::new();
    let escape = |at: usize| (at..at, "\\".to_owned());
    let mut links = 0usize;
    // The HTML block being read: whether its opening `<` is escaped, and whether a line has
    // held back the lines after it.
    let mut block: Option<(bool, bool)> = None;
    // An image in a link being read: its source, and its words so far, as literal Markdown.
    let mut image: Option<(Range<usize>, String)> = None;
    // Whether the event starts a line going on a paragraph.
    let mut line = false;
    // How deep the event is, and the text's last block when it's a paragraph outside any other.
    let (mut depth, mut last) = (0usize, None);
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        let starts_line = std::mem::replace(&mut line, matches!(event, Event::SoftBreak | Event::HardBreak));
        if depth == 0 {
            last = matches!(event, Event::Start(Tag::Paragraph)).then(|| range.clone());
        }
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
        match event {
            Event::Text(_) if shown && starts_line && image.is_none() => {
                let words = &text[range.clone()];
                let digits = words.bytes().take_while(u8::is_ascii_digit).count();
                let rest = &words[digits..];
                if (1..=9).contains(&digits)
                    && rest.starts_with('.')
                    && rest[1..].chars().next().is_none_or(|c| c == ' ' || c == '\t')
                {
                    edits.push(escape(range.start + digits));
                }
            }
            Event::Text(words) | Event::Code(words) if image.is_some() => {
                if let Some((_, written)) = &mut image {
                    for c in words.chars() {
                        if c.is_ascii_punctuation() {
                            written.push('\\');
                        }
                        written.push(c);
                    }
                }
            }
            Event::SoftBreak | Event::HardBreak if image.is_some() => {
                if let Some((_, written)) = &mut image {
                    written.push_str(if event == Event::HardBreak { "\\\n" } else { "\n" });
                }
            }
            Event::Start(Tag::HtmlBlock) => block = Some((false, false)),
            Event::End(TagEnd::HtmlBlock) => block = None,
            Event::Html(_) | Event::InlineHtml(_) if all => {
                edits.extend(text[range.clone()].match_indices('<').map(|(at, _)| escape(range.start + at)))
            }
            Event::Html(_) => {
                let Some((opened, held)) = &mut block else { continue };
                let mut at = range.start;
                for line in text[range.clone()].split_inclusive('\n') {
                    let tag = line.trim_start();
                    let indent = line.len() - tag.len();
                    if !*opened {
                        edits.extend(line.find('<').map(|offset| escape(at + offset)));
                        *opened = true;
                    } else if tag.is_empty() || tag.starts_with("```") || tag.starts_with("~~~") {
                        *held = true;
                    } else if !*held && indent <= 3 && opens_tag(tag) {
                        edits.push(escape(at + indent));
                    }
                    at += line.len();
                }
            }
            Event::InlineHtml(_) => edits.push(escape(range.start)),
            // A lone `-` under a line is a list item being typed, not an underline: the line
            // above isn't made a heading while the item has no words yet.
            Event::Start(Tag::Heading { .. }) => {
                edits.extend(lone_dash_underline(&text[range.clone()]).map(|at| escape(range.start + at)))
            }
            Event::Start(Tag::Link { .. }) => links += 1,
            Event::End(TagEnd::Link) => links = links.saturating_sub(1),
            // An image shows as the link it's sent as: pictures aren't fetched from anywhere. In
            // a link, it's its words, as links don't nest.
            Event::Start(Tag::Image { .. }) if shown && links > 0 => image = Some((range.clone(), String::new())),
            Event::Start(Tag::Image { .. }) if shown => {
                // A `!` before it stays one, not the next image's marker once this one's is gone.
                if let Some(before) = text[..range.start].strip_suffix('!')
                    && (before.len() - before.trim_end_matches('\\').len()) % 2 == 0
                {
                    edits.push(escape(before.len()));
                }
                edits.push((range.start..range.start + 1, String::new()));
            }
            Event::End(TagEnd::Image) => {
                if let Some((source, words)) = image.take() {
                    edits.push((source, words));
                }
            }
            _ => {}
        }
    }
    // A last paragraph of a line or two opening with `|` is a table still arriving to the
    // timeline's renderer, which would draw it as one.
    if shown && let Some(last) = last {
        let source = &text[last.clone()];
        let lead = source.len() - source.trim_start().len();
        if source.trim().starts_with('|') && source.trim_end().lines().count() <= 2 {
            edits.push(escape(last.start + lead));
        }
    }
    edits.sort_by_key(|(range, _)| range.start);
    edits
}

/// Where a setext heading's underline is a single `-` (after any indent or quote markers), in
/// the heading's source.
fn lone_dash_underline(heading: &str) -> Option<usize> {
    let heading = heading.trim_end_matches(['\n', '\r']);
    let start = heading.rfind('\n')? + 1;
    let underline = &heading[start..];
    let dash = underline.find('-')?;
    let lone =
        underline[..dash].trim_start_matches([' ', '\t', '>']).is_empty() && underline[dash + 1..].trim().is_empty();
    lone.then_some(start + dash)
}

/// Whether `line` starts with what reads as an HTML tag, a comment or a declaration (`<li>`,
/// `</div>`, `<!--`), not an address in angle brackets (`<https://x.org>`).
fn opens_tag(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('<') else { return false };
    if rest.starts_with(['!', '?']) {
        return true;
    }
    let name = rest.strip_prefix('/').unwrap_or(rest);
    let length = name.find(|c: char| !c.is_ascii_alphanumeric() && c != '-').unwrap_or(name.len());
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name[length..].chars().next().is_none_or(|c| c.is_whitespace() || c == '>' || c == '/')
}

/// How a stretch of Markdown source looks while it is written ([`styles`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Strong words (`**bold**`), their stars included.
    Strong,
    /// Emphasised words (`*italic*`), their stars included.
    Emphasis,
    /// Struck words (`~~old~~`), their tildes included.
    Strike,
    /// Inline code, its backticks included.
    Code,
    /// A link or an image, its brackets and address included.
    Link,
    /// A heading of level 1 to 6, its `#`s included.
    Heading(u8),
    /// A block quote, its `>`s included.
    Quote,
    /// A code block, its fences included.
    CodeBlock,
    /// A table, which shows as typed: nothing in it is styled.
    Table,
    /// Syntax: the characters that format rather than show (`**`, `#`, `>`, `- `, a link's
    /// address, a fence), which the composer keeps visible and dims.
    Marker,
}

/// A stretch of Markdown source and how it looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Styled {
    /// Its byte range in the source.
    pub range: Range<usize>,
    /// How it looks.
    pub style: Style,
}

/// How `text`'s Markdown looks while it is written: each formatted stretch by its byte range in
/// `text`, outer ones first, then its syntax as [`Style::Marker`]s. Tables get nothing: they
/// show as typed.
///
/// ```
/// use matrix_core::markdown::{styles, Style, Styled};
/// assert_eq!(
///     styles("**hi**"),
///     [
///         Styled { range: 0..6, style: Style::Strong },
///         Styled { range: 0..2, style: Style::Marker },
///         Styled { range: 4..6, style: Style::Marker },
///     ]
/// );
/// ```
pub fn styles(text: &str) -> Vec<Styled> {
    // Raw HTML reads as typed, as it's sent: what follows a `<div>` line is Markdown. Read as
    // the send path reads it, and map back past the backslashes it puts before markup.
    let (typed, put) = as_sent(text);
    if put.is_empty() {
        return typed_styles(text);
    }
    typed_styles(&typed)
        .into_iter()
        .map(|styled| Styled {
            range: back(&put, styled.range.start)..back(&put, styled.range.end),
            style: styled.style,
        })
        .filter(|styled| !styled.range.is_empty())
        .collect()
}

/// [`styles`] of text whose raw HTML is escaped already.
fn typed_styles(text: &str) -> Vec<Styled> {
    let mut styled = Vec::new();
    // What shows as written, and the elements whose syntax around it is markers.
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut framed: Vec<Range<usize>> = Vec::new();
    let mut tables = 0usize;
    // Emphasis Markdown reads inside a bare web address isn't: the address is sent as typed.
    let mut parser = Parser::new_ext(text, OPTIONS).into_offset_iter();
    let events: Vec<(Event, Range<usize>)> = parser.by_ref().collect();
    // A reference's definition (`[ref]: https://x.org`) is syntax: it shows nowhere.
    for (_, definition) in parser.reference_definitions().iter() {
        let source = text.get(definition.span.clone()).unwrap_or_default();
        let end = definition.span.start + source.trim_end().len();
        styled.push(Styled { range: definition.span.start..end, style: Style::Marker });
    }
    let closes: Vec<(Range<usize>, usize)> =
        events.iter().filter_map(|(event, range)| closing(text, event, range)).collect();
    let addresses: Vec<Range<usize>> = addresses(text, &closes).collect();
    let in_address =
        |range: &Range<usize>| addresses.iter().any(|link| link.start <= range.start && range.end <= link.end);
    for (event, range) in events {
        match event {
            Event::Start(Tag::Table(_)) => {
                if tables == 0 {
                    // It shows as typed, pipes and all: none of it is a frame's syntax.
                    words.push(range.clone());
                    styled.push(Styled { range, style: Style::Table });
                }
                tables += 1;
            }
            Event::End(TagEnd::Table) => tables = tables.saturating_sub(1),
            _ if tables > 0 => {}
            Event::Start(tag) => {
                let style = match tag {
                    Tag::Strong => Style::Strong,
                    Tag::Emphasis => Style::Emphasis,
                    Tag::Strikethrough => Style::Strike,
                    Tag::Link { .. } | Tag::Image { .. } => Style::Link,
                    Tag::Heading { level, .. } => Style::Heading(level as u8),
                    Tag::BlockQuote(_) => Style::Quote,
                    Tag::CodeBlock(_) => Style::CodeBlock,
                    Tag::Item => {
                        framed.push(range);
                        continue;
                    }
                    _ => continue,
                };
                if matches!(style, Style::Strong | Style::Emphasis | Style::Strike) && in_address(&range) {
                    continue;
                }
                framed.push(range.clone());
                styled.push(Styled { range, style });
            }
            Event::Code(_) => {
                // The code between the backticks shows (over a line break too); the backticks
                // are markers.
                let source = text.get(range.clone()).unwrap_or_default();
                let ticks = source.len() - source.trim_start_matches('`').len();
                words.push(range.start + ticks..range.end.saturating_sub(ticks).max(range.start + ticks));
                framed.push(range.clone());
                styled.push(Styled { range, style: Style::Code });
            }
            Event::Text(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_) => words.push(range),
            Event::Rule => styled.push(Styled { range, style: Style::Marker }),
            _ => {}
        }
    }
    words.sort_unstable_by_key(|range| range.start);
    // Syntax touching syntax (`***`, `**_`) is each element's own: runs part where elements do.
    let mut edges: Vec<usize> = framed.iter().flat_map(|frame| [frame.start, frame.end]).collect();
    edges.sort_unstable();
    edges.dedup();
    let mut markers: Vec<Range<usize>> = framed
        .iter()
        .flat_map(|frame| unwritten(text, frame, &words))
        .flat_map(|run| {
            let from = edges.partition_point(|at| *at <= run.start);
            let to = edges.partition_point(|at| *at < run.end);
            let cuts = edges[from..to.max(from)].iter().copied();
            let starts = std::iter::once(run.start).chain(cuts.clone());
            starts.zip(cuts.chain([run.end])).map(|(start, end)| start..end).collect::<Vec<_>>()
        })
        .collect();
    markers.sort_unstable_by_key(|range| (range.start, range.end));
    markers.dedup();
    styled.extend(markers.into_iter().map(|range| Styled { range, style: Style::Marker }));
    styled
}

/// The runs of `frame` in `text` that no stretch of `words` (sorted) covers and that aren't
/// blank: an element's syntax.
fn unwritten(text: &str, frame: &Range<usize>, words: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut gaps = Vec::new();
    let mut at = frame.start;
    // Words don't overlap, so sorted by start they're sorted by end too.
    let from = words.partition_point(|word| word.end <= frame.start);
    let to = words.partition_point(|word| word.start < frame.end);
    for word in words[from..to.max(from)].iter().filter(|word| word.start < frame.end && frame.start < word.end) {
        if at < word.start {
            gaps.push(at..word.start);
        }
        at = at.max(word.end);
    }
    if at < frame.end {
        gaps.push(at..frame.end);
    }
    let mut runs = Vec::new();
    for gap in gaps {
        let Some(source) = text.get(gap.clone()) else { continue };
        let mut start = None;
        for (offset, c) in source.char_indices().chain(std::iter::once((source.len(), ' '))) {
            match (c.is_whitespace(), start) {
                (false, None) => start = Some(offset),
                (true, Some(from)) => {
                    runs.push(gap.start + from..gap.start + offset);
                    start = None;
                }
                _ => {}
            }
        }
    }
    runs
}

/// `text`'s Markdown as Matrix HTML, or `None` when it uses none (plain paragraphs only).
///
/// ```
/// use matrix_core::markdown::to_html;
/// assert_eq!(to_html("**ship** it").as_deref(), Some("<p><strong>ship</strong> it</p>"));
/// assert_eq!(to_html("just words"), None);
/// ```
pub fn to_html(text: &str) -> Option<String> {
    let (html, formatted) = render(text);
    formatted.then_some(html)
}

/// `text`'s Markdown as Matrix HTML, even plain words: for text that goes with HTML for another
/// reason (a mention in it).
///
/// ```
/// assert_eq!(matrix_core::markdown::html("just words"), "<p>just words</p>");
/// ```
pub fn html(text: &str) -> String {
    render(text).0
}

/// `text` as Matrix HTML, and whether it used Markdown. Tables keep their head (`<thead>`) and
/// body; a task list's boxes show as ☐ and ☑, which Matrix HTML has no element for.
fn render(text: &str) -> (String, bool) {
    // Raw HTML and addresses show as typed, as the timeline shows them (`html_as_typed`).
    let text = &as_typed(text, false);
    let mut html = String::new();
    let mut formatted = false;
    // Whether the table cells being written head their table, and where the code block being
    // written starts its code.
    let mut head = false;
    let mut code = None;
    // For each link or image open, whether it went as a link: one inside another goes as its
    // words, as links don't nest.
    let mut anchors: Vec<bool> = Vec::new();
    for event in Parser::new_ext(text, OPTIONS) {
        match event {
            Event::Start(ref tag @ (Tag::Link { .. } | Tag::Image { .. })) => {
                formatted = true;
                let anchor = !anchors.contains(&true);
                anchors.push(anchor);
                if anchor {
                    open(tag, &mut html);
                }
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if anchors.pop() == Some(true) {
                    html.push_str("</a>");
                }
            }
            Event::Start(tag @ Tag::CodeBlock(_)) => {
                formatted = true;
                open(&tag, &mut html);
                code = Some(html.len());
            }
            // Blank lines at a block's edges go: HTML readers drop a code block's first line
            // break, which would shift its lines.
            Event::End(TagEnd::CodeBlock) => {
                if let Some(start) = code.take() {
                    let mut lines: Vec<&str> = html[start..].trim_start_matches('\n').split('\n').collect();
                    while lines.last().is_some_and(|line| line.trim().is_empty()) {
                        lines.pop();
                    }
                    let code = lines.join("\n");
                    html.replace_range(start.., &code);
                }
                html.push_str("</code></pre>");
            }
            Event::Start(Tag::TableHead) => {
                head = true;
                html.push_str("<thead><tr>");
            }
            Event::End(TagEnd::TableHead) => {
                head = false;
                html.push_str("</tr></thead><tbody>");
            }
            Event::Start(Tag::TableCell) => html.push_str(if head { "<th>" } else { "<td>" }),
            Event::End(TagEnd::TableCell) => html.push_str(if head { "</th>" } else { "</td>" }),
            Event::Start(tag) => {
                formatted |= !matches!(tag, Tag::Paragraph | Tag::HtmlBlock);
                open(&tag, &mut html);
            }
            Event::End(tag) => close(tag, &mut html),
            Event::Code(code) => {
                formatted = true;
                html.push_str("<code>");
                escape(&code, &mut html);
                html.push_str("</code>");
            }
            Event::Text(words) | Event::Html(words) | Event::InlineHtml(words) => escape(&words, &mut html),
            Event::SoftBreak | Event::HardBreak => html.push_str("<br>"),
            Event::Rule => {
                formatted = true;
                html.push_str("<hr>");
            }
            Event::InlineMath(words) | Event::DisplayMath(words) | Event::FootnoteReference(words) => {
                escape(&words, &mut html);
            }
            Event::TaskListMarker(done) => {
                formatted = true;
                html.push_str(if done { "☑ " } else { "☐ " });
            }
        }
    }
    (html, formatted)
}

fn open(tag: &Tag<'_>, html: &mut String) {
    match tag {
        Tag::Paragraph => html.push_str("<p>"),
        Tag::Heading { level, .. } => html.push_str(&format!("<{level}>")),
        Tag::BlockQuote(_) => html.push_str("<blockquote>"),
        Tag::CodeBlock(kind) => {
            html.push_str("<pre><code");
            if let CodeBlockKind::Fenced(language) = kind
                && let Some(language) = language.split_whitespace().next()
            {
                html.push_str(" class=\"language-");
                escape(language, html);
                html.push('"');
            }
            html.push('>');
        }
        Tag::List(Some(1)) => html.push_str("<ol>"),
        Tag::List(Some(start)) => html.push_str(&format!("<ol start=\"{start}\">")),
        Tag::List(None) => html.push_str("<ul>"),
        Tag::Item => html.push_str("<li>"),
        Tag::Emphasis => html.push_str("<em>"),
        Tag::Strong => html.push_str("<strong>"),
        Tag::Strikethrough => html.push_str("<del>"),
        Tag::Table(_) => html.push_str("<table>"),
        Tag::TableRow => html.push_str("<tr>"),
        // An image shows as a link to it, its words the description.
        Tag::Link { link_type, dest_url, .. } | Tag::Image { link_type, dest_url, .. } => {
            html.push_str("<a href=\"");
            if matches!(link_type, LinkType::Email) {
                html.push_str("mailto:");
            }
            escape(dest_url, html);
            html.push_str("\">");
        }
        _ => {}
    }
}

fn close(tag: TagEnd, html: &mut String) {
    match tag {
        TagEnd::Paragraph => html.push_str("</p>"),
        TagEnd::Heading(level) => html.push_str(&format!("</{level}>")),
        TagEnd::BlockQuote(_) => html.push_str("</blockquote>"),
        TagEnd::List(true) => html.push_str("</ol>"),
        TagEnd::List(false) => html.push_str("</ul>"),
        TagEnd::Item => html.push_str("</li>"),
        TagEnd::Emphasis => html.push_str("</em>"),
        TagEnd::Strong => html.push_str("</strong>"),
        TagEnd::Strikethrough => html.push_str("</del>"),
        TagEnd::Table => html.push_str("</tbody></table>"),
        TagEnd::TableRow => html.push_str("</tr>"),
        TagEnd::Link | TagEnd::Image => html.push_str("</a>"),
        _ => {}
    }
}

fn escape(text: &str, html: &mut String) {
    for c in text.chars() {
        match c {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            c => html.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Style, Styled, html_as_typed, is_formatted, styles, to_html};

    #[test]
    fn a_blank_line_after_a_quoted_fence_should_be_outside_it() {
        assert_eq!(super::fences("> ```\n> x\n\n"), [super::Fence { open: 0, close: Some(2) }]);
    }

    #[test]
    fn a_tab_before_a_quotes_marker_should_keep_its_fence_open() {
        assert_eq!(super::fences("> ```\n> x\n\t> "), [super::Fence { open: 0, close: None }]);
    }

    #[test]
    fn a_last_line_without_its_quotes_should_be_past_a_quoted_fence() {
        for text in [
            "> ```\n> x\n",
            "> > ```\n> > x\n> ",
            "> - ```\n>   x\n\n",
            "> ```\n> x\n    > ",
            "> > ```\n> > x\n>     >",
        ] {
            assert_eq!(super::fences(text), [super::Fence { open: 0, close: Some(2) }], "{text:?}");
        }
    }

    #[test]
    fn inline_code_over_a_line_break_should_show_its_words() {
        let marked: Vec<_> = styles("`x\ny`").into_iter().filter(|styled| styled.style == Style::Marker).collect();
        assert_eq!(marked.iter().map(|styled| styled.range.clone()).collect::<Vec<_>>(), [0..1, 4..5]);
    }

    #[test]
    fn a_table_in_a_quote_should_show_its_cells_as_typed() {
        let text = "> | a |\n> | - |";
        let cell = text.find('a').unwrap_or_default();
        let marked = styles(text).into_iter().filter(|styled| styled.style == Style::Marker);
        assert!(!marked.into_iter().any(|styled| styled.range.contains(&cell)));
    }

    fn styled(text: &str, style: Style) -> Vec<&str> {
        styles(text).into_iter().filter(|s| s.style == style).map(|s| &text[s.range]).collect()
    }

    #[test]
    fn an_address_with_underscores_should_not_count_as_markdown() {
        assert!(!is_formatted("see https://x.org/src/__tests__/app_test_.ts"));
        assert!(styles("https://x.org/__init__").iter().all(|s| s.style != Style::Strong));
    }

    #[test]
    fn strong_words_ending_in_an_address_should_stay_strong() {
        assert_eq!(
            to_html("**See https://x.org/a_b**").as_deref(),
            Some("<p><strong>See https://x.org/a_b</strong></p>")
        );
    }

    #[test]
    fn emphasis_nested_around_an_address_should_stay_formatted() {
        for (text, html) in [
            ("***see https://x.org/a***", "<p><em><strong>see https://x.org/a</strong></em></p>"),
            ("**bold *and https://x.org/a***", "<p><strong>bold <em>and https://x.org/a</em></strong></p>"),
            ("~~**gone https://x.org/a**~~", "<p><del><strong>gone https://x.org/a</strong></del></p>"),
        ] {
            assert_eq!(to_html(text).as_deref(), Some(html), "{text}");
        }
    }

    #[test]
    fn an_address_opening_strong_words_should_stay_as_typed() {
        assert_eq!(
            to_html("**https://x.org/__tests__/run**").as_deref(),
            Some("<p><strong>https://x.org/__tests__/run</strong></p>")
        );
    }

    #[test]
    fn a_linked_image_should_link_to_its_outer_address() {
        assert_eq!(
            to_html("[![cat](https://img.org/cat.png)](https://outer.org)").as_deref(),
            Some("<p><a href=\"https://outer.org\">cat</a></p>")
        );
    }

    #[test]
    fn typed_html_lines_should_go_as_typed_lines() {
        let html = to_html("see `a`\n\n<config>\n  <a>1</a>\n</config>").unwrap_or_default();
        assert!(html.ends_with("<p>&lt;config&gt;<br>&lt;a&gt;1&lt;/a&gt;<br>&lt;/config&gt;</p>"), "{html}");
    }

    #[test]
    fn syntax_touching_syntax_should_belong_to_each_element() {
        assert_eq!(styled("**bold *both***", Style::Marker), ["**", "*", "*", "**"]);
    }

    #[test]
    fn a_mention_links_words_should_end_before_its_title() {
        let text = "[Ada](https://matrix.to/#/@ada:x.org \"a](b\")";
        assert_eq!(super::mentions(text), [(1..4, "@ada:x.org".to_owned())]);
    }

    #[test]
    fn code_opening_a_quote_should_open_the_text() {
        assert_eq!(super::opening_code("> ```rust\n> a\n> ```").as_deref(), Some("rust"));
    }

    #[test]
    fn code_in_typed_html_should_keep_its_words() {
        assert_eq!(
            to_html("<p>Use `Vec<T>` here</p>").as_deref(),
            Some("<p>&lt;p&gt;Use <code>Vec&lt;T&gt;</code> here&lt;/p&gt;</p>")
        );
    }

    #[test]
    fn an_image_in_a_plain_body_should_show_as_the_link_it_is_sent_as() {
        let text = "see ![diagram](https://img.org/d.png)";
        let shown = super::html(&html_as_typed(text));
        assert_eq!(shown, super::html(text), "{shown}");
        assert!(!shown.contains('!'), "{shown}");
    }

    #[test]
    fn a_last_line_of_pipes_in_a_plain_body_should_show_as_typed() {
        let text = "**Status**\n\n| job 1 | pending |";
        assert_eq!(html_as_typed(text), "**Status**\n\n\\| job 1 | pending |");
        assert_eq!(super::html(&html_as_typed(text)), super::html(text));
        let table = "| a | b |\n| - | - |\n| 1 | 2 |";
        assert_eq!(html_as_typed(table), table);
    }

    #[test]
    fn numbers_going_on_a_plain_bodys_paragraph_should_show_as_typed() {
        let text = "**Termine**\n2. Dezember\n7. Dezember";
        assert_eq!(html_as_typed(text), "**Termine**\n2\\. Dezember\n7\\. Dezember");
        assert_eq!(super::html(&html_as_typed(text)), super::html(text));
        assert_eq!(html_as_typed("intro\n1. first\n2. second"), "intro\n1. first\n2. second");
    }

    #[test]
    fn an_exclamation_mark_before_an_image_in_a_plain_body_should_stay() {
        for text in ["wow!![cat](https://img.org/cat)", "wow\\\\!![cat](https://img.org/cat)"] {
            assert_eq!(super::html(&html_as_typed(text)), super::html(text), "{text}");
        }
    }

    #[test]
    fn a_linked_image_in_a_plain_body_should_show_as_its_link() {
        assert_eq!(html_as_typed("[![cat](https://img.org/cat)](https://docs.org)"), "[cat](https://docs.org)");
    }

    #[test]
    fn a_linked_images_words_should_stay_words() {
        assert_eq!(
            html_as_typed("[![<https://x.org/foo>](https://x.org/i)](https://x.org/)"),
            "[https\\:\\/\\/x\\.org\\/foo](https://x.org/)"
        );
    }

    #[test]
    fn an_address_after_a_typed_html_line_should_stay_as_typed() {
        let text = "<div>\nhttps://x.org/src/__tests__/file?a=1&copy=2\n**done**";
        let html = to_html(text).unwrap_or_default();
        assert!(html.contains("https://x.org/src/__tests__/file?a=1&amp;copy=2"), "{html}");
        assert!(html.contains("<strong>done</strong>"), "{html}");
        assert!(html_as_typed(text).contains("https://x.org/src/\\_\\_tests\\_\\_/file?a=1\\&copy=2"));
        let done = text.find("**done**").unwrap_or_default();
        assert!(styles(text).iter().all(|styled| styled.range.start >= done || styled.style != Style::Strong));
    }

    #[test]
    fn a_linked_images_words_should_keep_their_line_breaks() {
        assert_eq!(
            html_as_typed("[![overview\nchart](https://x.org/i)](https://x.org/)"),
            "[overview\nchart](https://x.org/)"
        );
    }

    #[test]
    fn an_address_below_a_typed_html_line_should_need_its_escapes() {
        let text = "<div>\nhttps://x.org/__a__";
        let at = text.find("__").unwrap_or_default();
        assert_eq!(super::address_escapes(text), [at, at + 1, at + 3, at + 4]);
    }

    #[test]
    fn an_escape_below_a_typed_html_line_should_count() {
        assert!(super::has_escapes("<div>\n\\*literal\\*"));
        assert!(!super::has_escapes("<alice> hi \\o/"));
    }

    #[test]
    fn a_backslash_line_break_should_count_as_an_escape() {
        assert!(super::has_escapes("alpha\\\nbeta"));
    }

    #[test]
    fn markdown_after_a_typed_html_line_should_count_as_formatting() {
        assert!(is_formatted("<div>\n**done**"));
    }

    #[test]
    fn a_long_typed_html_list_should_go_as_typed() {
        let text = format!("<ul>\n{}</ul>", "<li>item</li>\n".repeat(20));
        let html = super::html(&text);
        assert_eq!(html.matches("&lt;li&gt;").count(), 20, "{html}");
        assert!(!html.contains("<li"), "{html}");
        let typed = html_as_typed(&text);
        assert_eq!(typed.matches("\\<").count(), typed.matches('<').count(), "{typed}");
    }

    #[test]
    fn code_in_a_typed_html_block_should_keep_its_tags() {
        let html = super::html("<div>\n```\n<b>\n```\n</div>");
        assert_eq!(html, "<p>&lt;div&gt;</p><pre><code>&lt;b&gt;</code></pre><p>&lt;/div&gt;</p>");
    }

    #[test]
    fn a_link_inside_a_link_should_go_as_its_words() {
        assert_eq!(
            to_html("[a <https://x.org> b](https://y.org)").as_deref(),
            Some("<p><a href=\"https://y.org\">a https://x.org b</a></p>")
        );
    }

    #[test]
    fn an_address_after_punctuation_should_stay_as_typed() {
        assert_eq!(
            to_html("(**https://x.org/__a__**)").as_deref(),
            Some("<p>(<strong>https://x.org/__a__</strong>)</p>")
        );
    }

    #[test]
    fn a_fence_indented_into_the_code_should_not_close_it() {
        assert_eq!(super::fences("```\nx\n    ```"), [super::Fence { open: 0, close: None }]);
        assert_eq!(super::fences("- ```\n  x\n  ```"), [super::Fence { open: 0, close: Some(2) }]);
    }

    #[test]
    fn a_blank_last_line_should_not_close_a_fence() {
        for text in ["```\ncode\n   ", "```\n   ", "> ```\n> x\n> ", "> ```\n> x\n>", "- ```\n  x\n  "] {
            assert_eq!(super::fences(text), [super::Fence { open: 0, close: None }], "{text:?}");
        }
        assert_eq!(super::fences("> ~~~\n> x\n> ~~~"), [super::Fence { open: 0, close: Some(2) }]);
    }

    #[test]
    fn a_references_definition_should_be_syntax() {
        assert!(styled("[a][r]\n\n[r]: https://x.org", Style::Marker).contains(&"[r]: https://x.org"));
    }

    #[test]
    fn an_entity_in_an_address_should_stay_as_typed() {
        assert_eq!(html_as_typed("https://x.org/?a=1&copy=2"), "https://x.org/?a=1\\&copy=2");
    }

    #[test]
    fn an_escaped_underscore_in_an_address_should_not_be_escaped_twice() {
        assert_eq!(html_as_typed("https://x.org/a\\_b_c"), "https://x.org/a\\_b\\_c");
    }

    #[test]
    fn a_code_blocks_last_line_should_keep_its_spaces() {
        assert_eq!(to_html("```\na  \nb  \n\n```").as_deref(), Some("<pre><code>a  \nb  </code></pre>"));
    }

    #[test]
    fn a_destination_should_read_back_as_its_address() {
        for url in [
            "https://x.org/a",
            "https://en.wikipedia.org/wiki/Rust_(language)",
            "https://x.org/?a&copy;=1&b=2",
            "https://x.org/a b\\c<d>",
            "https://x.org/a)b(",
        ] {
            let markdown = format!("[x]({})", super::destination(url));
            let read = pulldown_cmark::Parser::new(&markdown).find_map(|event| match event {
                pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link { dest_url, .. }) => {
                    Some(dest_url.into_string())
                }
                _ => None,
            });
            assert_eq!(read.as_deref(), Some(url), "{markdown}");
        }
    }

    #[test]
    fn a_table_should_count_as_markdown() {
        assert!(is_formatted("| a | b |\n|---|---|\n| 1 | 2 |"));
    }

    #[test]
    fn markdown_after_a_typed_html_line_should_be_styled_as_sent() {
        assert_eq!(styled("<div>\n**bold**", Style::Strong), ["**bold**"]);
        assert_eq!(styled("<sigh>\n```\n<b>\n```", Style::CodeBlock), ["```\n<b>\n```"]);
        assert_eq!(styled("a <b>**x**</b>", Style::Marker), ["**", "**"]);
    }

    #[test]
    fn a_block_of_raw_html_should_show_as_typed() {
        assert_eq!(super::html_as_typed("<div>\nhi\n</div>"), "\\<div>\nhi\n\\</div>");
    }

    #[test]
    fn a_table_should_become_matrix_html() {
        assert_eq!(
            to_html("| a | b |\n|---|---|\n| 1 | **2** |").as_deref(),
            Some(
                "<table><thead><tr><th>a</th><th>b</th></tr></thead>\
                 <tbody><tr><td>1</td><td><strong>2</strong></td></tr></tbody></table>"
            )
        );
    }

    #[test]
    fn a_task_list_should_show_its_boxes() {
        assert_eq!(to_html("- [ ] milk\n- [x] eggs").as_deref(), Some("<ul><li>☐ milk</li><li>☑ eggs</li></ul>"));
    }

    #[test]
    fn a_task_list_should_count_as_markdown() {
        assert!(is_formatted("- [ ] milk"));
    }

    #[test]
    fn plain_words_and_bare_addresses_should_not_count_as_markdown() {
        assert!(!is_formatted("meet at 5 * 3, see https://matrix.org\n\nsnake_case_names"));
    }

    #[test]
    fn strong_words_should_be_styled_with_their_stars_as_markers() {
        assert_eq!(styled("a **big** deal", Style::Strong), ["**big**"]);
        assert_eq!(styled("a **big** deal", Style::Marker), ["**", "**"]);
    }

    #[test]
    fn a_list_item_started_under_a_line_should_not_make_the_line_a_heading() {
        for typed in ["Test message\n-", "Test message\n- ", "> Test message\n> -"] {
            assert!(!styles(typed).iter().any(|styled| matches!(styled.style, Style::Heading(_))), "{typed:?}");
            assert!(!to_html(typed).is_some_and(|html| html.contains("<h2>")), "{typed:?}");
        }
    }

    #[test]
    fn a_line_underlined_with_dashes_should_still_be_a_heading() {
        assert_eq!(to_html("Notes\n---").as_deref(), Some("<h2>Notes</h2>"));
    }

    #[test]
    fn a_heading_should_keep_its_level_and_mark_its_hashes() {
        let found = styles("## Notes");
        assert!(found.contains(&Styled { range: 0..8, style: Style::Heading(2) }));
        assert!(found.contains(&Styled { range: 0..2, style: Style::Marker }));
    }

    #[test]
    fn a_link_should_mark_its_brackets_and_address() {
        assert_eq!(styled("[docs](https://x.org)", Style::Marker), ["[", "](https://x.org)"]);
    }

    #[test]
    fn inline_code_should_mark_only_its_backticks() {
        assert_eq!(styled("run `make`", Style::Code), ["`make`"]);
        assert_eq!(styled("run `make`", Style::Marker), ["`", "`"]);
    }

    #[test]
    fn a_fenced_block_should_mark_its_fences_but_not_its_code() {
        let text = "```rust\nlet a = 1;\n```";
        assert_eq!(styled(text, Style::CodeBlock), [text]);
        assert_eq!(styled(text, Style::Marker), ["```rust", "```"]);
    }

    #[test]
    fn list_and_quote_syntax_should_be_markers() {
        assert_eq!(styled("- one\n> two", Style::Marker), ["-", ">"]);
    }

    #[test]
    fn a_table_should_get_no_preview() {
        assert_eq!(styles("| **a** | b |\n|---|---|\n| 1 | 2 |"), [Styled { range: 0..33, style: Style::Table }]);
    }

    #[test]
    fn plain_text_should_get_no_styles() {
        assert_eq!(styles("just words, 5 * 3"), []);
    }

    #[test]
    fn plain_paragraphs_should_stay_plain() {
        assert_eq!(to_html("Hello\n\nSee you at 5 * 3 = 15"), None);
    }

    #[test]
    fn words_inside_a_word_should_not_turn_italic() {
        assert_eq!(to_html("call snake_case_names"), None);
    }

    #[test]
    fn links_should_become_anchors() {
        assert_eq!(
            to_html("[Github](https://github.com/x) | [Office](https://bbb.example/join)").as_deref(),
            Some(
                "<p><a href=\"https://github.com/x\">Github</a> | <a href=\"https://bbb.example/join\">Office</a></p>"
            )
        );
    }

    #[test]
    fn line_breaks_should_stay_line_breaks() {
        assert_eq!(to_html("**one**\ntwo").as_deref(), Some("<p><strong>one</strong><br>two</p>"));
    }

    #[test]
    fn raw_html_should_show_as_typed() {
        assert_eq!(
            to_html("*hi* <img src=x onerror=alert(1)>").as_deref(),
            Some("<p><em>hi</em> &lt;img src=x onerror=alert(1)&gt;</p>")
        );
    }

    #[test]
    fn inline_code_should_keep_its_markdown_literal() {
        assert_eq!(to_html("run `**not bold**`").as_deref(), Some("<p>run <code>**not bold**</code></p>"));
    }

    #[test]
    fn a_fenced_block_should_become_code_without_its_last_line_break() {
        assert_eq!(
            to_html("```rust\nfn main() {}\n```").as_deref(),
            Some("<pre><code class=\"language-rust\">fn main() {}</code></pre>")
        );
    }

    #[test]
    fn a_heading_should_keep_its_level() {
        assert_eq!(to_html("## Notes").as_deref(), Some("<h2>Notes</h2>"));
    }

    #[test]
    fn lists_should_keep_their_items() {
        assert_eq!(to_html("- one\n- two").as_deref(), Some("<ul><li>one</li><li>two</li></ul>"));
    }

    #[test]
    fn strikethrough_should_become_deleted_text() {
        assert_eq!(to_html("~~old~~ new").as_deref(), Some("<p><del>old</del> new</p>"));
    }

    #[test]
    fn an_image_should_become_a_link_to_it() {
        assert_eq!(
            to_html("![logo](https://x.org/logo.png)").as_deref(),
            Some("<p><a href=\"https://x.org/logo.png\">logo</a></p>")
        );
    }

    #[test]
    fn an_email_autolink_should_mail_its_address() {
        assert_eq!(to_html("<ada@x.org>").as_deref(), Some("<p><a href=\"mailto:ada@x.org\">ada@x.org</a></p>"));
    }
}
