//! Read-only message formatting. Selectable text keeps link hit testing and text selection
//! without making a received message a text field.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use rune::{
    Block, Color, Cursor, El, InlineImage, Link, Mark, PillStyle, Span, TextEdit, TextStyle, col, el, row, text,
};

use super::theme::{Palette, font};
use crate::i18n::t;
use crate::state::{
    HASHTAG_LINK, MediaCache, NameFormat, PlacedCode, RichText, SPOILER_LINK, State, mention_name, place_code,
};

/// What a message's text needs besides its words: whose it is, who reads it, which spoilers
/// they revealed, and the custom emoji's pictures.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    /// The message's event ID: its spoilers' link ids carry it.
    pub event_id: &'a str,
    /// The reader's own user ID: their mentions stand out.
    pub me: &'a str,
    pub revealed: &'a HashSet<String>,
    pub media: &'a MediaCache,
    /// Whether its custom emoji show as pictures: not while the account keeps the message's
    /// media back (ADR 0011), when they read as their short codes.
    pub pictures: bool,
    /// How people's names in mentions show.
    pub names: &'a NameFormat,
    /// The code block whose copy button says it copied, by its key.
    pub copied_code: Option<&'a str>,
}

/// How far beside a message's text a press still lands on the text: a click or drag that
/// starts just left or right of the words selects them rather than opening the thread. Less
/// than the gap to the sender's picture and the readers' column, which keep their own presses.
pub(super) const REACH: f32 = 8.0;

/// Widens a message text's press target by [`REACH`] on each side without moving its words.
pub fn reach(text: El) -> El {
    text.px(REACH).mx(-REACH)
}

/// How formatted text fits its place: wrapping as a message's body does, or one line cut short.
#[derive(Clone, Copy)]
enum Fit {
    /// Body text in `color`, wrapping.
    Wrap(Color),
    /// One line in `style` and `color`, ending in "…" when longer than its room.
    Line(TextStyle, Color),
}

/// Whether formatted text is a selection of its own or joins the selection group around it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    /// A drag stays within the text, and Cmd+A selects all of it.
    Own,
    /// A drag carries on into the texts beside it: a timeline's other messages.
    Joined,
}

pub fn formatted(key: &str, rich: &RichText, look: Look<'_>, p: &Palette) -> El {
    formatted_in(key, rich, look, p.text, p)
}

/// [`formatted`] text that joins the selection group around it rather than being one of its
/// own: a timeline's, so a drag selects across messages.
pub fn formatted_joined(key: &str, rich: &RichText, look: Look<'_>, p: &Palette) -> El {
    build(key, rich, look, p.text, Selection::Joined, p)
}

/// [`formatted`] text whose plain words take `color`. Words written in Markdown
/// ([`RichText::markdown`]) are drawn from it, by rune-kit's renderer.
pub fn formatted_in(key: &str, rich: &RichText, look: Look<'_>, color: Color, p: &Palette) -> El {
    build(key, rich, look, color, Selection::Own, p)
}

fn build(key: &str, rich: &RichText, look: Look<'_>, color: Color, selection: Selection, p: &Palette) -> El {
    if let Some(source) = &rich.markdown {
        return markdown(key, source, &rich.edit, look, color, selection, p);
    }
    let edit = &rich.edit;
    let fit = Fit::Wrap(color);
    let mut body = col().key(key.to_owned()).w_full().selection_group(selection == Selection::Own);
    let placed = place_code(edit, &rich.code);
    let mut colors_by_line = code_colors(rich, &placed, p);
    // The code block being gathered: which one it is (its place, or none for code no block was
    // placed on), where it starts, its lines' elements and its code.
    let mut code: Option<(Option<usize>, usize, Vec<El>, String)> = None;
    let finish = |code: Option<(Option<usize>, usize, Vec<El>, String)>| {
        code.map(|(place, start, lines, words)| {
            let language = place.and_then(|place| placed.get(place)).and_then(|code| code.language);
            code_block(key, start, language, lines, words, look.copied_code, p)
        })
    };
    let mut paragraphs = edit.paragraphs().into_iter().peekable();
    let mut numbers = [0usize; 4];
    while let Some(paragraph) = paragraphs.next() {
        let mut range = paragraph.range;
        while paragraphs.peek().is_some_and(|next| next.soft_break) {
            if let Some(next) = paragraphs.next() {
                range.end = next.range.end;
            }
        }
        let block = paragraph.block;
        let line_key = format!("{key}-{}", range.start);
        let place = placed.iter().position(|code| code.first <= paragraph.index && paragraph.index <= code.last);
        // A blank line Rune put between placed blocks belongs to neither: an ordinary line.
        let block =
            if block == Block::Code && !placed.is_empty() && place.is_none() { Block::Paragraph } else { block };
        if block == Block::Code {
            let colors = colors_by_line.remove(&range.start).unwrap_or_default();
            let line =
                row().w_full().px(8.0).child(inline(&line_key, edit, range.clone(), block, colors, look, fit, p));
            match &mut code {
                Some((from, _, lines, words)) if *from == place => {
                    lines.push(line);
                    words.push('\n');
                    words.push_str(&edit.text[range]);
                }
                _ => {
                    body = body.children(finish(code.take()));
                    code = Some((place, range.start, vec![line], edit.text[range].to_owned()));
                }
            }
            continue;
        }
        body = body.children(finish(code.take()));
        let content = inline(&line_key, edit, range, block, Vec::new(), look, fit, p);
        let paragraph = match block {
            Block::Bullet(level) | Block::Numbered(level) => {
                let level = usize::from(level).min(numbers.len() - 1);
                numbers[level + 1..].fill(0);
                let marker = if matches!(block, Block::Numbered(_)) {
                    numbers[level] += 1;
                    format!("{}.", numbers[level])
                } else {
                    numbers[level] = 0;
                    ["•", "◦", "▪"][level.min(2)].to_owned()
                };
                row()
                    .w_full()
                    .pl(level as f32 * 20.0)
                    .gap(6.0)
                    .child(text(marker.clone()).font(font::BODY).color(p.text_muted).w(20.0))
                    .child(content.copy_prefix(format!("{marker} ")))
            }
            Block::Quote => row().w_full().pl(12.0).border_sides([0.0, 0.0, 0.0, 3.0], p.divider).child(content),
            Block::Rule => {
                numbers.fill(0);
                row().w_full().py(6.0).child(row().w_full().h(1.0).fill(p.divider))
            }
            Block::Paragraph | Block::Heading(_) | Block::Code => {
                numbers.fill(0);
                content
            }
        };
        body = body.child(paragraph);
    }
    body.children(finish(code))
}

