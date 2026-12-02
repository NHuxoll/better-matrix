//! Matrix HTML as Markdown, so the timeline draws every message with one renderer (ADR 0007):
//! headings, lists, quotes, tables, rules, code blocks in their language and inline formatting
//! keep their shape; mentions become matrix.to links, custom emoji their short codes. Words are
//! escaped, so nothing a sender wrote as text turns into formatting.

use super::{attribute, decode, link_pill, mention_link, tag_name};

/// `html` (Matrix HTML, as the SDK's sanitiser leaves it) as Markdown, or `None` when it holds
/// what Markdown can't carry: a spoiler, whose words must stay hidden, maths, underline, a
/// custom emoji without a short code the renderer draws (or two pictures under one, or words
/// spelling its short code), or a table too large to fill out. A reply's quoted fallback is
/// left out. Colours, superscripts and the like keep their words only; images other than custom
/// emoji, their description.
///
/// The Markdown is read back before it is given: when its words or their inline formatting
/// (bold, italic, strikethrough, code, links) differ from the HTML's, as where Markdown's rules
/// for emphasis can't say what the HTML does (`<b>Note:</b>text`), it's `None`.
///
/// ```
/// use matrix_core::html::to_markdown;
/// assert_eq!(to_markdown("<h2>Notes</h2><p>see <b>this</b></p>").as_deref(), Some("## Notes\n\nsee **this**"));
/// assert_eq!(to_markdown("<span data-mx-spoiler>secret</span>"), None);
/// ```
pub fn to_markdown(html: &str) -> Option<String> {
    convert(html, false)
}

/// `html` as Markdown to edit: as [`to_markdown`] writes it, but each spoiler and formula, which
/// Markdown can't carry, is a placeholder ([`held`]) for the field to put its pill back in.
///
/// ```
/// use matrix_core::html::{held, to_editable_markdown};
/// let html = "<p>a __b__ <span data-mx-spoiler>c</span></p>";
/// assert_eq!(to_editable_markdown(html), Some(format!("a \\_\\_b\\_\\_ {}", held(0))));
/// ```
pub fn to_editable_markdown(html: &str) -> Option<String> {
    convert(html, true)
}

/// What stands for the `index`th spoiler or formula in [`to_editable_markdown`]'s Markdown:
/// private-use characters no one types.
pub fn held(index: usize) -> String {
    format!("\u{e000}{index}\u{e001}")
}

