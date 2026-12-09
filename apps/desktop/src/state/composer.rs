//! The message composer: rich text, pending attachments and link entry. Turns into
//! [`Outgoing`] messages on send.

use std::ops::Range;
use std::path::PathBuf;

use matrix_core::{AccountId, Outgoing, TimelineKey, Upload};
use rune::{Block, Mark, TextEdit};

use super::Emoticons;

/// Every formatting action the composer offers. The toolbar renders this list; shortcuts and
/// menus can call [`Composer::format`] with the same values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    BulletList,
    NumberedList,
    Quote,
    CodeBlock,
    /// Hides the selection until a reader reveals it.
    Spoiler,
    /// The selection is a formula (LaTeX), shown typeset as Unicode.
    Math,
}

impl Format {
    pub const ALL: [Format; 11] = [
        Format::Bold,
        Format::Italic,
        Format::Strike,
        Format::Code,
        Format::Link,
        Format::BulletList,
        Format::NumberedList,
        Format::Quote,
        Format::CodeBlock,
        Format::Spoiler,
        Format::Math,
    ];

    fn mark(self) -> Option<Mark> {
        match self {
            Format::Bold => Some(Mark::Bold),
            Format::Italic => Some(Mark::Italic),
            Format::Strike => Some(Mark::Strike),
            Format::Code => Some(Mark::Code),
            _ => None,
        }
    }

    fn block(self) -> Option<Block> {
        match self {
            Format::BulletList => Some(Block::Bullet(0)),
            Format::NumberedList => Some(Block::Numbered(0)),
            Format::Quote => Some(Block::Quote),
            Format::CodeBlock => Some(Block::Code),
            _ => None,
        }
    }

    /// A stable name for keys and tests, the same in every language.
    pub fn id(self) -> &'static str {
        match self {
            Format::Bold => "bold",
            Format::Italic => "italic",
            Format::Strike => "strike",
            Format::Code => "code",
            Format::Link => "link",
            Format::BulletList => "bullets",
            Format::NumberedList => "numbers",
            Format::Quote => "quote",
            Format::CodeBlock => "code-block",
            Format::Spoiler => "spoiler",
            Format::Math => "math",
        }
    }

    /// Whether this starts a new group in the toolbar.
    pub fn starts_group(self) -> bool {
        matches!(self, Format::Link | Format::BulletList | Format::CodeBlock | Format::Spoiler)
    }

    /// The pill this turns a selection into, by id ([`matrix_core::html`]).
    fn pill(self) -> Option<&'static str> {
        match self {
            Format::Spoiler => Some("spoiler"),
            Format::Math => Some("math"),
            _ => None,
        }
    }
}

/// A voice memo being recorded, and the timeline it is for: once that leaves the screen, the
/// memo is dropped.
#[derive(Clone)]
pub struct VoiceMemo {
    pub recorder: crate::platform::sound::Recorder,
    pub timeline: (matrix_core::AccountId, matrix_core::TimelineKey),
}

impl std::fmt::Debug for VoiceMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceMemo").field("seconds", &self.recorder.elapsed()).finish()
    }
}

/// The message a draft answers, shown above the field while replying.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyTarget {
    pub event_id: String,
    pub sender_name: String,
    pub excerpt: String,
}

#[derive(Debug)]
pub struct Composer {
    pub edit: TextEdit,
    pub attachments: Vec<Upload>,
    /// The formatting toolbar is open (the Aa button).
    pub formatting: bool,
    /// A mark just applied to a selection, and where the selection ended: text typed on from
    /// there stays plain, so formatting a word doesn't format what follows it.
    fresh: Option<(Mark, usize)>,
    /// A voice memo being recorded, in place of the field until it is sent or dropped.
    pub voice: Option<VoiceMemo>,
    /// The URL being typed for a link, while link entry is open.
    pub link: Option<TextEdit>,
    /// The message this draft answers, when replying.
    pub reply_to: Option<ReplyTarget>,
    /// The user's own message being edited. The field holds its text, and sending changes it
    /// rather than sending a new message.
    pub editing: Option<Editing>,
    /// The selection and its content-space caret line last revealed by the editor.
    pub revealed_caret: Option<(usize, usize, f32)>,
    /// The timeline whose draft this composer holds; `State::follow_drafts` swaps drafts as
    /// the timeline on screen changes.
    pub owner: Option<(AccountId, TimelineKey)>,
    /// The suggestions offered for what is being typed (`@`, `#`, `:`, `/`).
    pub suggest: super::suggest::Suggest,
    /// The field's pills as `keep_pills` last saw them, by id and words.
    pills_seen: Vec<(String, String)>,
    /// The field's code-block lines as [`Composer::keep_pills`] last saw them.
    code_seen: String,
    /// [`Composer::stored_draft`], and a fingerprint of the field it was read from: drafts are
    /// checked every frame, and read again only once the field changed.
    stored: Option<(u64, Option<matrix_core::Draft>)>,
}

impl Default for Composer {
    fn default() -> Self {
        Self {
            edit: new_edit(),
            attachments: Vec::new(),
            formatting: false,
            fresh: None,
            voice: None,
            link: None,
            reply_to: None,
            editing: None,
            revealed_caret: None,
            owner: None,
            suggest: super::suggest::Suggest::default(),
            pills_seen: Vec::new(),
            code_seen: String::new(),
            stored: None,
        }
    }
}

/// A field's text as Matrix HTML, made from its Markdown (ADR 0007): the words are Markdown as
/// typed, the toolbar's lists, quotes and code blocks are written as Markdown ([`markdown_of`]),
/// and what Markdown can't always say goes in as HTML: the toolbar's inline formatting and each
/// pill ([`matrix_core::html::pill`]). `None` for words without formatting or pills, which go
/// as the plain body alone.
fn html_of(edit: &TextEdit) -> Option<String> {
    let (source, pieces) = markdown_of(edit);
    // With pieces of HTML there is always HTML: a mention is a link. So with an escape typed
    // (`\*`), which only Markdown reads away.
    let html = match pieces.is_empty() && !matrix_core::markdown::has_escapes(&edit.text) {
        true => matrix_core::markdown::to_html(&source)?,
        false => matrix_core::markdown::html(&source),
    };
    Some(put_back(&html, &pieces))
}

/// A piece of HTML in [`markdown_of`]'s Markdown: a pill, or a tag opening or closing the
/// toolbar's formatting.
struct Piece {
    html: String,
    /// A pill's words: what it goes as where it can't go as a pill (in a link's address, in a
    /// link or in code).
    words: Option<String>,
}

/// What stands for the `index`th [`Piece`] in [`markdown_of`]'s Markdown: private-use
/// characters no one types, which Markdown leaves alone. Each end reads to Markdown as the
/// character beside the piece on its other side reads (`before`, `after`): as a letter beside
/// a letter or digit (`un**` then a piece then `break` still opens bold), else as punctuation.
fn piece_mark(index: usize, before: Option<char>, after: Option<char>) -> String {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let open = if word(after) { PIECE_OPENS[1] } else { PIECE_OPENS[0] };
    let close = if word(before) { PIECE_CLOSES[1] } else { PIECE_CLOSES[0] };
    format!("{open}{index}{close}")
}

/// How a [`piece_mark`] starts: read as punctuation, or as a letter.
const PIECE_OPENS: [&str; 2] = ["\u{2e28}\u{e000}", "\u{e002}"];
/// How a [`piece_mark`] ends: read as punctuation, or as a letter.
const PIECE_CLOSES: [&str; 2] = ["\u{e001}\u{2e29}", "\u{e003}"];
/// The private-use characters [`piece_mark`]s are made of, which typed text never holds.
const PIECE_CHARS: [char; 4] = ['\u{e000}', '\u{e001}', '\u{e002}', '\u{e003}'];

/// `html` with each [`piece_mark`] as its piece's HTML, or a pill's words where it landed
/// inside a tag (a link's address), a link (links don't nest) or code (which shows no pills).
fn put_back(html: &str, pieces: &[Piece]) -> String {
    // The first of `marks` in `text`: where, and how long.
    let first = |text: &str, marks: [&str; 2]| {
        marks.into_iter().filter_map(|mark| text.find(mark).map(|at| (at, mark.len()))).min()
    };
    // How many links and code elements `written` opens, less those it closes.
    let tally = |written: &str| -> isize {
        [("<a ", "</a>"), ("<code", "</code>")]
            .into_iter()
            .map(|(opens, closes)| written.matches(opens).count() as isize - written.matches(closes).count() as isize)
            .sum()
    };
    // How many are open in `out`.
    let mut inside = 0;
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((at, open)) = first(rest, PIECE_OPENS) {
        let before = &rest[..at];
        out.push_str(before);
        inside += tally(before);
        let after = &rest[at + open..];
        let Some((end, close)) = first(after, PIECE_CLOSES) else {
            out.push_str(&rest[at..]);
            return out;
        };
        let piece = after[..end].parse::<usize>().ok().and_then(|index| pieces.get(index));
        let in_tag = out.rfind('<') > out.rfind('>');
        match piece {
            // No HTML goes inside a tag (an address): a pill goes as its words.
            Some(piece) if in_tag => {
                out.push_str(&matrix_core::html::escape(piece.words.as_deref().unwrap_or_default()))
            }
            Some(Piece { words: Some(words), .. }) if inside > 0 => out.push_str(&matrix_core::html::escape(words)),
            Some(piece) => {
                out.push_str(&piece.html);
                inside += tally(&piece.html);
            }
            None => {}
        }
        rest = &after[end + close..];
    }
    out.push_str(rest);
    out
}

/// A field as Markdown, and the pieces of HTML its [`piece_mark`]s stand for: the words as
/// typed, laid out as the toolbar's blocks put them ([`lay_out`]), its inline formatting and
/// pills as pieces ([`inline_markdown`]).
fn markdown_of(edit: &TextEdit) -> (String, Vec<Piece>) {
    let lines = edit.paragraphs();
    let source = Source::new(edit, &lines, 0);
    let syntax = line_syntax(edit, &lines, &source);
    let mut pieces = Vec::new();
    let laid = lay_out(
        edit,
        &lines,
        &source.fenced,
        |index| inline_markdown(&edit.text, lines[index].range.clone(), &syntax[index], &mut pieces),
        // The characters marking a piece are never code either.
        |index| edit.text[lines[index].range.clone()].replace(PIECE_CHARS, "\u{fffd}"),
    );
    (laid.text, pieces)
}

/// A field's lines written as Markdown ([`lay_out`]).
struct Laid {
    text: String,
    /// Where each line's words start in `text`; `None` for a line that goes nowhere.
    starts: Vec<Option<usize>>,
}

/// Writes a field's `lines` as Markdown, each line's `words` after what its toolbar block puts
/// before them: a list item's marker on its first line with words, under its parents' markers,
/// and its later lines indented under its marker; `> ` on a quote's lines; a code block's lines
/// (each its `code`) in a fence of its own, unless `fenced`: then, in a typed fence, each is a
/// line of it. A list or quote and a paragraph beside it are parted by a blank line. Indents are
/// written as typed: what Markdown reads in them is what's sent, and what the field previews
/// ([`Source`]); a list item's first words after one to three spaces start its content there,
/// so what's under it is indented that much further.
fn lay_out(
    edit: &TextEdit,
    lines: &[rune::ParagraphInfo],
    fenced: &[bool],
    mut words: impl FnMut(usize) -> String,
    code: impl Fn(usize) -> String,
) -> Laid {
    let mut out = String::with_capacity(edit.text.len() + 8 * lines.len());
    let mut starts = vec![None; lines.len()];
    let mut previous: Option<Block> = None;
    // The width of the marker of the last item at each list level.
    let mut widths = [0usize; 8];
    // Whether the list item being written has had no words yet: its marker goes on its first
    // line with words (`- ` alone under words would underline them as a heading, and an item
    // starts with at most one blank line), and an item blank throughout goes nowhere.
    let mut wordless = false;
    let marker = |block: Block| if matches!(block, Block::Numbered(_)) { "1. " } else { "- " };
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        let listed = matches!(line.block, Block::Bullet(_) | Block::Numbered(_));
        let continues = line.soft_break && previous == Some(line.block);
        let blank = edit.text[line.range.clone()].trim().is_empty() && line.block != Block::Code;
        if listed && blank && (!continues || wordless) {
            // Its marker isn't written yet: nothing under it is indented by it.
            if !continues {
                let level = usize::from(line.block.list_level().unwrap_or(0)).min(widths.len() - 1);
                widths[level] = 0;
            }
            wordless = true;
            previous = Some(line.block);
            index += 1;
            continue;
        }
        // Its first words start the item.
        let continues = continues && !(listed && wordless);
        wordless = false;
        // Each line written goes on a line of its own, a blank first one too.
        if starts.iter().any(Option::is_some) {
            out.push('\n');
        }
        let in_fence = |index: usize| fenced.get(index).is_some_and(|fenced| *fenced);
        if line.block == Block::Code && in_fence(index) {
            starts[index] = Some(out.len());
            out.push_str(&code(index));
            previous = Some(Block::Code);
            index += 1;
            continue;
        }
        if line.block == Block::Code {
            let end =
                (index..lines.len()).find(|at| lines[*at].block != Block::Code || in_fence(*at)).unwrap_or(lines.len());
            let code: Vec<String> = (index..end).map(&code).collect();
            let longest = code.iter().flat_map(|l| l.split(|c| c != '`')).map(str::len).max().unwrap_or(0);
            let fence = "`".repeat(longest.max(2) + 1);
            out.push_str(&fence);
            for (at, line) in code.iter().enumerate() {
                out.push('\n');
                starts[index + at] = Some(out.len());
                out.push_str(line);
            }
            out.push('\n');
            out.push_str(&fence);
            previous = Some(Block::Code);
            index = end;
            continue;
        }
        // A list or quote and a paragraph beside it are parted by a blank line: a paragraph
        // after one would join it, and `- ` alone under words would underline them as a heading.
        let framed = |block: Block| matches!(block, Block::Bullet(_) | Block::Numbered(_) | Block::Quote);
        if previous.is_some_and(|block| framed(block) != framed(line.block) && block != Block::Code) {
            out.push('\n');
        }
        match line.block {
            Block::Bullet(level) | Block::Numbered(level) => {
                let level = usize::from(level).min(widths.len() - 1);
                let marker = marker(line.block);
                if !continues {
                    let typed = &edit.text[line.range.clone()];
                    let lead = typed.len() - typed.trim_start_matches(' ').len();
                    widths[level] = marker.len() + if lead < 4 { lead } else { 0 };
                }
                let parents: usize = widths[..level].iter().sum();
                out.push_str(&" ".repeat(parents));
                if continues {
                    out.push_str(&" ".repeat(widths[level]));
                } else {
                    out.push_str(marker);
                }
            }
            Block::Quote => out.push_str("> "),
            _ => {}
        }
        let words = words(index);
        starts[index] = Some(out.len());
        out.push_str(&words);
        previous = Some(line.block);
        index += 1;
    }
    Laid { text: out, starts }
}

/// A field's Markdown as Markdown reads it: laid out as it's sent ([`lay_out`]), each line's
/// words as [`markdown_source`] masks them, so what Markdown finds in it maps back to the field.
struct Source {
    text: String,
    /// Each line written: where its words start in `text`, and the field's bytes they are.
    words: Vec<(usize, Range<usize>)>,
    /// Each field line's line in `text`, `None` for a line that goes nowhere.
    rows: Vec<Option<usize>>,
    /// Which lines are a toolbar code block's in a typed fence, which go as lines of that fence
    /// ([`lay_out`]); empty when none can be.
    fenced: Vec<bool>,
}

impl Source {
    /// The field's Markdown, without the slash command's name (`command` bytes) on its first
    /// line.
    fn new(edit: &TextEdit, lines: &[rune::ParagraphInfo], command: usize) -> Self {
        let masked = markdown_source(edit);
        let ranges: Vec<Range<usize>> = lines.iter().map(|line| line_range(&edit.text, line, command)).collect();
        // A toolbar code line keeps the `>`s and indent it's typed with: in a typed fence, they
        // put it in that fence's quote or list item.
        let line = |index: usize| {
            let range = ranges[index].clone();
            let typed = &edit.text[range.clone()];
            let lead = match lines[index].block {
                Block::Code => typed.len() - typed.trim_start_matches(['>', ' ', '\t']).len(),
                _ => 0,
            };
            format!("{}{}", &typed[..lead], &masked[range.start + lead..range.end])
        };
        // A toolbar code block's lines in a typed fence: found with every such line read as
        // words, where the fences are as typed.
        let mut fenced = Vec::new();
        if lines.iter().any(|line| line.block == Block::Code) && edit.text.contains(['`', '~']) {
            let code: Vec<bool> = lines.iter().map(|line| line.block == Block::Code).collect();
            let typed = Self::read(lay_out(edit, lines, &code, line, line), ranges.clone(), Vec::new());
            let fences = typed.fences();
            fenced = (0..lines.len())
                .map(|at| code[at] && fences.iter().any(|f| f.open < at && f.close.is_none_or(|close| at < close)))
                .collect();
        }
        Self::read(lay_out(edit, lines, &fenced, line, line), ranges, fenced)
    }

    /// The field's Markdown as `laid` out, each line's words the field's `ranges`.
    fn read(laid: Laid, ranges: Vec<Range<usize>>, fenced: Vec<bool>) -> Self {
        let mut words = Vec::with_capacity(ranges.len());
        let mut rows = Vec::with_capacity(ranges.len());
        let (mut row, mut counted) = (0, 0);
        for (start, range) in laid.starts.iter().zip(ranges) {
            rows.push(start.map(|start| {
                row += laid.text[counted..start].matches('\n').count();
                counted = start;
                words.push((start, range));
                row
            }));
        }
        Self { text: laid.text, words, rows, fenced }
    }

    /// `at` in the field, `None` in the layout's own syntax.
    fn field(&self, at: usize) -> Option<usize> {
        let line = self.words.partition_point(|(start, range)| start + range.len() <= at);
        self.words.get(line).filter(|(start, _)| *start <= at).map(|(start, range)| range.start + at - start)
    }

    /// `at` in the field, as a range's end: a place in the layout's own syntax goes to the words
    /// before it.
    fn end(&self, at: usize) -> usize {
        let line = self.words.partition_point(|(start, _)| *start < at);
        line.checked_sub(1)
            .and_then(|line| self.words.get(line))
            .map_or(0, |(start, range)| range.start + (at - start).min(range.len()))
    }

    /// What Markdown finds in the field's words, in the field's bytes: what the layout's own
    /// syntax starts (the toolbar's quotes and code blocks) is the field's to show.
    fn styles(&self) -> Vec<matrix_core::markdown::Styled> {
        matrix_core::markdown::styles(&self.text)
            .into_iter()
            .filter_map(|styled| {
                let start = self.field(styled.range.start)?;
                Some(matrix_core::markdown::Styled { range: start..self.end(styled.range.end).max(start), ..styled })
            })
            .collect()
    }