/// A code block: a header naming its language with a button copying its code, then its lines.
/// `copied` names the block whose button says it copied.
fn code_block(
    key: &str,
    start: usize,
    language: Option<&str>,
    lines: Vec<El>,
    code: String,
    copied: Option<&str>,
    p: &Palette,
) -> El {
    let key = format!("{key}-code-{start}");
    let copied = copied == Some(key.as_str());
    code_card(&key, language, code, col().w_full().py(6.0).children(lines), start == 0, copied, p)
}

/// A code block's card: its header ([`code_header`]) over `lines`, outlined. One that `opens` the
/// message starts below the reach of the message's hover toolbar
/// ([`super::timeline::TOOLBAR_OVERLAP`]), which would cover its header's copy button. Its button
/// says it `copied` a moment after a press.
fn code_card(key: &str, language: Option<&str>, code: String, lines: El, opens: bool, copied: bool, p: &Palette) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .mt(if opens { super::timeline::TOOLBAR_OVERLAP } else { 0.0 })
        .fill(p.surface)
        .border(1.0, p.divider)
        .radius(6.0)
        .clip_rounded(6.0)
        .child(code_header(key, language, code, copied, p))
        .child(lines)
}

/// A code block's header: its language (or "Code") on the left, a button that copies its code on
/// the right, showing a tick a moment once it has (rune-kit's `CopyButton`).
fn code_header(key: &str, language: Option<&str>, code: String, copied: bool, p: &Palette) -> El {
    let copy = copy_button(key, code, copied, p).key(format!("{key}-copy"));
    let language = language.filter(|language| !language.is_empty()).unwrap_or(t!("message.code"));
    row()
        .key(format!("{key}-header"))
        .w_full()
        .h(30.0)
        .pl(10.0)
        .pr(4.0)
        .gap(2.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.divider)
        .child(text(language.to_owned()).font(font::META).color(p.text_muted).min_w(0.0).truncate().grow(1.0))
        .child(copy)
}

/// The code block `key`'s copy button, as the app's other icon buttons look
/// ([`super::components::icon_button`]): a copy glyph, a tick in the palette's success colour
/// while it says it `copied`.
fn copy_button(key: &str, code: String, copied: bool, p: &Palette) -> El {
    use rune_kit::{ControlSize, CopyButton, IconButtonMetrics, IconButtonVariant, Kit};
    thread_local! {
        static KIT: std::cell::RefCell<Kit> = std::cell::RefCell::new({
            let mut kit = Kit::neutral(true);
            let mut metrics = IconButtonMetrics::kit(&kit);
            metrics.large = IconButtonMetrics { size: 28.0, radius: 6.0, icon: 18.0 };
            kit.metrics.icon_button = Some(metrics);
            kit
        });
    }
    let key = key.to_owned();
    KIT.with_borrow_mut(|kit| {
        kit.dark = p.dark;
        kit.c.text_base = p.text_muted;
        kit.c.border_focus = p.accent;
        kit.c.hover = p.hover.alpha(p.hover.a * 2.0);
        kit.c.pressed = p.hover.alpha(p.hover.a * 3.0);
        CopyButton::new(code)
            .label(t!("actions.copy_code"))
            .copied_label(t!("actions.code_copied"))
            .icon(&super::icons::COPY)
            .copied_icon(&super::icons::CHECK)
            .copied_color(p.success)
            .icon_variant(IconButtonVariant::Ghost)
            .control_size(ControlSize::Large)
            .copied(copied)
            .on_copy(move |s: &mut State, tx: &mut rune::Tx| s.code_copied(&key, tx))
            .build(kit)
            .cursor(Cursor::Pointer)
    })
}

/// Words written in Markdown, drawn by rune-kit's renderer: headings, lists, quotes, tables,
/// task lists and code blocks in their language, each block with its header ([`code_header`]).
/// Line breaks stay line breaks, as typed in chat. Links open as the app opens them; mentions
/// (matrix.to links to a person or room) draw as chips, the reader's own filled, as pills do;
/// custom emoji (`edit`'s pills) show their pictures.
fn markdown(
    key: &str,
    source: &str,
    edit: &TextEdit,
    look: Look<'_>,
    color: Color,
    selection: Selection,
    p: &Palette,
) -> El {
    let style = markdown_style(color, p);
    let (me, palette, frame_key) = (look.me.to_owned(), *p, key.to_owned());
    let source = rules_as_code(diagrams_as_code(hashtags_as_links(named_mentions(source, look.names))));
    // Blocks keyed by where they start, as the classic layout keys its lines.
    let blocks: Vec<_> =
        matrix_core::markdown::block_starts(&source).into_iter().map(|at| (at, format!("{key}-{at}"))).collect();
    // A block opening the message, a diff or other code, keeps clear of the hover toolbar.
    let is_diff = |language: &str| matches!(language, "diff" | "patch");
    let opening = matrix_core::markdown::opening_code(&source);
    let opens_with_diff = opening.as_deref().is_some_and(is_diff);
    let opens_with_code = opening.is_some() && !opens_with_diff;
    let diff_key = key.to_owned();
    let (shown_copied, diff_copied) = (look.copied_code.map(str::to_owned), look.copied_code.map(str::to_owned));
    // The renderer counts diffs apart from other code: each is labelled with its own language.
    let diffs: Vec<String> = matrix_core::markdown::fence_languages(&source)
        .into_iter()
        .map(|(_, language)| language)
        .filter(|language| is_diff(language))
        .collect();
    let mut document = rune_kit::Markdown::new(source)
        .block_keys(blocks)
        .selectable(true)
        .hard_breaks(true)
        .wrap_anywhere(true)
        // Only addresses a link may lead to are links: never the app's own (a spoiler's), which
        // a sender could otherwise write to uncover a spoiler for the reader. Others read as
        // their words, with no hand, press or Tab stop.
        .link_targets(|url| url.starts_with(HASHTAG_LINK) || link_target(url).is_some())
        .on_link_tx(|s: &mut State, url, tx| {
            if let Some(tag) = url.strip_prefix(HASHTAG_LINK) {
                s.search_hashtag(tag);
            } else if let Some(url) = link_target(url) {
                s.open_link(&url, tx);
            }
        })
        .link_style(move |url| mention_look(url, &me, &palette))
        .code_frame(move |card, frame| {
            // Only the empty blocks breaks become: a sender's code in this language stays code.
            if frame.language == Some(RULE) && frame.source.is_empty() {
                return rule(format!("{frame_key}-rule-{}", frame.index), &palette);
            }
            let key = format!("{frame_key}-code-{}", frame.index);
            // The renderer keys the frame as its block: the card inside keeps its own key.
            let opens = opens_with_code && frame.index == 0;
            let language = frame.language.map(|language| language.trim_end_matches(DIAGRAM));
            let copied = shown_copied.as_deref() == Some(key.as_str());
            col().w_full().child(code_card(&key, language, frame.source.to_owned(), card, opens, copied, &palette))
        })
        .diff_frame(move |card, frame| {
            let key = format!("{diff_key}-diff-{}", frame.index);
            let opens = opens_with_diff && frame.index == 0;
            let language = diffs.get(frame.index).map_or("diff", String::as_str);
            let copied = diff_copied.as_deref() == Some(key.as_str());
            let code = frame.source.to_owned();
            col().w_full().child(code_card(&key, Some(language), code, card, opens, copied, &palette))
        });
    let pictures = custom_emoji(edit, look);
    if !pictures.is_empty() {
        document = document.emoji(move |name| pictures.get(name).cloned());
    }
    reach(
        col()
            .key(key.to_owned())
            .w_full()
            .cursor(Cursor::Text)
            .on_press(|_: &mut State| {})
            // The renderer makes the document a selection group; a joined one leaves it to the
            // group around it, which copies as this one does.
            .child(document.render(&style).selection_group(selection == Selection::Own).selection_copy(copied)),
    )
}