fn convert(html: &str, hold: bool) -> Option<String> {
    let mut writer = Writer::default();
    let mut rest = html;
    while !rest.is_empty() {
        let start = rest.find('<').unwrap_or(rest.len());
        writer.text(&decode(&rest[..start]));
        rest = &rest[start..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        let Some(end) = rest.find('>') else {
            writer.text(&decode(rest));
            break;
        };
        let tag = &rest[..=end];
        rest = &rest[end + 1..];
        let Some((name, closing)) = tag_name(tag) else { continue };
        // Names stop at a hyphen here (`mx` for `mx-reply`).
        if !closing && tag.get(..9).is_some_and(|start| start.eq_ignore_ascii_case("<mx-reply")) {
            rest = rest.find("</mx-reply>").map_or("", |at| &rest[at + "</mx-reply>".len()..]);
            continue;
        }
        let pill = attribute(tag, "data-mx-spoiler").is_some() || attribute(tag, "data-mx-maths").is_some();
        if hold && pill && !closing {
            writer.hold()?;
            rest = super::element_text(rest, &name).1;
        } else if closing {
            writer.close(&name);
        } else {
            writer.open(&name, tag)?;
        }
    }
    writer.finish()
}

/// A block holding others, outermost first.
enum Container {
    Quote,
    /// A list item: how far its lines are indented, its marker until its first line takes it,
    /// and whether it's its list's first.
    Item {
        indent: usize,
        marker: Option<String>,
        first: bool,
    },
}

struct List {
    ordered: bool,
    next: u64,
    /// Whether an item was written: the first keeps the blank line before the list.
    started: bool,
    /// Whether its markers are the other spelling (`*`, `1)`), as a list right after one of its
    /// kind needs, or Markdown reads the two as one.
    other: bool,
}

/// The highest number a Markdown list item can have (nine digits).
const LIST_MAX: u64 = 999_999_999;

/// The most cells a table may fill out to (its rows by its widest row).
const TABLE_CELLS: usize = 10_000;

/// The most columns the renderer draws a table with.
const TABLE_COLUMNS: usize = 128;

/// Inline formatting a character is written in, as [`Writer`] and the read-back compare it.
const STRONG: u8 = 1;
const EMPHASIS: u8 = 2;
const STRIKE: u8 = 4;
const CODE: u8 = 8;
const LINK: u8 = 16;

/// Word characters in the inline formatting they show in, and where words part, as the
/// read-back compares them: a separator is a space between two words of one block.
#[derive(Default, PartialEq, Debug)]
struct Words {
    chars: Vec<(char, u8)>,
    /// Whether the block has words yet.
    started: bool,
    spaced: bool,
}

impl Words {
    fn push(&mut self, words: &str, style: u8) {
        for c in words.chars() {
            if c.is_whitespace() {
                self.space();
            } else {
                if std::mem::take(&mut self.spaced) {
                    self.chars.push((' ', 0));
                }
                self.started = true;
                self.chars.push((c, style));
            }
        }
    }

    /// Parts the words before from the words after.
    fn space(&mut self) {
        self.spaced |= self.started;
    }

    /// Ends a block: no space parts it from the next.
    fn part(&mut self) {
        self.started = false;
        self.spaced = false;
    }
}

#[derive(Default)]
struct Table {
    /// Each row: whether it heads the table, and its cells' Markdown.
    rows: Vec<(bool, Vec<String>)>,
    head: bool,
    cell: Option<String>,
}

#[derive(Default)]
struct Writer {
    out: String,
    containers: Vec<Container>,
    lists: Vec<List>,
    /// The block being written: its inline Markdown, and what starts it (`## ` for a heading).
    line: String,
    lead: String,
    /// Emphasis opened but not yet followed by words: written with the first of them, so it
    /// hugs its words as Markdown needs (`<b> a</b>` is ` **a**`).
    pending: String,
    /// Whether the next block needs a blank line before it, as paragraphs do.
    parted: bool,
    /// Each open link's destination (`None`: a link without one, written as its words).
    links: Vec<Option<String>>,
    /// Inline code being gathered.
    code: Option<String>,
    /// A code block being gathered: its language and code.
    pre: Option<(Option<String>, String)>,
    table: Option<Table>,
    /// How many of each inline formatting are open: strong, emphasis, strikethrough.
    open: [usize; 3],
    /// The words written, in the formatting they're in, for the read-back.
    written: Words,
    /// The level and kind of the list closed last, and whether its markers were the other
    /// spelling ([`List::other`]).
    closed: Option<(usize, bool, bool)>,
    /// Each custom emoji's short code and picture: one short code names one picture.
    emoji: Vec<(String, String)>,
    /// Why the HTML can't be written: something Markdown can't carry.
    refused: bool,
    /// How many spoilers and formulas were [`held`].
    held: usize,
}

impl Writer {
    /// Where inline Markdown goes: the table cell being written, else the block.
    fn buffer(&mut self) -> &mut String {
        match self.table.as_mut().and_then(|table| table.cell.as_mut()) {
            Some(cell) => cell,
            None => &mut self.line,
        }
    }

    fn in_cell(&self) -> bool {
        self.table.as_ref().is_some_and(|table| table.cell.is_some())
    }

    /// The inline formatting open now.
    fn style(&self) -> u8 {
        let [strong, emphasis, strike] = self.open;
        let mut style = 0;
        for (count, flag) in [(strong, STRONG), (emphasis, EMPHASIS), (strike, STRIKE)] {
            if count > 0 {
                style |= flag;
            }
        }
        if self.links.iter().any(Option::is_some) {
            style |= LINK;
        }
        style
    }

    /// Notes `words`, written in `extra` beside the formatting open, for the read-back.
    fn note(&mut self, words: &str, extra: u8) {
        let style = self.style() | extra;
        self.written.push(words, style);
    }

    /// Writes the next [`held`] placeholder; `None` in a link or code, whose words Markdown
    /// keeps as words.
    fn hold(&mut self) -> Option<()> {
        if self.links.iter().any(Option::is_some) || self.code.is_some() || self.pre.is_some() {
            return None;
        }
        self.words_start();
        let mark = held(self.held);
        self.held += 1;
        self.note(&mark, 0);
        self.buffer().push_str(&mark);
        Some(())
    }

    /// Words, as HTML shows them: runs of white space as one space, none at a line's start.
    fn text(&mut self, words: &str) {
        if let Some((_, code)) = &mut self.pre {
            code.push_str(words);
            return;
        }
        if let Some(code) = &mut self.code {
            code.push_str(&words.replace('\n', " "));
            return;
        }
        let in_cell = self.in_cell();
        for c in words.chars() {
            if c.is_ascii_whitespace() {
                self.written.space();
                let buffer = self.buffer();
                if !buffer.is_empty() && !buffer.ends_with([' ', '\n']) {
                    buffer.push(' ');
                }
                continue;
            }
            self.words_start();
            let style = self.style();
            self.written.push(c.encode_utf8(&mut [0; 4]), style);
            let buffer = self.buffer();
            if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '&' | '~' | '|') || (c == '#' && in_cell) {
                buffer.push('\\');
            }
            buffer.push(c);
        }
    }

    /// Writes emphasis opened before the words starting now.
    fn words_start(&mut self) {
        if !self.pending.is_empty() {
            let pending = std::mem::take(&mut self.pending);
            self.buffer().push_str(&pending);
        }
    }

    /// Opens emphasis written as `marker`, the `kind`th of [`Self::open`]. Right after the same
    /// emphasis closed, it carries that on instead (`<b>a</b><b>b</b>` is `**ab**`).
    fn open_mark(&mut self, kind: usize, marker: &str) {
        self.open[kind] += 1;
        if self.pending.is_empty() {
            let buffer = self.buffer();
            if let Some(kept) = buffer.strip_suffix(marker).filter(|kept| !kept.ends_with('\\')) {
                let kept = kept.len();
                buffer.truncate(kept);
                return;
            }
        }
        self.pending.push_str(marker);
    }

    /// Closes emphasis written as `marker`, the `kind`th of [`Self::open`]: right after its
    /// words, a space it swallowed after it.
    fn close_mark(&mut self, kind: usize, marker: &str) {
        self.open[kind] = self.open[kind].saturating_sub(1);
        if let Some(kept) = self.pending.strip_suffix(marker) {
            // Nothing was written inside it.
            self.pending = kept.to_owned();
            return;
        }
        let buffer = self.buffer();
        let spaced = buffer.ends_with(' ');
        let trimmed = buffer.trim_end_matches(' ').len();
        buffer.truncate(trimmed);
        buffer.push_str(marker);
        if spaced {
            buffer.push(' ');
        }
    }

    fn open(&mut self, name: &str, tag: &str) -> Option<()> {
        if attribute(tag, "data-mx-spoiler").is_some() || attribute(tag, "data-mx-maths").is_some() || name == "u" {
            return None;
        }
        if self.pre.is_some() {
            match name {
                "br" => self.text("\n"),
                "code" => {
                    if let Some((language, _)) = &mut self.pre {
                        *language = attribute(tag, "class").and_then(|class| {
                            class
                                .split_whitespace()
                                .find_map(|class| class.strip_prefix("language-").map(str::to_owned))
                        });
                    }
                }
                _ => {}
            }
            return Some(());
        }
        match name {
            // Blocks in a cell are parted by a space: a cell is one line.
            "p" | "div" if self.in_cell() => self.text(" "),
            "p" | "div" => self.flush(),
            // Markdown can't break a line in inline code or a heading.
            "br" if self.code.is_some() || !self.lead.is_empty() => return None,
            "br" if self.in_cell() => self.text(" "),
            "br" => {
                self.written.space();
                let buffer = self.buffer();
                let trimmed = buffer.trim_end_matches(' ').len();
                buffer.truncate(trimmed);
                buffer.push('\n');
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                let level = name[1..].parse().unwrap_or(1);
                self.lead = format!("{} ", "#".repeat(level));
            }
            "blockquote" => {
                self.flush();
                self.containers.push(Container::Quote);
                self.parted = false;
            }
            "ul" | "ol" => {
                self.flush();
                let next = attribute(tag, "start").and_then(|start| start.trim().parse().ok()).unwrap_or(1u64);
                let ordered = name == "ol";
                let other = self
                    .closed
                    .is_some_and(|(level, kind, other)| level == self.lists.len() && kind == ordered && !other);
                self.lists.push(List { ordered, next: next.min(LIST_MAX), started: false, other });
            }
            "li" => {
                self.flush();
                let first = self.lists.last().is_none_or(|list| !list.started);
                let marker = match self.lists.last_mut() {
                    Some(list) => {
                        list.started = true;
                        let number = list.next;
                        list.next = (number + 1).min(LIST_MAX);
                        match (list.ordered, list.other) {
                            (true, false) => format!("{number}. "),
                            (true, true) => format!("{number}) "),
                            (false, false) => "- ".to_owned(),
                            (false, true) => "* ".to_owned(),
                        }
                    }
                    None => "- ".to_owned(),
                };
                self.containers.push(Container::Item { indent: marker.len(), marker: Some(marker), first });
                // The first item keeps the blank line a paragraph before the list needs.
                if !first {
                    self.parted = false;
                }
            }
            "pre" => {
                self.flush();
                self.pre = Some((None, String::new()));
            }
            "code" => {
                self.words_start();
                self.code = Some(String::new());
            }
            "strong" | "b" => self.open_mark(0, "**"),
            "em" | "i" => self.open_mark(1, "*"),
            "del" | "s" | "strike" => self.open_mark(2, "~~"),
            "a" => {
                let href = attribute(tag, "href").filter(|href| !href.is_empty()).map(|href| {
                    // A mention in any spelling (`matrix:` URIs too) as its matrix.to link.
                    link_pill(&href).and_then(|id| mention_link(&id)).unwrap_or(href)
                });
                if href.is_some() {
                    self.words_start();
                    self.buffer().push('[');
                }
                self.links.push(href);
            }
            "img" => {
                let words = attribute(tag, "alt").or_else(|| attribute(tag, "title")).unwrap_or_default();
                match attribute(tag, "src") {
                    // A custom emoji, as its short code (`:blobcat:`), which the renderer draws;
                    // one it can't name keeps the classic renderer, which draws any picture.
                    Some(src) if src.starts_with("mxc://") => {
                        let named = self.emoji.iter().find(|(name, _)| *name == words);
                        if !is_short_code(&words) || named.is_some_and(|(_, picture)| *picture != src) {
                            return None;
                        }
                        self.emoji.push((words.clone(), src));
                        self.words_start();
                        self.note(&words, 0);
                        self.buffer().push_str(&words);
                    }
                    _ => self.text(&words),
                }
            }
            "hr" => {
                self.flush();
                // Not `---`, which right under words would underline them as a heading, nor `***`,
                // which after a `*` list marker would be one rule.
                self.write_block(vec!["___".to_owned()]);
            }
            "table" => {
                self.flush();
                self.table = Some(Table::default());
            }
            "thead" => self.set_head(true),
            "tbody" | "tfoot" => self.set_head(false),
            "tr" => {
                if let Some(table) = &mut self.table {
                    table.rows.push((table.head, Vec::new()));
                }
            }
            "th" | "td" => {
                if let Some(table) = &mut self.table {
                    if table.rows.is_empty() {
                        table.rows.push((name == "th", Vec::new()));
                    }
                    table.cell = Some(String::new());
                    self.written.part();
                }
            }
            _ => {}
        }
        Some(())
    }

    fn set_head(&mut self, head: bool) {
        if let Some(table) = &mut self.table {
            table.head = head;
        }
    }

    fn close(&mut self, name: &str) {
        if self.pre.is_some() && name != "pre" {
            return;
        }
        match name {
            "p" | "div" if self.in_cell() => self.text(" "),
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.flush(),
            "blockquote" => {
                self.flush();
                if let Some(at) = self.containers.iter().rposition(|c| matches!(c, Container::Quote)) {
                    self.containers.truncate(at);
                }
                self.parted = true;
            }
            "ul" | "ol" => {
                self.flush();
                if let Some(list) = self.lists.pop() {
                    self.closed = Some((self.lists.len(), list.ordered, list.other));
                }
                self.parted = !matches!(self.containers.last(), Some(Container::Item { .. }));
            }
            "li" => {
                self.flush();
                // An empty item still holds its place: without it the next renumbers. Opening its
                // list, it can't follow a paragraph's line: it'd go on with it, or underline it.
                if let Some(Container::Item { marker: Some(_), first, .. }) = self.containers.last() {
                    self.parted |= *first;
                    self.write_block(vec![String::new()]);
                    let line = self.out.trim_end().len();
                    self.out.truncate(line);
                    self.out.push('\n');
                }
                if let Some(at) = self.containers.iter().rposition(|c| matches!(c, Container::Item { .. })) {
                    self.containers.truncate(at);
                }
            }
            "pre" => {
                if let Some((language, code)) = self.pre.take() {
                    self.code_block(language, &code);
                }
            }
            "code" => {
                if let Some(code) = self.code.take().filter(|code| !code.is_empty()) {
                    self.note(&code, CODE);
                    let in_cell = self.in_cell();
                    let code = if in_cell { code.replace('|', "\\|") } else { code };
                    let ticks = "`".repeat(longest_run(&code, '`') + 1);
                    // Markdown takes a space off each end of code spaced at both: one more keeps it.
                    let spaced = code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty();
                    let pad = if spaced || code.starts_with('`') || code.ends_with('`') { " " } else { "" };
                    self.buffer().push_str(&format!("{ticks}{pad}{code}{pad}{ticks}"));
                }
            }
            "strong" | "b" => self.close_mark(0, "**"),
            "em" | "i" => self.close_mark(1, "*"),
            "del" | "s" | "strike" => self.close_mark(2, "~~"),
            "a" => {
                if let Some(Some(href)) = self.links.pop() {
                    let href = crate::markdown::destination(&href);
                    let buffer = self.buffer();
                    // A space ending its words goes after it, still parting them from the next.
                    let spaced = buffer.ends_with(' ');
                    let trimmed = buffer.trim_end_matches(' ').len();
                    buffer.truncate(trimmed);
                    buffer.push_str(&format!("]({href})"));
                    if spaced {
                        buffer.push(' ');
                    }
                }
            }
            "th" | "td" => {
                if let Some(table) = &mut self.table
                    && let Some(cell) = table.cell.take()
                    && let Some((_, cells)) = table.rows.last_mut()
                {
                    cells.push(cell.trim().to_owned());
                }
            }
            "table" => {
                if let Some(table) = self.table.take() {
                    let columns = table.rows.iter().map(|(_, cells)| cells.len()).max().unwrap_or(0);
                    if columns > TABLE_COLUMNS || table.rows.len().saturating_mul(columns) > TABLE_CELLS {
                        self.refused = true;
                        return;
                    }
                    let lines = table_lines(table);
                    if !lines.is_empty() {
                        self.write_block(lines);
                    }
                }
            }
            _ => {}
        }
    }

    fn code_block(&mut self, language: Option<String>, code: &str) {
        let code = code.strip_suffix('\n').unwrap_or(code);
        self.note(code, CODE);
        let fence = "`".repeat(longest_run(code, '`').max(2) + 1);
        let language = language.filter(|language| !language.contains(['`', ' '])).unwrap_or_default();
        let mut lines = vec![format!("{fence}{language}")];
        lines.extend(code.split('\n').map(|line| line.trim_end_matches('\r').to_owned()));
        lines.push(fence);
        self.write_block(lines);
    }

    /// Ends the block being written, as lines in its containers.
    fn flush(&mut self) {
        self.pending.clear();
        self.written.part();
        let line = std::mem::take(&mut self.line);
        let lead = std::mem::take(&mut self.lead);
        let text = line.trim();
        if text.is_empty() {
            return;
        }
        let lines: Vec<String> = if lead.is_empty() {
            text.split('\n').map(|line| escape_line_start(line.trim())).collect()
        } else {
            // A heading is one line.
            vec![format!("{lead}{}", text.split('\n').map(str::trim).collect::<Vec<_>>().join(" "))]
        };
        self.write_block(lines);
    }

    /// Writes a block's lines in the open containers, parted from the block before it.
    fn write_block(&mut self, lines: Vec<String>) {
        if self.parted && !self.out.is_empty() {
            let mut blank = String::new();
            for container in &self.containers {
                match container {
                    Container::Quote => blank.push_str("> "),
                    Container::Item { indent, .. } => blank.push_str(&" ".repeat(*indent)),
                }
            }
            self.out.push_str(blank.trim_end());
            self.out.push('\n');
        }
        for line in lines {
            let mut opens_item = false;
            for container in &mut self.containers {
                opens_item = false;
                match container {
                    Container::Quote => self.out.push_str("> "),
                    Container::Item { indent, marker, .. } => match marker.take() {
                        Some(marker) => {
                            self.out.push_str(&marker);
                            opens_item = true;
                        }
                        None => self.out.push_str(&" ".repeat(*indent)),
                    },
                }
            }
            // A list item opening with a ballot box is a task, as the app sends one.
            let task = [("\u{2611} ", "[x] "), ("\u{2610} ", "[ ] ")]
                .into_iter()
                .find_map(|(box_, task)| line.strip_prefix(box_).filter(|_| opens_item).map(|rest| (task, rest)));
            if let Some((task, rest)) = task {
                self.out.push_str(task);
                self.out.push_str(rest);
            } else {
                self.out.push_str(&line);
            }
            self.out.push('\n');
        }
        self.parted = !matches!(self.containers.last(), Some(Container::Item { .. }));
        self.written.part();
    }

    fn finish(mut self) -> Option<String> {
        if let Some((language, code)) = self.pre.take() {
            self.code_block(language, &code);
        }
        if let Some(code) = self.code.take() {
            self.text(&code);
        }
        self.flush();
        let markdown = self.out.trim_end().to_owned();
        // The renderer draws a short code wherever it is written: words spelling one aren't.
        let read: String = self.written.chars.iter().map(|(c, _)| c).collect();
        let named_alike = self.emoji.iter().any(|(name, _)| {
            read.matches(name.as_str()).count() > self.emoji.iter().filter(|(other, _)| other == name).count()
        });
        (!self.refused && !named_alike && read_back(&markdown) == self.written).then_some(markdown)
    }
}