    /// The Markdown fences in the field, by its lines.
    fn fences(&self) -> Vec<matrix_core::markdown::Fence> {
        // The field line on a line of `text`, or the first after it.
        let at_or_after =
            |row: usize| self.rows.iter().position(|r| r.is_some_and(|r| r >= row)).unwrap_or(self.rows.len());
        matrix_core::markdown::fences(&self.text)
            .into_iter()
            .filter_map(|fence| {
                // A fence the layout writes (around a toolbar code block) is on no field line.
                let open = self.rows.iter().position(|row| *row == Some(fence.open))?;
                Some(matrix_core::markdown::Fence { open, close: fence.close.map(at_or_after) })
            })
            .collect()
    }
}

/// The Markdown typed on one line of a field, as the toolbar's formatting must keep out of it
/// ([`line_syntax`]).
#[derive(Default)]
struct LineSyntax<'a> {
    /// Code (inline or a block) and tables: as typed, without the toolbar's formatting.
    literal: Vec<Range<usize>>,
    /// Markdown's own syntax (`**`, `#`, `- `), which no formatting goes around.
    markers: Vec<Range<usize>>,
    /// Inline elements (strong, emphasis, strikethrough, links), each with the words between
    /// its markers: formatting over all of those words goes around the element, markers and all.
    elements: Vec<(Range<usize>, Range<usize>)>,
    /// Links typed as Markdown, which a link made with the toolbar keeps out of.
    links: Vec<Range<usize>>,
    /// Where Markdown's elements start and end, sorted: the toolbar's formatting breaks there,
    /// so its HTML nests inside theirs.
    bounds: Vec<usize>,
    /// Bytes to escape, sorted: an address's emphasis characters, as Markdown would read the
    /// address, and the backticks and tildes of code holding a pill, which goes as typed so the
    /// pill keeps its meaning (a spoiler in code would show its words).
    escaped: Vec<usize>,
    /// The pills, in order, and their ids.
    pills: Vec<(Range<usize>, &'a str)>,
    /// The toolbar's inline formatting over the line.
    marks: Vec<&'a rune::MarkRange>,
}

/// Each of `lines`' Markdown ([`LineSyntax`]), read as it's sent ([`Source`]): with each pill as
/// the punctuation-bounded piece it goes as ([`piece_mark`]), so nothing in a pill's words counts.
fn line_syntax<'a>(edit: &'a TextEdit, lines: &[rune::ParagraphInfo], source: &Source) -> Vec<LineSyntax<'a>> {
    use matrix_core::markdown::Style;
    let mut syntax: Vec<LineSyntax<'a>> = lines.iter().map(|_| LineSyntax::default()).collect();
    // The lines a stretch touches, its ends included.
    let touched = |range: &Range<usize>| {
        let first = lines.partition_point(|line| line.range.end < range.start);
        let last = lines.partition_point(|line| line.range.start <= range.end);
        first..last.max(first)
    };
    let clip = |range: &Range<usize>, line: usize| {
        let line = &lines[line].range;
        range.start.max(line.start)..range.end.min(line.end)
    };
    let pills: Vec<(Range<usize>, &str)> = edit.pills().collect();
    for (range, id) in &pills {
        for line in touched(range) {
            syntax[line].pills.push((range.clone(), id));
        }
    }
    for mark in edit.marks() {
        if matches!(mark.mark, Mark::Bold | Mark::Italic | Mark::Underline | Mark::Strike | Mark::Code | Mark::Link(_))
        {
            for line in touched(&mark.range()) {
                syntax[line].marks.push(mark);
            }
        }
    }
    let styles = source.styles();
    let mut markers: Vec<Range<usize>> =
        styles.iter().filter(|styled| styled.style == Style::Marker).map(|styled| styled.range.clone()).collect();
    markers.sort_unstable_by_key(|range| range.start);
    let mut ends = markers.clone();
    ends.sort_unstable_by_key(|range| range.end);
    let holds_pill =
        |range: &Range<usize>| pills.iter().any(|(pill, _)| range.start < pill.end && pill.start < range.end);
    let mut escaped: Vec<usize> =
        matrix_core::markdown::address_escapes(&source.text).into_iter().filter_map(|at| source.field(at)).collect();
    for styled in &styles {
        let range = styled.range.clone();
        for line in touched(&range) {
            syntax[line].bounds.extend([range.start, range.end]);
        }
        match styled.style {
            Style::Marker => {
                for line in touched(&range) {
                    syntax[line].markers.push(clip(&range, line));
                }
            }
            Style::Code | Style::CodeBlock if holds_pill(&range) => {
                let from = markers.partition_point(|marker| marker.start < range.start);
                for marker in markers[from..].iter().take_while(|marker| marker.start < range.end) {
                    let typed = edit.text[marker.clone()].char_indices();
                    escaped.extend(typed.filter(|(_, c)| matches!(c, '`' | '~')).map(|(at, _)| marker.start + at));
                }
                // The toolbar's formatting still keeps out of what was typed as code.
                for line in touched(&range) {
                    syntax[line].literal.push(clip(&range, line));
                }
            }
            Style::Code | Style::CodeBlock | Style::Table => {
                for line in touched(&range) {
                    syntax[line].literal.push(clip(&range, line));
                }
            }
            Style::Strong | Style::Emphasis | Style::Strike | Style::Link => {
                // Its words: after a marker opening it, before one closing it.
                let opening = markers.binary_search_by_key(&range.start, |marker| marker.start).ok();
                let closing = ends.binary_search_by_key(&range.end, |marker| marker.end).ok();
                let words =
                    opening.map_or(range.start, |at| markers[at].end)..closing.map_or(range.end, |at| ends[at].start);
                for line in touched(&range) {
                    let line = &mut syntax[line];
                    line.elements.push((range.clone(), words.clone()));
                    if styled.style == Style::Link {
                        line.links.push(range.clone());
                    }
                }
            }
            _ => {}
        }
    }
    escaped.sort_unstable();
    escaped.dedup();
    for at in escaped {
        for line in touched(&(at..at)) {
            syntax[line].escaped.push(at);
        }
    }
    for line in &mut syntax {
        for ranges in [&mut line.literal, &mut line.markers, &mut line.links] {
            ranges.sort_unstable_by_key(|range| range.start);
        }
        line.bounds.sort_unstable();
        line.bounds.dedup();
    }
    syntax
}

/// A field's text as its Markdown reads, byte for byte: each pill and each stretch of the
/// toolbar's inline code and links as the punctuation-bounded pieces it goes as
/// ([`piece_mark`]), so nothing in its words counts (the blank space at a stretch's edges stays,
/// as it goes outside its pieces), and each line of a code block made with the toolbar as
/// letters, since it goes in a fence of its own.
fn markdown_source(edit: &TextEdit) -> String {
    use matrix_core::markdown::Style;
    let mut masked = edit.text.clone();
    let code =
        edit.paragraphs().into_iter().filter(|line| line.block == Block::Code).map(|line| (line.range, 'x', false));
    let inline = edit.marks().iter().filter(|mark| mark.mark == Mark::Code).map(|mark| (mark.range(), ',', true));
    // A pill goes as one piece, the blank space at its edges and all.
    let pills = edit.pills().map(|(range, _)| (range, ',', false));
    mask(&mut masked, code.chain(inline).chain(pills));
    let links: Vec<Range<usize>> =
        edit.marks().iter().filter(|mark| matches!(mark.mark, Mark::Link(_))).map(rune::MarkRange::range).collect();
    if !links.is_empty() {
        // A link or code typed as Markdown under a toolbar link stays one: the toolbar's keeps
        // out of it.
        let mut typed: Vec<Range<usize>> = matrix_core::markdown::styles(&masked)
            .into_iter()
            .filter(|styled| matches!(styled.style, Style::Link | Style::Code))
            .map(|styled| styled.range)
            .collect();
        typed.sort_unstable_by_key(|range| range.start);
        let words = links.into_iter().flat_map(|link| without(link, &typed));
        mask(&mut masked, words.map(|range| (range, ',', true)));
    }
    masked
}

/// Writes each of `stretches` over `text` at the same length, line by line (a line break stays
/// one), as `x`s between two of its `edge`: a code block's line all letters (`x`), a pill and the
/// toolbar's code or a link's words as a punctuation-bounded piece (`,`). Where it keeps its
/// blank edges (code, a link), they stay as typed, since they go outside the piece's tags.
fn mask(text: &mut String, stretches: impl Iterator<Item = (Range<usize>, char, bool)>) {
    for (range, edge, keeps_edges) in stretches {
        let fill: Vec<String> = text[range.clone()]
            .split('\n')
            .map(|part| {
                let (lead, words, trail) = match keeps_edges {
                    false => ("", part, ""),
                    true => {
                        let (start, words) = (part.len() - part.trim_start().len(), part.trim());
                        (&part[..start], words, &part[start + words.len()..])
                    }
                };
                let mask = match words.len() {
                    0 | 1 => edge.to_string().repeat(words.len()),
                    length => format!("{edge}{}{edge}", "x".repeat(length - 2)),
                };
                format!("{lead}{mask}{trail}")
            })
            .collect();
        text.replace_range(range, &fill.join("\n"));
    }
}

/// `range` without the stretches in `out` (sorted by start), each part that's left on its own.
fn without(range: Range<usize>, out: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let mut at = range.start;
    for cut in out.iter().take_while(|cut| cut.start < range.end) {
        if cut.end <= at {
            continue;
        }
        if at < cut.start {
            parts.push(at..cut.start);
        }
        at = cut.end;
    }
    if at < range.end {
        parts.push(at..range.end);
    }
    parts
}

/// `part` widened over each element whose words it covers, and those elements.
fn covering(mut part: Range<usize>, elements: &[(Range<usize>, Range<usize>)]) -> (Range<usize>, Vec<Range<usize>>) {
    loop {
        let wider = elements
            .iter()
            .filter(|(_, words)| words.start < words.end && part.start <= words.start && words.end <= part.end)
            .fold(part.clone(), |part, (element, _)| part.start.min(element.start)..part.end.max(element.end));
        if wider == part {
            break;
        }
        part = wider;
    }
    let covered = elements
        .iter()
        .map(|(element, _)| element.clone())
        .filter(|e| part.start <= e.start && e.end <= part.end)
        .collect();
    (part, covered)
}

/// A line's words as Markdown: typed as they are, the toolbar's inline formatting around them as
/// [`piece_mark`]s of HTML tags (nested, closed and opened again where they cross), each pill as
/// its own. The formatting keeps out of typed code, tables and Markdown's syntax, goes around
/// an element whose words it covers, breaks where Markdown's other elements do, and leaves out
/// the blank space at its edges; a link keeps out of typed links and pills, code made with the
/// toolbar keeps out of pills, and Markdown reads nothing in it.
fn inline_markdown(text: &str, line: Range<usize>, syntax: &LineSyntax<'_>, pieces: &mut Vec<Piece>) -> String {
    let pill_ranges: Vec<Range<usize>> = syntax.pills.iter().map(|(range, _)| range.clone()).collect();
    // Each stretch of formatting, as (range, opening tag, closing tag, literal: code or a link,
    // whose words read nothing as Markdown).
    let mut spans: Vec<(Range<usize>, String, &str, bool)> = Vec::new();
    for mark in &syntax.marks {
        let (open, close) = match &mark.mark {
            Mark::Bold => ("<strong>".to_owned(), "</strong>"),
            Mark::Italic => ("<em>".to_owned(), "</em>"),
            Mark::Underline => ("<u>".to_owned(), "</u>"),
            Mark::Strike => ("<del>".to_owned(), "</del>"),
            Mark::Code => ("<code>".to_owned(), "</code>"),
            Mark::Link(url) => (format!("<a href=\"{}\">", matrix_core::html::escape(url)), "</a>"),
            _ => continue,
        };
        // Code and a link's words read nothing as Markdown (a link pasted as `__init__.py`).
        let literal = matches!(mark.mark, Mark::Code | Mark::Link(_));
        let range = mark.start.max(line.start)..mark.end.min(line.end);
        if range.start >= range.end {
            continue;
        }
        let mut out = syntax.literal.clone();
        // Code shows no pills, and links don't nest: a mention is one.
        if literal {
            out.extend(pill_ranges.iter().cloned());
        }
        if matches!(mark.mark, Mark::Link(_)) {
            out.extend(syntax.links.iter().cloned());
        }
        out.sort_unstable_by_key(|range| range.start);
        for part in without(range, &out) {
            // Code and a link's words read nothing as Markdown: they go inside the elements they
            // meet.
            let (part, covered) = if literal { (part, Vec::new()) } else { covering(part, &syntax.elements) };
            let inside = |at: &Range<usize>| covered.iter().any(|e| e.start <= at.start && at.end <= e.end);
            let markers: Vec<Range<usize>> = syntax.markers.iter().filter(|m| !inside(m)).cloned().collect();
            for piece in without(part, &markers) {
                let from = syntax.bounds.partition_point(|at| *at <= piece.start);
                let to = syntax.bounds.partition_point(|at| *at < piece.end);
                let cuts = syntax.bounds[from..to.max(from)]
                    .iter()
                    .copied()
                    .filter(|at| !covered.iter().any(|e| e.start <= *at && *at <= e.end));
                let mut start = piece.start;
                for end in cuts.chain([piece.end]) {
                    let words = &text[start..end];
                    let (first, last) = (
                        start + (words.len() - words.trim_start().len()),
                        end - (words.len() - words.trim_end().len()),
                    );
                    if first < last {
                        spans.push((first..last, open.clone(), close, literal));
                    }
                    start = end;
                }
            }
        }
    }
    let inside_pill = |at: &usize| pill_ranges.iter().any(|pill| pill.start < *at && *at < pill.end);
    let mut bounds: Vec<usize> = spans
        .iter()
        .flat_map(|(range, ..)| [range.start, range.end])
        .chain(pill_ranges.iter().flat_map(|range| [range.start, range.end]))
        .chain([line.start, line.end])
        .filter(|at| !inside_pill(at))
        .collect();
    bounds.sort_unstable();
    bounds.dedup();
    let mut out = String::new();
    // A piece of formatting at `at`, its ends read as what's beside it ([`piece_mark`]); a pill's
    // or a literal span's piece (no `at`), and one beside them, read as punctuation, as they're
    // read for the preview ([`markdown_source`]).
    let bounded: Vec<Range<usize>> =
        pill_ranges.iter().cloned().chain(spans.iter().filter(|span| span.3).map(|span| span.0.clone())).collect();
    let put = |out: &mut String, pieces: &mut Vec<Piece>, at: Option<usize>, html: String, words: Option<&str>| {
        let bounded_at = |at: usize, edge: fn(&Range<usize>) -> usize| bounded.iter().any(|range| edge(range) == at);
        let before =
            at.and_then(|at| text[line.start..at].chars().next_back().filter(|_| !bounded_at(at, |range| range.end)));
        let after =
            at.and_then(|at| text[at..line.end].chars().next().filter(|_| !bounded_at(at, |range| range.start)));
        out.push_str(&piece_mark(pieces.len(), before, after));
        pieces.push(Piece { html, words: words.map(str::to_owned) });
    };
    // The spans open now, outermost first.
    let mut open: Vec<usize> = Vec::new();
    let mut opened = vec![false; spans.len()];
    for pair in bounds.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let active = |span: &usize| spans[*span].0.start <= from && to <= spans[*span].0.end;
        // Close back to the first that ends here, then open what starts, longest first.
        if let Some(depth) = open.iter().position(|span| !active(span)) {
            for span in open.drain(depth..).rev() {
                opened[span] = false;
                put(&mut out, pieces, (!spans[span].3).then_some(from), spans[span].2.to_owned(), None);
            }
        }
        let mut starting: Vec<usize> = (0..spans.len()).filter(|span| !opened[*span] && active(span)).collect();
        starting.sort_by_key(|span| (spans[*span].0.start, std::cmp::Reverse(spans[*span].0.end)));
        for span in starting {
            put(&mut out, pieces, (!spans[span].3).then_some(from), spans[span].1.clone(), None);
            opened[span] = true;
            open.push(span);
        }
        if let Some((range, id)) = syntax.pills.iter().find(|(range, _)| range.start == from) {
            let label = &text[range.clone()];
            // Where it can't go as a pill (a link's address), a spoiler still hides its words.
            let words = if *id == "spoiler" { SPOILER_FALLBACK } else { label };
            put(&mut out, pieces, None, matrix_core::html::pill(id, label), Some(words));
            continue;
        }
        let code = open.iter().any(|span| spans[*span].3);
        for (offset, c) in text[from..to].char_indices() {
            if syntax.escaped.binary_search(&(from + offset)).is_ok() || (code && c.is_ascii_punctuation()) {
                out.push('\\');
            }
            // The characters marking a piece are never words.
            out.push(if PIECE_CHARS.contains(&c) { '\u{fffd}' } else { c });
        }
    }
    for span in open.into_iter().rev() {
        put(&mut out, pieces, (!spans[span].3).then_some(line.end), spans[span].2.to_owned(), None);
    }
    out
}

/// Whether the caret is on a paragraph, quote or list line in a Markdown code fence, from its
/// opening line to before its closing one.
pub(super) fn in_code_fence(edit: &TextEdit) -> bool {
    match edit.active_block() {
        // A toolbar code line in a typed fence goes as a line of it ([`lay_out`]).
        Block::Code => {
            let line = edit.line_of_byte(edit.focus);
            Source::new(edit, &edit.paragraphs(), command_len(edit)).fenced.get(line).is_some_and(|fenced| *fenced)
        }
        _ => caret_fence(edit).is_some(),
    }
}

/// The Markdown code fence the caret's line is in.
fn caret_fence(edit: &TextEdit) -> Option<matrix_core::markdown::Fence> {
    let line = edit.line_of_byte(edit.focus);
    code_fences(edit).into_iter().find(|fence| fence.open <= line && fence.close.is_none_or(|close| line < close))
}

/// The fences in a field, as Markdown reads it once sent ([`Source`]): in a quote or list item
/// too, typed or made with the toolbar (code blocks made with it hold none). A slash command's
/// name isn't part of its line: `/plain ```` opens one too. The toolbar's inline code and pills
/// hold none.
fn code_fences(edit: &TextEdit) -> Vec<matrix_core::markdown::Fence> {
    Source::new(edit, &edit.paragraphs(), command_len(edit)).fences()
}

/// What Markdown finds in a field, by its bytes, as it reads once sent ([`Source`]): what the
/// field's preview styles.
pub fn markdown_styles(edit: &TextEdit) -> Vec<matrix_core::markdown::Styled> {
    Source::new(edit, &edit.paragraphs(), command_len(edit)).styles()
}