/// What pads a chip's words inside its link (a word joiner, then a narrow no-break space):
/// unlike the chip's painted padding, it takes room in the line, so the words breathe and
/// neighbouring chips stay apart. rune-kit pads inline code that way, but not links. The word
/// joiner marks the padding as the chip's, so copying leaves it out ([`copied`]).
const CHIP_PAD: &str = "\u{2060}\u{202f}";
/// What ends a chip's words: their padding, then a word joiner, which isn't whitespace, so the
/// padding stays where a block's trailing whitespace is trimmed.
const CHIP_END: &str = "\u{202f}\u{2060}";

/// What copying a selection of message text puts on the clipboard (`El::selection_copy`): its
/// words without their chips' padding ([`CHIP_PAD`]), or `None` for the words as drawn when they
/// hold no chip.
pub fn copied(selection: &rune::TextSelection) -> Option<String> {
    let text = selection.text();
    (text.contains(CHIP_PAD) || text.contains(CHIP_END)).then(|| text.replace(CHIP_PAD, "").replace(CHIP_END, ""))
}

/// `source` with each mention (a matrix.to link, as [`matrix_core::html::to_markdown`] writes
/// it: `[words](https://matrix.to/#/@id)`) padded as a chip ([`CHIP_PAD`]), a person named as
/// the reader's name format names people ([`mention_name`]), as mention pills are.
fn named_mentions<'a>(source: &'a str, names: &NameFormat) -> std::borrow::Cow<'a, str> {
    let mentions = matrix_core::markdown::mentions(source);
    if mentions.is_empty() {
        return std::borrow::Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len() + mentions.len() * 8);
    let mut at = 0;
    for (words, id) in mentions {
        out.push_str(&source[at..words.start]);
        out.push_str(CHIP_PAD);
        let written = &source[words.clone()];
        // A person shows in the reader's name format; a room as written.
        let plain = unescaped(written);
        let renamed = match id.starts_with('@').then(|| mention_name(&plain, &id, names)) {
            Some(std::borrow::Cow::Owned(name)) => Some(name),
            _ => None,
        };
        match renamed {
            Some(name) => {
                for c in name.chars() {
                    if c.is_ascii_punctuation() {
                        out.push('\\');
                    }
                    out.push(c);
                }
            }
            None => out.push_str(written),
        }
        out.push_str(CHIP_END);
        at = words.end;
    }
    out.push_str(&source[at..]);
    std::borrow::Cow::Owned(out)
}