/// `markdown`'s words, each character in the inline formatting it shows in, as [`Writer`]
/// notes the HTML's. A task's box reads as the ballot box the app sends it as.
fn read_back(markdown: &str) -> Words {
    use pulldown_cmark::{Event, Parser, TagEnd};
    // How many of each are open, in the order of `FLAGS`.
    const FLAGS: [u8; 5] = [STRONG, EMPHASIS, STRIKE, CODE, LINK];
    let mut open = [0usize; 5];
    let mut written = Words::default();
    let flag = |tag: &TagEnd| match tag {
        TagEnd::Strong => Some(0),
        TagEnd::Emphasis => Some(1),
        TagEnd::Strikethrough => Some(2),
        TagEnd::CodeBlock => Some(3),
        TagEnd::Link => Some(4),
        _ => None,
    };
    let inline = |tag: &TagEnd| {
        matches!(
            tag,
            TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image
                | TagEnd::Superscript
                | TagEnd::Subscript
        )
    };
    let style = |open: &[usize; 5], code: bool| {
        let open =
            FLAGS.into_iter().zip(open).filter(|(_, count)| **count > 0).fold(0, |style, (flag, _)| style | flag);
        if code { open | CODE } else { open }
    };
    for event in Parser::new_ext(markdown, crate::markdown::OPTIONS) {
        let (words, code) = match event {
            Event::Start(tag) => {
                let tag = tag.to_end();
                if let Some(at) = flag(&tag) {
                    open[at] += 1;
                }
                if !inline(&tag) {
                    written.part();
                }
                continue;
            }
            Event::End(tag) => {
                if let Some(at) = flag(&tag) {
                    open[at] = open[at].saturating_sub(1);
                }
                if !inline(&tag) {
                    written.part();
                }
                continue;
            }
            Event::SoftBreak | Event::HardBreak => {
                written.space();
                continue;
            }
            // The space after the box is the marker's.
            Event::TaskListMarker(checked) => (if checked { "\u{2611} " } else { "\u{2610} " }.into(), false),
            Event::Code(code) => (code, true),
            Event::Text(words) | Event::Html(words) | Event::InlineHtml(words) => (words, false),
            _ => continue,
        };
        written.push(&words, style(&open, code));
    }
    written
}