/// What starts each line of the fence the caret is in, as typed on its opening line: its quote
/// markers and its list item's indent (`> - ```` goes on with `>   `).
fn fence_prefix(edit: &TextEdit, fence: matrix_core::markdown::Fence) -> String {
    let paragraphs = edit.paragraphs();
    let Some(open) = paragraphs.get(fence.open).cloned() else { return String::new() };
    let typed = line_text(&edit.text, &open, command_len(edit));
    let mut before = typed.find(['`', '~']).map_or("", |at| &typed[..at]);
    // On a toolbar list item's first line with words, the spaces before them are its marker's
    // ([`lay_out`]): its later lines are indented by them already.
    let mut item = fence.open;
    while item > 0 && paragraphs[item].soft_break && paragraphs[item - 1].block == open.block {
        item -= 1;
    }
    let wordless = paragraphs[item..fence.open].iter().all(|line| edit.text[line.range.clone()].trim().is_empty());
    if matches!(open.block, Block::Bullet(_) | Block::Numbered(_)) && wordless {
        before = before.trim_start_matches(' ');
    }
    before.chars().map(|c| if c == '>' || c.is_whitespace() { c } else { ' ' }).collect()
}

/// Keeps `lines`, just broken off a line of code, in `block`: a toolbar quote's stay quoted, and
/// a toolbar list's go on in its item, as Shift+Enter would.
fn keep_in_block(edit: &mut TextEdit, block: Block, lines: Range<usize>) {
    if lines.is_empty() || !matches!(block, Block::Quote | Block::Bullet(_) | Block::Numbered(_)) {
        return;
    }
    let mut blocks = edit.blocks().to_vec();
    for slot in blocks.iter_mut().skip(lines.start).take(lines.len()) {
        *slot = block;
    }
    edit.set_blocks(blocks);
    if block != Block::Quote {
        let mut soft = edit.soft_breaks().to_vec();
        soft.extend(lines.map(|line| line as u32));
        soft.sort_unstable();
        soft.dedup();
        edit.set_soft_breaks(soft);
    }
}

/// A line of `text` as Markdown reads it: without the slash command's name (`command` bytes).
fn line_text<'a>(text: &'a str, line: &rune::ParagraphInfo, command: usize) -> &'a str {
    &text[line_range(text, line, command)]
}

/// Where a line of `text` is as Markdown reads it ([`line_text`]).
fn line_range(text: &str, line: &rune::ParagraphInfo, command: usize) -> Range<usize> {
    if command <= line.range.start {
        return line.range.clone();
    }
    let start = command.min(line.range.end);
    let typed = &text[start..line.range.end];
    start + typed.len() - typed.trim_start().len()..line.range.end
}

/// How many bytes a slash command's name takes at the start of the field; 0 for a message.
fn command_len(edit: &TextEdit) -> usize {
    match super::slash::parse(&edit.text) {
        super::slash::Parsed::Command { len, .. } => len,
        _ => 0,
    }
}

/// Writes each of a field's code blocks that has a language (`code`: a message's code blocks,
/// as [`matrix_core::html::code_blocks`] reads them) as the Markdown code fence it came from,
/// so editing a message keeps its blocks and their languages: Rune's code blocks carry no
/// language and join when they follow each other. Each fence is longer than any line of
/// backticks in its code, which would otherwise close it. A blank line Rune put between blocks
/// becomes an ordinary line. Left alone when the field's code doesn't line up with `code`.
fn fence_code_blocks(field: &mut TextEdit, code: &[matrix_core::html::CodeBlock]) {
    let lines = field.paragraphs();
    let placed = super::place_code(field, code);
    // A block in a language goes back as its fence; so does one right beside another block,
    // which would otherwise join it.
    let beside = |block: &super::PlacedCode<'_>| {
        placed.iter().any(|other| other.last + 1 == block.first || block.last + 1 == other.first)
    };
    let fenced: Vec<(usize, usize, &str)> = placed
        .iter()
        .filter(|block| block.language.is_some() || beside(block))
        .map(|block| (block.first, block.last, block.language.unwrap_or_default()))
        .collect();
    if fenced.is_empty() {
        return;
    }
    let mut blocks = Vec::new();
    let mut soft_breaks = Vec::new();
    for line in &lines {
        let fence = fenced.iter().find(|&&(first, last, _)| first <= line.index && line.index <= last);
        if fence.is_some_and(|&(first, _, _)| first == line.index) {
            blocks.push(Block::Paragraph);
        }
        if line.soft_break && fence.is_none() {
            soft_breaks.push(blocks.len() as u32);
        }
        let in_place = placed.iter().any(|block| block.first <= line.index && line.index <= block.last);
        let block =
            if fence.is_some() || (line.block == Block::Code && !in_place) { Block::Paragraph } else { line.block };
        blocks.push(block);
        if fence.is_some_and(|&(_, last, _)| last == line.index) {
            blocks.push(Block::Paragraph);
        }
    }
    // From the end, so each block's place still holds.
    for &(first, last, language) in fenced.iter().rev() {
        let longest = lines[first..=last]
            .iter()
            .map(|line| field.text[line.range.clone()].trim())
            .filter(|text| !text.is_empty() && text.chars().all(|c| c == '`'))
            .map(str::len)
            .max()
            .unwrap_or(0);
        let ticks = "`".repeat(longest.max(2) + 1);
        let end = lines[last].range.end;
        field.set_selection(end, end);
        field.insert(&format!("\n{ticks}"));
        let start = lines[first].range.start;
        field.set_selection(start, start);
        field.insert(&format!("{ticks}{language}\n"));
    }
    field.set_blocks(blocks);
    field.set_soft_breaks(soft_breaks);
}

/// The field with [`Emoticons::AsEmoji`]: its text emoticons as emoji
/// (`matrix_core::emoticons`), but not in code (the toolbar's or Markdown's), links or pills
/// (mentions, maths, spoilers), which go as typed.
fn with_emoji(edit: &TextEdit, emoticons: Emoticons) -> std::borrow::Cow<'_, TextEdit> {
    use matrix_core::markdown::Style;
    if emoticons == Emoticons::AsTyped {
        return std::borrow::Cow::Borrowed(edit);
    }
    let kept: Vec<std::ops::Range<usize>> = edit
        .marks()
        .iter()
        .filter(|mark| matches!(mark.mark, Mark::Code | Mark::Link(_) | Mark::Pill(_)))
        .map(rune::MarkRange::range)
        .chain(edit.paragraphs().into_iter().filter(|p| p.block == Block::Code).map(|p| p.range))
        .chain(
            markdown_styles(edit)
                .into_iter()
                .filter(|styled| matches!(styled.style, Style::Code | Style::CodeBlock | Style::Link))
                .map(|styled| styled.range),
        )
        .collect();
    let found: Vec<_> = matrix_core::emoticons::find(&edit.text)
        .into_iter()
        .filter(|(range, _)| !kept.iter().any(|kept| kept.start < range.end && range.start < kept.end))
        .collect();
    if found.is_empty() {
        return std::borrow::Cow::Borrowed(edit);
    }
    let mut sent = edit.clone();
    // From the end, so each range still points at its emoticon.
    for (range, emoji) in found.into_iter().rev() {
        sent.set_selection(range.start, range.end);
        sent.insert(emoji);
    }
    std::borrow::Cow::Owned(sent)
}

/// What a spoiler's words become in a message's plain body: the same in every language, as
/// it goes to everyone.
pub(super) const SPOILER_FALLBACK: &str = matrix_core::html::SPOILER_FALLBACK;

/// A field's plain body: its text, with each spoiler's words kept out of it, as clients that
/// show only the body would show them to everyone. Blank space around it goes, but code that
/// starts it keeps its first line's indentation.
pub(super) fn body_of(edit: &TextEdit) -> String {
    let starts_with_code = edit
        .paragraphs()
        .into_iter()
        .find(|line| !edit.text[line.range.clone()].trim().is_empty())
        .is_some_and(|line| line.block == Block::Code)
        || matrix_core::markdown::opening_code(&edit.text).is_some();
    let mut body = edit.text.clone();
    let mut spoilers: Vec<_> = edit.pills().filter(|(_, id)| *id == "spoiler").map(|(range, _)| range).collect();
    spoilers.sort_by_key(|range| std::cmp::Reverse(range.start));
    for range in spoilers {
        body.replace_range(range, SPOILER_FALLBACK);
    }
    if !starts_with_code {
        return body.trim().to_owned();
    }
    let text = body.len() - body.trim_start().len();
    let first_line = body[..text].rfind('\n').map_or(0, |at| at + 1);
    body[first_line..].trim_end().to_owned()
}

/// Whom a field's pills mention on purpose.
pub(super) fn mentions_of(edit: &TextEdit) -> matrix_core::Mentions {
    let mut mentions = matrix_core::Mentions::default();
    for (_, id) in edit.pills() {
        if id == "everyone" {
            mentions.room = true;
        } else if let Some(user) = id.strip_prefix("user:")
            && !mentions.user_ids.iter().any(|known| known == user)
        {
            mentions.user_ids.push(user.to_owned());
        }
    }
    mentions
}

/// Puts Matrix HTML into a field, its mentions, spoilers, maths and custom emoji as pills.
fn paste_matrix_html(field: &mut TextEdit, html: &str, body: &str) {
    let pills = matrix_core::html::to_pills(html, matrix_core::html::Pills::Compose);
    let _ = field.paste_html_with_pills(&pills, body);
}

/// The field a message was written in, when it was written in Markdown, as this app and most
/// clients send it: its body is the Markdown as typed, each pill's words in it, and its HTML is
/// made from that Markdown. The body comes back with the HTML's pills (mentions, custom emoji,
/// spoilers) in place of their words, and counts only when it makes the message's HTML again
/// (read as a field reads it, so how a server or sanitiser spells HTML doesn't matter). `None`
/// for HTML written another way (a rich-text editor's, or the toolbar's before Markdown).
fn typed_field(body: &str, html: &str) -> Option<TextEdit> {
    // A pill's words in an address or other syntax aren't the pill.
    let syntax: Vec<Range<usize>> = matrix_core::markdown::styles(body)
        .into_iter()
        .filter(|styled| styled.style == matrix_core::markdown::Style::Marker)
        .map(|styled| styled.range)
        .collect();
    let field = with_pills(body, &sent_field(html), &syntax, |id, label| {
        Some(if id == "spoiler" { SPOILER_FALLBACK } else { label }.to_owned())
    })?;
    matrix_core::html::same(&html_of(&field)?, html).then_some(field)
}

/// `html` as a field reads it, its mentions, spoilers, maths and custom emoji as pills.
fn sent_field(html: &str) -> TextEdit {
    TextEdit::from_html(&matrix_core::html::to_pills(html, matrix_core::html::Pills::Compose))
}

/// A field holding `text`, each of `sent`'s pills in place of how `text` spells it
/// (`spelling(id, label)`; a pill without one stays words). Pills are found in order: the same
/// words before a pill that aren't one come before it in `text` too, and spellings overlapping
/// `syntax` don't count. `None` when a pill's spelling isn't there.
fn with_pills(
    text: &str,
    sent: &TextEdit,
    syntax: &[Range<usize>],
    spelling: impl Fn(&str, &str) -> Option<String>,
) -> Option<TextEdit> {
    let mut field = new_edit();
    let mut at = 0;
    // Where the last pill ended in `sent`'s words.
    let mut after = 0;
    for (range, id) in sent.pills() {
        let label = &sent.text[range.clone()];
        let Some(words) = spelling(id, label).filter(|words| !words.is_empty()) else { continue };
        let before = sent.text.get(after..range.start).map_or(0, |text| text.matches(words.as_str()).count());
        let found = text[at..]
            .match_indices(words.as_str())
            .map(|(offset, _)| at + offset)
            .filter(|start| !syntax.iter().any(|range| range.start < start + words.len() && *start < range.end))
            .nth(before)?;
        field.insert(&text[at..found]);
        field.insert_pill(id, label);
        at = found + words.len();
        after = range.end;
    }
    field.insert(&text[at..]);
    Some(field)
}

/// [`Composer::formatted_paste`] on `edit`.
fn paste_formatted(edit: &mut TextEdit, text: &str, html: &str) -> bool {
    if styled(html) {
        return false;
    }
    let field = TextEdit::from_html(html);
    let text = text.replace("\r\n", "\n");
    // Each character that isn't blank space: where, how long, and which.
    let shown = |text: &str| -> Vec<(usize, usize, char)> {
        text.char_indices().filter(|(_, c)| !c.is_whitespace()).map(|(at, c)| (at, c.len_utf8(), c)).collect()
    };
    let (theirs, ours) = (shown(&field.text), shown(&text));
    if theirs.len() != ours.len() || theirs.iter().zip(&ours).any(|(a, b)| a.2 != b.2) {
        return false;
    }
    let marks: Vec<&rune::MarkRange> =
        field.marks().iter().filter(|mark| !matches!(mark.mark, Mark::Pill(_))).collect();
    let mut placed = placed_blocks(&field, &text, &theirs, &ours);
    let (start, end) = (edit.anchor.min(edit.focus), edit.anchor.max(edit.focus));
    let first = edit.line_of_byte(start);
    let paragraphs = edit.paragraphs();
    let (line, last) = (paragraphs.get(first), paragraphs.get(edit.line_of_byte(end)));
    let before = line.is_none_or(|line| line.range.start == start);
    let after = last.is_none_or(|last| last.range.end == end);
    let into = line.map_or(Block::Paragraph, |line| line.block);
    if into != Block::Paragraph || !before || (placed.len() == 1 && !after) {
        placed[0] = None;
    }
    let blocks = placed.iter().flatten().any(|(block, _)| *block != Block::Paragraph);
    if marks.is_empty() && !blocks {
        return false;
    }
    edit.undo_group(|edit| {
        paste_unlinked(edit, &text);
        let mapped = marks.iter().filter_map(|mark| {
            let from = theirs.partition_point(|shown| shown.0 < mark.start);
            let to = theirs.partition_point(|shown| shown.0 < mark.end);
            let last = ours.get(to.checked_sub(1)?)?;
            (from < to).then(|| rune::MarkRange::new(start + ours[from].0..start + last.0 + last.1, mark.mark.clone()))
        });
        let all = edit.marks().iter().cloned().chain(mapped).collect();
        edit.set_marks(all);
        if blocks {
            let mut kept = edit.blocks().to_vec();
            let mut soft = edit.soft_breaks().to_vec();
            for (at, (block, soft_break)) in placed.iter().enumerate().filter_map(|(at, line)| Some((at, (*line)?))) {
                if let Some(slot) = kept.get_mut(first + at) {
                    *slot = block;
                }
                if soft_break {
                    soft.push((first + at) as u32);
                }
            }
            soft.sort_unstable();
            soft.dedup();
            edit.set_blocks(kept);
            edit.set_soft_breaks(soft);
        }
    });
    true
}

/// Pastes `text` keeping out of a link it replaces: one selected and pasted over would spread
/// over it, making its Markdown the link's words. Other formatting stays, toolbar code keeping
/// the words literal.
fn paste_unlinked(edit: &mut TextEdit, text: &str) {
    let start = edit.anchor.min(edit.focus);
    let kept = edit.text.len() - (edit.anchor.max(edit.focus) - start);
    edit.paste(text);
    let pasted = start..start + (edit.text.len() - kept);
    let marks = edit
        .marks()
        .iter()
        .flat_map(|mark| {
            let parts = match mark.mark {
                Mark::Link(_) => [mark.start..mark.end.min(pasted.start), mark.start.max(pasted.end)..mark.end],
                _ => [mark.start..mark.end, 0..0],
            };
            parts
                .into_iter()
                .filter(|range| range.start < range.end)
                .map(|range| rune::MarkRange::new(range, mark.mark.clone()))
        })
        .collect();
    edit.set_marks(marks);
}

/// Whether `html` styles an element (another app's copy): a tag with a `style` attribute, not
/// `style=` in words or in an attribute's value.
fn styled(html: &str) -> bool {
    // Whether in a tag, the quote its value is in, the word so far and whether blank space ended
    // it (`style = x`).
    let (mut tag, mut quote, mut word, mut ended) = (false, None, String::new(), false);
    // Comments hold no attributes (and maybe a lone quote).
    let (mut bare, mut rest) = (String::new(), html);
    while let Some(at) = rest.find("<!--") {
        bare.push_str(&rest[..at]);
        rest = rest[at..].find("-->").map_or("", |end| &rest[at + end + 3..]);
    }
    bare.push_str(rest);
    for c in bare.chars().map(|c| c.to_ascii_lowercase()) {
        match (tag, quote) {
            (false, _) => tag = c == '<',
            (true, Some(open)) => {
                if c == open {
                    quote = None;
                }
            }
            (true, None) => match c {
                '"' | '\'' => quote = Some(c),
                '>' => tag = false,
                '=' if word == "style" => return true,
                '/' | '=' => word.clear(),
                c if c.is_whitespace() => ended = true,
                c => {
                    if std::mem::take(&mut ended) {
                        word.clear();
                    }
                    word.push(c);
                }
            },
        }
        if !tag || quote.is_some() {
            word.clear();
            ended = false;
        }
    }
    false
}

/// Each line of `text` with the block (and soft break) its `field` copy gives it: line for line
/// when the line counts match, else each field line with words on the text line holding its
/// first shown character, the blank ones between filling the gap from its end, and a blank line
/// left over going on in the block before it.
fn placed_blocks(
    field: &TextEdit,
    text: &str,
    theirs: &[(usize, usize, char)],
    ours: &[(usize, usize, char)],
) -> Vec<Option<(Block, bool)>> {
    let lines = field.paragraphs();
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    if lines.len() == starts.len() {
        return lines.iter().map(|line| Some((line.block, line.soft_break))).collect();
    }
    let mut placed = vec![None; starts.len()];
    // Each field line with words and the text line it's placed on, in order.
    let mut anchors: Vec<(usize, usize)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let shown = theirs.partition_point(|shown| shown.0 < line.range.start);
        if theirs.get(shown).is_some_and(|shown| shown.0 < line.range.end)
            && let Some(ours) = ours.get(shown)
        {
            let at = starts.partition_point(|start| *start <= ours.0).saturating_sub(1);
            if let Some(slot) = placed.get_mut(at) {
                *slot = Some((line.block, line.soft_break));
                anchors.push((index, at));
            }
        }
    }
    // The field's blank lines between two placed ones fill the gap from its end: the `<br>`s
    // that go missing end the block before it.
    for pair in anchors.windows(2) {
        let [(from, above), (to, below)] = [pair[0], pair[1]];
        for (line, at) in lines[from + 1..to].iter().rev().zip((above + 1..below).rev()) {
            placed[at] = Some((line.block, line.soft_break));
        }
    }
    let mut before = None;
    for at in 0..placed.len() {
        match placed[at] {
            Some((block, _)) => before = Some(block),
            None if placed[at..].iter().any(Option::is_some) => {
                placed[at] = before.map(|block| (block, true));
            }
            None => {}
        }
    }
    placed
}

/// Whether `html` holds what a field can't (a table, a heading, a rule), which editing keeps
/// as Markdown.
pub(super) fn holds_markdown_only(html: &str) -> bool {
    let html = html.to_ascii_lowercase();
    ["<table", "<h1", "<h2", "<h3", "<h4", "<h5", "<h6", "<hr"].into_iter().any(|tag| html.contains(tag))
}

