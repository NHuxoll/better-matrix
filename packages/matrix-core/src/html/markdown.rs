//! Matrix HTML as Markdown, so the timeline draws every message with one renderer (ADR 0007):
//! headings, lists, quotes, tables, rules, code blocks in their language and inline formatting
//! keep their shape; mentions become matrix.to links, custom emoji their short codes. Words are
//! escaped, so nothing a sender wrote as text turns into formatting.

use super::{attribute, decode, link_pill, mention_link, tag_name};

/// `html` (Matrix HTML, as the SDK's sanitiser leaves it) as Markdown, or `None` when it holds
/// what Markdown can't carry: a spoiler, whose words must stay hidden, or maths. A reply's
/// quoted fallback is left out. Underline, colours, superscripts and the like keep their words
/// only; images other than custom emoji, their description.
///
/// ```
/// use matrix_core::html::to_markdown;
/// assert_eq!(to_markdown("<h2>Notes</h2><p>see <b>this</b></p>").as_deref(), Some("## Notes\n\nsee **this**"));
/// assert_eq!(to_markdown("<span data-mx-spoiler>secret</span>"), None);
/// ```
pub fn to_markdown(html: &str) -> Option<String> {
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
        if closing {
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
    /// A list item: how far its lines are indented, and its marker until its first line takes it.
    Item {
        indent: usize,
        marker: Option<String>,
    },
}

struct List {
    ordered: bool,
    next: u64,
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
                let buffer = self.buffer();
                if !buffer.is_empty() && !buffer.ends_with([' ', '\n']) {
                    buffer.push(' ');
                }
                continue;
            }
            self.words_start();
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

    /// Opens emphasis written as `marker`.
    fn open_mark(&mut self, marker: &str) {
        self.pending.push_str(marker);
    }

    /// Closes emphasis written as `marker`: right after its words, a space it swallowed after it.
    fn close_mark(&mut self, marker: &str) {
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
        if attribute(tag, "data-mx-spoiler").is_some() || attribute(tag, "data-mx-maths").is_some() {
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
            "p" | "div" => self.flush(),
            "br" if self.in_cell() => self.text(" "),
            "br" => {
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
                let next = attribute(tag, "start").and_then(|start| start.trim().parse().ok()).unwrap_or(1);
                self.lists.push(List { ordered: name == "ol", next });
            }
            "li" => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(List { ordered: true, next }) => {
                        *next += 1;
                        format!("{}. ", *next - 1)
                    }
                    _ => "- ".to_owned(),
                };
                self.containers.push(Container::Item { indent: marker.len(), marker: Some(marker) });
                self.parted = false;
            }
            "pre" => {
                self.flush();
                self.pre = Some((None, String::new()));
            }
            "code" => {
                self.words_start();
                self.code = Some(String::new());
            }
            "strong" | "b" => self.open_mark("**"),
            "em" | "i" => self.open_mark("*"),
            "del" | "s" | "strike" => self.open_mark("~~"),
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
                    // A custom emoji, as its short code (`:blobcat:`), which the renderer draws.
                    Some(src) if src.starts_with("mxc://") && is_short_code(&words) => {
                        self.words_start();
                        self.buffer().push_str(&words);
                    }
                    _ => self.text(&words),
                }
            }
            "hr" => {
                self.flush();
                self.write_block(vec!["---".to_owned()]);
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
                self.lists.pop();
                self.parted = !matches!(self.containers.last(), Some(Container::Item { .. }));
            }
            "li" => {
                self.flush();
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
                if let Some(code) = self.code.take() {
                    let in_cell = self.in_cell();
                    let code = if in_cell { code.replace('|', "\\|") } else { code };
                    let ticks = "`".repeat(longest_run(&code, '`') + 1);
                    let pad = if code.starts_with('`') || code.ends_with('`') { " " } else { "" };
                    self.buffer().push_str(&format!("{ticks}{pad}{code}{pad}{ticks}"));
                }
            }
            "strong" | "b" => self.close_mark("**"),
            "em" | "i" => self.close_mark("*"),
            "del" | "s" | "strike" => self.close_mark("~~"),
            "a" => {
                if let Some(Some(href)) = self.links.pop() {
                    let href = href.replace(' ', "%20").replace('(', "%28").replace(')', "%29");
                    let buffer = self.buffer();
                    let trimmed = buffer.trim_end_matches(' ').len();
                    buffer.truncate(trimmed);
                    buffer.push_str(&format!("]({href})"));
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
                    Container::Item { indent, marker } => match marker.take() {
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
    }

    fn finish(mut self) -> Option<String> {
        if let Some((language, code)) = self.pre.take() {
            self.code_block(language, &code);
        }
        if let Some(code) = self.code.take() {
            self.text(&code);
        }
        self.flush();
        Some(self.out.trim_end().to_owned())
    }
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

/// Whether `words` is a custom emoji's short code: `:name:` with nothing Markdown would read.
fn is_short_code(words: &str) -> bool {
    words.len() > 2
        && words.starts_with(':')
        && words.ends_with(':')
        && words[1..words.len() - 1].chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+'))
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
    fn ballot_boxes_opening_list_items_should_read_as_tasks() {
        let html = "<ul><li>\u{2611} Benchmarks</li><li>\u{2610} Changelog</li><li>Plain \u{2610}</li></ul>";
        assert_eq!(to_markdown(html).as_deref(), Some("- [x] Benchmarks\n- [ ] Changelog\n- Plain \u{2610}"));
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
        assert_eq!(md("<h3>Plan</h3><hr><p>go</p>"), "### Plan\n\n---\n\ngo");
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