/// A line's words with what would start a block there escaped: a heading's `#`, a quote's `>`
/// (already escaped), a list's `-`, `+` or `1.`, a heading underline's `=`.
fn escape_line_start(line: &str) -> String {
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    match line[digits..].chars().next() {
        Some('.' | ')') if digits > 0 => format!("{}\\{}", &line[..digits], &line[digits..]),
        Some('#' | '-' | '+' | '=') if digits == 0 => format!("\\{line}"),
        _ => line.to_owned(),
    }
}

/// A table's Markdown: its head row (the first row when none heads it), a rule, its other rows.
fn table_lines(table: Table) -> Vec<String> {
    let mut rows = table.rows.into_iter().filter(|(_, cells)| !cells.is_empty());
    let Some((_, head)) = rows.next() else { return Vec::new() };
    let rows: Vec<Vec<String>> = rows.map(|(_, cells)| cells).collect();
    let columns = rows.iter().map(Vec::len).chain([head.len()]).max().unwrap_or(1);
    let row = |cells: &[String]| {
        let cells: Vec<&str> = (0..columns).map(|at| cells.get(at).map_or("", String::as_str)).collect();
        format!("| {} |", cells.join(" | "))
    };
    let mut lines = vec![row(&head), format!("|{}", " --- |".repeat(columns))];
    lines.extend(rows.iter().map(|cells| row(cells)));
    lines
}