/// Whether sending `field` unchanged keeps `html`'s words, rather than reading Markdown in them.
fn keeps_words(field: &TextEdit, html: &str) -> bool {
    let words = |html: &str| -> String { sent_field(html).text.split_whitespace().collect() };
    html_of(field).is_none_or(|sent| words(&sent) == words(html))
}

/// `markdown`, written from `html` ([`matrix_core::html::to_editable_markdown`]), in a field,
/// its mentions, custom emoji, spoilers and formulas as pills again; `None` when a spoiler or
/// formula can't be put back.
fn markdown_field(markdown: &str, html: &str) -> Option<TextEdit> {
    let held = std::cell::Cell::new(0);
    let field = with_pills(markdown, &sent_field(html), &[], |id, label| {
        if id == "spoiler" || id.starts_with("math") {
            let index = held.replace(held.get() + 1);
            return Some(matrix_core::html::held(index));
        }
        matrix_core::html::to_markdown(&matrix_core::html::pill(id, label))
    });
    field.filter(|field| !field.text.contains(PIECE_CHARS))
}

/// Which message an edit changes: the account's message `event_id` in the timeline `key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditTarget {
    pub account: AccountId,
    pub key: TimelineKey,
    pub event_id: String,
}

impl EditTarget {
    /// Whether both edit the same message, from whichever timeline (a thread's root shows in
    /// the room too).
    pub fn same_message(&self, other: &EditTarget) -> bool {
        self.account == other.account && self.key.room_id == other.key.room_id && self.event_id == other.event_id
    }
}

/// One of the user's messages being edited in a composer.
#[derive(Debug)]
pub struct Editing {
    pub target: EditTarget,
    /// The message as it read in the field, text and HTML: an edit leaving the field so isn't
    /// sent.
    original: (String, Option<String>),
    /// The draft set aside while editing.
    draft: Box<Draft>,
}

/// A message being written: the field, the message it answers and its attachments. It is set
/// aside while an edit takes the field, and kept per timeline while another one shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    edit: TextEdit,
    reply_to: Option<ReplyTarget>,
    attachments: Vec<Upload>,
}

impl Draft {
    /// Nothing written, answered or attached.
    pub fn is_empty(&self) -> bool {
        self.edit.text.trim().is_empty() && self.reply_to.is_none() && self.attachments.is_empty()
    }

    /// What of it this device's store keeps: the text and its formatting, unless blank.
    pub fn stored(&self) -> Option<matrix_core::Draft> {
        stored_draft(&self.edit)
    }

    /// Takes a draft read from the store as its text, the caret at its end.
    pub fn restore(&mut self, draft: &matrix_core::Draft) {
        self.edit = field_of(draft);
    }
}

/// A field holding a draft read from the store, the caret at its end.
fn field_of(draft: &matrix_core::Draft) -> TextEdit {
    let mut field = new_edit();
    match &draft.html {
        Some(html) => paste_matrix_html(&mut field, html, &draft.body),
        None => field.insert(&draft.body),
    }
    field.clear_history();
    field
}

/// A field's text and formatting as the store keeps a draft, unless blank. One with formatting
/// (pills included) keeps the field's own HTML, its Markdown as typed and its pills as they are
/// (`@room` included, which Matrix HTML writes as plain words): drafts stay on this device, and
/// restoring reads it as it reads a paste, so the draft comes back as it was written.
fn stored_draft(edit: &TextEdit) -> Option<matrix_core::Draft> {
    let formatted = !edit.marks().is_empty() || edit.blocks().iter().any(|b| *b != Block::Paragraph);
    let html = formatted.then(|| edit.to_html());
    (!edit.text.trim().is_empty()).then(|| matrix_core::Draft { body: edit.text.clone(), html })
}

/// An edit on its way: the message, its new text and formatting, and the field as the user left
/// it, which comes back if the edit fails.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub target: EditTarget,
    pub body: String,
    pub html: Option<String>,
    pub mentions: matrix_core::Mentions,
    field: TextEdit,
    original: (String, Option<String>),
}

/// A rich field limited to what Matrix HTML carries (no underline).
fn new_edit() -> TextEdit {
    TextEdit::new("")
        .rich()
        .allow_marks([
            Mark::Bold,
            Mark::Italic,
            Mark::Strike,
            Mark::Code,
            Mark::Link(String::new()),
            Mark::Pill(String::new()),
        ])
        .allow_blocks([Block::Bullet(0), Block::Numbered(0), Block::Quote, Block::Code])
}

impl Composer {
    pub fn is_active(&self, format: Format) -> bool {
        if let Some(pill) = format.pill() {
            let caret = self.edit.focus;
            return self.edit.pills().any(|(range, id)| id == pill && range.start < caret && caret <= range.end);
        }
        match (format.mark(), format.block()) {
            (Some(mark), _) => self.edit.has_mark(&mark),
            (_, Some(block)) => std::mem::discriminant(&self.edit.active_block()) == std::mem::discriminant(&block),
            _ => self.edit.active_link().is_some(),
        }
    }

    pub fn format(&mut self, format: Format) {
        if let Some(pill) = format.pill() {
            // A code block keeps no pills: a spoiler there would go out as plain code.
            if self.edit.active_block() == Block::Code {
                return;
            }
            // The selection becomes the pill; nothing selected, nothing to hide or typeset.
            let (start, end) = (self.edit.anchor.min(self.edit.focus), self.edit.anchor.max(self.edit.focus));
            let label = self.edit.text[start..end].trim().to_owned();
            if !label.is_empty() {
                self.edit.replace_with_pill(start..end, pill, &label);
            }
            return;
        }
        match (format.mark(), format.block()) {
            (Some(mark), _) => {
                let selection = (self.edit.anchor.min(self.edit.focus), self.edit.anchor.max(self.edit.focus));
                self.edit.toggle_mark(mark.clone());
                self.fresh = (selection.0 < selection.1 && self.edit.has_mark(&mark)).then_some((mark, selection.1));
            }
            // A code block keeps no pills: one over a spoiler, a mention or a formula would send
            // their words as plain code, so it isn't made there.
            (_, Some(Block::Code)) if self.pills_in_selected_paragraphs() => {}
            (_, Some(block)) => self.edit.toggle_block(block),
            _ if self.edit.active_link().is_some() => self.edit.set_link(None),
            _ => self.link = Some(TextEdit::new("https://")),
        }
    }

    /// Takes back the last change if it turned a pill into code: code blocks keep no pills, so
    /// a spoiler's words would go as plain code. However it happened (a key the field handles
    /// itself, an input method, a paste), a pill whose words now stand in a code block, no
    /// longer a pill, is one the change stripped. Called from `poll`; true when it undid.
    pub fn keep_pills(&mut self) -> bool {
        let seen = |edit: &TextEdit| -> Vec<(String, String)> {
            edit.pills().map(|(range, id)| (id.to_owned(), edit.text[range].to_owned())).collect()
        };
        let code = |edit: &TextEdit| -> String {
            edit.paragraphs()
                .into_iter()
                .filter(|paragraph| paragraph.block == Block::Code)
                .map(|paragraph| &edit.text[paragraph.range])
                .collect::<Vec<_>>()
                .join("\n")
        };
        let (now, code_now) = (seen(&self.edit), code(&self.edit));
        // Counted, not just looked for: of two alike pills, one may go while the other stays.
        let stripped = self.pills_seen.iter().any(|pill| {
            let pills = |pills: &[(String, String)]| pills.iter().filter(|other| *other == pill).count();
            let words = |code: &str| code.matches(pill.1.as_str()).count();
            pills(&now) < pills(&self.pills_seen) && words(&code_now) > words(&self.code_seen)
        });
        if stripped {
            self.edit.undo();
        }
        self.pills_seen = seen(&self.edit);
        self.code_seen = code(&self.edit);
        stripped
    }

    /// Whether a paste would land in a code block or a Markdown code fence, where text pastes
    /// plain: a spoiler copied there would lose its pill and go as plain words.
    pub fn pastes_into_code(&self) -> bool {
        let (start, end) = (self.edit.anchor.min(self.edit.focus), self.edit.anchor.max(self.edit.focus));
        self.in_code_fence()
            || self.edit.paragraphs().iter().any(|paragraph| {
                paragraph.block == Block::Code && paragraph.range.start <= end && start <= paragraph.range.end
            })
    }

    /// Whether the field's text starts inside a pill: a slash there is a spoiler's or a
    /// formula's words, not a command.
    pub fn starts_in_pill(&self) -> bool {
        let start = self.edit.text.len() - self.edit.text.trim_start().len();
        self.edit.pills().any(|(range, _)| range.contains(&start))
    }

    /// Whether a spoiler pill lies at or after byte `from`.
    pub fn spoiler_after(&self, from: usize) -> bool {
        self.edit.pills().any(|(range, id)| range.end > from && id == "spoiler")
    }

    /// Whether `key` would join a paragraph holding a pill onto a code block, whose lines keep no
    /// pills: a spoiler's words would then go as plain code. Such a key does nothing.
    pub fn would_strip_pills(&self, key: &rune::KeyEvent) -> bool {
        if self.edit.anchor != self.edit.focus {
            // Whatever replaces a selection (typing, Enter, deleting, cutting) joins its ends.
            let cut = matches!(&key.key, rune::Key::Text(text) if text.eq_ignore_ascii_case("x"))
                && (key.mods.ctrl || key.mods.cmd);
            let replaces = cut
                || (matches!(
                    key.key,
                    rune::Key::Backspace | rune::Key::Delete | rune::Key::Enter | rune::Key::Text(_)
                ) && !(key.mods.ctrl || key.mods.cmd));
            return replaces && self.replacing_selection_strips_pills();
        }
        let caret = self.edit.focus;
        let paragraphs = self.edit.paragraphs();
        let Some(at) = paragraphs.iter().position(|p| p.range.start <= caret && caret <= p.range.end) else {
            return false;
        };
        let (joined, into) = match key.key {
            rune::Key::Backspace if caret == paragraphs[at].range.start && at > 0 => (at, at - 1),
            rune::Key::Delete if caret == paragraphs[at].range.end && at + 1 < paragraphs.len() => (at + 1, at),
            _ => return false,
        };
        let (joined, into) = (&paragraphs[joined], &paragraphs[into]);
        let holds_pill =
            self.edit.pills().any(|(range, _)| joined.range.start <= range.start && range.end <= joined.range.end);
        into.block == Block::Code && joined.block != Block::Code && holds_pill
    }

    /// Whether replacing the selection would join a paragraph holding a pill (after the
    /// selection's end) onto a code block (where it starts). Pastes ask this too.
    pub fn replacing_selection_strips_pills(&self) -> bool {
        let (start, end) = (self.edit.anchor.min(self.edit.focus), self.edit.anchor.max(self.edit.focus));
        let paragraphs = self.edit.paragraphs();
        let holding = |at: usize| paragraphs.iter().find(|p| p.range.start <= at && at <= p.range.end);
        let (Some(first), Some(last)) = (holding(start), holding(end)) else { return false };
        first.index != last.index
            && first.block == Block::Code
            && last.block != Block::Code
            && self.edit.pills().any(|(range, _)| end <= range.start && range.end <= last.range.end)
    }

    /// Whether `field`, this field after a paste over its selection, took a spoiler after the
    /// selection out of its pill (a code block's last line taking in the rest of the line, which
    /// code keeps no pills in): its words would go as plain text. Each such spoiler is looked
    /// for as far from the end as it was, so pills the paste brings can't stand in for it.
    pub fn paste_loses_spoiler(&self, field: &TextEdit) -> bool {
        let end = self.edit.anchor.max(self.edit.focus);
        let (old, new) = (self.edit.text.len(), field.text.len());
        let moved = |at: usize| new.checked_sub(old - at);
        self.edit.pills().filter(|(range, id)| *id == "spoiler" && range.start >= end).any(|(range, _)| {
            let (Some(start), Some(stop)) = (moved(range.start), moved(range.end)) else { return true };
            !field.pills().any(|(pill, id)| id == "spoiler" && pill == (start..stop))
        })
    }

    /// Whether the editor's own paste of `content` (what follows a paste hook declining it)
    /// would take a spoiler after the selection out of its pill. Tried on a copy of the field,
    /// as the editor pastes: the app's own copies with their pills.
    pub fn editor_paste_loses_spoiler(&self, content: &rune::clipboard::ClipboardContent) -> bool {
        if !self.spoiler_after(self.edit.anchor.max(self.edit.focus)) {
            return false;
        }
        let mut field = self.edit.clone();
        match content.html() {
            Some(html) if content.has_own_pills() => drop(field.paste_html_with_pills(html, content.text())),
            Some(html) => drop(field.paste_html(html, content.text())),
            None => drop(field.paste(content.text())),
        }
        self.paste_loses_spoiler(&field)
    }