/// `source` with each hashtag Markdown shows as words written as a link to its search
/// ([`HASHTAG_LINK`]), so the renderer draws and presses it as one.
fn hashtags_as_links(source: std::borrow::Cow<'_, str>) -> std::borrow::Cow<'_, str> {
    let tags = matrix_core::markdown::hashtags(&source);
    if tags.is_empty() {
        return source;
    }
    let mut out = String::with_capacity(source.len() + tags.len() * 32);
    let mut at = 0;
    for found in tags {
        out.push_str(&source[at..found.range.start]);
        let words = &source[found.range.clone()];
        out.push_str(&format!("[{CHIP_PAD}{words}{CHIP_END}](<{}>)", crate::state::hashtag_link(&found.tag)));
        at = found.range.end;
    }
    out.push_str(&source[at..]);
    std::borrow::Cow::Owned(out)
}

/// What marks a diagram's language ([`diagrams_as_code`]): a zero-width space.
const DIAGRAM: char = '\u{200b}';

/// `source` with each diagram (a `mermaid` fence) as code: the renderer draws diagrams past the
/// code card, header and copy button, so the diagram's language gets a mark it doesn't know.
fn diagrams_as_code(source: std::borrow::Cow<'_, str>) -> std::borrow::Cow<'_, str> {
    let diagrams: Vec<usize> = matrix_core::markdown::fence_languages(&source)
        .into_iter()
        .filter(|(_, language)| language == "mermaid")
        .map(|(range, _)| range.end)
        .collect();
    if diagrams.is_empty() {
        return source;
    }
    let mut marked = source.into_owned();
    for at in diagrams.into_iter().rev() {
        marked.insert(at, DIAGRAM);
    }
    std::borrow::Cow::Owned(marked)
}

/// What marks a thematic break's stand-in code block ([`rules_as_code`]): a zero-width space as
/// its language.
const RULE: &str = "\u{200b}";

/// `source` with each thematic break (`---`) as an empty code block in the [`RULE`] language:
/// the renderer draws its rules a hairline thin, and only code blocks come back to the app to
/// draw ([`rule`]). The fence's second line repeats the break's quote marks, and spaces where it
/// has a list marker, so the block stays where the break was.
fn rules_as_code(source: std::borrow::Cow<'_, str>) -> std::borrow::Cow<'_, str> {
    let rules = matrix_core::markdown::rules(&source);
    if rules.is_empty() {
        return source;
    }
    let mut marked = source.into_owned();
    for at in rules.into_iter().rev() {
        let line = marked[..at.start].rfind(['\n', '\r']).map_or(0, |end| end + 1);
        // Tabs as the spaces they stand for (to the next multiple of four columns), so the
        // markers' columns stay put when a quote marker gains a space below.
        let mut columns = String::new();
        for c in marked[line..at.start].chars() {
            match c {
                '\t' => columns.extend(std::iter::repeat_n(' ', 4 - columns.chars().count() % 4)),
                c => columns.push(c),
            }
        }
        let mut within = String::new();
        let mut prefix = columns.chars().peekable();
        while let Some(c) = prefix.next() {
            match c {
                // A quote marker takes one space after it: give it one of its own, so the
                // spaces standing for a list marker after it (`>- `) all stay indent.
                '>' => {
                    within.push('>');
                    if prefix.peek().is_some_and(|next| !next.is_whitespace()) {
                        within.push(' ');
                    }
                }
                c if c.is_whitespace() => within.push(c),
                _ => within.push(' '),
            }
        }
        marked.replace_range(at, &format!("```{RULE}\n{within}```"));
    }
    std::borrow::Cow::Owned(marked)
}

/// A thematic break, two points thick in the palette's divider colour, with room around it.
fn rule(key: String, p: &Palette) -> El {
    col().w_full().py(4.0).child(el().key(key).w_full().h(2.0).radius(1.0).fill(p.divider).a11y_hidden())
}

/// Markdown words without their backslash escapes.
fn unescaped(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    let mut chars = words.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(next) if c == '\\' && next.is_ascii_punctuation() => {}
            _ => out.push(c),
        }
    }
    out
}

/// How Markdown looks in a message: the body's font and `color`, the palette's links, code and
/// rules, headings a step up from the body, and paragraphs close together, as chat is.
fn markdown_style(color: Color, p: &Palette) -> rune_kit::MarkdownStyle {
    let heading = |size: f32, line_height: f32| TextStyle::new(size, 700.0).lh(line_height);
    rune_kit::MarkdownStyle::neutral(p.dark)
        .text(color)
        .muted(p.text_muted)
        .link(p.accent)
        .link_underline(p.accent.alpha(0.65))
        .inline_code_bg(p.surface)
        // The card around each block draws its outline and corners.
        .code_block(p.surface, Color::TRANSPARENT)
        .code_block_radius(0.0)
        .quote_rule(p.divider)
        .rule(p.divider)
        .body_font(font::BODY)
        .heading_font(1, heading(22.0, 30.0))
        .heading_font(2, heading(19.0, 26.0))
        .heading_font(3, heading(16.0, 24.0))
        .syntax_theme(p.syntax)
        .paragraph_margin(0.0, 8.0)
        .heading_margin(1, 8.0, 6.0)
        .heading_margin(2, 8.0, 6.0)
        .heading_margin(3, 6.0, 4.0)
        .code_margin(4.0, 8.0)
}

/// A mention's look in Markdown, as a mention pill's ([`pill`]): a link to a person or room on
/// matrix.to draws as a chip, filled when it names the reader; a hashtag as a chip too. Other
/// links keep the link look. The chip's words carry their padding ([`CHIP_PAD`]).
fn mention_look(url: &str, me: &str, p: &Palette) -> Option<(Span, rune::LinkPaint)> {
    use matrix_core::LinkTarget;
    let own = if url.starts_with(HASHTAG_LINK) {
        false
    } else {
        match matrix_core::Permalink::parse(url)?.target {
            LinkTarget::User(id) => id == me,
            LinkTarget::Room { event: None, .. } => false,
            // A link to a message is a link, not a mention.
            LinkTarget::Room { .. } => return None,
        }
    };
    let (bg, fg) = if own { (p.accent, p.on_accent) } else { (p.accent.alpha(0.14), p.accent) };
    Some((Span::new(0, 0).bg(bg, 1.0).color(fg), rune::LinkPaint::new().bg(bg.alpha(bg.a * 0.8))))
}

/// Where a link leads, if it may lead anywhere ([`openable`]): an email address in angle
/// brackets (`<ada@x.org>`) reaches the link as the bare mailbox.
fn link_target(url: &str) -> Option<std::borrow::Cow<'_, str>> {
    let mailbox = url
        .split_once('@')
        .is_some_and(|(name, domain)| !name.is_empty() && !domain.is_empty() && !domain.contains('@'))
        && !url.contains(|c: char| matches!(c, ':' | '/' | '?' | '#') || c.is_whitespace());
    if mailbox {
        return Some(format!("mailto:{url}").into());
    }
    openable(url).then_some(url.into())
}

/// Whether a link in a message may be opened: a web or mail address, or a permalink.
fn openable(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "mailto")) || matrix_core::Permalink::is_permalink(url)
}

/// The pictures of `edit`'s custom emoji, by their short code without its colons, as Markdown
/// names them: those already fetched, none while the account keeps the message's media back.
fn custom_emoji(edit: &TextEdit, look: Look<'_>) -> HashMap<String, rune::Pixels> {
    if !look.pictures {
        return HashMap::new();
    }
    edit.pills()
        .filter_map(|(range, id)| {
            let media = matrix_core::MediaRef::from_mxc(id.strip_prefix("emote:")?)?;
            let pixels = look.media.image(&media)?.pixels().clone();
            let name = edit.text.get(range)?.trim_matches(':').to_owned();
            Some((name, pixels))
        })
        .collect()
}

/// Formatted text on one line in `style` and `color`, cut short with "…": its blocks (list
/// markers, quotes) are left out, its words keep their marks.
pub fn line(key: &str, edit: &TextEdit, look: Look<'_>, style: TextStyle, color: Color, p: &Palette) -> El {
    inline(key, edit, 0..edit.text.len(), Block::Paragraph, Vec::new(), look, Fit::Line(style, color), p)
}