/// Whether `words` is a custom emoji's short code as the renderer names them: `:name:`, the name
/// ASCII letters, digits, `_`, `+` and `-`.
fn is_short_code(words: &str) -> bool {
    words.len() > 2
        && words.starts_with(':')
        && words.ends_with(':')
        && words[1..words.len() - 1].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
}

/// The longest run of `c` in `text`.
fn longest_run(text: &str, c: char) -> usize {
    text.split(|other| other != c).map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::to_markdown;

    fn md(html: &str) -> String {
        to_markdown(html).unwrap_or_else(|| "<none>".to_owned())
    }

    #[test]
    fn a_spoiler_in_a_link_or_code_should_not_be_held_for_editing() {
        let linked = "<p><a href=\"https://x.org/\"><span data-mx-spoiler>secret</span></a></p>";
        assert_eq!(super::to_editable_markdown(linked), None);
        assert_eq!(super::to_editable_markdown("<p><code><span data-mx-spoiler>s</span></code></p>"), None);
        assert!(super::to_editable_markdown("<p><span data-mx-spoiler>s</span></p>").is_some());
    }

    #[test]
    fn emphasis_markdown_cant_hug_should_keep_the_classic_renderer() {
        assert_eq!(to_markdown("<strong>Note:</strong>text"), None);
        assert_eq!(to_markdown("foo<b>(bar)</b>"), None);
    }

    #[test]
    fn the_same_emphasis_twice_in_a_row_should_read_as_one() {
        assert_eq!(md("<b>a</b><b>b</b> and <em>c</em><em>d</em>"), "**ab** and *cd*");
    }

    #[test]
    fn underline_should_keep_the_classic_renderer() {
        assert_eq!(to_markdown("<u>under</u>"), None);
    }

    #[test]
    fn a_custom_emoji_the_renderer_cant_name_should_keep_the_classic_renderer() {
        for html in [
            "<img data-mx-emoticon src=\"mxc://x/a\">",
            "<img data-mx-emoticon src=\"mxc://x/a\" alt=\":caf\u{e9}:\">",
            "<img data-mx-emoticon src=\"mxc://x/a\" alt=\":_cat_:\">",
            "<img data-mx-emoticon src=\"mxc://x/a\" alt=\":cat:\"><img data-mx-emoticon src=\"mxc://x/b\" alt=\":cat:\">",
        ] {
            assert_eq!(to_markdown(html), None, "{html}");
        }
    }

    #[test]
    fn words_spelling_a_custom_emojis_short_code_should_keep_the_classic_renderer() {
        assert_eq!(to_markdown(":cat: <img data-mx-emoticon src=\"mxc://x/a\" alt=\":cat:\">"), None);
        assert_eq!(to_markdown(":a_b: <img data-mx-emoticon src=\"mxc://x/a\" alt=\":a_b:\">"), None);
    }

    #[test]
    fn a_table_too_large_to_fill_out_should_keep_the_classic_renderer() {
        let wide = format!("<tr>{}</tr>", "<td>x</td>".repeat(200));
        let html = format!("<table>{wide}{}</table>", "<tr><td>y</td></tr>".repeat(100));
        assert_eq!(to_markdown(&html), None);
    }

    #[test]
    fn a_list_after_a_paragraph_should_stay_a_list() {
        assert_eq!(md("<p>x</p><ol start=\"3\"><li>c</li></ol>"), "x\n\n3. c");
    }

    #[test]
    fn a_list_starting_past_what_markdown_numbers_should_count_from_its_largest_number() {
        assert_eq!(md("<ol start=\"18446744073709551615\"><li>a</li><li>b</li></ol>"), "999999999. a\n999999999. b");
    }

    #[test]
    fn a_link_should_keep_its_address_as_written() {
        let html = "<a href=\"https://en.wikipedia.org/wiki/Rust_(language)?a&amp;copy;=1\">Rust</a>";
        assert_eq!(md(html), "[Rust](<https://en.wikipedia.org/wiki/Rust_(language)?a\\&copy;=1>)");
    }

    #[test]
    fn ballot_boxes_opening_list_items_should_read_as_tasks() {
        let html = "<ul><li>\u{2611} Benchmarks</li><li>\u{2610} Changelog</li><li>Plain \u{2610}</li></ul>";
        assert_eq!(to_markdown(html).as_deref(), Some("- [x] Benchmarks\n- [ ] Changelog\n- Plain \u{2610}"));
    }

    #[test]
    fn a_space_ending_a_links_words_should_still_part_them_from_the_next() {
        assert_eq!(md("<a href=\"https://x.org\">read </a>more"), "[read](https://x.org) more");
    }

    #[test]
    fn inline_code_spaced_at_both_ends_should_keep_its_spaces() {
        for html in ["a<code> b </code>c", "<p><code> x </code></p>", "<p>a <code> x </code> b</p>"] {
            let markdown = md(html);
            let shown = crate::markdown::html(&markdown);
            assert!(shown.contains("<code> "), "{html} {markdown:?} {shown}");
        }
    }

    #[test]
    fn two_lists_in_a_row_should_stay_two_lists() {
        assert_eq!(md("<ul><li>a</li></ul><ul><li>b</li></ul>"), "- a\n\n* b");
        assert_eq!(md("<ol><li>a</li></ol><ol><li>b</li></ol><ol><li>c</li></ol>"), "1. a\n\n1) b\n\n1. c");
    }

    #[test]
    fn a_table_wider_than_the_renderer_draws_should_keep_the_classic_renderer() {
        let html = format!("<table><tr>{}</tr></table>", "<td>x</td>".repeat(129));
        assert_eq!(to_markdown(&html), None);
    }

    #[test]
    fn paragraphs_in_a_table_cell_should_stay_apart() {
        assert_eq!(md("<table><tr><td><p>a</p><p>b</p></td></tr></table>"), "| a b |\n| --- |");
    }

    #[test]
    fn paragraphs_should_be_parted_by_a_blank_line() {
        assert_eq!(md("<p>one</p>\n<p>two</p>"), "one\n\ntwo");
    }

    #[test]
    fn a_line_break_should_stay_a_line_break() {
        assert_eq!(md("one<br />two"), "one\ntwo");
    }

    #[test]
    fn inline_formatting_should_hug_its_words() {
        assert_eq!(md("<b> big</b> and <em>small </em>news"), "**big** and *small* news");
    }

    #[test]
    fn words_that_look_like_markdown_should_be_escaped() {
        assert_eq!(md("<p>5 * 3 = [15]</p><p># not a heading</p>"), "5 \\* 3 = \\[15\\]\n\n\\# not a heading");
    }

    #[test]
    fn a_code_block_should_keep_its_language_and_spacing() {
        assert_eq!(
            md("<pre><code class=\"language-rust\">fn a() {\n    b();\n}\n</code></pre>"),
            "```rust\nfn a() {\n    b();\n}\n```"
        );
    }

    #[test]
    fn inline_code_should_stay_as_written() {
        assert_eq!(md("run <code>a*b</code>"), "run `a*b`");
    }

    #[test]
    fn nested_lists_should_keep_their_levels() {
        assert_eq!(md("<ul><li>one<ul><li>inner</li></ul></li><li>two</li></ul>"), "- one\n  - inner\n- two");
    }

    #[test]
    fn an_empty_list_item_should_keep_its_place() {
        let markdown = md("<ol><li>one</li><li></li><li>three</li></ol>");
        assert_eq!(markdown, "1. one\n2.\n3. three");
        assert_eq!(crate::markdown::to_html(&markdown).unwrap_or_default().matches("<li").count(), 3);
    }

    #[test]
    fn an_empty_first_item_in_a_nested_list_should_leave_its_parent_a_list_item() {
        for (source, items) in [
            ("<ul><li>parent<ul><li></li><li>child</li></ul></li></ul>", 3),
            ("<ul><li>parent<ul><li></li></ul></li></ul>", 2),
            ("<ol><li>parent<ul><li></li></ul></li></ol>", 2),
            ("<ul><li>parent<ol><li></li><li>child</li></ol></li></ul>", 3),
        ] {
            let markdown = md(source);
            let html = crate::markdown::to_html(&markdown).unwrap_or_default();
            assert!(!html.contains("<h2"), "{markdown:?} {html}");
            assert_eq!(html.matches("<li").count(), items, "{markdown:?} {html}");
        }
    }

    #[test]
    fn numbers_going_on_a_paragraph_should_stay_words() {
        let html = crate::markdown::to_html("**Termine**\n2. Dezember\n7. Dezember").unwrap_or_default();
        let markdown = md(&html);
        assert!(markdown.contains("2\\. Dezember") && markdown.contains("7\\. Dezember"), "{html} {markdown:?}");
    }

    #[test]
    fn a_line_break_markdown_cant_hold_should_keep_the_classic_renderer() {
        assert_eq!(to_markdown("<p><code>git status<br>git diff</code></p>"), None);
        assert_eq!(to_markdown("<h2>Morning<br>Afternoon</h2>"), None);
        assert_eq!(to_markdown("<table><tr><td><code>git status<br>git diff</code></td></tr></table>"), None);
    }

    #[test]
    fn a_last_line_of_pipes_should_stay_words() {
        let markdown = md("<p><strong>Status</strong></p><p>| job 1 | pending |</p>");
        assert!(rune_kit_safe(&markdown), "{markdown:?}");
    }

    /// Whether no paragraph line opens with a bare `|`, which rune-kit would draw as a table.
    fn rune_kit_safe(markdown: &str) -> bool {
        markdown.lines().all(|line| !line.trim_start().starts_with('|'))
    }

    #[test]
    fn an_ordered_list_should_keep_its_start() {
        assert_eq!(md("<ol start=\"3\"><li>c</li><li>d</li></ol>"), "3. c\n4. d");
    }

    #[test]
    fn a_quote_should_mark_each_line() {
        assert_eq!(md("<blockquote><p>a</p><p>b</p></blockquote><p>after</p>"), "> a\n>\n> b\n\nafter");
    }

    #[test]
    fn a_table_should_become_a_pipe_table() {
        let html = "<table><thead><tr><th>Name</th><th>Score</th></tr></thead>\
                    <tbody><tr><td>Ada | B</td><td><b>9</b></td></tr></tbody></table>";
        assert_eq!(md(html), "| Name | Score |\n| --- | --- |\n| Ada \\| B | **9** |");
    }

    #[test]
    fn a_mention_should_become_its_matrix_to_link() {
        assert_eq!(md("hi <a href=\"matrix:u/ada:x.org\">Ada</a>"), "hi [Ada](https://matrix.to/#/@ada:x.org)");
    }

    #[test]
    fn a_custom_emoji_should_become_its_short_code() {
        assert_eq!(md("<img data-mx-emoticon src=\"mxc://x/y\" alt=\":blob:\" />"), ":blob:");
    }

    #[test]
    fn a_heading_and_a_rule_should_keep_their_shape() {
        assert_eq!(md("<h3>Plan</h3><hr><p>go</p>"), "### Plan\n\n___\n\ngo");
    }

    #[test]
    fn a_rule_in_a_list_item_should_not_make_a_heading() {
        assert!(!md("<ul><li>one<hr>two</li></ul>").contains("---"));
        assert!(!md("<ul><li>a</li></ul><ul><li><hr>two</li></ul>").contains("* ***"));
    }

    #[test]
    fn a_replys_fallback_should_be_left_out() {
        assert_eq!(md("<mx-reply><blockquote>old</blockquote></mx-reply>new"), "new");
    }

    #[test]
    fn spoilers_and_maths_should_keep_their_own_rendering() {
        assert!(to_markdown("<span data-mx-spoiler>x</span>").is_none());
        assert!(to_markdown("<span data-mx-maths=\"x^2\"><code>x^2</code></span>").is_none());
    }

    #[test]
    fn whatever_comes_back_should_read_as_its_html_did() {
        let html = "<h2>Title</h2><p>A <strong>bold</strong> <em>move</em> with <code>code</code> and \
                    <a href=\"https://x.org\">a link</a>.</p><ul><li>one</li><li>two</li></ul>";
        let back = crate::markdown::to_html(&md(html)).unwrap_or_default();
        assert_eq!(
            back,
            "<h2>Title</h2><p>A <strong>bold</strong> <em>move</em> with <code>code</code> and \
             <a href=\"https://x.org\">a link</a>.</p><ul><li>one</li><li>two</li></ul>"
        );
    }
}