    /// Whether a pill lies in the paragraphs the selection touches.
    fn pills_in_selected_paragraphs(&self) -> bool {
        let text = &self.edit.text;
        let (start, end) = (self.edit.anchor.min(self.edit.focus), self.edit.anchor.max(self.edit.focus));
        let first = text[..start.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
        let last = text[end.min(text.len())..].find('\n').map_or(text.len(), |i| end + i);
        self.edit.pills().any(|(range, _)| range.start < last.max(first + 1) && first < range.end.max(range.start + 1))
    }

    /// Applies the typed URL to the selection and closes link entry.
    pub fn confirm_link(&mut self) {
        if let Some(url) = self.link.take().map(|edit| edit.text.trim().to_owned())
            && !url.is_empty()
            && url != "https://"
        {
            self.edit.set_link(Some(&url));
        }
    }

    /// Pastes a web address as a link: over a selection, the selection links to it; else the
    /// address goes in as a link, and what is typed after it stays plain. One undo step.
    pub fn paste_link(&mut self, url: &str) {
        self.edit.undo_group(|edit| {
            let (start, end) = (edit.anchor.min(edit.focus), edit.anchor.max(edit.focus));
            let end = if start == end {
                edit.insert(url);
                start + url.len()
            } else {
                end
            };
            edit.set_selection(start, end);
            edit.set_link(Some(url));
            edit.set_selection(end, end);
            // An empty selection arms the style typed next: without the link.
            edit.set_link(None);
        });
    }

    /// Puts a suggestion in for the word being typed (`query`), one undo step: a pill for a
    /// mention or custom emoji, the emoji itself, or a command's name; a space follows, so the
    /// next word starts at once.
    pub fn accept_suggestion(&mut self, query: &super::suggest::Query, suggestion: &super::suggest::Suggestion) {
        use super::suggest::Suggestion;
        let range = query.range.clone();
        let pill = match suggestion {
            Suggestion::Person { user_id, name, .. } => {
                matrix_core::html::mention_id(user_id).map(|id| (id, name.clone()))
            }
            Suggestion::Room { room_id, name, .. } => {
                matrix_core::html::mention_id(room_id).map(|id| (id, format!("#{name}")))
            }
            Suggestion::Everyone => Some(("everyone".to_owned(), "@room".to_owned())),
            Suggestion::Custom(image) => Some((format!("emote:{}", image.url), format!(":{}:", image.shortcode))),
            Suggestion::Emoji { .. } | Suggestion::Command(_) | Suggestion::Tag(_) => None,
        };
        self.edit.undo_group(|edit| {
            match (pill, suggestion) {
                (Some((id, label)), _) => edit.replace_with_pill(range, id, &label),
                (None, Suggestion::Emoji { emoji, .. }) => {
                    edit.set_selection(range.start, range.end);
                    edit.insert(emoji);
                }
                (None, Suggestion::Command(command)) => {
                    edit.set_selection(range.start, range.end);
                    edit.insert(&format!("/{}", command.name()));
                }
                (None, Suggestion::Tag(tag)) => {
                    edit.set_selection(range.start, range.end);
                    edit.insert(&format!("#{tag}"));
                }
                (None, _) => return,
            }
            edit.insert(" ");
        });
        self.suggest.reset();
    }

    /// Starts editing the user's message `event_id` in `key`: the field takes its text and
    /// formatting, and the draft (with its reply and attachments) is set aside until the edit
    /// is sent or dropped.
    pub fn start_edit(&mut self, target: EditTarget, body: &str, html: Option<&str>) {
        let mut field = new_edit();
        match html {
            // A message written in Markdown comes back as it was typed.
            Some(html) if let Some(typed) = typed_field(body, html) => field = typed,
            // Other HTML comes back as rich text, unless that can't hold it (a table, a heading)
            // or Markdown would read its words as formatting (a `/plain` message's stars,
            // another client's `__init__`): then as the Markdown that writes it, words escaped.
            Some(html) => {
                paste_matrix_html(&mut field, html, body);
                fence_code_blocks(&mut field, &matrix_core::html::code_blocks(html));
                if (holds_markdown_only(html) || !keeps_words(&field, html))
                    && let Some(markdown) = matrix_core::html::to_editable_markdown(html)
                    && let Some(edited) = markdown_field(&markdown, html)
                {
                    field = edited;
                }
            }
            None => field.insert(body),
        }
        field.clear_history();
        let original = (body_of(&field), html_of(&field));
        self.edit_with(target, field, original);
    }

    fn edit_with(&mut self, target: EditTarget, mut field: TextEdit, original: (String, Option<String>)) {
        self.cancel_edit();
        field.focused = true;
        let draft = Draft {
            edit: std::mem::replace(&mut self.edit, field),
            reply_to: self.reply_to.take(),
            attachments: std::mem::take(&mut self.attachments),
        };
        self.link = None;
        self.editing = Some(Editing { target, original, draft: Box::new(draft) });
    }

    /// Stops editing: the draft set aside comes back.
    pub fn cancel_edit(&mut self) {
        let Some(editing) = self.editing.take() else { return };
        let Draft { edit, reply_to, attachments } = *editing.draft;
        self.edit = edit;
        self.reply_to = reply_to;
        self.attachments = attachments;
        self.link = None;
    }

    /// The edit under way, as the user left it, taken out of the field: the draft comes back.
    pub fn set_aside_edit(&mut self, emoticons: Emoticons) -> Option<Edit> {
        let editing = self.editing.as_ref()?;
        let sent = with_emoji(&self.edit, emoticons);
        let edit = Edit {
            target: editing.target.clone(),
            body: body_of(&sent),
            html: html_of(&sent),
            mentions: mentions_of(&sent),
            field: self.edit.clone(),
            original: editing.original.clone(),
        };
        self.cancel_edit();
        Some(edit)
    }

    /// The edit to send, if one is under way and changed the message; the draft comes back
    /// either way. An emptied message isn't sent: it stays as it was.
    pub fn take_edit(&mut self, emoticons: Emoticons) -> Option<Edit> {
        self.set_aside_edit(emoticons)
            // Unchanged is the field as it was: what it sends may differ from the message
            // (emoticons), and opening a message and sending it as it was changes nothing.
            .filter(|edit| !edit.body.is_empty() && (body_of(&edit.field), html_of(&edit.field)) != edit.original)
    }

    /// Takes an edit that failed back into the field, as the user left it, to try again.
    pub fn resume_edit(&mut self, edit: Edit) {
        self.edit_with(edit.target, edit.field, edit.original);
    }

    /// The draft written here, taken out: the composer is left empty, its field as focused as
    /// it was. Call with no edit under way (`set_aside_edit` first).
    pub fn take_draft(&mut self) -> Draft {
        let mut field = new_edit();
        field.focused = self.edit.focused;
        self.link = None;
        self.fresh = None;
        self.revealed_caret = None;
        Draft {
            edit: std::mem::replace(&mut self.edit, field),
            reply_to: self.reply_to.take(),
            attachments: std::mem::take(&mut self.attachments),
        }
    }

    /// A copy of what is written here: kept while a scheduled message's server answers.
    pub fn copy_draft(&self) -> Draft {
        Draft { edit: self.edit.clone(), reply_to: self.reply_to.clone(), attachments: self.attachments.clone() }
    }

    /// Takes back a draft written here before, keeping the field as focused as it is.
    pub fn put_draft(&mut self, draft: Draft) {
        let focused = self.edit.focused;
        let Draft { edit, reply_to, attachments } = draft;
        self.edit = edit;
        self.edit.focused = focused;
        self.reply_to = reply_to;
        self.attachments = attachments;
        self.link = None;
        self.fresh = None;
        self.revealed_caret = None;
    }

    /// The draft's text as the store keeps it: the draft set aside while an edit holds the field.
    pub fn stored_draft(&self) -> Option<matrix_core::Draft> {
        match &self.editing {
            Some(editing) => editing.draft.stored(),
            None => stored_draft(&self.edit),
        }
    }

    /// Reads [`Composer::stored_draft`] again if the field it comes from changed since the last
    /// call, for [`Composer::stored_draft_read`]: cheap enough to call every frame.
    pub fn read_stored_draft(&mut self) {
        use std::hash::{Hash, Hasher};
        let source = match &self.editing {
            Some(editing) => &editing.draft.edit,
            None => &self.edit,
        };
        // A blank field keeps no draft, whatever else it holds: nothing to read.
        if source.text.trim().is_empty() {
            self.stored = None;
            return;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (self.editing.is_some(), source).hash(&mut hasher);
        let fingerprint = hasher.finish();
        if self.stored.as_ref().is_none_or(|(known, _)| *known != fingerprint) {
            self.stored = Some((fingerprint, self.stored_draft()));
        }
    }

    /// [`Composer::stored_draft`] as [`Composer::read_stored_draft`] last read it.
    pub fn stored_draft_read(&self) -> Option<&matrix_core::Draft> {
        self.stored.as_ref().and_then(|(_, draft)| draft.as_ref())
    }

    /// Puts a draft read from the store into the draft's text, the caret at its end: the field,
    /// or the draft set aside under an edit. A reply and attachments stay.
    pub fn restore_draft(&mut self, draft: &matrix_core::Draft) {
        match &mut self.editing {
            Some(editing) => editing.draft.restore(draft),
            None => {
                let focused = self.edit.focused;
                self.edit = field_of(draft);
                self.edit.focused = focused;
            }
        }
    }

    /// Before a key reaches the field: typing straight on from a freshly formatted selection
    /// starts plain. The mark keeps covering the selection itself.
    pub fn before_key(&mut self, key: &rune::KeyEvent) {
        if !matches!(key.key, rune::Key::Text(_)) {
            return;
        }
        if let Some((mark, end)) = self.fresh.take()
            && self.edit.anchor == end
            && self.edit.focus == end
            && self.edit.has_mark(&mark)
        {
            self.edit.toggle_mark(mark);
        }
    }

    /// Takes the field's first `len` bytes away (a command's name), one undo step.
    pub fn cut_front(&mut self, len: usize) {
        let len = len.min(self.edit.text.len());
        self.edit.undo_group(|edit| {
            edit.set_selection(0, len);
            edit.insert("");
            // The space after a command's name goes too.
            let space = edit.text.len() - edit.text.trim_start().len();
            if space > 0 {
                edit.set_selection(0, space);
                edit.insert("");
            }
        });
    }

    /// Adds `text` at the end of the field, a space before it when the field holds anything.
    pub fn append(&mut self, text: &str) {
        let end = self.edit.text.len();
        self.edit.set_selection(end, end);
        if self.edit.text.trim().is_empty() {
            self.edit.insert(text);
        } else {
            self.edit.insert(&format!(" {text}"));
        }
    }

    /// Empties the field and drops its reply, keeping its focus: a command took its text.
    pub fn clear(&mut self) {
        let focused = self.edit.focused;
        self.edit = new_edit();
        self.edit.focused = focused;
        self.reply_to = None;
        self.suggest.reset();
    }

    /// Opens or closes the formatting toolbar.
    pub fn toggle_formatting(&mut self) {
        self.formatting = !self.formatting;
    }

    pub fn cancel_link(&mut self) {
        self.link = None;
    }

    pub fn attach(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for upload in paths.into_iter().map(Upload::Path) {
            if !self.attachments.contains(&upload) {
                self.attachments.push(upload);
            }
        }
    }

    /// Attaches a pasted image, named `image.png`, `image-2.png` and so on within this draft.
    pub fn attach_pasted_image(&mut self, png: &[u8]) {
        let taken = |name: &str| self.attachments.iter().any(|upload| upload.name() == name);
        let name = (1..)
            .map(|n| if n == 1 { "image.png".to_owned() } else { format!("image-{n}.png") })
            .find(|name| !taken(name))
            .unwrap_or_default();
        self.attachments.push(Upload::Bytes { name, bytes: png.into() });
    }

    pub fn remove_attachment(&mut self, index: usize) {
        if index < self.attachments.len() {
            self.attachments.remove(index);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.edit.text.trim().is_empty() && self.attachments.is_empty()
    }

    /// Whether Enter should send rather than let the editor continue a list or code block.
    /// Inside a Markdown code fence Enter starts a new line ([`Composer::in_code_fence`]).
    pub fn enter_sends(&self) -> bool {
        matches!(self.edit.active_block(), Block::Paragraph | Block::Quote) && !self.in_code_fence()
    }

    /// Whether the caret is in a Markdown code fence: from its opening line to before its
    /// closing one, where Enter starts a new line as in a code block.
    pub fn in_code_fence(&self) -> bool {
        in_code_fence(&self.edit)
    }

    /// Enter inside a Markdown code fence: the next line of code, in the quote or list item its
    /// fence is in, typed or the toolbar's; one step to undo. Before a line's own `>`s or
    /// indent, the line it makes takes them too; before the opening fence, it's a line of its own.
    pub fn new_code_line(&mut self) {
        let Some(fence) = caret_fence(&self.edit) else { return self.edit.insert("\n") };
        let prefix = fence_prefix(&self.edit, fence);
        let at = self.edit.anchor.min(self.edit.focus);
        let line = self.edit.line_of_byte(at);
        let start = self.edit.paragraphs().get(line).map_or(at, |paragraph| paragraph.range.start);
        let before = &self.edit.text[start..at];
        let inserted = match before {
            "" if line == fence.open => "\n".to_owned(),
            "" => format!("{prefix}\n"),
            _ if before.len() <= prefix.len() && before.chars().all(|c| c == '>' || c.is_whitespace()) => {
                format!("\n{before}")
            }
            _ => format!("\n{prefix}"),
        };
        let block = self.edit.active_block();
        self.edit.undo_group(|edit| {
            edit.insert(&inserted);
            let line = edit.line_of_byte(edit.focus);
            keep_in_block(edit, block, line..line + 1);
        });
    }

    /// A paste into a Markdown code fence: its lines as typed, each in the quote or list item
    /// its fence is in, as Enter puts them; one step to undo. On a line's own `>`s or indent,
    /// it goes after them, where the line's code starts.
    pub fn paste_in_fence(&mut self, text: &str) {
        let Some(fence) = caret_fence(&self.edit) else { return self.edit.insert(text) };
        let prefix = fence_prefix(&self.edit, fence);
        let line = self.edit.line_of_byte(self.edit.focus);
        if self.edit.anchor == self.edit.focus
            && line != fence.open
            && let Some(paragraph) = self.edit.paragraphs().get(line)
        {
            let own = self.edit.text[paragraph.range.clone()]
                .char_indices()
                .take_while(|(at, c)| *at < prefix.len() && (*c == '>' || c.is_whitespace()))
                .last()
                .map_or(0, |(at, c)| at + c.len_utf8());
            let start = paragraph.range.start + own;
            if self.edit.focus < start {
                self.edit.set_selection(start, start);
            }
        }
        let lines: Vec<&str> = text.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).collect();
        let block = self.edit.active_block();
        let first = self.edit.line_of_byte(self.edit.anchor.min(self.edit.focus));
        self.edit.undo_group(|edit| {
            edit.insert(&lines.join(&format!("\n{prefix}")));
            keep_in_block(edit, block, first + 1..first + lines.len());
        });
    }

    /// A paste of Markdown `text` as written; one step to undo.
    pub fn paste_markdown(&mut self, text: &str) {
        self.edit.undo_group(|edit| paste_unlinked(edit, text));
    }

    /// A paste of Markdown `text` whose `html` holds its words with formatting besides (a draft
    /// copied from a composer: toolbar bold beside typed `**`): the text goes in as written and
    /// the HTML's formatting over it, its marks matched character for character past the blank
    /// space HTML collapses, its blocks line by line (each HTML line on the line holding its
    /// first character when a `<br>` went missing); one step to undo. As a rich paste, a
    /// fragment's first block takes over the line only where the paste starts it (a lone line
    /// only into an empty one). `None` when the HTML holds other words, no
    /// formatting, or another app's styles. Made on a copy of the field, returned to be checked
    /// ([`Composer::paste_loses_spoiler`]) before it takes the field's place.
    pub fn formatted_paste(&self, text: &str, html: &str) -> Option<TextEdit> {
        let mut field = self.edit.clone();
        paste_formatted(&mut field, text, html).then_some(field)
    }

    /// The field's plain body as typed: what `/plain` sends.
    pub fn typed_body(&self, emoticons: Emoticons) -> String {
        body_of(&with_emoji(&self.edit, emoticons))
    }

    /// Everything to send, text first, and a fresh composer. The words go as typed, Markdown and
    /// all; HTML is sent only when the text carries formatting (a mention, the toolbar's). The
    /// reply target, if any, goes with the first message.
    pub fn take_outgoing(&mut self, emoticons: Emoticons) -> (Option<ReplyTarget>, Vec<Outgoing>) {
        let mut outgoing = Vec::new();
        let sent = with_emoji(&self.edit, emoticons);
        let body = body_of(&sent);
        if !body.is_empty() {
            outgoing.push(Outgoing::Text { body, html: html_of(&sent), mentions: mentions_of(&sent) });
        }
        drop(sent);
        outgoing.extend(self.attachments.drain(..).map(Outgoing::File));
        // The emptied field keeps its focus, so the next message can follow straight away.
        let focused = self.edit.focused;
        self.edit = new_edit();
        self.edit.focused = focused;
        self.link = None;
        (self.reply_to.take(), outgoing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_style_attribute_should_count_as_another_apps_styles() {
        assert!(styled("<span style=\"color: red\">x</span>"));
        assert!(styled("<P CLASS=x STYLE='a'>x</P>"));
        assert!(!styled("<a href=\"https://x.org/?style=dark\">x</a>"));
        assert!(!styled("<p>use style=x</p>"));
        assert!(styled("<span title=\"3 > 2\" style=\"font-weight: bold\">x</span>"));
        assert!(styled("<span style = 'font-style: italic'>x</span>"));
        assert!(styled("<!-- editor's fragment --><p style='font-weight: bold'>x</p>"));
        assert!(!styled("<a title=style href=x>x</a>"));
    }

    fn composer(text: &str) -> Composer {
        let mut c = Composer::default();
        c.edit.insert(text);
        c
    }

    #[test]
    fn plain_text_should_be_sent_without_html() {
        assert_eq!(
            composer("hello").take_outgoing(Emoticons::AsEmoji).1,
            [Outgoing::Text { body: "hello".into(), html: None, mentions: Default::default() }]
        );
    }

    fn sent(mut c: Composer) -> Outgoing {
        c.take_outgoing(Emoticons::AsEmoji).1.into_iter().next().unwrap_or_else(|| panic!("nothing sent"))
    }

    fn sent_body(c: Composer) -> String {
        match sent(c) {
            Outgoing::Text { body, .. } => body,
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn text_emoticons_should_be_sent_as_emoji() {
        assert_eq!(sent_body(composer(":) :P :D :( :/ o.O O.o <3")), "🙂 😛 😃 🙁 😕 🤨 🤨 ❤️");
    }

    #[test]
    fn with_emoticons_as_typed_they_should_be_sent_as_typed() {
        let Some(Outgoing::Text { body, .. }) = composer("hi :D <3").take_outgoing(Emoticons::AsTyped).1.pop() else {
            panic!("nothing sent")
        };
        assert_eq!(body, "hi :D <3");
    }

    #[test]
    fn with_emoticons_as_typed_an_edit_should_be_sent_as_typed() {
        let mut c = Composer::default();
        c.start_edit(target(), "hello", None);
        c.edit.set_selection(5, 5);
        c.edit.insert(" :)");
        let edit = c.take_edit(Emoticons::AsTyped).unwrap_or_else(|| panic!("no edit"));
        assert_eq!(edit.body, "hello :)");
    }

    #[test]
    fn a_comparison_should_be_sent_as_typed() {
        assert_eq!(sent_body(composer("is 2<3? f(:)")), "is 2<3? f(:)");
    }

    #[test]
    fn the_composer_should_keep_emoticons_until_sending() {
        let c = composer("hi :)");
        assert_eq!(c.edit.text, "hi :)");
    }

    #[test]
    fn an_emoticon_in_inline_code_should_be_sent_as_typed() {
        let mut c = composer("type :) for :)");
        c.edit.set_selection(5, 7);
        c.format(Format::Code);
        assert_eq!(sent_body(c), "type :) for 🙂");
    }

    #[test]
    fn an_emoticon_in_a_typed_links_words_should_be_sent_as_typed() {
        assert_eq!(
            sent_body(composer("[vote :) here](https://matrix.org) :)")),
            "[vote :) here](https://matrix.org) 🙂"
        );
    }

    #[test]
    fn an_emoticon_in_a_code_block_should_be_sent_as_typed() {
        let mut c = composer("x <3 y :)");
        c.format(Format::CodeBlock);
        assert_eq!(sent_body(c), "x <3 y :)");
    }

    #[test]
    fn an_emoticon_in_maths_should_be_sent_as_typed() {
        let mut c = composer("a <3 b");
        c.edit.set_selection(0, 6);
        c.format(Format::Math);
        let Outgoing::Text { body, html, .. } = sent(c) else { panic!("expected text") };
        assert!(!body.contains('❤'), "{body}");
        assert!(!html.unwrap_or_default().contains('❤'));
    }

    #[test]
    fn a_formatted_message_should_send_the_emoji_in_its_html_too() {
        let mut c = composer("great :D");
        c.edit.set_selection(0, 5);
        c.format(Format::Bold);
        let Outgoing::Text { body, html: Some(html), .. } = sent(c) else { panic!("expected formatted text") };
        assert_eq!(body, "great 😃");
        assert!(html.contains("😃") && !html.contains(":D"), "{html}");
    }

    #[test]
    fn an_edit_should_be_sent_with_emoji() {
        let mut c = Composer::default();
        let target = EditTarget {
            account: AccountId::new("@ada:x.org"),
            key: TimelineKey::room("!r:x.org"),
            event_id: "$e".into(),
        };
        c.start_edit(target, "hello", None);
        c.edit.set_selection(5, 5);
        c.edit.insert(" :)");
        let edit = c.take_edit(Emoticons::AsEmoji).unwrap_or_else(|| panic!("no edit"));
        assert_eq!(edit.body, "hello 🙂");
        assert_eq!(edit.field.text, "hello :)");
    }

    #[test]
    fn bold_text_should_be_sent_with_html() {
        let mut c = composer("hello");
        c.edit.set_selection(0, 5);
        c.format(Format::Bold);
        let Some(Outgoing::Text { html: Some(html), .. }) = c.take_outgoing(Emoticons::AsEmoji).1.into_iter().next()
        else {
            panic!("expected formatted text");
        };
        assert!(html.contains("<b>hello</b>") || html.contains("<strong>hello</strong>"), "{html}");
    }

    #[test]
    fn a_mark_toggled_twice_without_a_selection_should_be_off_again() {
        let mut c = Composer::default();
        c.format(Format::Bold);
        c.format(Format::Bold);
        c.edit.insert("plain");
        assert!(c.edit.marks().is_empty());
    }

    #[test]
    fn a_mark_toggled_without_a_selection_should_apply_to_what_is_typed() {
        let mut c = Composer::default();
        c.format(Format::Bold);
        c.edit.insert("loud");
        assert!(c.is_active(Format::Bold));
        assert!(!c.edit.marks().is_empty());
    }

    #[test]
    fn formatting_a_selection_should_not_format_what_is_typed_after_it() {
        let mut c = Composer::default();
        c.edit.insert("word");
        c.edit.anchor = 0;
        c.edit.focus = 4;
        c.format(Format::Bold);
        c.edit.anchor = 4;
        c.edit.focus = 4;
        c.before_key(&rune::KeyEvent { key: rune::Key::Text("x".into()), mods: rune::Mods::default() });
        assert!(!c.is_active(Format::Bold));
    }

    #[test]
    fn formatting_a_selection_should_mark_exactly_it() {
        let mut c = Composer::default();
        c.edit.insert("one two");
        c.edit.anchor = 4;
        c.edit.focus = 7;
        c.format(Format::Bold);
        assert_eq!(c.edit.to_html(), "<p>one <strong>two</strong></p>");
    }

    #[test]
    fn pasted_images_should_get_their_own_names() {
        let mut c = Composer::default();
        c.attach_pasted_image(b"one");
        c.attach_pasted_image(b"two");
        let names: Vec<_> = c.attachments.iter().map(Upload::name).collect();
        assert_eq!(names, ["image.png", "image-2.png"]);
    }

    #[test]
    fn attachments_should_be_sent_after_the_text() {
        let mut c = composer("look");
        c.attach([PathBuf::from("/tmp/a.png")]);
        assert_eq!(c.take_outgoing(Emoticons::AsEmoji).1[1], Outgoing::File(Upload::Path(PathBuf::from("/tmp/a.png"))));
    }

    #[test]
    fn attaching_the_same_file_twice_should_keep_one() {
        let mut c = Composer::default();
        c.attach([PathBuf::from("/a"), PathBuf::from("/a")]);
        assert_eq!(c.attachments.len(), 1);
    }

    #[test]
    fn sending_should_leave_an_empty_composer() {
        let mut c = composer("hi");
        c.take_outgoing(Emoticons::AsEmoji);
        assert!(c.is_empty());
    }

    #[test]
    fn sending_should_keep_the_field_focused() {
        let mut c = composer("hi");
        c.edit.focused = true;
        c.take_outgoing(Emoticons::AsEmoji);
        assert!(c.edit.focused);
    }

    #[test]
    fn enter_should_continue_a_list_instead_of_sending() {
        let mut c = composer("item");
        c.format(Format::BulletList);
        assert!(!c.enter_sends());
    }

    #[test]
    fn a_code_fence_should_go_as_typed_in_the_body_and_as_a_code_block_in_its_language() {
        let Outgoing::Text { body, html, .. } = sent(composer("look:\n```rust\nfn main() {}\nlet x = 1;\n```\ndone"))
        else {
            panic!("expected text")
        };
        assert_eq!(body, "look:\n```rust\nfn main() {}\nlet x = 1;\n```\ndone");
        assert_eq!(
            html.as_deref(),
            Some("<p>look:</p><pre><code class=\"language-rust\">fn main() {}\nlet x = 1;</code></pre><p>done</p>")
        );
    }

    #[test]
    fn a_code_fence_typed_with_soft_breaks_should_be_sent_as_a_code_block() {
        let mut c = Composer::default();
        let shift_enter =
            rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods { shift: true, ..Default::default() } };
        for line in ["```", "a :)", "```"] {
            if !c.edit.text.is_empty() {
                c.edit.key(&shift_enter, None);
            }
            c.edit.insert(line);
        }
        c.edit.key(&shift_enter, None);
        c.edit.insert("after");
        let Outgoing::Text { html, .. } = sent(c) else { panic!("expected text") };
        assert_eq!(html.as_deref(), Some("<pre><code>a :)</code></pre><p>after</p>"));
    }

    #[test]
    fn the_field_should_keep_a_code_fence_as_typed_after_an_edit_is_set_aside() {
        let mut c = Composer::default();
        c.start_edit(target(), "hello", None);
        c.edit.set_selection(0, 5);
        c.edit.insert("```\nhello\n```");
        let edit = c.take_edit(Emoticons::AsEmoji).unwrap_or_else(|| panic!("no edit"));
        assert_eq!(
            (edit.body.as_str(), edit.html.as_deref()),
            ("```\nhello\n```", Some("<pre><code>hello</code></pre>"))
        );
        assert_eq!(edit.field.text, "```\nhello\n```");
    }

    #[test]
    fn markdown_inside_a_code_fence_should_be_sent_as_typed() {
        let mut c = composer("```\n**not bold**\n```");
        let start = c.edit.text.find("**").unwrap_or_default();
        c.edit.set_selection(start, start + 4);
        c.format(Format::Bold);
        let Outgoing::Text { html, .. } = sent(c) else { panic!("expected text") };
        assert_eq!(html.as_deref(), Some("<pre><code>**not bold**</code></pre>"));
    }

    #[test]
    fn a_code_fence_around_blank_lines_should_be_sent_as_typed() {
        assert_eq!(sent_body(composer("```\n    \n```")), "```\n    \n```");
    }

    #[test]
    fn opening_a_message_with_code_fences_and_sending_it_unchanged_should_send_no_edit() {
        let mut c = Composer::default();
        c.start_edit(target(), "```\ncode\n```", None);
        assert!(c.take_edit(Emoticons::AsEmoji).is_none());
    }

    #[test]
    fn editing_a_code_block_with_a_language_should_keep_its_language() {
        let mut c = Composer::default();
        let html = r#"<p>see</p><pre><code class="language-rust">fn main() {}
let x = 1;</code></pre><p>done</p>"#;
        c.start_edit(target(), "see\nfn main() {}\nlet x = 1;\ndone", Some(html));
        assert_eq!(c.edit.text, "see\n```rust\nfn main() {}\nlet x = 1;\n```\ndone");
        c.edit.set_selection(c.edit.text.len(), c.edit.text.len());
        c.edit.insert("!");
        let edit = c.take_edit(Emoticons::AsEmoji).unwrap_or_else(|| panic!("no edit"));
        assert_eq!(
            edit.html.as_deref(),
            Some("<p>see</p><pre><code class=\"language-rust\">fn main() {}\nlet x = 1;</code></pre><p>done!</p>")
        );
    }

    #[test]
    fn editing_should_leave_a_code_block_holding_fences_as_it_was() {
        let mut c = Composer::default();
        let html = "<pre><code class=\"language-markdown\">```\ninner\n```</code></pre><p>after</p>";
        c.start_edit(target(), "```\ninner\n```\nafter", Some(html));
        c.edit.set_selection(c.edit.text.len(), c.edit.text.len());
        c.edit.insert("!");
        let edit = c.take_edit(Emoticons::AsEmoji).unwrap_or_else(|| panic!("no edit"));
        assert_eq!(
            edit.html.as_deref(),
            Some("<pre><code class=\"language-markdown\">```\ninner\n```</code></pre><p>after!</p>")
        );
    }

    #[test]
    fn code_fences_that_follow_each_other_should_be_sent_as_blocks_of_their_own() {
        let Outgoing::Text { html, .. } = sent(composer("```rust\nfn a() {}\n```\n```python\nprint(1)\n```")) else {
            panic!("expected text")
        };
        assert_eq!(
            html.as_deref(),
            Some(
                "<pre><code class=\"language-rust\">fn a() {}</code></pre>\
                 <pre><code class=\"language-python\">print(1)</code></pre>"
            )
        );
    }

    #[test]
    fn editing_code_blocks_that_follow_each_other_should_keep_each_ones_language() {
        let mut c = Composer::default();
        let html = "<pre><code class=\"language-rust\">fn a() {}</code></pre><pre><code class=\"language-python\">print(1)</code></pre><p>x</p>";
        c.start_edit(target(), "fn a() {}\nprint(1)\nx", Some(html));
        assert_eq!(c.edit.text, "```rust\nfn a() {}\n```\n```python\nprint(1)\n```\nx");
    }

    #[test]
    fn a_code_fence_should_keep_its_indentation_in_the_plain_body() {
        let body = sent_body(composer("```python\n    if ready:\n        go()\n```"));
        assert_eq!(body, "```python\n    if ready:\n        go()\n```");
    }

    #[test]
    fn a_toolbar_code_block_starting_a_message_should_keep_its_indentation_in_the_plain_body() {
        let mut c = composer("    if ready:\n        go()");
        c.edit.set_selection(0, c.edit.text.len());
        c.format(Format::CodeBlock);
        assert_eq!(sent_body(c), "    if ready:\n        go()");
    }

    #[test]
    fn blank_lines_at_a_code_fences_edges_should_not_be_sent() {
        let Outgoing::Text { html, .. } = sent(composer("```rust\n\nfn a() {}\n\n```\n```python\nprint(1)\n```"))
        else {
            panic!("expected text")
        };
        assert_eq!(
            html.as_deref(),
            Some(
                "<pre><code class=\"language-rust\">fn a() {}</code></pre>\
                 <pre><code class=\"language-python\">print(1)</code></pre>"
            )
        );
    }

    #[test]
    fn code_fences_after_right_to_left_text_should_keep_their_languages() {
        let Outgoing::Text { html, .. } = sent(composer("مرحبا\n```rust\nfn a() {}\n```\n```python\nprint(1)\n```"))
        else {
            panic!("expected text")
        };
        let html = html.unwrap_or_default();
        assert!(html.contains("<code class=\"language-rust\">fn a() {}</code>"), "{html}");
        assert!(html.contains("<code class=\"language-python\">print(1)</code>"), "{html}");
    }

    #[test]
    fn editing_code_blocks_without_languages_that_follow_each_other_should_keep_them_apart() {
        let mut c = Composer::default();
        c.start_edit(target(), "a\nb\nx", Some("<pre><code>a</code></pre><pre><code>b</code></pre><p>x</p>"));
        assert_eq!(c.edit.text, "```\na\n```\n```\nb\n```\nx");
    }

    #[test]
    fn editing_a_code_block_without_a_language_should_keep_it_a_code_block() {
        let mut c = Composer::default();
        c.start_edit(target(), "ls", Some("<pre><code>ls</code></pre>"));
        assert_eq!((c.edit.text.as_str(), c.edit.blocks()), ("ls", &[Block::Code][..]));
    }

    #[test]
    fn an_unclosed_code_fence_should_run_to_the_end_as_markdown_reads_it() {
        assert_eq!(
            sent(composer("```\ncode")),
            Outgoing::Text {
                body: "```\ncode".into(),
                html: Some("<pre><code>code</code></pre>".into()),
                mentions: Default::default()
            }
        );
    }

    #[test]
    fn a_code_fence_around_a_spoiler_should_be_sent_as_typed() {
        let mut c = composer("```\n");
        c.edit.insert_pill("spoiler", "secret");
        c.edit.insert("\n```");
        let Outgoing::Text { html, .. } = sent(c) else { panic!("expected text") };
        assert!(html.is_some_and(|html| html.contains("```") && html.contains("data-mx-spoiler")));
    }

    #[test]
    fn enter_should_not_send_inside_an_open_code_fence() {
        let mut c = composer("```");
        assert!(!c.enter_sends());
        c.edit.insert("\ncode");
        assert!(!c.enter_sends());
    }

    #[test]
    fn enter_on_a_closing_code_fence_should_send() {
        assert!(composer("```\ncode\n```").enter_sends());
    }

    #[test]
    fn a_code_fence_opened_after_a_command_should_send_once_it_closes() {
        assert!(!composer("/plain ```\ncode").enter_sends());
        assert!(composer("/plain ```\ncode\n```").enter_sends());
    }

    #[test]
    fn enter_should_not_send_inside_a_fence_in_a_typed_quote() {
        assert!(!composer("> ~~~\n> code").enter_sends());
        assert!(composer("> ~~~\n> code\n> ~~~").enter_sends());
    }

    #[test]
    fn an_indented_fence_inside_a_fence_should_be_code() {
        assert!(!composer("```\nx\n    ```").enter_sends());
    }

    #[test]
    fn enter_should_not_send_inside_a_fence_in_a_toolbar_quote() {
        let mut c = formatted("```rust", &[(0..0, Format::Quote)]);
        let end = c.edit.text.len();
        c.edit.set_selection(end, end);
        assert!(!c.enter_sends());
    }

    #[test]
    fn enter_in_a_fence_in_a_toolbar_quote_should_keep_the_code_in_the_quote() {
        let mut c = formatted("```", &[(0..0, Format::Quote)]);
        let end = c.edit.text.len();
        c.edit.set_selection(end, end);
        for line in ["let a = 1;", "let b = 2;"] {
            assert!(c.in_code_fence());
            c.new_code_line();
            c.edit.insert(line);
        }
        assert!(c.in_code_fence());
        c.new_code_line();
        c.edit.insert("```");
        assert!(c.enter_sends());
        let Outgoing::Text { html, .. } = sent(c) else { panic!("expected text") };
        assert_eq!(html.as_deref(), Some("<blockquote><pre><code>let a = 1;\nlet b = 2;</code></pre></blockquote>"));
    }

    /// Types `lines` into a fence opened by `c`, Enter going on in the fence, and closes it.
    fn typed_in_fence(c: Composer, lines: &[&str]) -> Composer {
        let mut c = composer_at_end(c);
        for line in lines {
            assert!(c.in_code_fence(), "{:?}", c.edit.text);
            c.new_code_line();
            c.edit.insert(line);
        }
        assert!(c.in_code_fence(), "{:?}", c.edit.text);
        c.new_code_line();
        c.edit.insert("```");
        assert!(!c.in_code_fence(), "{:?}", c.edit.text);
        c
    }

    #[test]
    fn enter_in_a_fence_in_a_typed_quote_should_keep_the_code_in_the_quote() {
        let c = typed_in_fence(composer("> ```"), &["let a = 1;", "let b = 2;"]);
        assert_eq!(c.edit.text, "> ```\n> let a = 1;\n> let b = 2;\n> ```");
        assert_eq!(html_sent(c), "<blockquote><pre><code>let a = 1;\nlet b = 2;</code></pre></blockquote>");
    }

    #[test]
    fn enter_in_a_fence_in_a_typed_list_item_should_keep_the_code_in_the_item() {
        let c = typed_in_fence(composer("> 1. ```"), &["let a = 1;"]);
        assert_eq!(c.edit.text, "> 1. ```\n>    let a = 1;\n>    ```");
        assert_eq!(html_sent(c), "<blockquote><ol><li><pre><code>let a = 1;</code></pre></li></ol></blockquote>");
    }

    #[test]
    fn enter_in_a_fence_in_a_toolbar_list_should_keep_the_code_in_the_item() {
        for format in [Format::BulletList, Format::NumberedList] {
            let c = typed_in_fence(formatted("```rust", &[(0..0, format)]), &["let n = 1;", "let m = 2;"]);
            let html = html_sent(c);
            assert_eq!(html.matches("<li>").count(), 1, "{html}");
            assert!(html.contains("<pre><code class=\"language-rust\">let n = 1;\nlet m = 2;</code></pre>"), "{html}");
        }
    }

    /// `text` after Enter in a fence with the caret at `at`.
    fn entered_at(text: &str, at: usize) -> Composer {
        let mut c = composer(text);
        c.edit.set_selection(at, at);
        c.new_code_line();
        c
    }

    #[test]
    fn enter_before_a_quoted_code_lines_markers_should_keep_the_new_line_quoted() {
        let c = entered_at("text\n> ```\n> code\n> ```", 10);
        assert_eq!(c.edit.text, "text\n> ```\n> \n> code\n> ```");
        assert!(composer_at_end(c).enter_sends());
    }

    #[test]
    fn enter_before_a_quoted_opening_fence_should_keep_the_block() {
        let c = entered_at("text\n> ```\n> code\n> ```", 7);
        assert_eq!(c.edit.text, "text\n> \n> ```\n> code\n> ```");
        assert!(composer_at_end(c).enter_sends());
    }

    #[test]
    fn enter_at_the_start_of_a_listed_opening_fence_should_add_a_line_above() {
        let c = entered_at("- ```\n  code\n  ```", 0);
        assert_eq!(c.edit.text, "\n- ```\n  code\n  ```");
        assert_eq!(html_sent(c), "<ul><li><pre><code>code</code></pre></li></ul>");
    }

    #[test]
    fn enter_inside_a_listed_code_lines_indent_should_keep_the_code_in_the_item() {
        let c = entered_at("- ```\n  code\n  ```", 7);
        assert_eq!(c.edit.text, "- ```\n \n  code\n  ```");
        assert_eq!(html_sent(c), "<ul><li><pre><code>code</code></pre></li></ul>");
    }

    #[test]
    fn enter_before_the_opening_fence_in_a_toolbar_block_should_keep_the_fence_in_it() {
        for (format, open, close) in [
            (Format::Quote, "<blockquote>", "</blockquote>"),
            (Format::BulletList, "<ul>", "</li></ul>"),
            (Format::NumberedList, "<ol>", "</li></ol>"),
        ] {
            let mut c = typed_in_fence(formatted("```rust", &[(0..0, format)]), &["let n = 1;"]);
            c.edit.set_selection(0, 0);
            c.new_code_line();
            let html = html_sent(c);
            let code = "<pre><code class=\"language-rust\">let n = 1;</code></pre>";
            assert!(html.starts_with(open) && html.contains(&format!("{code}{close}")), "{html}");
        }
    }

    #[test]
    fn enter_twice_before_the_opening_fence_in_a_toolbar_list_should_keep_the_fence_in_it() {
        let mut c = typed_in_fence(formatted("```rust", &[(0..0, Format::BulletList)]), &["let n = 1;"]);
        c.edit.set_selection(0, 0);
        c.new_code_line();
        c.edit.set_selection(0, 0);
        c.new_code_line();
        let html = html_sent(c);
        assert_eq!(html, "<ul><li><pre><code class=\"language-rust\">let n = 1;</code></pre></li></ul>");
    }

    #[test]
    fn an_empty_nested_item_should_not_make_its_parent_a_heading() {
        let mut c = composer("Agenda\n");
        c.edit.set_blocks(vec![Block::Bullet(0), Block::Bullet(1)]);
        assert_eq!(html_sent(c), "<ul><li>Agenda</li></ul>");
    }

    #[test]
    fn a_typed_list_in_a_toolbar_quote_should_keep_its_nesting() {
        let c = formatted("- a\n  - b", &[(0..9, Format::Quote)]);
        assert_eq!(html_sent(c), "<blockquote><ul><li>a<ul><li>b</li></ul></li></ul></blockquote>");
    }

    #[test]
    fn a_fence_in_a_typed_list_in_a_toolbar_quote_should_stay_in_the_item() {
        let text = "- top\n  ```rust\n    let a = 1;\n  ```";
        let c = formatted(text, &[(0..text.len(), Format::Quote)]);
        let html = html_sent(c);
        assert!(html.contains("<li>top<pre><code class=\"language-rust\">  let a = 1;</code></pre></li>"), "{html}");
    }

    #[test]
    fn an_indented_toolbar_item_should_go_as_the_code_it_previews() {
        for (format, sent) in [
            (Format::BulletList, "<ul><li><pre><code>indented</code></pre></li></ul>"),
            (Format::Quote, "<blockquote><pre><code>indented</code></pre></blockquote>"),
        ] {
            let c = formatted("    indented", &[(0..0, format), (4..12, Format::Bold)]);
            let previewed = markdown_styles(&c.edit);
            assert!(previewed.iter().any(|styled| styled.style == matrix_core::markdown::Style::CodeBlock));
            assert_eq!(html_sent(c), sent);
        }
    }

    #[test]
    fn a_typed_list_nested_after_a_blank_line_in_a_toolbar_quote_should_keep_its_nesting() {
        let text = "- parent\n\n    - child";
        let html = html_sent(formatted(text, &[(0..text.len(), Format::Quote)]));
        assert!(!html.contains("<pre>"), "{html}");
        assert!(html.contains("<ul>\n<li>child</li>\n</ul>") || html.contains("<ul><li>child</li></ul>"), "{html}");
    }

    #[test]
    fn an_indented_fence_in_a_toolbar_quote_should_be_code_as_sent() {
        let text = "    ```rust\n    demo();\n    ```\nafter";
        let c = formatted(text, &[(0..text.len(), Format::Quote)]);
        let mut inside = c.edit.clone();
        inside.set_selection(16, 16);
        assert!(!in_code_fence(&inside));
        let html = html_sent(c);
        assert!(html.contains("</code></pre>") && html.ends_with("<p>after</p></blockquote>"), "{html}");
    }

    #[test]
    fn an_emoticon_in_code_a_toolbar_quote_makes_should_go_as_typed() {
        let c = formatted("Example\n    :)", &[(8..14, Format::Quote)]);
        let Outgoing::Text { body, html, .. } = sent(c) else { panic!("expected text") };
        assert!(body.contains(":)"), "{body}");
        assert!(html.unwrap_or_default().contains("<pre><code>:)</code></pre>"));
    }

    #[test]
    fn toolbar_code_in_a_typed_fence_should_stay_in_it() {
        let c = formatted("```rust\ndemo\n```", &[(8..12, Format::CodeBlock)]);
        assert_eq!(html_sent(c), "<pre><code class=\"language-rust\">demo</code></pre>");
    }

    #[test]
    fn toolbar_code_in_a_quoted_typed_fence_should_stay_in_it() {
        let c = formatted("> ```rust\n> demo\n> ```", &[(10..16, Format::CodeBlock)]);
        assert_eq!(html_sent(c), "<blockquote><pre><code class=\"language-rust\">demo</code></pre></blockquote>");
    }

    #[test]
    fn toolbar_code_in_a_typed_fence_in_a_typed_list_should_stay_in_it() {
        let c = formatted("- ```rust\n  demo\n  ```", &[(10..16, Format::CodeBlock)]);
        assert_eq!(html_sent(c), "<ul><li><pre><code class=\"language-rust\">demo</code></pre></li></ul>");
    }

    #[test]
    fn toolbar_code_inside_intraword_bold_should_go_as_it_previews() {
        let c = formatted("a**foo**", &[(3..6, Format::Code)]);
        assert!(!markdown_styles(&c.edit).iter().any(|styled| styled.style == matrix_core::markdown::Style::Strong));
        assert!(!html_sent(c).contains("<strong>"));
    }

    #[test]
    fn a_fence_on_a_toolbar_items_first_line_with_words_should_keep_its_code_as_typed() {
        let mut c = composer("\n ```");
        c.edit.set_blocks(vec![Block::Bullet(0), Block::Bullet(0)]);
        c.edit.set_soft_breaks(vec![1]);
        let c = typed_in_fence(c, &["code"]);
        assert_eq!(html_sent(c), "<ul><li><pre><code>code</code></pre></li></ul>");
    }

    #[test]
    fn enter_on_toolbar_code_in_a_quoted_typed_fence_should_go_on_in_the_fence() {
        let mut c = formatted("> ```rust\n> demo\n> ```", &[(10..16, Format::CodeBlock)]);
        c.edit.set_selection(16, 16);
        assert!(c.in_code_fence());
        c.new_code_line();
        c.edit.insert("more");
        assert_eq!(html_sent(c), "<blockquote><pre><code class=\"language-rust\">demo\nmore</code></pre></blockquote>");
    }

    #[test]
    fn enter_in_a_quoted_fence_after_a_blank_first_line_should_keep_the_quote() {
        let c = typed_in_fence(composer("\n> ```rust"), &["fn main() {}"]);
        assert_eq!(
            html_sent(c),
            "<blockquote><pre><code class=\"language-rust\">fn main() {}</code></pre></blockquote>"
        );
    }

    #[test]
    fn a_blank_line_after_an_unclosed_quoted_fence_should_be_outside_it() {
        let c = composer_at_end(composer("> ```\n> x\n\n"));
        assert!(!c.in_code_fence());
    }

    #[test]
    fn toolbar_code_over_an_indented_line_should_go_as_the_code_it_previews() {
        let c = formatted("    let x = 1;", &[(0..14, Format::Code)]);
        let previewed = markdown_styles(&c.edit);
        assert!(previewed.iter().any(|styled| styled.style == matrix_core::markdown::Style::CodeBlock));
        assert_eq!(html_sent(c), "<pre><code>let x = 1;</code></pre>");
    }

    #[test]
    fn toolbar_bold_and_code_on_an_intraword_stretch_should_go_as_previewed() {
        let c = formatted("a**foo**", &[(3..6, Format::Code), (3..6, Format::Bold)]);
        assert_eq!(html_sent(c).matches("<strong>").count(), 1);
    }

    #[test]
    fn a_toolbar_link_starting_in_typed_code_should_keep_out_of_it() {
        let mut c = composer("run `make` now");
        c.edit.set_selection(5, 14);
        c.edit.set_link(Some("https://x.org"));
        let html = html_sent(c);
        assert!(html.contains("<code>make</code>") && !html.contains('\\'), "{html}");
    }

    #[test]
    fn a_spoiler_with_blank_edges_should_preview_as_it_sends() {
        let mut c = composer("-");
        c.edit.set_selection(1, 1);
        c.edit.insert_pill("spoiler", " title");
        let previewed = markdown_styles(&c.edit);
        assert!(
            !previewed
                .iter()
                .any(|styled| styled.style == matrix_core::markdown::Style::Marker && styled.range.start == 0)
        );
    }

    #[test]
    fn a_toolbar_link_should_keep_out_of_code_holding_a_pill() {
        let mut c = composer("`a b`");
        c.edit.set_selection(1, 2);
        c.format(Format::Spoiler);
        let end = c.edit.text.len();
        c.edit.set_selection(end - 2, end - 1);
        c.edit.set_link(Some("https://x.org"));
        assert!(!html_sent(c).contains("<a "));
    }

    #[test]
    fn toolbar_italic_inside_bold_inside_a_word_should_keep_the_bold() {
        let c = formatted("un**breakable**ly", &[(4..9, Format::Italic)]);
        assert_eq!(html_sent(c), "<p>un<strong><em>break</em>able</strong>ly</p>");
    }

    #[test]
    fn a_toolbar_item_typed_after_spaces_should_keep_its_children() {
        let mut c = composer(" parent\nchild");
        c.edit.set_blocks(vec![Block::Bullet(0), Block::Bullet(1)]);
        assert_eq!(html_sent(c), "<ul><li>parent<ul><li>child</li></ul></li></ul>");
    }

    #[test]
    fn a_fence_in_a_toolbar_item_typed_after_a_space_should_keep_its_code_as_typed() {
        let c = typed_in_fence(formatted(" ```", &[(0..0, Format::BulletList)]), &["code"]);
        assert_eq!(html_sent(c), "<ul><li><pre><code>code</code></pre></li></ul>");
    }

    #[test]
    fn a_toolbar_quote_should_preview_only_the_quotes_typed_in_it() {
        let c = formatted("> nested\n\nplain", &[(0..15, Format::Quote)]);
        let quotes: Vec<_> = markdown_styles(&c.edit)
            .into_iter()
            .filter(|styled| styled.style == matrix_core::markdown::Style::Quote)
            .map(|styled| styled.range)
            .collect();
        assert_eq!(quotes, vec![std::ops::Range { start: 0, end: 8 }]);
    }

    #[test]
    fn empty_parent_items_should_not_indent_their_child_into_code() {
        let mut c = composer("\n\nx");
        c.edit.set_blocks(vec![Block::Bullet(0), Block::Bullet(1), Block::Bullet(2)]);
        assert!(!html_sent(c).contains("<pre>"));
    }

    #[test]
    fn a_paste_before_a_quoted_code_lines_marker_should_go_after_it() {
        let mut c = composer("> ```\n> here\n> ```");
        c.edit.set_selection(6, 6);
        c.paste_in_fence("a\nb");
        assert_eq!(c.edit.text, "> ```\n> a\n> bhere\n> ```");
    }

    #[test]
    fn a_paste_in_a_toolbar_list_fence_should_keep_its_lines_in_the_item_and_undo_at_once() {
        let mut c = composer_at_end(formatted("```", &[(0..0, Format::BulletList)]));
        c.new_code_line();
        let before = (c.edit.text.clone(), c.edit.blocks().to_vec());
        c.paste_in_fence("one\ntwo\nthree");
        let mut undone = c.edit.clone();
        undone.undo();
        assert_eq!((undone.text.clone(), undone.blocks().to_vec()), before);
        c.new_code_line();
        c.edit.insert("```");
        assert_eq!(html_sent(c), "<ul><li><pre><code>one\ntwo\nthree</code></pre></li></ul>");
    }

    #[test]
    fn a_paste_in_a_quoted_fence_should_keep_its_lines_in_the_quote() {
        let mut c = composer_at_end(composer("> ```"));
        c.new_code_line();
        c.paste_in_fence("one\ntwo");
        assert_eq!(c.edit.text, "> ```\n> one\n> two");
        c.edit.undo();
        assert_eq!(c.edit.text, "> ```\n> ");
    }

    fn composer_at_end(mut c: Composer) -> Composer {
        let end = c.edit.text.len();
        c.edit.set_selection(end, end);
        c
    }

    #[test]
    fn toolbar_code_should_not_open_a_fence() {
        let c = composer_at_end(formatted("```", &[(0..3, Format::Code)]));
        assert!(!c.in_code_fence());
    }

    #[test]
    fn toolbar_code_over_a_line_break_should_leave_the_next_line_markdown() {
        let c = formatted("ab\n# head", &[(0..3, Format::Code)]);
        assert_eq!(markdown_source(&c.edit).split('\n').nth(1), Some("# head"));
    }

    #[test]
    fn toolbar_bold_over_an_address_below_typed_html_should_keep_its_words() {
        let text = "<div>\nhttps://x.org/src/__tests__/file";
        let html = html_sent(formatted(text, &[(6..text.len(), Format::Bold)]));
        assert!(html.contains("https://x.org/src/__tests__/file"), "{html}");
    }

    #[test]
    fn enter_in_a_fence_in_a_toolbar_quote_should_undo_in_one_step() {
        let mut c = formatted("```", &[(0..0, Format::Quote)]);
        c.edit.set_selection(3, 3);
        c.new_code_line();
        c.edit.undo();
        assert_eq!((c.edit.text.as_str(), c.edit.blocks()), ("```", &[Block::Quote][..]));
    }

    #[test]
    fn a_fence_after_typed_html_should_hold_enter() {
        assert!(!composer("<div>\n```\ncode").enter_sends());
    }

    #[test]
    fn a_quoted_fence_inside_a_fence_should_be_code() {
        assert!(!composer("```rust\nlet a = 1;\n> ```").enter_sends());
    }

    #[test]
    fn enter_should_not_send_inside_a_fence_in_a_typed_list_item() {
        assert!(!composer("- ```\n  code").enter_sends());
        assert!(composer("- ```\n  code\n  ```").enter_sends());
    }

    #[test]
    fn inline_backticks_should_not_hold_back_enter() {
        assert!(composer("run ```ls``` now").enter_sends());
    }

    #[test]
    fn a_pasted_address_should_go_in_as_a_link() {
        let mut c = composer("see ");
        c.paste_link("https://matrix.org");
        assert_eq!(c.edit.to_html(), "<p>see <a href=\"https://matrix.org\">https://matrix.org</a></p>");
    }

    #[test]
    fn typing_after_a_pasted_link_should_be_plain() {
        let mut c = Composer::default();
        c.paste_link("https://matrix.org");
        c.edit.insert(" now");
        assert_eq!(c.edit.to_html(), "<p><a href=\"https://matrix.org\">https://matrix.org</a> now</p>");
    }

    #[test]
    fn an_address_pasted_over_a_selection_should_link_it() {
        let mut c = composer("the blog");
        c.edit.set_selection(4, 8);
        c.paste_link("https://matrix.org/blog");
        assert_eq!(c.edit.to_html(), "<p>the <a href=\"https://matrix.org/blog\">blog</a></p>");
    }

    #[test]
    fn markdown_should_go_as_typed_in_the_body_and_as_html() {
        let Outgoing::Text { body, html, .. } = sent(composer("**loud** and *soft*")) else { panic!("expected text") };
        assert_eq!(body, "**loud** and *soft*");
        assert_eq!(html.as_deref(), Some("<p><strong>loud</strong> and <em>soft</em></p>"));
    }

    #[test]
    fn a_markdown_table_should_be_sent_as_an_html_table() {
        let Outgoing::Text { html, .. } = sent(composer("| Name | Score |\n|---|---|\n| Ada | 9 |")) else {
            panic!("expected text")
        };
        assert_eq!(
            html.as_deref(),
            Some(
                "<table><thead><tr><th>Name</th><th>Score</th></tr></thead>\
                 <tbody><tr><td>Ada</td><td>9</td></tr></tbody></table>"
            )
        );
    }

    #[test]
    fn markup_typed_beside_markdown_should_be_sent_as_typed() {
        let Outgoing::Text { html, .. } = sent(composer("<b>x</b> **y**")) else { panic!("expected text") };
        assert_eq!(html.as_deref(), Some("<p>&lt;b&gt;x&lt;/b&gt; <strong>y</strong></p>"));
    }

    #[test]
    fn a_mention_beside_markdown_should_be_sent_as_a_mention_link() {
        let mut c = composer("**hi** ");
        c.edit.insert_pill("user:@bob:x.org", "Bob");
        let Outgoing::Text { body, html, mentions } = sent(c) else { panic!("expected text") };
        assert_eq!(body, "**hi** Bob");
        assert_eq!(
            html.as_deref(),
            Some("<p><strong>hi</strong> <a href=\"https://matrix.to/#/@bob:x.org\">Bob</a></p>")
        );
        assert_eq!(mentions.user_ids, ["@bob:x.org"]);
    }

    #[test]
    fn toolbar_formatting_beside_markdown_should_be_sent_together() {
        let mut c = composer("loud *soft*");
        c.edit.set_selection(0, 4);
        c.format(Format::Bold);
        let Outgoing::Text { html, .. } = sent(c) else { panic!("expected text") };
        assert_eq!(html.as_deref(), Some("<p><strong>loud</strong> <em>soft</em></p>"));
    }

    #[test]
    fn editing_a_markdown_message_should_bring_back_its_markdown() {
        let mut c = Composer::default();
        c.start_edit(target(), "**loud** text", Some("<p><strong>loud</strong> text</p>"));
        assert_eq!(c.edit.text, "**loud** text");
        assert!(c.edit.marks().is_empty());
        assert!(c.take_edit(Emoticons::AsEmoji).is_none(), "unchanged, nothing is sent");
    }

    #[test]
    fn editing_a_markdown_message_with_a_mention_should_keep_the_mention() {
        let mut c = Composer::default();
        let html = "<p><strong>hi</strong> <a href=\"https://matrix.to/#/@bob:x.org\">Bob</a></p>";
        c.start_edit(target(), "**hi** Bob", Some(html));
        assert_eq!(c.edit.text, "**hi** Bob");
        assert_eq!(c.edit.pills().count(), 1);
    }

    fn html_sent(c: Composer) -> String {
        match sent(c) {
            Outgoing::Text { html, .. } => html.unwrap_or_default(),
            other => panic!("expected text, got {other:?}"),
        }
    }

    fn formatted(text: &str, marks: &[(std::ops::Range<usize>, Format)]) -> Composer {
        let mut c = composer(text);
        for (range, format) in marks {
            c.edit.set_selection(range.start, range.end);
            c.format(*format);
        }
        c
    }

    #[test]
    fn toolbar_formatting_in_a_fence_after_typed_html_should_stay_out_of_the_code() {
        let text = "<div>\n```\ncode\n```";
        let at = text.find("code").unwrap_or_default();
        let html = html_sent(formatted(text, &[(at..at + 4, Format::Bold)]));
        assert!(html.contains("<pre><code>code</code></pre>"), "{html}");
    }

    #[test]
    fn toolbar_code_should_keep_its_words_as_typed() {
        assert_eq!(html_sent(formatted("__init__", &[(0..8, Format::Code)])), "<p><code>__init__</code></p>");
        assert_eq!(html_sent(formatted("a **b** c", &[(2..7, Format::Code)])), "<p>a <code>**b**</code> c</p>");
    }

    #[test]
    fn toolbar_formatting_beside_punctuation_should_still_be_sent() {
        assert_eq!(html_sent(formatted("A(hi)B", &[(1..5, Format::Italic)])), "<p>A<em>(hi)</em>B</p>");
        assert_eq!(html_sent(formatted("wichtig!", &[(7..8, Format::Bold)])), "<p>wichtig<strong>!</strong></p>");
    }

    #[test]
    fn crossing_toolbar_formatting_should_be_sent_nested() {
        let html = html_sent(formatted("abcd", &[(0..3, Format::Bold), (2..4, Format::Italic)]));
        assert_eq!(html, "<p><strong>ab<em>c</em></strong><em>d</em></p>");
    }

    #[test]
    fn toolbar_formatting_over_typed_code_should_keep_to_the_words_around_it() {
        let html = html_sent(formatted("run `make` now", &[(0..14, Format::Bold)]));
        assert_eq!(html, "<p><strong>run</strong> <code>make</code> <strong>now</strong></p>");
    }

    #[test]
    fn toolbar_code_over_a_spoiler_should_keep_its_words_hidden() {
        let mut c = composer("see ");
        c.edit.insert_pill("spoiler", "secret");
        c.edit.insert(" now");
        let end = c.edit.text.len();
        c.edit.set_selection(0, end);
        c.format(Format::Code);
        let html = html_sent(c);
        assert_eq!(html.matches("secret").count(), 1, "{html}");
        assert!(html.contains("data-mx-spoiler") && !html.contains("<code>see secret"), "{html}");
    }

    #[test]
    fn a_mention_typed_into_a_links_address_should_go_as_its_words() {
        let mut c = composer("[docs](https://x.org/");
        c.edit.insert_pill("user:@bob:x.org", "Bob");
        c.edit.insert(")");
        let html = html_sent(c);
        assert_eq!(html, "<p><a href=\"https://x.org/Bob\">docs</a></p>");
    }

    #[test]
    fn a_pill_whose_words_look_like_markdown_should_go_once_as_itself() {
        let mut c = composer("hi ");
        c.edit.insert_pill("user:@ada:x.org", "Ada **B");
        c.edit.insert(" c**");
        let html = html_sent(c);
        assert_eq!(html, "<p>hi <a href=\"https://matrix.to/#/@ada:x.org\">Ada **B</a> c**</p>");
    }

    #[test]
    fn a_spoiler_typed_into_a_links_address_should_keep_its_words_hidden() {
        let mut c = composer("[docs](https://x.org/");
        c.edit.insert_pill("spoiler", "secret");
        c.edit.insert(")");
        let html = html_sent(c);
        assert!(!html.contains("secret"), "{html}");
    }

    #[test]
    fn toolbar_formatting_over_a_markdown_element_should_go_around_it() {
        let html = html_sent(formatted("A**bold**B", &[(0..10, Format::Italic)]));
        assert_eq!(html, "<p><em>A<strong>bold</strong>B</em></p>");
    }

    #[test]
    fn a_toolbar_link_over_a_markdown_link_should_keep_out_of_it() {
        let mut c = composer("see [x](https://a.org) y");
        let end = c.edit.text.len();
        c.edit.set_selection(0, end);
        c.edit.set_link(Some("https://b.org"));
        let html = html_sent(c);
        assert_eq!(
            html,
            "<p><a href=\"https://b.org\">see</a> <a href=\"https://a.org\">x</a> <a href=\"https://b.org\">y</a></p>"
        );
    }

    #[test]
    fn a_pasted_address_with_underscores_should_link_as_written() {
        let mut c = composer("see ");
        c.paste_link("https://x.org/a_b_c");
        let end = c.edit.text.len();
        c.edit.set_selection(0, end);
        c.format(Format::Bold);
        let html = html_sent(c);
        assert!(html.contains(">https://x.org/a_b_c</a>"), "{html}");
    }

    #[test]
    fn a_fence_typed_in_a_toolbar_code_block_should_leave_the_words_after_it_formatted() {
        let html = html_sent(formatted("```\nb\nbold words", &[(0..5, Format::CodeBlock), (6..10, Format::Bold)]));
        assert!(html.ends_with("<p><strong>bold</strong> words</p>"), "{html}");
    }

    #[test]
    fn an_empty_bullet_after_words_should_not_make_them_a_heading() {
        let html = html_sent(formatted("Title\n", &[(6..6, Format::BulletList)]));
        assert!(!html.contains("<h2>"), "{html}");
    }

    #[test]
    fn toolbar_formatting_over_typed_emphasis_beside_words_should_keep_both() {
        let html = html_sent(formatted("x**bold**y", &[(3..7, Format::Italic)]));
        assert_eq!(html, "<p>x<em><strong>bold</strong></em>y</p>");
    }

    #[test]
    fn a_pieces_mark_pasted_into_a_toolbar_code_block_should_stay_words() {
        let mut c = composer("hi ");
        c.edit.insert_pill("user:@ada:x.org", "Ada");
        c.edit.insert("\n\u{2e28}\u{e000}0\u{e001}\u{2e29}");
        let end = c.edit.text.len();
        c.edit.set_selection(end - 3, end - 3);
        c.format(Format::CodeBlock);
        let html = html_sent(c);
        assert_eq!(html.matches("matrix.to").count(), 1, "{html}");
    }

    #[test]
    fn a_toolbar_link_over_a_mention_should_go_around_it() {
        let mut c = composer("see ");
        c.edit.insert_pill("user:@ada:x.org", "Ada");
        c.edit.insert(" now");
        let end = c.edit.text.len();
        c.edit.set_selection(0, end);
        c.edit.set_link(Some("https://b.org"));
        let html = html_sent(c);
        assert_eq!(
            html,
            "<p><a href=\"https://b.org\">see</a> <a href=\"https://matrix.to/#/@ada:x.org\">Ada</a> \
             <a href=\"https://b.org\">now</a></p>"
        );
    }

    #[test]
    fn a_mention_typed_into_a_links_words_should_go_as_its_words() {
        let mut c = composer("[before ");
        c.edit.insert_pill("user:@bob:x.org", "Bob");
        c.edit.insert("](https://b.org)");
        assert_eq!(html_sent(c), "<p><a href=\"https://b.org\">before Bob</a></p>");
    }

    #[test]
    fn a_spoiler_in_indented_code_should_keep_its_words_hidden() {
        let mut c = composer("    code ");
        c.edit.insert_pill("spoiler", "secret");
        let html = html_sent(c);
        assert!(html.starts_with("<pre><code>") && !html.contains("secret"), "{html}");
    }

    #[test]
    fn typed_escapes_should_be_sent_read_away() {
        let html = html_sent(composer("\\*not italic\\* and 1\\. x"));
        assert_eq!(html, "<p>*not italic* and 1. x</p>");
    }

    #[test]
    fn toolbar_formatting_over_part_of_an_autolink_should_keep_out_of_its_address() {
        let html = html_sent(formatted("<https://x.org/abc>", &[(9..14, Format::Bold)]));
        assert!(html.contains("href=\"https://x.org/abc\""), "{html}");
    }

    #[test]
    fn toolbar_formatting_over_a_reference_link_should_keep_its_definition() {
        let text = "[text][ref]\n\n[ref]: https://x.org";
        let html = html_sent(formatted(text, &[(0..text.len(), Format::Bold)]));
        assert!(html.contains("href=\"https://x.org\"") && !html.contains("[ref]"), "{html}");
    }

    #[test]
    fn a_long_formatted_message_should_be_written_quickly() {
        let line = "some **typed** words and `code` with https://x.org/a_b ";
        let text = line.repeat(200);
        let mut c = composer(&text);
        for at in (0..text.len() - 4).step_by(7) {
            c.edit.set_selection(at, at + 3);
            c.format(Format::Bold);
        }
        let started = std::time::Instant::now();
        let _ = html_sent(c);
        // Generous for a loaded machine: the quadratic walk this guards against took seconds.
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "{:?}", started.elapsed());
    }

    #[test]
    fn a_pasted_address_with_parentheses_should_link_all_of_it() {
        let mut c = Composer::default();
        c.paste_link("https://en.wikipedia.org/wiki/Rust_(programming_language)");
        let html = html_sent(c);
        assert!(html.contains("href=\"https://en.wikipedia.org/wiki/Rust_(programming_language)\""), "{html}");
        assert!(html.contains(">https://en.wikipedia.org/wiki/Rust_(programming_language)</a>"), "{html}");
    }

    #[test]
    fn a_typed_address_with_underscores_should_go_as_typed() {
        let Outgoing::Text { html, .. } = sent(composer("see https://x.org/src/__tests__/app_test_.ts")) else {
            panic!("expected text")
        };
        assert_eq!(html, None);
    }

    #[test]
    fn a_bullet_under_a_numbered_item_should_be_sent_nested() {
        let mut c = composer("one\ntwo");
        c.edit.set_blocks(vec![Block::Numbered(0), Block::Bullet(1)]);
        assert_eq!(html_sent(c), "<ol><li>one<ul><li>two</li></ul></li></ol>");
    }

    #[test]
    fn a_message_opening_with_indented_code_should_keep_its_indentation_in_the_body() {
        assert_eq!(sent_body(composer("    let x = 1;\n    x")), "    let x = 1;\n    x");
    }

    #[test]
    fn enter_should_not_send_inside_an_open_tilde_fence() {
        assert!(!composer("~~~").enter_sends());
        assert!(composer("~~~\ncode\n~~~").enter_sends());
    }

    #[test]
    fn editing_a_message_with_a_mention_should_put_it_where_it_was() {
        let mut c = Composer::default();
        let html = "<p><strong>Bob</strong> then <a href=\"https://matrix.to/#/@bob:x.org\">Bob</a></p>";
        c.start_edit(target(), "**Bob** then Bob", Some(html));
        assert_eq!(c.edit.text, "**Bob** then Bob");
        assert_eq!(c.edit.pills().map(|(range, _)| range.start).collect::<Vec<_>>(), [13]);
    }

    #[test]
    fn editing_a_code_block_in_a_language_its_body_doesnt_name_should_keep_the_language() {
        let mut c = Composer::default();
        c.start_edit(target(), "```\nx\n```", Some("<pre><code class=\"language-rust\">x</code></pre>"));
        assert_eq!(c.edit.text, "```rust\nx\n```");
    }

    #[test]
    fn editing_a_table_with_toolbar_formatting_should_keep_the_table() {
        let mut c = formatted("Scores\n\n| a | b |\n|---|---|\n| 1 | 2 |", &[(0..6, Format::Bold)]);
        let Outgoing::Text { body, html, .. } = sent(std::mem::take(&mut c)) else { panic!("expected text") };
        let mut c = Composer::default();
        c.start_edit(target(), &body, html.as_deref());
        let end = c.edit.text.len();
        c.edit.set_selection(end, end);
        c.edit.insert("!");
        let edit = c.take_edit(Emoticons::AsEmoji).unwrap_or_else(|| panic!("no edit"));
        let html = edit.html.unwrap_or_default();
        assert!(html.contains("<table>") && html.contains("<strong>Scores</strong>"), "{html}");
    }

    #[test]
    fn editing_a_message_whose_address_spells_a_mention_should_put_the_mention_after_it() {
        let mut c = Composer::default();
        let body = "[docs](https://x.org/Bob) for Bob";
        let html =
            "<p><a href=\"https://x.org/Bob\">docs</a> for <a href=\"https://matrix.to/#/@bob:x.org\">Bob</a></p>";
        c.start_edit(target(), body, Some(html));
        assert_eq!(c.edit.text, body);
        assert_eq!(c.edit.pills().map(|(range, _)| range.start).collect::<Vec<_>>(), [30]);
    }

    #[test]
    fn editing_another_clients_table_should_keep_its_mentions() {
        let mut c = Composer::default();
        let html =
            "<table><tr><th>Who</th></tr><tr><td><a href=\"https://matrix.to/#/@bob:x.org\">Bob</a></td></tr></table>";
        c.start_edit(target(), "Who: Bob", Some(html));
        assert_eq!(c.edit.text, "| Who |\n| --- |\n| Bob |");
        assert_eq!(c.edit.pills().map(|(_, id)| id.to_owned()).collect::<Vec<_>>(), ["user:@bob:x.org"]);
    }

    fn target() -> EditTarget {
        EditTarget { account: AccountId::new("@a:x"), key: TimelineKey::room("!r:x"), event_id: "$1".into() }
    }

    #[test]
    fn editing_should_put_the_message_in_the_field_and_send_it_back_changed() {
        let mut c = Composer::default();
        c.start_edit(target(), "helo", None);
        c.edit.insert("!");
        let edit = c.take_edit(Emoticons::AsEmoji).map(|edit| (edit.target, edit.body, edit.html));
        assert_eq!(edit, Some((target(), "helo!".to_owned(), None)));
        assert!(c.editing.is_none() && c.is_empty());
    }

    #[test]
    fn editing_a_formatted_message_should_keep_its_formatting() {
        let mut c = Composer::default();
        c.start_edit(target(), "loud", Some("<strong>loud</strong>"));
        c.edit.insert("er");
        let html = c.take_edit(Emoticons::AsEmoji).and_then(|edit| edit.html).unwrap_or_default();
        assert!(html.contains("<strong>louder</strong>"), "{html}");
    }

    #[test]
    fn editing_a_plain_message_should_keep_its_stars() {
        let (body, html) = ("A **B**", "A **B**");
        let mut c = Composer::default();
        c.start_edit(target(), body, Some(html));
        let end = c.edit.text.len();
        c.edit.set_selection(end, end);
        c.edit.insert("!");
        let html = c.take_edit(Emoticons::AsEmoji).and_then(|edit| edit.html).unwrap_or_default();
        assert!(!html.contains("<strong>") && html.contains("**B**!"), "{html}");
    }

    #[test]
    fn editing_another_clients_message_should_keep_its_literal_words() {
        let html = "<p>call <code>x</code> __init__ with **kwargs and *args*</p>";
        let mut c = Composer::default();
        c.start_edit(target(), "call x __init__ with **kwargs and *args*", Some(html));
        let end = c.edit.text.len();
        c.edit.set_selection(end, end);
        c.edit.insert("!");
        let html = c.take_edit(Emoticons::AsEmoji).and_then(|edit| edit.html).unwrap_or_default();
        assert_eq!(html, "<p>call <code>x</code> __init__ with **kwargs and *args*!</p>");
    }

    #[test]
    fn editing_a_message_with_a_spoiler_should_keep_its_literal_words() {
        let html = "<p>call __init__ <span data-mx-spoiler>ending</span></p>";
        let mut c = Composer::default();
        c.start_edit(target(), "call __init__ [Spoiler]", Some(html));
        let end = c.edit.text.len();
        c.edit.set_selection(end, end);
        c.edit.insert("!");
        let html = c.take_edit(Emoticons::AsEmoji).and_then(|edit| edit.html).unwrap_or_default();
        assert!(html.contains("__init__") && !html.contains("<strong>"), "{html}");
        assert!(html.contains("data-mx-spoiler") && html.contains("ending"), "{html}");
    }

    #[test]
    fn editing_a_message_with_a_spoiler_in_a_link_should_keep_both() {
        let html = "<h1>Title</h1><p><a href=\"https://example.com\"><span data-mx-spoiler>secret</span></a></p>";
        let mut c = Composer::default();
        c.start_edit(target(), "# Title\n\n[Spoiler](https://example.com)", Some(html));
        let end = c.edit.text.find("Title").unwrap_or_default() + 5;
        c.edit.set_selection(end, end);
        c.edit.insert("s");
        let html = c.take_edit(Emoticons::AsEmoji).and_then(|edit| edit.html).unwrap_or_default();
        assert!(html.contains("data-mx-spoiler"), "{html}");
        assert!(html.contains("secret"), "{html}");
    }

    #[test]
    fn editing_a_message_with_a_rule_should_keep_it() {
        let mut c = formatted("Hello\n\n---\n\nbye", &[(0..5, Format::Bold)]);
        let Outgoing::Text { body, html, .. } = sent(c) else { panic!("expected text") };
        let html = html.unwrap_or_default();
        assert!(html.contains("<hr"), "{html}");
        c = Composer::default();
        c.start_edit(target(), &body, Some(&html));
        let end = c.edit.text.len();
        c.edit.set_selection(end, end);
        c.edit.insert(" now");
        let html = c.take_edit(Emoticons::AsEmoji).and_then(|edit| edit.html).unwrap_or_default();
        assert!(html.contains("<hr"), "{html}");
    }

    #[test]
    fn an_emptied_edit_should_not_be_sent() {
        let mut c = Composer::default();
        c.start_edit(target(), "x", None);
        c.edit.set_selection(0, 1);
        c.edit.insert("");
        assert!(c.take_edit(Emoticons::AsEmoji).is_none());
    }

    #[test]
    fn an_unchanged_edit_should_not_be_sent() {
        let mut c = Composer::default();
        c.start_edit(target(), "same", None);
        assert!(c.take_edit(Emoticons::AsEmoji).is_none());
    }

    #[test]
    fn a_kept_draft_should_bring_its_room_mention_back() {
        let mut c = composer("");
        c.edit.insert_pill("everyone", "@room");
        c.edit.insert(" release is out");
        let draft = stored_draft(&c.edit).expect("a draft");
        let mut restored = composer("");
        restored.edit = field_of(&draft);
        let (_, sent) = restored.take_outgoing(Emoticons::AsEmoji);
        assert!(matches!(sent.as_slice(), [Outgoing::Text { mentions, .. }] if mentions.room), "{sent:?}");
    }

    #[test]
    fn a_draft_should_come_back_after_editing() {
        let mut c = composer("half a thought");
        c.attach([PathBuf::from("/a.png")]);
        c.start_edit(target(), "older", None);
        assert!(c.attachments.is_empty());
        c.cancel_edit();
        assert_eq!((c.edit.text.as_str(), c.attachments.len()), ("half a thought", 1));
    }

    #[test]
    fn a_failed_edit_should_come_back_as_the_user_left_it() {
        let mut c = composer("draft");
        c.start_edit(target(), "helo", None);
        c.edit.insert("!");
        let Some(edit) = c.take_edit(Emoticons::AsEmoji) else { panic!("expected an edit") };
        c.resume_edit(edit);
        assert_eq!(c.edit.text, "helo!");
        c.cancel_edit();
        assert_eq!(c.edit.text, "draft");
    }

    #[test]
    fn backspace_should_not_join_a_spoiler_onto_a_code_block() {
        let mut c = composer("let x");
        c.format(Format::CodeBlock);
        c.edit.set_selection(5, 5);
        c.edit.insert("\n");
        c.edit.toggle_block(Block::Code);
        c.edit.insert_pill("spoiler", "secret");
        let start = c.edit.text.find("secret").unwrap_or_default();
        c.edit.set_selection(start, start);
        let backspace = rune::KeyEvent { key: rune::Key::Backspace, mods: rune::Mods::default() };
        assert!(c.would_strip_pills(&backspace));
    }

    #[test]
    fn deleting_a_selection_should_not_join_a_spoiler_onto_a_code_block() {
        let mut c = composer("let x");
        c.format(Format::CodeBlock);
        c.edit.set_selection(5, 5);
        c.edit.insert("\n");
        c.edit.toggle_block(Block::Code);
        c.edit.insert_pill("spoiler", "secret");
        // The line break alone, selected.
        c.edit.set_selection(5, 6);
        for key in [rune::Key::Delete, rune::Key::Backspace, rune::Key::Text(" ".into()), rune::Key::Enter] {
            assert!(c.would_strip_pills(&rune::KeyEvent { key, mods: rune::Mods::default() }));
        }
        assert!(c.replacing_selection_strips_pills());
    }

    #[test]
    fn a_spoiler_joined_onto_a_code_block_should_be_taken_back() {
        let mut c = composer("let x");
        c.format(Format::CodeBlock);
        c.edit.set_selection(5, 5);
        c.edit.insert("\n");
        c.edit.toggle_block(Block::Code);
        c.edit.insert_pill("spoiler", "secret");
        c.keep_pills();
        // However the field joins the lines (here: deleting the break directly).
        c.edit.set_selection(5, 6);
        c.edit.insert("");
        assert!(c.keep_pills());
        assert_eq!(c.edit.pills().map(|(_, id)| id.to_owned()).collect::<Vec<_>>(), ["spoiler"]);
    }

    #[test]
    fn a_spoiler_joined_onto_a_code_block_should_be_taken_back_while_its_twin_stays() {
        let mut c = composer("let x");
        c.format(Format::CodeBlock);
        c.edit.set_selection(5, 5);
        c.edit.insert("\n");
        c.edit.toggle_block(Block::Code);
        c.edit.insert_pill("spoiler", "secret");
        c.edit.insert("\n");
        c.edit.insert_pill("spoiler", "secret");
        assert_eq!(c.edit.pills().count(), 2);
        c.keep_pills();
        c.edit.set_selection(5, 6);
        c.edit.insert("");
        assert!(c.keep_pills());
        assert_eq!(c.edit.pills().count(), 2);
    }

    #[test]
    fn deleting_a_pill_should_not_be_taken_back() {
        let mut c = composer("hi ");
        c.edit.insert_pill("spoiler", "secret");
        c.keep_pills();
        let end = c.edit.text.len();
        c.edit.set_selection(3, end);
        c.edit.insert("");
        assert!(!c.keep_pills());
        assert_eq!(c.edit.text, "hi ");
    }

    #[test]
    fn deleting_one_of_two_alike_pills_beside_code_holding_their_words_should_not_be_taken_back() {
        let mut c = composer("secret");
        c.format(Format::CodeBlock);
        c.edit.set_selection(6, 6);
        c.edit.insert("\n");
        c.edit.toggle_block(Block::Code);
        c.edit.insert_pill("spoiler", "secret");
        c.edit.insert_pill("spoiler", "secret");
        c.keep_pills();
        let end = c.edit.text.len();
        c.edit.set_selection(end - "secret".len(), end);
        c.edit.insert("");
        assert!(!c.keep_pills());
        assert_eq!(c.edit.pills().count(), 1);
    }

    #[test]
    fn a_code_block_should_not_be_made_over_a_spoiler() {
        let mut c = composer("the ");
        c.edit.insert_pill("spoiler", "butler");
        c.edit.set_selection(0, 0);
        c.format(Format::CodeBlock);
        assert_eq!(c.edit.pills().count(), 1);
        assert_ne!(c.edit.active_block(), Block::Code);
    }

    #[test]
    fn a_spoiler_should_not_be_made_in_a_code_block() {
        let mut c = composer("let secret");
        c.format(Format::CodeBlock);
        c.edit.set_selection(4, 10);
        c.format(Format::Spoiler);
        assert_eq!(c.edit.pills().count(), 0);
    }

    #[test]
    fn the_link_button_should_open_link_entry() {
        let mut c = composer("site");
        c.format(Format::Link);
        assert!(c.link.is_some());
    }
}