/// The colours of `rich`'s code in its blocks' languages: each code line's spans (from the
/// line's start), by where the line starts in the text. Each block is highlighted whole, once
/// (and cached), so a comment or string over several lines colours each of them, and its
/// tokens are walked once alongside its lines.
fn code_colors(rich: &RichText, placed: &[PlacedCode<'_>], p: &Palette) -> HashMap<usize, Vec<Span>> {
    let lines = rich.edit.paragraphs();
    let mut colors = HashMap::new();
    for block in placed {
        let Some(language) = block.language else { continue };
        let (start, end) = (lines[block.first].range.start, lines[block.last].range.end);
        let Some(code) = rich.edit.text.get(start..end) else { continue };
        let found = rune_kit::syntax::Highlighter::builtin().highlight(Some(language), code);
        let mut next = 0;
        for line in &lines[block.first..=block.last] {
            let (from, to) = (line.range.start - start, line.range.end - start);
            while found.get(next).is_some_and(|(range, _)| range.end <= from) {
                next += 1;
            }
            // A token running on past the line stays for the next one.
            let on_line: Vec<_> = found[next..]
                .iter()
                .take_while(|(range, _)| range.start < to)
                .map(|(range, paint)| (range.start.max(from) - from..range.end.min(to) - from, *paint))
                .collect();
            colors.insert(line.range.start, p.syntax.spans(&on_line, 0));
        }
    }
    colors
}

/// A line's displayed text, with its user mention ranges mapped back to the original offsets.
struct MentionLabels {
    text: String,
    ranges: Vec<(Range<usize>, Range<usize>)>,
}

impl MentionLabels {
    /// `format` is `None` where mentions read as written (code).
    fn new(edit: &TextEdit, line: Range<usize>, format: Option<&NameFormat>) -> Self {
        let words = &edit.text[line.clone()];
        let Some(format) = format.filter(|format| **format != NameFormat::AsSet) else {
            return Self { text: words.to_owned(), ranges: Vec::new() };
        };
        let mut labels: Vec<_> = edit
            .marks()
            .iter()
            .filter_map(|mark| {
                let Mark::Pill(id) = &mark.mark else { return None };
                let user_id = id.strip_prefix("user:")?;
                if mark.start < line.start || mark.end > line.end {
                    return None;
                }
                let range = mark.start - line.start..mark.end - line.start;
                let std::borrow::Cow::Owned(label) = mention_name(&words[range.clone()], user_id, format) else {
                    return None;
                };
                Some((range, label))
            })
            .collect();
        labels.sort_unstable_by_key(|(range, _)| range.start);
        let mut text = String::with_capacity(words.len());
        let mut ranges = Vec::new();
        let mut previous = 0;
        for (range, label) in labels {
            if range.start < previous {
                continue;
            }
            text.push_str(&words[previous..range.start]);
            let start = text.len();
            text.push_str(&label);
            previous = range.end;
            ranges.push((range, start..text.len()));
        }
        text.push_str(&words[previous..]);
        Self { text, ranges }
    }

    fn span(&self, start: usize, end: usize) -> Range<usize> {
        self.offset(start, false)..self.offset(end, true)
    }

    fn offset(&self, at: usize, end: bool) -> usize {
        let (mut source, mut target) = (0, 0);
        for (original, shown) in &self.ranges {
            if at <= original.start {
                break;
            }
            if at < original.end {
                // A style inside a mention follows the displayed pill as a whole.
                return if end { shown.end } else { shown.start };
            }
            (source, target) = (original.end, shown.end);
        }
        target + (at - source)
    }
}

#[expect(clippy::too_many_arguments, reason = "one line's text, place and look, as each caller has them")]
fn inline(
    key: &str,
    edit: &TextEdit,
    range: std::ops::Range<usize>,
    block: Block,
    // A code line's colours in its language.
    colors: Vec<Span>,
    look: Look<'_>,
    fit: Fit,
    p: &Palette,
) -> El {
    let words = &edit.text[range.clone()];
    let displayed = MentionLabels::new(edit, range.clone(), (block != Block::Code).then_some(look.names));
    let mut spans = Vec::new();
    let mut links = Vec::new();
    let mut strikes = Vec::new();
    let mut pills = Vec::new();
    let mut emoji = Vec::new();
    let mut hidden: Vec<std::ops::Range<usize>> = Vec::new();
    if block == Block::Code {
        spans.push(Span::new(0, words.len()).mono());
        spans.extend(colors);
    } else {
        for mark in edit.marks() {
            let (start, end) = (mark.start.max(range.start), mark.end.min(range.end));
            if start >= end {
                continue;
            }
            let original = start - range.start..end - range.start;
            let shown = displayed.span(original.start, original.end);
            let (start, end) = (shown.start, shown.end);
            let span = Span::new(start, end);
            let span = match &mark.mark {
                Mark::Bold => span.weight(650.0),
                Mark::Italic => span.italic(),
                Mark::Underline => span.underline(p.text),
                Mark::Code => span.mono().bg(p.surface, 2.0),
                Mark::Link(url) => {
                    links.push(Link::new(start..end, url.clone()));
                    // A hashtag is a chip, as a mention's pill is ([`pill`]).
                    if url.starts_with(HASHTAG_LINK) {
                        pills.push((start..end, PillStyle::new().bg(p.accent.alpha(0.14)).fg(p.accent)));
                        continue;
                    }
                    span.color(p.accent).underline(p.accent.alpha(0.65))
                }
                Mark::Strike => {
                    strikes.push((start, end, None));
                    continue;
                }
                Mark::Pill(id) => {
                    let absolute = mark.start;
                    match pill(id, start..end, absolute, &words[original], look, p) {
                        Inline::Chip { style, link, span: chip_span, hides } => {
                            if hides {
                                hidden.push(start..end);
                            }
                            pills.push((start..end, style));
                            links.extend(link.map(|link| *link));
                            match chip_span {
                                Some(chip_span) => chip_span,
                                None => continue,
                            }
                        }
                        Inline::Emoji(pixels) => {
                            // The picture stands in for the short code, which stays the text
                            // that selection and copying see (`:blobcat:`).
                            emoji.push((start..end, pixels));
                            continue;
                        }
                        Inline::Plain => continue,
                    }
                }
                _ => continue,
            };
            spans.push(span);
        }
    }
    // Hidden words never reach the text: not the screen reader, not a copied selection. Blanks
    // of the same length keep every other range where it is.
    let mut shown = displayed.text;
    for range in hidden {
        shown.replace_range(range.clone(), &" ".repeat(range.len()));
    }
    let content = rune::rich(shown, spans).key(key.to_owned());
    let content = match fit {
        Fit::Wrap(color) => content
            .font(font::BODY)
            .color(color)
            .self_start()
            .shrink()
            .min_h(22.0)
            // A word longer than the line (a link, say) breaks rather than runs out of the message.
            .wrap_anywhere(),
        Fit::Line(style, color) => content.font(style).color(color).min_w(0.0).truncate(),
    };
    let mut content = content
        .strikes(strikes)
        .pills(pills)
        .selectable(true)
        .cursor(Cursor::Text)
        .on_press(|_: &mut State| {})
        .on_link(|s: &mut State, url, tx| s.open_link(url, tx));
    for (range, pixels) in emoji {
        content = content.inline_image(range, InlineImage::new(pixels, EMOJI, EMOJI_ASCENT, EMOJI - EMOJI_ASCENT));
    }
    if matches!(fit, Fit::Wrap(_)) {
        content = reach(content);
    }
    for link in links {
        content = content.link(link);
    }
    content
}

/// A short fingerprint of a spoiler's words, for its link id.
fn fingerprint(words: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    words.hash(&mut hasher);
    hasher.finish()
}

/// The side of a custom emoji in text: within a body line (Inter at 15 pt on 22 pt stands about
/// 16.45 pt above its baseline and 5.55 below), so it never makes the line taller.
const EMOJI: f32 = 21.0;
/// How far a custom emoji stands above the baseline, the rest of it below.
const EMOJI_ASCENT: f32 = 16.0;

/// How a pill in a message draws.
enum Inline {
    /// A chip, maybe pressable, maybe with its words styled; `hides` its words (a spoiler not
    /// revealed yet).
    Chip { style: PillStyle, link: Option<Box<Link>>, span: Option<Span>, hides: bool },
    /// A custom emoji's picture.
    Emoji(rune::Pixels),
    /// Its words as they are (a custom emoji whose picture isn't here yet).
    Plain,
}

/// A message's pill (`matrix_core::html`): a mention opens its person or room and the reader's
/// own stands out; a spoiler hides its words until pressed; maths reads in italics on a
/// chip; a custom emoji shows its picture.
fn pill(id: &str, range: std::ops::Range<usize>, absolute: usize, words: &str, look: Look<'_>, p: &Palette) -> Inline {
    if let Some(link) = matrix_core::html::mention_link(id) {
        let mine = id.strip_prefix("user:") == Some(look.me);
        let style = if mine {
            PillStyle::new().bg(p.accent).fg(p.on_accent)
        } else {
            PillStyle::new().bg(p.accent.alpha(0.14)).fg(p.accent)
        };
        return Inline::Chip { style, link: Some(Box::new(Link::new(range, link))), span: None, hides: false };
    }
    if id == "spoiler" {
        // Revealed words stay revealed for these words only: an edit that hides others in their
        // place hides them again.
        let link_id = format!("{SPOILER_LINK}{}/{absolute}/{:x}", look.event_id, fingerprint(words));
        if look.revealed.contains(&link_id) {
            return Inline::Chip {
                style: PillStyle::new().bg(p.text_muted.alpha(0.15)).fg(p.text),
                link: None,
                span: None,
                hides: false,
            };
        }
        // The words take the chip's colour: there, but unread until pressed.
        let link = Link::new(range, link_id).label(crate::i18n::t!("message.spoiler"));
        return Inline::Chip {
            style: PillStyle::new().bg(p.text_muted).fg(p.text_muted),
            link: Some(Box::new(link)),
            span: None,
            hides: true,
        };
    }
    if id.starts_with("math") {
        let span = Span::new(range.start, range.end).italic();
        return Inline::Chip {
            style: PillStyle::new().bg(p.surface).fg(p.text),
            link: None,
            span: Some(span),
            hides: false,
        };
    }
    if let Some(url) = id.strip_prefix("emote:") {
        if !look.pictures {
            return Inline::Plain;
        }
        let pixels = matrix_core::MediaRef::from_mxc(url)
            .and_then(|media| look.media.image(&media).map(|image| image.pixels().clone()));
        return pixels.map_or(Inline::Plain, Inline::Emoji);
    }
    Inline::Plain
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn test_look(s: &State) -> Look<'_> {
        Look {
            event_id: "$m",
            me: "@me:x",
            revealed: &s.revealed,
            media: &s.media,
            pictures: true,
            names: &s.settings.name_format,
            copied_code: None,
        }
    }

    fn view(s: &State, _: &mut rune::Cx<State>) -> El {
        let edit = TextEdit::from_html("Text <b>before <a href='https://matrix.org'>a link</a></b> after");
        formatted(
            "message",
            &RichText { edit, ..RichText::default() },
            test_look(s),
            &super::super::theme::palette(true),
        )
    }

    #[test]
    fn hovering_a_message_link_should_show_the_pointer() {
        let mut rt = Runtime::new(State::detached(), view, (500.0, 100.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let (x, y) = rt.find("https://matrix.org").expect("the link");
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.cursor(), Cursor::Pointer);
    }

    #[test]
    fn hovering_text_beside_a_link_should_keep_the_text_cursor() {
        let mut rt = Runtime::new(State::detached(), view, (500.0, 100.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.pointer_move(5.0, 10.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.cursor(), Cursor::Text);
    }

    #[test]
    fn the_mention_should_show_the_reordered_name_and_keep_its_link() {
        let mut rt = Runtime::new(
            State::detached(),
            |s, _| {
                let edit = TextEdit::from_html(
                    "<p><span data-pill='user:@jose:x'>@García,José</span> and <a href='https://matrix.org'>Matrix</a></p>",
                );
                formatted(
                    "mention",
                    &RichText { edit, ..RichText::default() },
                    test_look(s),
                    &super::super::theme::palette(true),
                )
            },
            (600.0, 100.0),
            Env::new(true, 1.0),
        );
        let words =
            |rt: &Runtime<State>| rt.elements().into_iter().filter_map(|element| element.text).collect::<Vec<_>>();
        rt.frame(0.0);
        let before = words(&rt);
        assert!(before.iter().any(|text| text.contains("@García,José")), "{before:?}");
        rt.update(|s, _| s.set_name_format(NameFormat::CommaSwap));
        rt.frame(0.0);
        let after = words(&rt);
        assert!(after.iter().any(|text| text.contains("@José, García")), "{after:?}");
        assert!(rt.find("https://matrix.to/#/@jose:x").is_some());
        assert!(rt.find("https://matrix.org").is_some());
    }

    fn hidden_spoiler(s: &State, _: &mut rune::Cx<State>) -> El {
        let edit = TextEdit::from_html("<p>the end: <span data-pill=\"spoiler\">the butler did it</span></p>");
        formatted(
            "message",
            &RichText { edit, ..RichText::default() },
            test_look(s),
            &super::super::theme::palette(true),
        )
    }

    #[test]
    fn a_hidden_spoiler_should_give_its_words_to_nothing() {
        let mut rt = Runtime::new(State::detached(), hidden_spoiler, (500.0, 100.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let texts: Vec<String> = rt.elements().into_iter().filter_map(|element| element.text).collect();
        assert!(texts.iter().any(|text| text.starts_with("the end:")), "{texts:?}");
        assert!(texts.iter().all(|text| !text.contains("butler")), "{texts:?}");
    }

    fn multiline_lists(s: &State, _: &mut rune::Cx<State>) -> El {
        let edit = TextEdit::from_html(
            "<ul><li>first<br>continuation<br>last line</li><li>second</li></ul><ol><li>numbered<br>continued</li><li>next</li></ol>",
        );
        formatted(
            "message",
            &RichText { edit, ..RichText::default() },
            test_look(s),
            &super::super::theme::palette(true),
        )
    }

    #[test]
    fn soft_breaks_should_continue_the_same_list_item() {
        let mut rt = Runtime::new(State::detached(), multiline_lists, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let elements = rt.elements();
        let words: Vec<&str> = elements.iter().filter_map(|element| element.text.as_deref()).collect();
        assert!(
            words.contains(&"first\ncontinuation\nlast line"),
            "a continuation must share its paragraph: {words:?}"
        );
        assert_eq!(words.iter().filter(|word| **word == "•").count(), 2);
        assert!(words.contains(&"1.") && words.contains(&"2.") && !words.contains(&"3."));
    }

    fn long_blocks(s: &State, _: &mut rune::Cx<State>) -> El {
        let words = "word ".repeat(60);
        let edit = TextEdit::from_html(&format!(
            "<ul><li>{words}</li></ul><ol><li>{words}</li></ol><blockquote>{words}</blockquote><pre><code>{words}</code></pre>"
        ));
        formatted(
            "message",
            &RichText { edit, ..RichText::default() },
            test_look(s),
            &super::super::theme::palette(true),
        )
    }

    #[test]
    fn long_lists_quotes_and_code_should_wrap_within_the_message() {
        let mut rt = Runtime::new(State::detached(), long_blocks, (300.0, 1100.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let blocks: Vec<_> =
            rt.elements().into_iter().filter(|e| e.text.as_ref().is_some_and(|text| text.len() > 50)).collect();
        assert_eq!(blocks.len(), 4);
        for block in blocks {
            // The box reaches past the words; the words stay within the message.
            assert!(block.rect[0] + block.rect[2] - REACH <= 300.5, "overflow: {:?}", block.rect);
            assert!(block.rect[3] > 22.0, "the block must wrap");
        }
    }

    #[test]
    fn code_in_a_known_language_should_take_its_colours_on_every_line() {
        let rich = RichText::from_html("<pre><code class=\"language-rust\">/* one\ntwo */\nfn main() {}</code></pre>");
        let colors = code_colors(&rich, &place_code(&rich.edit, &rich.code), &super::super::theme::palette(true));
        let lines: Vec<_> = rich.edit.paragraphs().into_iter().map(|line| line.range.start).collect();
        // The comment's second line is still a comment: the block is highlighted whole.
        let comment = &colors[&lines[1]];
        assert_eq!(comment.first().map(|span| (span.start, span.end)), Some((0, 6)), "{comment:?}");
        assert!(!colors[&lines[2]].is_empty());
    }

    #[test]
    fn code_blocks_that_follow_each_other_should_each_take_their_language() {
        let rich = RichText::from_html(
            "<pre><code class=\"language-rust\">fn main() {}</code></pre><pre><code>fn main() {}</code></pre>",
        );
        let colors = code_colors(&rich, &place_code(&rich.edit, &rich.code), &super::super::theme::palette(true));
        let lines: Vec<_> = rich.edit.paragraphs().into_iter().map(|line| line.range.start).collect();
        assert!(!colors[&lines[0]].is_empty());
        assert!(!colors.contains_key(&lines[1]), "the second block has no language");
    }

    #[test]
    fn a_link_in_a_message_should_open_only_web_mail_and_matrix_addresses() {
        assert!(openable("https://x.org") && openable("mailto:a@x.org") && openable("matrix:u/bob:x.org"));
        assert!(!openable("better-matrix:spoiler/$e/0") && !openable("file:///etc/passwd"));
    }

    #[test]
    fn an_email_address_in_angle_brackets_should_open_as_mail() {
        assert_eq!(link_target("ada@x.org").as_deref(), Some("mailto:ada@x.org"));
        assert_eq!(link_target("https://x.org/@ada").as_deref(), Some("https://x.org/@ada"));
        assert_eq!(link_target("better-matrix:spoiler/$e/0"), None);
        assert_eq!(link_target("//example.org/@ada"), None);
        assert_eq!(link_target("/team/@ada"), None);
    }

    #[test]
    fn a_hashtag_in_markdown_should_link_to_its_search_outside_code() {
        let linked = hashtags_as_links(std::borrow::Cow::Borrowed("**#news** and `#code`"));
        assert_eq!(linked, "**[\u{2060}\u{202f}#news\u{202f}\u{2060}](<better-matrix:hashtag/news>)** and `#code`");
    }

    #[test]
    fn a_mention_link_written_in_code_should_stay_as_written() {
        let source = "`[Doe, Jane](https://matrix.to/#/@jane:x.org)`";
        assert_eq!(named_mentions(source, &NameFormat::CommaToSpace), source);
    }

    #[test]
    fn the_readers_own_mention_should_stand_out_however_its_link_is_spelled() {
        let p = super::super::theme::palette(true);
        let own = |url: &str| mention_look(url, "@a=b:x.org", &p).map(|(span, _)| span);
        assert_eq!(own("https://matrix.to/#/%40a%3Db%3Ax.org"), own("https://matrix.to/#/@a=b:x.org"));
        assert_ne!(own("https://matrix.to/#/@a=b:x.org"), own("https://matrix.to/#/@c:x.org"));
        assert!(mention_look("https://matrix.to/#/!r:x.org/$e", "@a=b:x.org", &p).is_none());
    }

    fn diff_block(s: &State, _: &mut rune::Cx<State>) -> El {
        let rich = crate::state::rich_body("```diff\n-a\n+b\n```", None).unwrap_or_default();
        formatted("message", &rich, test_look(s), &super::super::theme::palette(true))
    }

    #[test]
    fn a_diff_should_get_a_code_header_too() {
        let mut rt = Runtime::new(State::detached(), diff_block, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("message-diff-0-copy").is_some());
    }

    fn diagram(s: &State, _: &mut rune::Cx<State>) -> El {
        let rich = crate::state::rich_body("```mermaid\ngraph TD\n```", None).unwrap_or_default();
        formatted("message", &rich, test_look(s), &super::super::theme::palette(true))
    }

    #[test]
    fn a_diagram_should_get_a_code_header_with_its_language() {
        let mut rt = Runtime::new(State::detached(), diagram, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("message-code-0-copy").is_some());
        assert!(rt.elements().into_iter().any(|e| e.text.as_deref() == Some("mermaid")));
    }

    fn patch_after_diff(s: &State, _: &mut rune::Cx<State>) -> El {
        let rich = crate::state::rich_body("```diff\n-a\n```\n\n```Patch,x\n+b\n```", None).unwrap_or_default();
        formatted("message", &rich, test_look(s), &super::super::theme::palette(true))
    }

    #[test]
    fn each_diff_should_be_labelled_with_its_own_language() {
        let mut rt = Runtime::new(State::detached(), patch_after_diff, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let labels: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text.filter(|text| matches!(text.as_str(), "diff" | "patch")))
            .collect();
        assert_eq!(labels, ["diff", "patch"]);
    }

    #[test]
    fn a_mention_in_markdown_should_show_in_the_readers_name_format() {
        let source = "hi [Doe, Jane](https://matrix.to/#/@jane:x.org) and [Ops](https://matrix.to/#/#ops:x.org)";
        assert_eq!(
            named_mentions(source, &NameFormat::CommaToSpace),
            "hi [\u{2060}\u{202f}Jane Doe\u{202f}\u{2060}](https://matrix.to/#/@jane:x.org) and [\u{2060}\u{202f}Ops\u{202f}\u{2060}](https://matrix.to/#/#ops:x.org)"
        );
        assert_eq!(
            named_mentions(source, &NameFormat::AsSet),
            "hi [\u{2060}\u{202f}Doe, Jane\u{202f}\u{2060}](https://matrix.to/#/@jane:x.org) and [\u{2060}\u{202f}Ops\u{202f}\u{2060}](https://matrix.to/#/#ops:x.org)"
        );
    }

    #[test]
    fn a_mention_link_written_in_a_tables_code_should_stay_as_written() {
        let source = "| a |\n| --- |\n| `[Doe, Jane](https://matrix.to/#/@jane:x.org)` |";
        assert_eq!(named_mentions(source, &NameFormat::CommaToSpace), source);
    }

    fn rules(s: &State, _: &mut rune::Cx<State>) -> El {
        let rich = crate::state::rich_body("above\n\n---\n\n> quoted\n> ***\n\nbelow", None).unwrap_or_default();
        formatted("message", &rich, test_look(s), &super::super::theme::palette(true))
    }

    #[test]
    fn a_thematic_break_should_draw_two_points_thick_wherever_it_stands() {
        let mut rt = Runtime::new(State::detached(), rules, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let heights: Vec<f32> = ["message-rule-0", "message-rule-1"].iter().map(|key| rect(&rt, key)[3]).collect();
        assert_eq!(heights, [2.0, 2.0]);
        assert!(copy_buttons(&rt).is_empty());
    }

    fn code_in_the_rule_language(s: &State, _: &mut rune::Cx<State>) -> El {
        let rich = crate::state::rich_body("```\u{200b}\nhidden?\n```", None).unwrap_or_default();
        formatted("message", &rich, test_look(s), &super::super::theme::palette(true))
    }

    #[test]
    fn a_senders_code_in_the_rule_language_should_stay_code() {
        let mut rt = Runtime::new(State::detached(), code_in_the_rule_language, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(copy_buttons(&rt).len(), 1);
        assert!(rt.find("message-rule-0").is_none());
    }

    #[test]
    fn a_rule_between_carriage_returns_should_take_no_earlier_line() {
        let source = std::borrow::Cow::Borrowed("before\r\r> ***\rafter");
        assert_eq!(rules_as_code(source), "before\r\r> ```\u{200b}\n> ```\rafter");
    }

    #[test]
    fn a_rule_in_a_list_right_after_a_quote_marker_should_leave_the_quote_as_words() {
        let rewritten = rules_as_code(std::borrow::Cow::Borrowed(">- ***\n> after"));
        assert_eq!(rewritten, ">- ```\u{200b}\n>   ```\n> after");
        assert_eq!(matrix_core::markdown::fence_languages(&rewritten).len(), 1);
    }

    #[test]
    fn a_rule_after_a_tab_in_a_quote_should_leave_the_quote_as_words() {
        for source in [">-\t***\n> after", ">> \t***\n>> after"] {
            let rewritten = rules_as_code(std::borrow::Cow::Borrowed(source));
            assert_eq!(matrix_core::markdown::fence_languages(&rewritten).len(), 1, "{rewritten:?}");
        }
    }

    #[test]
    fn a_rule_in_a_list_should_stay_in_its_item_as_code() {
        let source = std::borrow::Cow::Borrowed("- a\n  ***\n\n> 1. ___");
        assert_eq!(rules_as_code(source), "- a\n  ```\u{200b}\n  ```\n\n> 1. ```\u{200b}\n>    ```");
    }

    fn two_blocks(s: &State, _: &mut rune::Cx<State>) -> El {
        let rich = RichText::from_html("<pre><code>a\n</code></pre>\n<pre><code>b\n</code></pre>");
        formatted("message", &rich, test_look(s), &super::super::theme::palette(true))
    }

    fn copy_buttons(rt: &Runtime<State>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter_map(|e| e.key)
            .filter(|key| key.contains("-code-") && key.ends_with("-copy"))
            .collect()
    }

    #[test]
    fn code_blocks_that_follow_each_other_should_each_get_a_copy_button() {
        let mut rt = Runtime::new(State::detached(), two_blocks, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(copy_buttons(&rt).len(), 2);
    }

    fn one_line_block(s: &State, _: &mut rune::Cx<State>) -> El {
        let rich = RichText::from_html("<pre><code class=\"language-sh\">ls</code></pre><p>after</p>");
        formatted("message", &rich, test_look(s), &super::super::theme::palette(true))
    }

    fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
        rt.presented(key).unwrap_or_else(|| panic!("no {key}")).0
    }

    #[test]
    fn a_one_line_code_blocks_copy_button_should_stay_within_it() {
        let mut rt = Runtime::new(State::detached(), one_line_block, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let (block, button) = (rect(&rt, "message-code-0"), rect(&rt, "message-code-0-copy"));
        assert!(button[1] + button[3] <= block[1] + block[3], "button {button:?}, block {block:?}");
    }

    #[test]
    fn a_code_blocks_copy_button_should_sit_at_its_right() {
        let mut rt = Runtime::new(State::detached(), one_line_block, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let (block, button) = (rect(&rt, "message-code-0"), rect(&rt, "message-code-0-copy"));
        assert!(button[0] > block[0] + block[2] / 2.0, "button {button:?}, block {block:?}");
    }

    #[test]
    fn a_code_blocks_header_should_name_its_language() {
        let mut rt = Runtime::new(State::detached(), one_line_block, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let header = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("message-code-0-header"));
        let texts: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(header.is_some());
        assert!(texts.iter().any(|text| text == "sh"), "{texts:?}");
    }

    fn table(s: &State, _: &mut rune::Cx<State>) -> El {
        let rich = crate::state::rich_body("| Name | Score |\n|---|---|\n| Ada | 9 |", None).unwrap_or_default();
        formatted("message", &rich, test_look(s), &super::super::theme::palette(true))
    }

    #[test]
    fn a_markdown_table_should_show_its_cells() {
        let mut rt = Runtime::new(State::detached(), table, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let texts: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        for cell in ["Name", "Score", "Ada", "9"] {
            assert!(texts.iter().any(|text| text.contains(cell)), "{cell} in {texts:?}");
        }
        assert!(!texts.iter().any(|text| text.contains('|')), "{texts:?}");
    }

    fn spoiler_code(s: &State, _: &mut rune::Cx<State>) -> El {
        let html = "<span data-mx-spoiler>x</span><pre><code class=\"language-rust\">fn a() {}</code></pre>";
        formatted("message", &RichText::from_html(html), test_look(s), &super::super::theme::palette(true))
    }

    #[test]
    fn code_beside_a_spoiler_should_keep_its_header_without_markdown() {
        let mut rt = Runtime::new(State::detached(), spoiler_code, (500.0, 300.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(copy_buttons(&rt).len(), 1);
    }

    #[test]
    fn code_without_a_language_should_stay_plain() {
        let rich = RichText::from_html("<pre><code>fn main() {}</code></pre>");
        assert!(
            code_colors(&rich, &place_code(&rich.edit, &rich.code), &super::super::theme::palette(true)).is_empty()
        );
    }
}
