//! Pre-parse a Markdown document, extracting mermaid diagrams, GFM tables,
//! list blocks, headings, fenced code, standalone local images and paragraph
//! placeholders before rendering.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::justify::{code_span_len, link_inner};

/// Failure to load a Markdown document from disk.
#[derive(Debug, thiserror::Error)]
pub enum DocError {
    /// The file could not be read at all.
    #[error("cannot read {}: {source}", path.display())]
    Io {
        /// Path the read was attempted on.
        path: PathBuf,
        /// Underlying OS error.
        source: std::io::Error,
    },
    /// The file was read but is not UTF-8.
    #[error("{} is not valid UTF-8", path.display())]
    NotUtf8 {
        /// Path that contained invalid UTF-8.
        path: PathBuf,
    },
    /// The file is larger than [`MAX_DOC_BYTES`].
    #[error(
        "{} is {len} bytes; the limit is {MAX_DOC_BYTES} bytes",
        path.display()
    )]
    TooLarge {
        /// Path that is too large.
        path: PathBuf,
        /// Size the file reports.
        len: u64,
    },
}

/// Hard cap on a document read into memory. The text, its prepared blocks and
/// every per-block parse are kept for the whole session, so an unbounded file
/// would run a viewer out of memory before it drew anything.
pub const MAX_DOC_BYTES: u64 = 32 * 1024 * 1024;

/// Read `path` as UTF-8 text, naming the file in every error message.
pub fn read_doc(path: &Path) -> Result<String, DocError> {
    // Reject non-regular files before opening: a FIFO would block until a
    // writer appears, and a device can stream without end (audit C-01).
    let meta = std::fs::metadata(path).map_err(|source| DocError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !meta.is_file() {
        return Err(DocError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"),
        });
    }
    // Check before reading: a huge regular file must never be allocated.
    if meta.len() > MAX_DOC_BYTES {
        return Err(DocError::TooLarge {
            path: path.to_path_buf(),
            len: meta.len(),
        });
    }
    let file = std::fs::File::open(path).map_err(|source| DocError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut bytes = Vec::new();
    // The cap applies to the read itself, so a file that grows after `stat`
    // still cannot allocate without bound.
    file.take(MAX_DOC_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| DocError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() as u64 > MAX_DOC_BYTES {
        return Err(DocError::TooLarge {
            path: path.to_path_buf(),
            len: bytes.len() as u64,
        });
    }
    let mut text = String::from_utf8(bytes).map_err(|_| DocError::NotUtf8 {
        path: path.to_path_buf(),
    })?;
    // A BOM would hide the first line's `#`, so strip it in place before
    // parsing. `drain` reuses the buffer instead of copying the document.
    if text.starts_with('\u{feff}') {
        text.drain(..'\u{feff}'.len_utf8());
    }
    Ok(text)
}

/// A Markdown document split into the library-rendered text and the
/// placeholders extracted from it.
pub struct Prepared {
    /// Markdown with diagrams, tables and paragraphs replaced by placeholders.
    pub markdown: String,
    /// Mermaid source keyed by [`diagram_id`].
    pub diagrams: HashMap<String, String>,
    /// Parsed tables keyed by [`table_id`].
    pub tables: HashMap<String, TableSpec>,
    /// Parsed list blocks keyed by [`list_id`].
    pub lists: HashMap<String, ListSpec>,
    /// Paragraph Markdown keyed by [`paragraph_id`].
    pub paragraphs: HashMap<String, String>,
    /// Nested blockquotes keyed by their id.
    pub quotes: HashMap<String, QuoteSpec>,
    /// Standalone local images keyed by [`image_id`].
    pub images: HashMap<String, ImageSpec>,
    /// Headings keyed by [`heading_id`].
    pub headings: HashMap<String, HeadingSpec>,
    /// Headings in document order, for the index overlay.
    pub toc: Vec<TocEntry>,
    /// Fenced code blocks keyed by [`code_id`].
    pub code: HashMap<String, CodeSpec>,
}

/// One heading in document order, as shown in the index overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    pub level: u8,
    pub text: String,
    pub id: String,
}

/// A top-level heading, parsed out of the Markdown before rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingSpec {
    /// Heading level, 1–6.
    pub level: u8,
    /// Heading text with the markers stripped, inline Markdown intact.
    pub text: String,
    /// Stable id, also the map key and the placeholder's `id="…"`.
    pub id: String,
    /// Whether the document needs a gap above this heading. Decided here so the
    /// renderer keeps the leading-heading and EOF rules in one place.
    pub space_before: bool,
    /// Whether the document needs a gap below this heading (no trailing gap at
    /// EOF).
    pub space_after: bool,
}

/// A fenced code block, extracted verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSpec {
    /// Verbatim block text, without the fences and the trailing newline.
    pub text: String,
    /// First token of the info string, empty when absent.
    pub lang: String,
}

/// A local image extracted from a paragraph that held nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageSpec {
    /// Absolute path resolved against the document directory.
    pub src: String,
    /// Alt text exactly as written between the brackets.
    pub alt: String,
    /// Optional `"title"` from the image destination, empty when absent.
    pub title: String,
}

/// A blockquote block: each line with its nesting depth and inline Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteSpec {
    pub lines: Vec<(u8, String)>,
}

/// The placeholder-id format: the first 16 hex characters of the BLAKE3 hash of
/// a canonical string. Every block id here is built this way, so the width is
/// changed in exactly one place.
fn short_id(canon: &str) -> String {
    let hex = blake3::hash(canon.as_bytes()).to_hex();
    hex.as_str()[..16].to_string()
}

/// Stable id for a quote block.
pub fn quote_id(spec: &QuoteSpec) -> String {
    let mut canon = String::new();
    for (depth, text) in &spec.lines {
        canon.push_str(&depth.to_string());
        canon.push('\u{1f}');
        canon.push_str(text);
        canon.push('\u{1e}');
    }
    short_id(&canon)
}

/// A top-level list block, parsed out of the Markdown before rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListSpec {
    /// Items in document order, with nesting depth and marker kind.
    pub items: Vec<ListItem>,
}

/// One list item: its nesting depth, marker and inline Markdown text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    /// Nesting depth (leading spaces / 2, capped at 5).
    pub depth: u8,
    /// Marker that opened the item.
    pub kind: ListKind,
    /// Item text with continuation lines joined by a single space.
    pub text: String,
}

/// The marker that opened a list item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    /// `-`, `*` or `+`.
    Bullet,
    /// Ordered marker: literal number and `.`/`)` delimiter from the source.
    Ordered(u64, char),
    /// Task marker: checkbox state plus the ordered number/delimiter that
    /// opened it, when present.
    Task {
        done: bool,
        ordered: Option<(u64, char)>,
    },
}

/// A top-level GFM table, parsed out of the Markdown before rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableSpec {
    /// Header cells, trimmed.
    pub header: Vec<String>,
    /// Data rows; short rows are padded with empty cells, long rows kept.
    pub rows: Vec<Vec<String>>,
}

/// Stable 16-hex-character id for a mermaid diagram source.
pub fn diagram_id(source: &str) -> String {
    short_id(source.trim())
}

/// Stable 16-hex-character id for a table's header and cell contents.
pub fn table_id(spec: &TableSpec) -> String {
    let mut canon = spec.header.join("\u{1f}");
    for row in &spec.rows {
        canon.push('\u{1e}');
        canon.push_str(&row.join("\u{1f}"));
    }
    short_id(&canon)
}

/// Stable 16-hex-character id for a paragraph's rewritten Markdown source.
pub fn paragraph_id(source: &str) -> String {
    short_id(source.trim())
}

/// Stable 16-hex-character id for a list block's items.
pub fn list_id(spec: &ListSpec) -> String {
    let mut canon = String::new();
    for (n, item) in spec.items.iter().enumerate() {
        if n > 0 {
            canon.push('\u{1e}');
        }
        canon.push_str(&item.depth.to_string());
        canon.push('\u{1f}');
        match item.kind {
            ListKind::Bullet => canon.push('b'),
            ListKind::Ordered(number, delim) => {
                canon.push('o');
                canon.push_str(&number.to_string());
                canon.push(delim);
            }
            ListKind::Task { done, ordered } => {
                canon.push(if done { 'x' } else { ' ' });
                if let Some((n, d)) = ordered {
                    canon.push_str(&n.to_string());
                    canon.push(d);
                }
            }
        }
        canon.push('\u{1f}');
        canon.push_str(item.text.trim_end());
    }
    short_id(&canon)
}

/// Stable 16-hex-character id for an image's resolved path and alt text.
pub fn image_id(src: &str, alt: &str) -> String {
    let mut canon = String::with_capacity(src.len() + alt.len() + 1);
    canon.push_str(src.trim());
    canon.push('\u{1f}');
    canon.push_str(alt.trim());
    short_id(&canon)
}

/// Stable id with the title appended only when present, so title-less images
/// keep the id [`image_id`] gives them while two images differing only in title
/// get distinct ids and both render.
fn image_id_with_title(src: &str, alt: &str, title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        return image_id(src, alt);
    }
    let mut canon = String::with_capacity(src.len() + alt.len() + title.len() + 2);
    canon.push_str(src.trim());
    canon.push('\u{1f}');
    canon.push_str(alt.trim());
    canon.push('\u{1f}');
    canon.push_str(title);
    short_id(&canon)
}

/// GitHub-style anchor slug from the heading's visible text: lowercase, spaces
/// to `-`, keep letters, digits, `-` and `_`; everything else is dropped. Inline
/// markup contributes its text (a link its label, never its destination).
pub fn slug(text: &str) -> String {
    let mut visible = String::with_capacity(text.len());
    for run in crate::justify::parse_inline(text) {
        if run.kind.is_code() {
            // A code span is visible text, so `<div>` must keep its letters
            // instead of being mistaken for an HTML tag.
            visible.push_str(&run.text);
        } else {
            visible.push_str(&strip_slug_html(&run.text));
        }
    }
    let mut out = String::with_capacity(visible.len());
    for c in visible.chars().flat_map(char::to_lowercase) {
        match c {
            ' ' => out.push('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => out.push(c),
            _ => {}
        }
    }
    out
}

/// Drop raw HTML tags from one inline run, but keep autolinks such as
/// `<https://example.com>` and `<mailto:a@b>`: they are visible text, not tags.
fn strip_slug_html(s: &str) -> String {
    if !s.contains('<') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    // First `>` at or after `i`, refreshed only once the scan passes it: a run
    // of `<a` with no `>` must not rescan the tail per `<` (audit P-04).
    let mut next_gt = s.find('>');
    while i < s.len() {
        if next_gt.is_some_and(|g| g <= i) {
            next_gt = s[i..].find('>').map(|k| i + k);
        }
        let rest = &s[i..];
        if let Some(len) = slug_tag_len(rest, next_gt.map(|g| g - i)) {
            i += len;
            continue;
        }
        let Some(c) = rest.chars().next() else {
            break;
        };
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Byte length of a tag-shaped `<…>` at the start of `s`: `<`, then an ASCII
/// letter, `/`, `!` or `?`, then the next `>`. `next_gt` is that `>` as an index
/// into `s`; the caller caches it so the scan stays linear. `None` for prose
/// comparisons such as `a < b`, which are text even when a `>` follows later in
/// the paragraph.
fn tag_shape_len(s: &str, next_gt: Option<usize>) -> Option<usize> {
    let rest = s.strip_prefix('<')?;
    let first = rest.chars().next()?;
    if !(first.is_ascii_alphabetic() || matches!(first, '/' | '!' | '?')) {
        return None;
    }
    Some(next_gt? + 1)
}

/// Byte length of a real tag-like `<...>` at the start of `s`. Autolinks are
/// rejected: their inner text carries `://` or starts with a URL scheme.
fn slug_tag_len(s: &str, next_gt: Option<usize>) -> Option<usize> {
    let len = tag_shape_len(s, next_gt)?;
    if looks_like_autolink(&s[1..len - 1]) {
        return None;
    }
    Some(len)
}

fn looks_like_autolink(inner: &str) -> bool {
    if inner.contains("://") {
        return true;
    }
    let Some(colon) = inner.find(':') else {
        return false;
    };
    let scheme = &inner[..colon];
    !scheme.is_empty()
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Stable 16-hex-character id for a heading's level, text and occurrence.
pub fn heading_id(level: u8, text: &str, occurrence: usize) -> String {
    short_id(&format!("{level}\u{1f}{text}\u{1f}{occurrence}"))
}

/// Stable 16-hex-character id for a code block's language and text.
pub fn code_id(lang: &str, text: &str) -> String {
    let mut canon = String::with_capacity(lang.len() + text.len() + 1);
    canon.push_str(lang);
    canon.push('\u{1f}');
    canon.push_str(text);
    short_id(&canon)
}

/// True when `line` may open a top-level paragraph: it starts at column 0, is
/// non-blank, and carries no block marker the library must own.
pub fn is_paragraph_start(line: &str) -> bool {
    let t = line.trim_end_matches(['\r', '\n', ' ', '\t']);
    let first = match t.chars().next() {
        Some(c) => c,
        None => return false,
    };
    if first == ' ' || first == '\t' {
        return false; // indented: code block, list continuation, ...
    }
    if open_fence(t).is_some() || is_thematic_break(t) || is_setext_underline(t) {
        return false;
    }
    match first {
        '#' | '>' | '<' => return false,
        '-' | '*' | '+' => {
            let rest = &t[1..];
            if rest.is_empty() || rest.starts_with([' ', '\t']) {
                return false; // bullet (or a lone marker)
            }
        }
        _ => {}
    }
    // Ordered list marker: digits then `.`/`)` then space (or end of line).
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits < t.len() {
        let next = t.as_bytes()[digits];
        if matches!(next, b'.' | b')')
            && (digits + 1 == t.len() || matches!(t.as_bytes()[digits + 1], b' ' | b'\t' | b'\r'))
        {
            return false;
        }
    }
    // ponytail: pipe lines stay with the library (table detection ran first and
    // rejected this one) so an inline `|` is never half-claimed.
    !t.contains('|')
}

/// True when `line` is paragraph text: [`is_paragraph_start`] plus the shapes
/// whose block takers have already declined it — 0–3 columns of hanging indent,
/// inline HTML (not a raw block), an ATX marker without a space, and an inline
/// `|`. Claiming these keeps one paragraph in one block instead of splitting it
/// around a line the library would have joined (audit P-02).
fn is_paragraph_text(line: &str) -> bool {
    let t = line.trim_end_matches(['\r', '\n', ' ', '\t']);
    let indent = t.len() - t.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let body = &t[indent..];
    if is_paragraph_start(body) {
        return true;
    }
    match body.as_bytes().first() {
        Some(b'<') => !opens_raw_html_block(line),
        Some(b'#') => atx_heading(body).is_none(),
        _ if body.contains('|') => !is_block_boundary(body),
        _ => false,
    }
}

/// True when a GFM table starts at `lines[j]`: the row carries a `|` and the
/// next line is a delimiter row with the same cell count, so the table taker
/// must own both lines. The count check matters: a one-cell delimiter row
/// (`---`, `:-:`) is shape-valid but cannot delimit a multi-cell header, and
/// `take_table` rejects that pair (review F-02).
fn starts_table(lines: &[&str], j: usize) -> bool {
    let header = lines[j];
    header.contains('|')
        && lines.get(j + 1).is_some_and(|next| {
            looks_like_delimiter_row(next) && split_row(next).len() == split_row(header).len()
        })
}

fn is_thematic_break(t: &str) -> bool {
    let mut marks = t.chars().filter(|c| !c.is_whitespace());
    let Some(m) = marks.next() else {
        return false;
    };
    if !matches!(m, '-' | '*' | '_') {
        return false;
    }
    // Three or more of one marker and nothing else; no buffer needed since the
    // predicate is checked as the chars arrive.
    let mut extra = 0usize;
    for c in marks {
        if c != m {
            return false;
        }
        extra += 1;
    }
    extra >= 2
}

/// Emit a placeholder as its own HTML block: blank line first, blank line after.
/// Type-7 HTML can never interrupt a paragraph, so the leading blank line stops
/// the tag from being inlined; the trailing one keeps the next paragraph out of
/// the block.
fn push_placeholder(out: &mut String, tag: &str, id: &str) {
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str(&format!("<{tag} id=\"{id}\">\n\n"));
}

/// Split an ATX heading line into its level and text. `None` for a line that is
/// not one: 0–3 leading spaces, 1–6 `#`, then a space/tab or end of line.
fn atx_heading(line: &str) -> Option<(u8, &str)> {
    let t = line.trim_end_matches(['\r', '\n']);
    let indent = t.len() - t.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let s = &t[indent..];
    let hashes = s.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = match s.as_bytes().get(hashes) {
        None => "",
        Some(b' ' | b'\t') => &s[hashes + 1..],
        Some(_) => return None,
    };
    // An optional closing sequence: trailing `#`s preceded by a space (or the
    // whole content). Without the space they are part of the text.
    let body = rest.trim_end();
    let closing = body.chars().rev().take_while(|&c| c == '#').count();
    let text = if closing > 0 {
        let before = &body[..body.len() - closing];
        if before.is_empty() || before.ends_with([' ', '\t']) {
            before.trim_end()
        } else {
            body
        }
    } else {
        body
    };
    Some((hashes as u8, text.trim_start()))
}

/// Level of a setext underline (`=` → 1, `-` → 2), `None` when not one.
fn setext_level(line: &str) -> Option<u8> {
    if !is_setext_underline(line) {
        return None;
    }
    match line.trim().chars().next() {
        Some('=') => Some(1),
        Some('-') => Some(2),
        _ => None,
    }
}

/// Open a fence only at 0–3 columns of indent (4+ is an indented code block).
/// A tab counts as the next 4-column stop.
fn fence_open(line: &str) -> Option<(char, usize, &str)> {
    let t = line.trim_end_matches(['\r', '\n']);
    if indent_columns(t) > 3 {
        return None;
    }
    open_fence(t.trim_start_matches([' ', '\t']))
}

/// Visual columns of the leading spaces and tabs (tab = next 4-column stop).
fn indent_columns(s: &str) -> usize {
    let mut col = 0;
    for c in s.chars() {
        match c {
            ' ' => col += 1,
            '\t' => col = (col / 4 + 1) * 4,
            _ => break,
        }
    }
    col
}

/// Strip `<!-- … -->` comments from prose. Code spans win, so a comment inside
/// inline code stays literal; an unclosed comment is left alone rather than
/// swallowing the rest of the paragraph.
fn strip_html_comments(s: &str) -> String {
    if !s.contains("<!--") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with('`') {
            if let Some(used) = code_span_len(rest) {
                out.push_str(&rest[..used]);
                i += used;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("<!--") {
            if let Some(end) = after.find("-->") {
                i += "<!--".len() + end + "-->".len();
                continue;
            }
            // No closer anywhere after this opener: no later `<!--` can be
            // closed either, so keep the rest literal instead of rescanning the
            // tail once per opener (audit P-03).
            out.push_str(rest);
            break;
        }
        let Some(c) = rest.chars().next() else {
            break;
        };
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Strip `<!-- … -->` comments from raw prose lines before the library sees
/// them. Code spans keep their comments (via [`strip_html_comments`]); indented
/// code (4+ columns or a leading tab) and fenced code are left byte-for-byte.
/// Quote markers are preserved so a quote stays a quote.
fn strip_prose_comments(lines: &[&str]) -> String {
    let mut out = String::with_capacity(lines.iter().map(|l| l.len()).sum());
    let mut fence: Option<(char, usize)> = None;
    for line in lines {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let had_newline = body.len() != line.len();
        let indented_line = body.starts_with('\t') || indent_columns(body) >= 4;
        let content_start = if indented_line {
            None
        } else {
            quote_content_start(body)
        };
        let content = match content_start {
            Some(k) => &body[k..],
            None => body,
        };
        let content_indented = content.starts_with('\t') || indent_columns(content) >= 4;
        let trimmed = content.trim_start_matches([' ', '\t']);
        if let Some((ch, len)) = fence {
            out.push_str(body);
            if is_close(content, ch, len) {
                fence = None;
            }
        } else if indented_line || content_indented {
            out.push_str(body);
        } else if let Some((ch, len, _)) = open_fence(trimmed) {
            out.push_str(body);
            fence = Some((ch, len));
        } else {
            out.push_str(&body[..body.len() - content.len()]);
            out.push_str(&strip_html_comments(content));
        }
        if had_newline {
            out.push('\n');
        }
    }
    out
}

/// Byte offset where a quote line's content starts (after leading whitespace
/// and every `>` marker plus one optional space). `None` for a non-quote line.
fn quote_content_start(s: &str) -> Option<usize> {
    let mut i = s.len() - s.trim_start_matches([' ', '\t']).len();
    if !s[i..].starts_with('>') {
        return None;
    }
    while s[i..].starts_with('>') {
        i += 1;
        if s[i..].starts_with(' ') {
            i += 1;
        }
    }
    Some(i)
}

/// Strip control characters that would render as tofu and turn Unicode line/
/// paragraph separators into spaces. Code fences keep their bytes verbatim.
pub(crate) fn clean_text(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() && c != '\n' && c != '\t' => None,
            c => Some(c),
        })
        .collect()
}

/// Normalize `\r\n` and lone `\r` to `\n`, exactly once, so stored text has
/// clean line offsets.
fn normalize_newlines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

/// Drop the single trailing newline of a code block body (and a CR before it).
fn strip_one_newline(s: &str) -> &str {
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

/// True when `lines[from..]` still holds a non-blank line, i.e. a spacer
/// emitted now would not sit at the end of the document.
fn has_content_after(last_content: Option<usize>, from: usize) -> bool {
    last_content.is_some_and(|last| last >= from)
}

/// A setext underline: one or more `=` or `-` and nothing else (up to 3 spaces
/// of indent). It turns the preceding line into a heading, so the library must
/// own both lines instead of us extracting that line as a paragraph.
fn is_setext_underline(line: &str) -> bool {
    // Four columns is indented code (or a lazy paragraph continuation), not an
    // underline; without this a `    ---` line would become a heading and the
    // line itself would be dropped.
    if indent_columns(line) > 3 {
        return false;
    }
    let t = line.trim();
    match t.chars().next() {
        Some('=') => t.chars().all(|c| c == '='),
        Some('-') => t.chars().all(|c| c == '-'),
        _ => false,
    }
}

/// A paragraph continuation may be indented 1–3 spaces (CommonMark allows a
/// hanging indent); 4+ spaces is code or a nested block, so the run ends there.
fn is_paragraph_continuation(line: &str) -> bool {
    is_paragraph_text(line)
}

/// A paragraph line with trailing CR/LF removed. Two or more trailing spaces
/// mean a hard break: they become a backslash before the join newline, which
/// [`crate::justify::parse_inline`] turns into a forced break. `allow_break` is
/// false for the paragraph's last line, where there is no following newline and
/// a lone backslash would paint as text.
fn paragraph_line(line: &str, allow_break: bool) -> String {
    let t = line.trim_end_matches(['\r', '\n']);
    let body = strip_hanging_indent(t);
    // Trailing spaces on an image-only line are layout noise, not a break.
    if parse_standalone_image(body.trim()).is_some() {
        return body.trim().to_string();
    }
    if allow_break && body.ends_with("  ") {
        format!("{}\\", body.trim_end())
    } else {
        body.to_string()
    }
}

/// Drop the 1–3 space hanging indent CommonMark allows on paragraph
/// continuation lines, so it never becomes a stray gap when the paragraph is
/// re-wrapped by the justified painter.
fn strip_hanging_indent(line: &str) -> &str {
    let n = line.len() - line.trim_start_matches(' ').len();
    &line[n.min(3)..]
}

/// One fenced block opener, kept while its body lines accumulate.
struct OpenFence {
    /// Fence character (`` ` `` or `~`).
    ch: char,
    /// Length of the opening run.
    len: usize,
    /// Info string after the run, empty when absent.
    info: String,
    /// The verbatim opener line, re-emitted when the fence never closes.
    open_line: String,
}

/// Mutable state of the [`prepare`] walk: the rewritten Markdown, every
/// extracted block, and the context each block taker needs.
struct Prep<'a> {
    out: String,
    diagrams: HashMap<String, String>,
    tables: HashMap<String, TableSpec>,
    lists: HashMap<String, ListSpec>,
    paragraphs: HashMap<String, String>,
    quotes: HashMap<String, QuoteSpec>,
    images: HashMap<String, ImageSpec>,
    headings: HashMap<String, HeadingSpec>,
    toc: Vec<TocEntry>,
    code: HashMap<String, CodeSpec>,
    /// Occurrence counter: identical headings still get distinct ids, so each
    /// keeps its own start/EOF gap flags in the map.
    heading_seq: usize,
    /// Link reference definitions, keyed by their normalized id.
    refs: HashMap<String, String>,
    /// Index of the last non-blank line: makes "any content after here" O(1)
    /// instead of a fresh scan per heading.
    last_content: Option<usize>,
    doc_dir: &'a Path,
}

impl Prep<'_> {
    /// Claim the block starting at `start`, emit it, and return the index just
    /// past it. The order is load-bearing: a footnote or raw HTML block owns its
    /// lines before any inline parse, a quoted mermaid/table is pulled out before
    /// the library sees it, a table and then a list win over a paragraph, and a
    /// heading wins over the paragraph run that would swallow it.
    fn take_block(&mut self, lines: &[&str], start: usize) -> usize {
        self.take_footnote(lines, start)
            .or_else(|| self.take_raw_html(lines, start))
            .or_else(|| self.take_quote_mermaid(lines, start))
            .or_else(|| self.take_quote_table(lines, start))
            .or_else(|| self.take_table(lines, start))
            .or_else(|| self.take_list(lines, start))
            .or_else(|| self.take_paragraph(lines, start))
            .or_else(|| self.take_quote(lines, start))
            .or_else(|| self.take_atx_heading(lines, start))
            .unwrap_or_else(|| {
                self.push_plain(lines[start]);
                start + 1
            })
    }

    /// Footnotes are unsupported: keep a definition and its indented
    /// continuation as literal prose so the continuation never turns into a
    /// top-level code block (audit T-GF-011).
    fn take_footnote(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        let end = footnote_definition_end(lines, start)?;
        let raw: Vec<String> = lines[start..end]
            .iter()
            .map(|l| literal_prose_line(l))
            .collect();
        let block: Vec<&str> = raw.iter().map(String::as_str).collect();
        let source = strip_prose_comments(&block);
        let source = source.trim_end_matches('\n');
        if !source.trim().is_empty() {
            let id = paragraph_id(source);
            self.paragraphs.insert(id.clone(), source.to_string());
            push_placeholder(&mut self.out, "mdpara", &id);
        }
        Some(end)
    }

    /// Raw HTML block: the line starts with `<` at ≤3 spaces of indent and is
    /// not an inline tag. Emit through to the next blank line verbatim and run
    /// no Markdown logic inside, so a spacer's blank line can never terminate
    /// the block and expose `# …` as a heading.
    fn take_raw_html(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        if !opens_raw_html_block(lines[start]) {
            return None;
        }
        let mut j = start + 1;
        while j < lines.len() && !lines[j].trim().is_empty() {
            j += 1;
        }
        let raw = lines[start..j].iter().copied().collect::<String>();
        let text = html_block_text(&raw);
        let text = text.trim();
        if !text.is_empty() {
            let source = rewrite_images(text, self.doc_dir);
            let id = paragraph_id(&source);
            self.paragraphs.insert(id.clone(), source);
            push_placeholder(&mut self.out, "mdpara", &id);
        }
        Some(j)
    }

    /// A Mermaid fence inside a quote: extract it so the library does not render
    /// it as a code block (audit T-MM-081).
    fn take_quote_mermaid(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        let (block_end, body) = quote_mermaid_block(lines, start)?;
        let id = diagram_id(&body);
        self.diagrams.insert(id.clone(), body.trim().to_string());
        push_placeholder(&mut self.out, "mermaid", &id);
        Some(block_end)
    }

    /// Blockquote that is exactly a table: extract it before the library sees
    /// it. A table nested in a blockquote leaves egui_commonmark's table flag
    /// set, and the next event makes it swallow the rest of the document (audit
    /// T-CM-061).
    fn take_quote_table(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        let (block_end, runs) = quote_table_runs(lines, start)?;
        let mut pos = start;
        for run in runs {
            let (run_start, run_end) = run.range();
            // Quote text before the table stays a quote; the table renders at
            // top level because the library's quote layout clips the
            // reading-column width.
            if run_start > pos {
                push_verbatim_block(&mut self.out, &lines[pos..run_start]);
            }
            match run {
                QuoteRun::Table { mut spec, .. } => {
                    self.expand_table_cells(&mut spec);
                    let id = table_id(&spec);
                    self.tables.insert(id.clone(), spec);
                    push_placeholder(&mut self.out, "mdtable", &id);
                }
                // The same rejected-table rule as the top-level path: a quote
                // table with an invalid delimiter row must not reach the
                // library's lenient parser. Emit the rows as an indented
                // verbatim block.
                QuoteRun::Rejected { body, .. } => {
                    push_indented_block(&mut self.out, &body);
                }
            }
            pos = run_end;
        }
        if pos < block_end {
            push_verbatim_block(&mut self.out, &lines[pos..block_end]);
        }
        Some(block_end)
    }

    /// Table block: consecutive `|`-lines starting at a top-level line (GFM
    /// headers may omit the leading pipe); block-level structures end the run.
    /// ponytail: an emphasis header like `*a | b*` counts as a boundary and is
    /// missed; loosen the marker set if that style shows up.
    fn take_table(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        let line = lines[start];
        if is_block_boundary(line) || !line.contains('|') {
            return None;
        }
        let mut j = start + 1;
        while j < lines.len() && lines[j].trim().contains('|') && !is_block_boundary(lines[j]) {
            j += 1;
        }
        let block: Vec<&str> = lines[start..j].iter().map(|l| l.trim()).collect();
        if let Some(mut spec) = parse_table_block(&block) {
            self.expand_table_cells(&mut spec);
            let id = table_id(&spec);
            self.tables.insert(id.clone(), spec);
            push_placeholder(&mut self.out, "mdtable", &id);
            return Some(j);
        }
        // A table-shaped block our parser rejected (for example `-:-` in the
        // delimiter row) must not be handed to the library, whose table parser
        // is more lenient. Indent it into a verbatim block so it renders as
        // literal text.
        if rejected_table_shape(&block) {
            push_indented_block(&mut self.out, &block);
            return Some(j);
        }
        None
    }

    /// List block: a marker at column 0 opens it, indented markers nest,
    /// indented non-markers continue the item. Claimed before paragraphs so a
    /// bullet is never a paragraph. Items the library must own (images, raw
    /// HTML) leave the whole block verbatim.
    fn take_list(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        let (j, spec) = parse_list_block(lines, start)?;
        // Blocks we cannot nest (fenced code) go to the library, which renders
        // them inside the item properly.
        let fallback = spec
            .items
            .iter()
            .any(|it| it.text.contains("![") || has_raw_html(&it.text));
        if fallback {
            // Fenced code already broke the block in `parse_list_block`, so
            // every line here is prose and keeps its comments stripped like the
            // mdlist path.
            for l in &lines[start..j] {
                let line = rewrite_images(&strip_html_comments(l), self.doc_dir);
                self.out.push_str(&line);
            }
        } else {
            let id = list_id(&spec);
            self.lists.insert(id.clone(), spec);
            push_placeholder(&mut self.out, "mdlist", &id);
        }
        Some(j)
    }

    /// Paragraph run starting at a paragraph line or a standalone image. A
    /// setext underline anywhere in or after the run makes the library's heading
    /// win, so the title and the underline are emitted as a heading placeholder.
    fn take_paragraph(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        let line = lines[start];
        if !(is_paragraph_text(line) || is_standalone_image_start(line)) {
            return None;
        }
        let mut j = start + 1;
        while j < lines.len() && is_paragraph_continuation(lines[j]) && !starts_table(lines, j) {
            j += 1;
        }
        let setext_end = if j < lines.len() && is_setext_underline(lines[j]) {
            Some(j + 1)
        } else {
            lines[start + 1..j]
                .iter()
                .position(|l| is_setext_underline(l))
                .map(|k| start + 2 + k)
        };
        if let Some(end) = setext_end {
            let level = setext_level(lines[end - 1]).unwrap_or(1);
            let text = expand_links(
                &strip_html_comments(&clean_text(&normalize_newlines(
                    &lines[start..end - 1]
                        .iter()
                        .map(|l| l.trim())
                        .collect::<Vec<_>>()
                        .join(" "),
                ))),
                &self.refs,
            );
            self.push_heading(level, text, end);
            return Some(end);
        }
        // CRLF safe: each line is trimmed at its end, then joined.
        let joined = expand_links(
            &strip_html_comments(&clean_text(
                &lines[start..j]
                    .iter()
                    .enumerate()
                    .map(|(k, l)| paragraph_line(l, k + 1 < j - start))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )),
            &self.refs,
        );
        // A paragraph that is only one local image becomes a placeholder, like a
        // mermaid fence. Inline images, remote/data URIs and images inside
        // tables, lists or quotes stay on the library path.
        if let Some((alt, target, title)) = parse_standalone_image(&joined) {
            if is_local_image(&target) {
                let src = self.doc_dir.join(target).to_string_lossy().into_owned();
                let id = image_id_with_title(&src, &alt, &title);
                self.images
                    .insert(id.clone(), ImageSpec { src, alt, title });
                push_placeholder(&mut self.out, "mdimg", &id);
                return Some(j);
            }
        }
        let source = rewrite_images(&joined, self.doc_dir);
        let id = paragraph_id(&source);
        self.paragraphs.insert(id.clone(), source);
        push_placeholder(&mut self.out, "mdpara", &id);
        Some(j)
    }

    /// Blockquote: one placeholder, nested depths kept so the renderer can draw
    /// one bar per level. Lazy continuation lines are folded into the last quoted
    /// line; complex content (fences, headings, lists, tables) keeps the library
    /// path so those blocks keep working.
    fn take_quote(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        strip_quote(lines[start])?;
        let mut end = start;
        let mut spec = QuoteSpec { lines: Vec::new() };
        while end < lines.len() {
            let Some((depth, rest)) = quote_parts(lines[end]) else {
                break;
            };
            let text = expand_links(&strip_html_comments(&clean_text(&rest)), &self.refs);
            spec.lines.push((depth, text));
            end += 1;
        }
        let mut lazy_end = end;
        while lazy_end < lines.len() {
            let l = lines[lazy_end];
            if l.trim().is_empty() || strip_quote(l).is_some() || is_block_boundary(l) {
                break;
            }
            let text = expand_links(&strip_html_comments(&clean_text(l.trim())), &self.refs);
            if let Some(last) = spec.lines.last_mut() {
                if !last.1.is_empty() {
                    last.1.push(' ');
                }
                last.1.push_str(&text);
            }
            lazy_end += 1;
        }
        let complex = spec.lines.iter().any(|(_, text)| {
            let t = text.trim();
            !t.is_empty() && (is_block_boundary(text) || text.contains('|'))
        });
        if !complex {
            let id = quote_id(&spec);
            self.quotes.insert(id.clone(), spec);
            push_placeholder(&mut self.out, "mdquote", &id);
            return Some(lazy_end);
        }
        // Complex quote content still goes to the library, but as one block:
        // comments are stripped from its prose while fenced and indented code
        // inside it stay verbatim.
        let rewritten: Vec<String> = lines[start..lazy_end]
            .iter()
            .map(|l| rewrite_images(l, self.doc_dir))
            .collect();
        let block: Vec<&str> = rewritten.iter().map(String::as_str).collect();
        push_verbatim_block(&mut self.out, &block);
        Some(lazy_end)
    }

    /// ATX heading: its text goes through the prose pipeline, then the heading
    /// placeholder replaces the line.
    fn take_atx_heading(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        let (level, text) = atx_heading(lines[start])?;
        let text = expand_links(
            &strip_html_comments(&clean_text(&normalize_newlines(text))),
            &self.refs,
        );
        self.push_heading(level, text, start + 1);
        Some(start + 1)
    }

    /// Record a heading: id, table-of-contents entry, gap flags and placeholder.
    /// `end` is the index just past the heading, so the gap below is only
    /// reserved when content follows.
    fn push_heading(&mut self, level: u8, text: String, end: usize) {
        let id = heading_id(level, &text, self.heading_seq);
        self.heading_seq += 1;
        self.toc.push(TocEntry {
            level,
            text: text.clone(),
            id: id.clone(),
        });
        self.headings.insert(
            id.clone(),
            HeadingSpec {
                level,
                text,
                id: id.clone(),
                space_before: !self.out.trim().is_empty(),
                space_after: has_content_after(self.last_content, end),
            },
        );
        push_placeholder(&mut self.out, "mdheading", &id);
    }

    /// Cells are ordinary Markdown: give them the same reference resolution and
    /// relative-image rewrite every other line gets.
    fn expand_table_cells(&mut self, spec: &mut TableSpec) {
        for c in &mut spec.header {
            *c = table_cell(c, &self.refs, self.doc_dir);
        }
        for row in &mut spec.rows {
            for c in row {
                *c = table_cell(c, &self.refs, self.doc_dir);
            }
        }
    }

    /// Emit one unclaimed line as prose: comments stripped, local images
    /// rewritten, everything else left for the library.
    fn push_plain(&mut self, line: &str) {
        let raw = strip_prose_comments(&[line]);
        let rewritten = rewrite_images(&raw, self.doc_dir);
        self.out.push_str(&rewritten);
    }

    /// Emit a closed fence: a mermaid diagram or a code block, keyed by its
    /// content id. `push_placeholder` also emits the leading blank line a type-7
    /// HTML block needs, or the tag would be inlined.
    fn finish_fence(&mut self, fence: &OpenFence, body: &str) {
        if fence.info.split_whitespace().next() == Some("mermaid") {
            let id = diagram_id(body);
            self.diagrams.insert(id.clone(), body.trim().to_string());
            push_placeholder(&mut self.out, "mermaid", &id);
            return;
        }
        let lang = fence
            .info
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string();
        let text = normalize_newlines(strip_one_newline(body));
        let id = code_id(&lang, &text);
        self.code.insert(id.clone(), CodeSpec { text, lang });
        push_placeholder(&mut self.out, "mdcode", &id);
    }
}

/// Extract mermaid fences, GFM tables and top-level paragraphs from `md`,
/// rewriting relative image links against `doc_dir`.
pub fn prepare(md: &str, doc_dir: &Path) -> Prepared {
    // A bare CR is a line ending exactly like LF, so normalize the whole
    // document once before splitting lines. Later paths that re-normalize are
    // then no-ops.
    let md = normalize_newlines(md);
    let lines: Vec<&str> = md.split_inclusive('\n').collect();
    let (refs, ref_lines) = collect_reference_definitions(&lines);
    let mut prep = Prep {
        out: String::with_capacity(md.len()),
        diagrams: HashMap::new(),
        tables: HashMap::new(),
        lists: HashMap::new(),
        paragraphs: HashMap::new(),
        quotes: HashMap::new(),
        images: HashMap::new(),
        headings: HashMap::new(),
        toc: Vec::new(),
        code: HashMap::new(),
        heading_seq: 0,
        refs,
        last_content: lines.iter().rposition(|line| !line.trim().is_empty()),
        doc_dir,
    };
    let mut fence: Option<OpenFence> = None;
    let mut body = String::new();
    let mut i = 0usize;
    while i < lines.len() {
        if ref_lines.contains(&i) {
            i += 1;
            continue;
        }
        let line = lines[i];
        if let Some(open) = fence.take() {
            if is_close(line, open.ch, open.len) {
                prep.finish_fence(&open, &body);
                body.clear();
            } else {
                body.push_str(line);
                fence = Some(open);
            }
            i += 1;
        } else if let Some((ch, len, info)) = fence_open(line) {
            fence = Some(OpenFence {
                ch,
                len,
                info: info.to_string(),
                open_line: line.to_string(),
            });
            i += 1;
        } else {
            i = prep.take_block(&lines, i);
        }
    }
    // Unclosed fence at EOF: emit as ordinary fenced text, never drop content.
    if let Some(open) = fence {
        prep.out.push_str(&open.open_line);
        prep.out.push_str(&body);
    }

    Prepared {
        markdown: prep.out,
        diagrams: prep.diagrams,
        tables: prep.tables,
        lists: prep.lists,
        paragraphs: prep.paragraphs,
        quotes: prep.quotes,
        images: prep.images,
        headings: prep.headings,
        toc: prep.toc,
        code: prep.code,
    }
}

/// Emit raw block lines between blank lines, so a quote block starts and ends
/// cleanly beside a table placeholder.
fn push_verbatim_block(out: &mut String, lines: &[&str]) {
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str(&strip_prose_comments(lines));
    if !out.ends_with("\n\n") {
        out.push('\n');
    }
}

/// Emit lines as a 4-space indented verbatim block: the library cannot parse a
/// table or other block structure inside indented code. The leading blank line
/// keeps the block from merging into whatever came before it.
fn push_indented_block(out: &mut String, lines: &[&str]) {
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
    for line in lines {
        out.push_str("    ");
        out.push_str(line);
        out.push('\n');
    }
    out.push('\n');
}

/// A blockquote that is exactly one mermaid fence. Returns the block end and
/// the diagram source; mixed quote content stays on the library path.
fn quote_mermaid_block(lines: &[&str], start: usize) -> Option<(usize, String)> {
    let mut end = start;
    let mut body = Vec::new();
    while end < lines.len() {
        let Some(rest) = strip_quote(lines[end]) else {
            break;
        };
        body.push(rest);
        end += 1;
    }
    if body.len() < 3 {
        return None;
    }
    let (ch, len, info) = open_fence(body[0])?;
    if info.split_whitespace().next() != Some("mermaid") {
        return None;
    }
    if !is_close(body[body.len() - 1], ch, len) {
        return None;
    }
    if body[1..body.len() - 1]
        .iter()
        .any(|l| l.trim_start().starts_with(">"))
    {
        return None;
    }
    let source = body[1..body.len() - 1].join("\n");
    Some((end, source))
}

/// Depth and text of one quote line: counts leading `>` markers.
fn quote_parts(line: &str) -> Option<(u8, String)> {
    let mut text = line.trim_start();
    let mut depth = 0u8;
    while let Some(rest) = text.strip_prefix('>') {
        depth = depth.saturating_add(1);
        text = rest.strip_prefix(' ').unwrap_or(rest);
    }
    (depth > 0).then(|| (depth, text.trim_end().to_string()))
}

fn strip_quote(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest).trim_end())
}

/// The table-shaped run found inside a blockquote: a table the app can render
/// itself, or one it rejected so the caller must keep it away from the
/// library's lenient parser.
enum QuoteRun<'a> {
    Table {
        run_start: usize,
        run_end: usize,
        spec: TableSpec,
    },
    Rejected {
        run_start: usize,
        run_end: usize,
        body: Vec<&'a str>,
    },
}

impl QuoteRun<'_> {
    /// The run's line range within the quote block.
    fn range(&self) -> (usize, usize) {
        match self {
            QuoteRun::Table {
                run_start, run_end, ..
            }
            | QuoteRun::Rejected {
                run_start, run_end, ..
            } => (*run_start, *run_end),
        }
    }
}

/// Find every table-shaped run inside the blockquote starting at `start`.
/// Moving past a whole run after examining it keeps a rejected run's interior
/// from being rescanned and promoted into a table. Valid runs are extracted;
/// runs with a rejected delimiter row are returned so the caller can emit them
/// verbatim instead of handing them to the lenient library (audit T-CM-061,
/// T-HO-031).
fn quote_table_runs<'a>(lines: &[&'a str], start: usize) -> Option<(usize, Vec<QuoteRun<'a>>)> {
    let mut block_end = start;
    while block_end < lines.len() && strip_quote(lines[block_end]).is_some() {
        block_end += 1;
    }
    if block_end == start {
        return None;
    }
    let mut runs = Vec::new();
    let mut line = start;
    while line < block_end {
        let Some(cell) = strip_quote(lines[line]) else {
            break;
        };
        if !cell.contains('|') {
            line += 1;
            continue;
        }
        let run_start = line;
        let mut run_end = line;
        let mut body = Vec::new();
        while run_end < block_end {
            let Some(cell) = strip_quote(lines[run_end]) else {
                break;
            };
            if !cell.contains('|') {
                break;
            }
            body.push(cell);
            run_end += 1;
        }
        if let Some(spec) = parse_table_block(&body) {
            runs.push(QuoteRun::Table {
                run_start,
                run_end,
                spec,
            });
        } else if rejected_table_shape(&body) {
            runs.push(QuoteRun::Rejected {
                run_start,
                run_end,
                body,
            });
        }
        // Advance past the whole run: a rejected delimiter row inside it must
        // not be re-examined as the header of a later run.
        line = run_end;
    }
    (!runs.is_empty()).then_some((block_end, runs))
}

/// True when a rejected block still has the shape of a GFM table: at least a
/// header and a delimiter row whose cells hold only `-` and `:`. The cell count
/// is deliberately ignored: a delimiter row with the wrong number of cells is
/// still table-shaped and the lenient library may accept it. Empty cells count.
fn rejected_table_shape(body: &[&str]) -> bool {
    body.len() >= 2 && looks_like_delimiter_row(body[1])
}

/// Run a table cell through the same prose pipeline as a paragraph: strip
/// controls and HTML comments, resolve references, rewrite local images.
fn table_cell(c: &str, refs: &HashMap<String, String>, doc_dir: &Path) -> String {
    rewrite_images(
        &expand_links(&strip_html_comments(&clean_text(c)), refs),
        doc_dir,
    )
}

/// Parse a full table block (header, delimiter row, then data rows) into a
/// `TableSpec`. The delimiter row must have the same cell count as the header
/// and each cell must match `:?-{1,}:?`. Malformed blocks return `None`, so
/// the caller can fall back to emitting the lines verbatim.
pub fn parse_table_block(lines: &[&str]) -> Option<TableSpec> {
    if lines.len() < 2 {
        return None;
    }
    let header = split_row(lines[0]);
    let ncols = header.len();
    let delimiter = split_row(lines[1]);
    if delimiter.len() != ncols || delimiter.iter().any(|c| !is_delim_cell(c)) {
        return None;
    }
    let mut rows = Vec::with_capacity(lines.len() - 2);
    for line in &lines[2..] {
        let mut cells = split_row(line);
        while cells.len() < ncols {
            cells.push(String::new());
        }
        // GFM: cells past the header's column count are dropped.
        cells.truncate(ncols);
        rows.push(cells);
    }
    Some(TableSpec { header, rows })
}

/// Split one table row into trimmed cells. Only unescaped `|` splits; a
/// leading and one trailing (unescaped) `|` wrap the cells.
fn split_row(line: &str) -> Vec<String> {
    let mut s = line.trim();
    if s.ends_with('|') {
        // A pipe preceded by an odd number of backslashes is escaped.
        let bytes = s.as_bytes();
        let mut slashes = 0;
        let mut k = bytes.len() - 1;
        while k > 0 && bytes[k - 1] == b'\\' {
            slashes += 1;
            k -= 1;
        }
        if slashes % 2 == 0 {
            s = &s[..s.len() - 1];
        }
    }
    if let Some(rest) = s.strip_prefix('|') {
        // A leading pipe is unambiguous and simply wraps the row.
        s = rest;
    }
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut slashes = 0usize;
    for c in s.chars() {
        if c == '|' && slashes.is_multiple_of(2) {
            cells.push(cur.trim().to_string());
            cur.clear();
            slashes = 0;
        } else if c == '\\' {
            cur.push(c);
            slashes += 1;
        } else {
            cur.push(c);
            slashes = 0;
        }
    }
    cells.push(cur.trim().to_string());
    for c in &mut cells {
        if c.contains("\\|") {
            *c = c.replace("\\|", "|");
        }
    }
    cells
}

/// Whether `line` has the shape of a GFM delimiter row: all cells hold only
/// `-` and `:` (empty cells included), even if the cell count is wrong or a
/// cell is invalid like `-:-`. Used to stop the library from accepting a table
/// we rejected.
fn looks_like_delimiter_row(line: &str) -> bool {
    let cells = split_row(line);
    !cells.is_empty()
        && cells
            .iter()
            .all(|c| c.chars().all(|ch| ch == '-' || ch == ':'))
}

/// True when `line` reads as a delimiter row: at least two cells, each made only
/// of `-` and `:` (`is_delim_cell`). Allocation-free counterpart of
/// `split_row(line)` + `all(is_delim_cell)`, for the per-line boundary scan.
/// An escaped `\|` de-unescapes to a `|`, which is never a delimiter char, so
/// treating every `|` as a separator cannot flip the verdict.
fn is_delimiter_row_shape(line: &str) -> bool {
    let mut s = line.trim();
    if let Some(rest) = s.strip_suffix('|') {
        s = rest;
    }
    if let Some(rest) = s.strip_prefix('|') {
        s = rest;
    }
    let mut cells = 0usize;
    for cell in s.split('|') {
        cells += 1;
        if !is_delim_cell(cell.trim()) {
            return false;
        }
    }
    cells > 1
}

fn is_delim_cell(c: &str) -> bool {
    let core = c.strip_prefix(':').unwrap_or(c);
    let core = core.strip_suffix(':').unwrap_or(core);
    !core.is_empty() && core.chars().all(|ch| ch == '-')
}

fn open_fence(t: &str) -> Option<(char, usize, &str)> {
    let ch = t.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let len = t.chars().take_while(|&c| c == ch).count();
    if len < 3 {
        return None;
    }
    let info = &t[len..];
    // CommonMark: a backtick fence's info string may not contain a backtick,
    // so such a line is not a fence opener at all.
    if ch == '`' && info.contains('`') {
        return None;
    }
    Some((ch, len, info))
}

/// A closing fence: same char, run at least as long as the opener, at most 3
/// columns of indent, and nothing after the run but whitespace. The raw line is
/// checked so an indented `    ``` inside a block does not end it early.
fn is_close(line: &str, ch: char, open_len: usize) -> bool {
    let t = line.trim_end_matches(['\r', '\n']);
    if indent_columns(t) > 3 {
        return false;
    }
    let body = t.trim_start_matches([' ', '\t']);
    let run = body.chars().take_while(|&c| c == ch).count();
    run >= open_len && body[run..].trim().is_empty()
}

/// HTML elements CommonMark treats as inline. A line starting with one of
/// these stays ordinary paragraph text; any other `<…>` line opens a raw HTML
/// block (types 1–7, simplified here to "ends at the next blank line").
const INLINE_HTML_TAGS: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "br", "cite", "code", "data", "del", "dfn", "em", "i", "img",
    "ins", "kbd", "mark", "q", "rp", "rt", "ruby", "s", "samp", "small", "span", "strong", "sub",
    "sup", "time", "u", "var", "wbr",
];

/// True when `line` opens a raw HTML block: at most three leading spaces, then
/// `<`, and either no tag name (comment, declaration, processing instruction,
/// CDATA) or a block-level tag name.
fn opens_raw_html_block(line: &str) -> bool {
    let t = line.trim_end_matches(['\r', '\n']);
    let indent = t.len() - t.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let Some(rest) = t[indent..].strip_prefix('<') else {
        return false;
    };
    let body = rest.strip_prefix('/').unwrap_or(rest);
    let name: String = body
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    // A tag name must be followed by whitespace, the tag end or a self-closing
    // slash. `<https://…>`, `<mailto:…>` and `<user@host>` fail this and are
    // autolinks: they belong to the paragraph path, not to a raw block.
    let after = &body[name.len()..];
    if !name.is_empty()
        && !(after.is_empty()
            || after.starts_with(|c: char| c.is_whitespace() || matches!(c, '>' | '/')))
    {
        return false;
    }
    !INLINE_HTML_TAGS
        .iter()
        .any(|tag| tag.eq_ignore_ascii_case(&name))
}

/// Element content that must never become visible text, even escaped
/// (audit T-SC-001/007/009, T-HO-030).
const DROPPED_HTML_TAGS: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "math", "noscript",
];

/// Block-level elements: stripping one starts a new line so adjacent
/// paragraphs, rows and cells do not run together.
const HTML_BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];

/// A tag found at the start of a raw HTML block, classified enough to decide
/// whether its content is dropped.
enum HtmlTag {
    /// Comment, CDATA, processing instruction or declaration: no content.
    Skip,
    /// An opening element with a lowercase name.
    Open(String),
    /// A closing element with a lowercase name.
    Close(String),
}

/// Length and kind of the HTML construct at the start of `s`, if any.
fn html_tag_at(s: &str) -> Option<(usize, HtmlTag)> {
    let rest = s.strip_prefix('<')?;
    if rest.starts_with("!--") {
        return Some((s.find("-->").map_or(s.len(), |e| e + 3), HtmlTag::Skip));
    }
    if rest.starts_with("![CDATA[") {
        return Some((s.find("]]>").map_or(s.len(), |e| e + 3), HtmlTag::Skip));
    }
    if rest.starts_with('?') {
        return Some((s.find("?>").map_or(s.len(), |e| e + 2), HtmlTag::Skip));
    }
    if rest.starts_with('!') {
        return Some((s.find('>').map_or(s.len(), |e| e + 1), HtmlTag::Skip));
    }
    let closing = rest.starts_with('/');
    let body = rest.strip_prefix('/').unwrap_or(rest);
    if !body.chars().next()?.is_ascii_alphabetic() {
        return None;
    }
    let name_len = body
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .count();
    let name = body[..name_len].to_ascii_lowercase();
    let end = s.find('>')?;
    Some((
        end + 1,
        if closing {
            HtmlTag::Close(name)
        } else {
            HtmlTag::Open(name)
        },
    ))
}

/// Markdown punctuation escaped in raw HTML text, so literal HTML prose cannot
/// turn into emphasis, a heading, a list or a table. `&` stays raw so entity
/// references still decode.
fn md_literal(c: char) -> bool {
    matches!(
        c,
        '\\' | '`'
            | '*'
            | '_'
            | '{'
            | '}'
            | '['
            | ']'
            | '('
            | ')'
            | '#'
            | '+'
            | '-'
            | '.'
            | '!'
            | '|'
            | '>'
            | '~'
    )
}

/// Separator emitted when a tag is stripped: a line break for block-level
/// elements, otherwise a space only between two visible non-space characters.
fn html_tag_separator(out: &mut String, name: &str, next: Option<char>) {
    if HTML_BLOCK_TAGS
        .iter()
        .any(|tag| tag.eq_ignore_ascii_case(name))
    {
        while out.ends_with(' ') {
            out.pop();
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        return;
    }
    if next.is_some_and(|c| !c.is_whitespace())
        && out.chars().next_back().is_some_and(|c| !c.is_whitespace())
    {
        out.push(' ');
    }
}

/// Convert one raw HTML block to escaped plain text: tags are stripped, text is
/// kept (and Markdown-escaped), line breaks survive, and comments/CDATA/PI/
/// DOCTYPE plus [`DROPPED_HTML_TAGS`] content are discarded.
fn html_block_text(block: &str) -> String {
    let mut out = String::with_capacity(block.len());
    let mut dropped: Option<String> = None;
    let mut i = 0;
    while i < block.len() {
        let rest = &block[i..];
        let Some(c) = rest.chars().next() else {
            break;
        };
        if c == '<' {
            if let Some((len, tag)) = html_tag_at(rest) {
                let next = block[i + len..].chars().next();
                match tag {
                    HtmlTag::Open(name)
                        if dropped.is_none() && DROPPED_HTML_TAGS.contains(&name.as_str()) =>
                    {
                        dropped = Some(name);
                    }
                    HtmlTag::Close(name) if dropped.as_deref() == Some(name.as_str()) => {
                        dropped = None;
                    }
                    HtmlTag::Open(name) | HtmlTag::Close(name) if dropped.is_none() => {
                        html_tag_separator(&mut out, &name, next);
                    }
                    _ => {}
                }
                i += len;
                continue;
            }
            if dropped.is_none() {
                out.push_str("\\<");
            }
            i += 1;
            continue;
        }
        if dropped.is_some() {
            i += c.len_utf8();
            continue;
        }
        if c == '\n' || c == '\r' {
            out.push(c);
        } else {
            if md_literal(c) {
                out.push('\\');
            }
            out.push(c);
        }
        i += c.len_utf8();
    }
    out
}

/// A table run ends (and cannot start) on such a line: fenced code, headings,
/// blockquotes, list items, or indented code (≥4 spaces or a tab). A blank
/// line qualifies too; it simply has no `|`, so the run stops at it anyway.
fn is_block_boundary(line: &str) -> bool {
    let t = line.trim_start();
    if line.len() - t.len() >= 4 || line.starts_with('\t') {
        return true; // indented code
    }
    let t = t.trim_end();
    if open_fence(t).is_some() {
        return true; // ``` / ~~~ fence line (may carry an info string with `|`)
    }
    match t.as_bytes().first() {
        None => true,
        Some(b'#') | Some(b'>') => true,
        // Bullets stop a run — but a delimiter row (`--- | ---`) is part of the
        // table, not a bullet, and `**bold**` / `*italic*` are inline markup.
        // A real list marker needs whitespace (or end of line) after it.
        Some(b'-') | Some(b'+') | Some(b'*') => {
            if is_delimiter_row_shape(t) {
                return false;
            }
            let rest = &t[1..];
            rest.is_empty() || rest.starts_with(char::is_whitespace)
        }
        Some(_) => {
            let digits = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            if digits == 0 || digits >= t.len() || !matches!(t.as_bytes()[digits], b'.' | b')') {
                return false;
            }
            let rest = &t[digits + 1..];
            rest.is_empty() || rest.starts_with(char::is_whitespace)
        }
    }
}

/// Whether `text` carries raw HTML. `<` inside an inline code span is a
/// comparison or a generic (`Option<FontDefinitions>`), not a tag: treating it
/// as HTML hands the whole item to the library, which then draws the bullet,
/// the checkbox and the indentation its own way.
fn has_raw_html(text: &str) -> bool {
    let mut in_code = false;
    for ch in text.chars() {
        match ch {
            '`' => in_code = !in_code,
            '<' if !in_code => return true,
            _ => {}
        }
    }
    false
}

/// Parse a list block starting at `start` (which must carry a column-0 marker)
/// into its items. Returns the index just past the block and the spec. Nested
/// markers (even indent / 2, capped at 5) stay in the same block; an indented
/// non-marker line joins the current item; a blank, column-0 non-marker or
/// odd-indent marker ends the block.
fn parse_list_block(lines: &[&str], start: usize) -> Option<(usize, ListSpec)> {
    let (indent, kind, text) = list_marker(lines[start])?;
    // CommonMark allows up to three spaces before a top-level marker, but this
    // parser nests on even steps: accept 0 or 2 columns so an odd indent keeps
    // its established library path. The base becomes the nesting origin, so a
    // two-space YAML-style list nests at four. Claiming the block here keeps
    // the justified mdlist painter instead of the ragged library fallback.
    if indent > 3 || indent % 2 == 1 {
        return None;
    }
    let base = indent;
    let mut items = Vec::new();
    let mut cur = ListItem {
        depth: 0,
        kind,
        text: text.to_string(),
    };
    let mut j = start + 1;
    while j < lines.len() {
        let line = lines[j];
        if line.trim().is_empty() {
            break;
        }
        if let Some((indent, kind, text)) = list_marker(line) {
            // Only indents at least two columns relative to the base are item
            // markers: a one-space marker is ambiguous and stays on the library
            // path. Any deeper even/odd indent nests, so a child aligned to an
            // ordered item's content column (`  2. ` → five spaces) stays a
            // list instead of falling through to indented code.
            if indent < base || (indent > base && indent - base < 2) {
                break;
            }
            let depth = ((indent - base) / 2).min(5) as u8;
            items.push(std::mem::replace(
                &mut cur,
                ListItem {
                    depth,
                    kind,
                    text: text.to_string(),
                },
            ));
            j += 1;
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        // A fence inside an item becomes a top-level code block; the library
        // cannot place a block inside a list item.
        if indent >= 1 && fence_open(line).is_some() {
            break;
        }
        if indent >= base + 2 {
            if !cur.text.is_empty() {
                cur.text.push(' ');
            }
            cur.text.push_str(line.trim());
            j += 1;
            continue;
        }
        // CommonMark lazy continuation: a non-indented line that is not a new
        // block still belongs to the current item.
        if !is_block_boundary(line) && !line.contains('|') && !line.trim_start().starts_with('<') {
            if !cur.text.is_empty() {
                cur.text.push(' ');
            }
            cur.text.push_str(line.trim());
            j += 1;
            continue;
        }
        break;
    }
    items.push(cur);
    for item in &mut items {
        item.text = strip_html_comments(&clean_text(&item.text));
    }
    Some((j, ListSpec { items }))
}

/// Split a line into its marker: leading spaces, kind, and remaining text.
/// Ordered markers keep their literal number; task suffixes are recognised
/// after a marker and 1–4 spaces (or one tab).
fn list_marker(line: &str) -> Option<(usize, ListKind, &str)> {
    let t = line.trim_end_matches(['\r', '\n', ' ', '\t']);
    let indent = t.len() - t.trim_start_matches(' ').len();
    let s = &t[indent..];
    if is_thematic_break(s) {
        return None;
    }
    let b = s.as_bytes();
    let (kind, end) = match b.first()? {
        b'-' | b'*' | b'+' => (ListKind::Bullet, 1),
        c if c.is_ascii_digit() => {
            let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
            let number = s[..digits].parse().ok()?;
            match b.get(digits) {
                Some(&d @ (b'.' | b')')) => (ListKind::Ordered(number, d as char), digits + 1),
                _ => return None,
            }
        }
        _ => return None,
    };
    if !(end == s.len() || matches!(b[end], b' ' | b'\t')) {
        return None;
    }
    let rest = &s[end..];
    match task_suffix(rest) {
        Some((done, text)) => {
            let ordered = match kind {
                ListKind::Ordered(n, d) => Some((n, d)),
                _ => None,
            };
            Some((indent, ListKind::Task { done, ordered }, text))
        }
        None => Some((indent, kind, rest.trim_start())),
    }
}

/// Task suffix after a marker: 1–4 spaces (or one tab), then `[ ]`, `[x]` or
/// `[X]`, then whitespace or end of line.
fn task_suffix(rest: &str) -> Option<(bool, &str)> {
    let body = match rest.strip_prefix('\t') {
        Some(r) => r,
        None => {
            let spaces = rest.len() - rest.trim_start_matches(' ').len();
            if !(1..=4).contains(&spaces) {
                return None;
            }
            &rest[spaces..]
        }
    };
    let done = match body.get(..3)? {
        "[ ]" => false,
        "[x]" | "[X]" => true,
        _ => return None,
    };
    match body[3..].chars().next() {
        None | Some(' ') | Some('\t') => Some((done, body[3..].trim_start())),
        _ => None,
    }
}

/// Collect `[id]: url "title"` definitions, returning the map and the line
/// indices that must not be rendered. Fences are skipped.
fn collect_reference_definitions(
    lines: &[&str],
) -> (
    std::collections::HashMap<String, String>,
    std::collections::HashSet<usize>,
) {
    let mut defs = std::collections::HashMap::new();
    let mut taken = std::collections::HashSet::new();
    let mut open: Option<(char, usize)> = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some((ch, len)) = open {
            if is_close(line, ch, len) {
                open = None;
            }
            continue;
        }
        if let Some((ch, len, _)) = fence_open(line) {
            open = Some((ch, len));
            continue;
        }
        // A definition can only start a block: first line, after a blank line,
        // or directly after another definition. Otherwise it is paragraph or
        // list text and must be rendered, not swallowed.
        let at_block_start = i == 0 || lines[i - 1].trim().is_empty() || taken.contains(&(i - 1));
        if !at_block_start {
            continue;
        }
        let t = line.trim();
        let Some(rest) = t.strip_prefix('[') else {
            continue;
        };
        // Indented lines are code (or a nested block), not definitions: claiming
        // them would delete real content from the document.
        if indent_columns(line) > 3 {
            continue;
        }
        let Some(end) = rest.find("]:") else {
            continue;
        };
        let id = normalize_ref(&rest[..end]);
        // `[^1]: text` is a footnote definition, not a link reference. Leaving
        // it unclaimed keeps the text visible as prose instead of dropping it.
        if id.starts_with('^') {
            continue;
        }
        let target = rest[end + 2..].trim();
        let Some((url, title)) = image_parts(target) else {
            continue;
        };
        if id.is_empty() || url.is_empty() {
            continue;
        }
        defs.entry(id).or_insert_with(|| url.to_string());
        taken.insert(i);
        // A definition without a title may carry it on the next line; claim that
        // line too so it is not rendered as a stray paragraph (audit P-06).
        if title.is_empty()
            && lines
                .get(i + 1)
                .is_some_and(|next| image_title(next.trim()).is_some())
        {
            taken.insert(i + 1);
        }
    }
    (defs, taken)
}

fn normalize_ref(id: &str) -> String {
    id.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Index just past a footnote definition starting at `start`. A definition is
/// `[^id]: text` at ≤3 columns of indent plus every continuation line indented
/// four or more columns (blank lines between them included). Footnotes are
/// unsupported, so the whole block is rendered as prose; claiming it here keeps
/// its indented fence from reaching the library as a code block.
fn footnote_definition_end(lines: &[&str], start: usize) -> Option<usize> {
    let line = lines.get(start)?.trim_end_matches(['\r', '\n']);
    if indent_columns(line) > 3 {
        return None;
    }
    let rest = line.trim_start().strip_prefix("[^")?;
    let id_end = rest.find("]:")?;
    if rest[..id_end].trim().is_empty() {
        return None;
    }
    let mut end = start + 1;
    while end < lines.len() {
        let l = lines[end].trim_end_matches(['\r', '\n']);
        if l.trim().is_empty() {
            // Blank lines belong to the definition only when an indented
            // continuation follows.
            let mut next = end + 1;
            while next < lines.len() && lines[next].trim().is_empty() {
                next += 1;
            }
            let indented = lines
                .get(next)
                .is_some_and(|n| indent_columns(n.trim_end_matches(['\r', '\n'])) >= 4);
            if !indented {
                break;
            }
            end = next;
            continue;
        }
        if indent_columns(l) < 4 {
            break;
        }
        end += 1;
    }
    Some(end)
}

/// One line of a footnote definition as literal prose: drop up to four columns
/// of continuation indent and escape fence characters, so an indented ``` or
/// ~~~ cannot open a code block.
fn literal_prose_line(line: &str) -> String {
    let body = line.trim_end_matches(['\r', '\n']);
    let had_newline = body.len() != line.len();
    let body = match body.strip_prefix('\t') {
        Some(rest) => rest,
        None => {
            let spaces = body.len() - body.trim_start_matches(' ').len();
            &body[spaces.min(4)..]
        }
    };
    let mut out = String::with_capacity(body.len() + 4);
    for c in body.chars() {
        if matches!(c, '`' | '~') {
            out.push('\\');
        }
        out.push(c);
    }
    if had_newline {
        out.push('\n');
    }
    out
}

/// Resolve reference links/images and linkify bare URLs and emails. Code spans
/// and existing inline links are left alone.
fn expand_links(md: &str, refs: &std::collections::HashMap<String, String>) -> String {
    let mut out = String::with_capacity(md.len());
    let mut i = 0;
    // First `>` at or after `i`, refreshed only once the scan passes it: a run
    // of `<a` with no `>` must not rescan the tail per `<` (audit P-04).
    let mut next_gt = md.find('>');
    while i < md.len() {
        if next_gt.is_some_and(|g| g <= i) {
            next_gt = md[i..].find('>').map(|k| i + k);
        }
        let rest = &md[i..];
        let Some(c) = rest.chars().next() else {
            break;
        };
        if c == '`' {
            if let Some(used) = code_span_len(rest) {
                out.push_str(&rest[..used]);
                i += used;
            } else {
                out.push_str(rest);
                break;
            }
            continue;
        }
        if c == '!' && rest[1..].starts_with('[') {
            if let Some((text, used)) = reference_or_inline(rest, refs, true) {
                out.push_str(&text);
                i += used;
                continue;
            }
        }
        if c == '[' {
            if let Some((text, used)) = reference_or_inline(rest, refs, false) {
                out.push_str(&text);
                i += used;
                continue;
            }
        }
        if c == '<' {
            // Inline HTML and autolinks: copy the tag verbatim so a URL inside
            // an attribute is not rewritten into Markdown. Only a tag-shaped
            // `<…>` counts; prose like `a < b` keeps its autolinks.
            if let Some(len) = tag_shape_len(rest, next_gt.map(|g| g - i)) {
                out.push_str(&rest[..len]);
                i += len;
                continue;
            }
        }
        // Autolinks only start at a word boundary; scanning from every
        // character would be quadratic on a long whitespace-free token. GFM:
        // "beginning of a line, after whitespace, or any of the delimiting
        // characters *, _, ~, and (" (audit P-08).
        let at_word_start = i == 0
            || md[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '*' | '_' | '~' | '('));
        if at_word_start {
            if let Some((len, url)) = autolink_at(rest) {
                let text = &rest[..len];
                out.push_str(&format!("[{text}]({url})"));
                i += len;
                continue;
            }
        }
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// `![alt][ref]`, `[text][ref]`, `[text][]`, `[ref]` or inline `[text](url)`.
/// Returns the replacement Markdown and the bytes consumed.
fn reference_or_inline(
    s: &str,
    refs: &std::collections::HashMap<String, String>,
    image: bool,
) -> Option<(String, usize)> {
    let bang = usize::from(image);
    let rest = s.get(bang..)?;
    let label_end = rest.find(']')?;
    let label = &rest[1..label_end];
    let after = &rest[label_end + 1..];
    if let Some(inner) = after.strip_prefix('(') {
        let (_, end) = link_inner(inner)?;
        let used = bang + label_end + 1 + 1 + end;
        return Some((s[..used].to_string(), used));
    }
    let (id, used_after) = if let Some(rest2) = after.strip_prefix('[') {
        let end = rest2.find(']')?;
        let id = if rest2[..end].is_empty() {
            label.to_string()
        } else {
            rest2[..end].to_string()
        };
        (id, end + 2)
    } else {
        (label.to_string(), 0)
    };
    let url = refs.get(&normalize_ref(&id))?;
    let text = if image {
        format!("![{label}]({})", link_destination(url))
    } else {
        format!("[{label}]({})", link_destination(url))
    };
    Some((text, bang + label_end + 1 + used_after))
}

/// A rewritten link destination: angle-bracket it when a bare destination would
/// end early or be invalid (whitespace, parentheses) — audit P-09. A `<`/`>`
/// inside the URL is left bare: the pointy form ends at the first `>`, so
/// bracketing such a destination would truncate it (review F-01). The image
/// path has the same rule in [`file_uri`].
fn link_destination(url: &str) -> String {
    let bare_breaks = url
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '(' | ')'));
    let pointy_breaks = url.chars().any(|c| matches!(c, '<' | '>'));
    if bare_breaks && !pointy_breaks {
        format!("<{url}>")
    } else {
        url.to_string()
    }
}

/// A bare `http(s)://`, `www.` or email at the start of `s`: length and target.
fn autolink_at(s: &str) -> Option<(usize, String)> {
    let scheme = ["https://", "http://", "www."]
        .into_iter()
        .find(|p| s.starts_with(p));
    if let Some(prefix) = scheme {
        let end = s
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .unwrap_or(s.len());
        let mut text = &s[..end];
        // GFM: trailing `? ! . , : * _ ~` (plus a closing bracket) stay outside
        // the link.
        while text.chars().last().is_some_and(|c| {
            matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '*' | '_' | '~'
            )
        }) {
            text = &text[..text.len() - 1];
        }
        if text.len() <= prefix.len() {
            return None;
        }
        let url = if prefix == "www." {
            format!("https://{text}")
        } else {
            text.to_string()
        };
        return Some((text.len(), url));
    }
    // Bare email: word@word.tld
    let end = s
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
        .unwrap_or(s.len());
    let mut word = &s[..end];
    // Same trailing punctuation as the URL branch: keep sentence punctuation
    // out of the address, and let a sentence-final `a@b.co.` still link.
    while word.chars().last().is_some_and(|c| {
        matches!(
            c,
            '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '*' | '_' | '~'
        )
    }) {
        word = &word[..word.len() - 1];
    }
    let at = word.find('@')?;
    let (user, domain) = (&word[..at], &word[at + 1..]);
    if user.is_empty() || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.')
    {
        return None;
    }
    Some((word.len(), format!("mailto:{word}")))
}

/// True when `line` is one standalone image paragraph, allowing CommonMark's
/// up-to-three-space paragraph indent. A leading tab is four columns, and four
/// or more columns stay indented code.
fn is_standalone_image_start(line: &str) -> bool {
    let t = line.trim_end_matches(['\r', '\n']);
    let body = t.trim_start_matches([' ', '\t']);
    let lead = &t[..t.len() - body.len()];
    !lead.contains('\t') && lead.len() <= 3 && parse_standalone_image(body).is_some()
}

/// The destination and remaining inline title of an image/link body:
/// `<a b.png>` keeps its spaces, an unbracketed destination ends at the first
/// whitespace. Returns `None` for an empty destination.
fn image_parts(inner: &str) -> Option<(&str, &str)> {
    let s = inner.trim();
    if let Some(rest) = s.strip_prefix('<') {
        let end = rest.find('>')?;
        let target = &rest[..end];
        return (!target.is_empty()).then(|| (target, rest[end + 1..].trim()));
    }
    let target = s.split_whitespace().next()?;
    (!target.is_empty()).then(|| (target, s[target.len()..].trim()))
}

fn image_target(inner: &str) -> Option<&str> {
    image_parts(inner).map(|(target, _)| target)
}

/// A Markdown title (`"…"`, `'…'` or `(…)`) from the text after the
/// destination. Empty or malformed titles are dropped.
fn image_title(rest: &str) -> Option<String> {
    let r = rest.trim();
    let close = match r.chars().next()? {
        '"' => '"',
        '\'' => '\'',
        '(' => ')',
        _ => return None,
    };
    let inner = r.strip_prefix(close)?.strip_suffix(close)?.trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

/// Parse `source` as exactly one Markdown image, optionally wrapped in
/// whitespace/newlines. Returns its alt text, link target and optional title;
/// text outside the image makes this return `None`.
pub(crate) fn parse_standalone_image(source: &str) -> Option<(String, String, String)> {
    let s = source.trim();
    let rest = s.strip_prefix("![")?;
    let mid = rest.find("](")?;
    let alt = &rest[..mid];
    let tail = &rest[mid + 2..];
    let (inner, consumed) = link_inner(tail)?;
    if !tail[consumed..].trim().is_empty() {
        return None;
    }
    let (target, title) = image_parts(inner)?;
    Some((
        alt.to_string(),
        target.to_string(),
        image_title(title).unwrap_or_default(),
    ))
}

/// Whether an image target is a relative local path. Remote (`http(s)://`,
/// other schemes), `data:` and absolute paths stay on the library path, which
/// shows its placeholder and never fetches anything.
fn is_local_image(src: &str) -> bool {
    !src.is_empty()
        && !src.starts_with('/')
        && !src.starts_with('#')
        && !src.starts_with("data:")
        && !src.contains("://")
}

/// A `file://` URI for the Markdown library's file loader. The path is used
/// literally (the loader does not percent-decode), so a destination with
/// whitespace is angle-bracketed to survive Markdown parsing.
fn file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if raw.chars().any(char::is_whitespace) {
        format!("<file://{raw}>")
    } else {
        format!("file://{raw}")
    }
}

fn rewrite_images(rest: &str, doc_dir: &Path) -> String {
    let mut out = String::with_capacity(rest.len());
    let mut i = 0;
    while i < rest.len() {
        let s = &rest[i..];
        // Code spans win over image syntax, as in `expand_links`: an image
        // inside inline code is literal text and must not be rewritten.
        if s.starts_with('`') {
            if let Some(used) = code_span_len(s) {
                out.push_str(&s[..used]);
                i += used;
                continue;
            }
        }
        if !s.starts_with("![") {
            let Some(c) = s.chars().next() else {
                break;
            };
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        let mid = match s.find("](") {
            Some(j) => j,
            None => {
                out.push_str(s);
                break;
            }
        };
        let (inner, end) = match link_inner(&s[mid + 2..]) {
            Some(v) => v,
            None => {
                out.push_str(s);
                break;
            }
        };
        let alt = &s[2..mid];
        // Drop an optional `"title"` and keep a bracketed destination's spaces.
        let Some(target) = image_target(inner) else {
            out.push_str("![");
            i += 2;
            continue;
        };
        let skip = target.starts_with('/')
            || target.starts_with('#')
            || target.starts_with("data:")
            || target.contains("://");
        if skip {
            // Remote/data/absolute images are never fetched. Show the alt text
            // instead of an image placeholder with no label.
            out.push_str(alt);
        } else {
            let full = doc_dir.join(target);
            if doc_dir.is_dir() && !full.exists() {
                // A missing local file in a real document cannot be drawn
                // either; the library would paint only a warning glyph. Keep
                // the alt text.
                out.push_str(alt);
            } else {
                out.push_str(&format!("![{alt}]({})", file_uri(&full)));
            }
        }
        i += mid + 2 + end;
    }
    out
}

#[cfg(test)]
mod tests {
    /// Every extracted paragraph's source, joined in map order, for assertions
    /// that only care about the visible prose.
    pub(super) fn prose_text(p: &super::Prepared) -> String {
        p.paragraphs
            .values()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }

    mod quote_table {
        use super::super::prepare;

        #[test]
        fn mixed_quote_keeps_text_around_the_extracted_table() {
            let p = prepare(
                "> intro line\n> | a | b |\n> | - | - |\n> | 1 | 2 |\n> outro line\n\nafter marker\n",
                std::path::Path::new("/tmp"),
            );
            assert_eq!(p.tables.len(), 1);
            assert!(p.markdown.contains("> intro line"), "{:?}", p.markdown);
            assert!(p.markdown.contains("> outro line"), "{:?}", p.markdown);
            assert!(p.markdown.contains("<mdtable"), "{:?}", p.markdown);
            assert!(p.markdown.contains("<mdpara"), "{:?}", p.markdown);
        }

        #[test]
        fn table_inside_a_blockquote_becomes_a_placeholder_and_keeps_later_content() {
            let p = prepare(
                "> | a | b |\n> | - | - |\n> | 1 | 2 |\n\nafter marker\n",
                std::path::Path::new("/tmp"),
            );
            assert_eq!(p.tables.len(), 1, "the quote table must be extracted");
            assert_eq!(
                p.tables.values().next().expect("table").header,
                vec!["a".to_string(), "b".to_string()]
            );
            assert!(
                p.markdown.contains("<mdtable"),
                "the quote table gets a placeholder: {:?}",
                p.markdown
            );
            assert!(
                p.markdown.contains("<mdpara"),
                "content after the quote must survive: {:?}",
                p.markdown
            );
        }

        #[test]
        fn quoted_table_cells_expand_links_like_top_level_cells() {
            let p = prepare(
                "> | a |\n> | - |\n> | [r] |\n\n[r]: https://example.com\n",
                std::path::Path::new("/d"),
            );
            let spec = p.tables.values().next().expect("table");
            assert_eq!(spec.rows[0][0], "[r](https://example.com)");
        }

        #[test]
        fn malformed_run_after_a_valid_table_in_the_same_quote_is_verbatim() {
            let p = prepare(
                "> | a | b |\n> | - | - |\n> break\n> | c | d |\n> | :-: | -:- |\n",
                std::path::Path::new("/tmp"),
            );
            assert_eq!(p.tables.len(), 1, "{:?}", p.markdown);
            assert!(
                !p.markdown.lines().any(|l| {
                    let l = l.trim_start();
                    l.starts_with('>') && l.contains("| :-: | -:- |")
                }),
                "the rejected quote run must not reach the library: {:?}",
                p.markdown
            );
            assert!(
                p.markdown.lines().any(|l| l.starts_with("    | c | d |")),
                "the rejected quote run must become verbatim text: {:?}",
                p.markdown
            );
        }

        #[test]
        fn rejected_quote_run_is_not_rescanned_for_a_later_table() {
            let p = prepare(
                "> | a | b |\n> | :-: | -:- |\n> | c | d |\n> | e | f |\n> | --- | --- |\n> | g | h |\n",
                std::path::Path::new("/tmp"),
            );
            assert!(
                p.tables.is_empty(),
                "a rejected run must not be rescanned: {:?}",
                p.tables
            );
            assert!(
                p.markdown.lines().any(|l| l.starts_with("    | e | f |")),
                "every line of the rejected run stays verbatim: {:?}",
                p.markdown
            );
        }
    }

    mod list_delimiters {
        use super::super::{prepare, ListKind};
        use std::path::Path;

        #[test]
        fn parenthesised_ordered_marker_is_kept() {
            let p = prepare("1) first\n2) second\n", Path::new("/d"));
            let spec = p.lists.values().next().expect("list extracted");
            assert_eq!(spec.items[0].kind, ListKind::Ordered(1, ')'));
            assert_eq!(spec.items[1].kind, ListKind::Ordered(2, ')'));
        }
    }

    mod anchors {
        use super::super::slug;

        #[test]
        fn slugs_match_github_style() {
            assert_eq!(slug("Hello, World!"), "hello-world");
            assert_eq!(slug("C++ & Rust"), "c--rust");
            assert_eq!(slug("snake_case and-dash"), "snake_case-and-dash");
            assert_eq!(slug("日本語 Heading"), "日本語-heading");
        }

        #[test]
        fn anchor_slug_ignores_link_destination() {
            let text = "Heading with `code`, *emphasis*, [link](https://example.com) & <b>html</b> & \"quotes\"";
            assert_eq!(slug(text), "heading-with-code-emphasis-link--html--quotes");
        }

        #[test]
        fn anchor_slug_keeps_autolinks_and_code_spans_visible() {
            assert_eq!(
                slug("See <https://example.com> now"),
                "see-httpsexamplecom-now"
            );
            assert_eq!(slug("Using `<div>` tags"), "using-div-tags");
        }
    }

    mod hard_break {
        use super::super::prepare;
        use std::path::Path;

        #[test]
        fn two_trailing_spaces_become_a_forced_break() {
            let p = prepare("first line  \nsecond line\n", Path::new("/d"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(out.contains("first line\\\nsecond line"), "{out:?}");
        }

        #[test]
        fn trailing_hard_break_at_eof_leaves_no_backslash() {
            let p = prepare("last line  \n", Path::new("/d"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(!out.contains('\\'), "{out:?}");
            assert_eq!(out.trim_end(), "last line", "{out:?}");
        }
    }

    mod quote_lazy {
        use super::super::prepare;
        use std::path::Path;

        #[test]
        fn bold_lead_quote_uses_the_custom_renderer() {
            let p = prepare("> **Case:** one\n> **Dokumen:** two\n", Path::new("/d"));
            assert!(p.quotes.values().next().is_some(), "quote extracted");
            assert!(p.markdown.contains("<mdquote"), "{:?}", p.markdown);
        }

        #[test]
        fn unindented_line_stays_inside_a_quote() {
            let p = prepare("> quote line\nlazy line\n\nnext para\n", Path::new("/d"));
            let spec = p.quotes.values().next().expect("quote extracted");
            assert_eq!(spec.lines[0].1, "quote line lazy line");
            assert!(p.markdown.contains("<mdquote"), "{:?}", p.markdown);
            assert!(p.markdown.contains("<mdpara"), "{:?}", p.markdown);
        }
    }

    mod toc {
        use super::super::prepare;
        use std::path::Path;

        #[test]
        fn toc_keeps_document_order_and_levels() {
            let p = prepare(
                "# One\n\n## One A\n\n### One A I\n\n#### Deep\n\n## One B\n\n# Two\n",
                Path::new("/d"),
            );
            let levels: Vec<u8> = p.toc.iter().map(|e| e.level).collect();
            assert_eq!(levels, vec![1, 2, 3, 4, 2, 1]);
            let texts: Vec<&str> = p.toc.iter().map(|e| e.text.as_str()).collect();
            assert_eq!(
                texts,
                vec!["One", "One A", "One A I", "Deep", "One B", "Two"]
            );
        }
    }

    mod text_hygiene {
        use super::super::{clean_text, prepare, strip_html_comments};
        use std::time::{Duration, Instant};

        #[test]
        fn controls_are_stripped_and_separators_become_spaces() {
            assert_eq!(clean_text("a\u{0}b\u{7}c\u{2028}d\u{2029}e"), "abc d e");
            assert_eq!(clean_text("keep\ttabs\nnewlines"), "keep\ttabs\nnewlines");
            let p = prepare("a\u{0}b\n\n\u{2028}x\n", std::path::Path::new("/tmp"));
            assert!(!p.markdown.contains('\u{0}'));
            assert!(!p.markdown.contains('\u{2028}'));
        }

        #[test]
        fn unterminated_comment_is_not_rescanned() {
            // The text stays literal; the scan must stop at the first opener
            // that has no `-->` instead of rescanning the tail per opener.
            assert_eq!(strip_html_comments("a<!--b<!--c"), "a<!--b<!--c");
            let src = format!("x{}", "<!--".repeat(25_000));
            let started = Instant::now();
            let out = strip_html_comments(&src);
            let elapsed = started.elapsed();
            assert_eq!(out, src);
            // Generous ceiling: the fixed scan is microseconds, the rescanning
            // one took seconds for this size on the audit machine.
            assert!(
                elapsed < Duration::from_secs(2),
                "an unterminated comment run was rescanned: {elapsed:?}"
            );
        }

        #[test]
        fn html_comments_are_stripped_from_every_prose_container() {
            let md = "# Head <!-- h --> line\n\n\
                      - item <!-- l --> text\n\n\
                      | a <!-- t --> | b |\n\
                      | --- | --- |\n\
                      | 1 <!-- c --> | 2 |\n\n\
                      > quote <!-- q --> text\n\n\
                      ```html\n<!-- fenced -->\n```\n";
            let p = prepare(md, std::path::Path::new("/d"));
            let heading = p.headings.values().next().expect("heading");
            assert!(
                !heading.text.contains("<!--") && heading.text.contains("Head  line"),
                "heading keeps its comment: {:?}",
                heading.text
            );
            let item = &p.lists.values().next().expect("list").items[0];
            assert!(
                !item.text.contains("<!--") && item.text == "item  text",
                "list item keeps its comment: {:?}",
                item.text
            );
            let cell = &p.tables.values().next().expect("table").header[0];
            assert!(
                !cell.contains("<!--") && cell.trim() == "a",
                "table cell keeps its comment: {cell:?}"
            );
            let quote = &p.quotes.values().next().expect("quote").lines[0].1;
            assert!(
                !quote.contains("<!--") && quote.contains("quote  text"),
                "blockquote keeps its comment: {quote:?}"
            );
            assert!(
                p.code.values().any(|c| c.text.contains("<!-- fenced -->")),
                "fenced code must keep the comment: {:?}",
                p.code
            );
        }

        #[test]
        fn html_comments_strip_around_multibyte_text() {
            let p = prepare(
                "# 日本語 <!-- 注釈 --> 見出し\n\n- 項目 <!-- コメント --> 続き\n",
                std::path::Path::new("/d"),
            );
            let heading = p.headings.values().next().expect("heading");
            assert_eq!(heading.text, "日本語  見出し");
            let item = &p.lists.values().next().expect("list").items[0];
            assert_eq!(item.text, "項目  続き");
        }

        #[test]
        fn unclosed_html_comment_stays_literal() {
            let p = prepare(
                "before <!-- never closed\n\nafter\n",
                std::path::Path::new("/d"),
            );
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s.contains("before <!-- never closed")),
                "an unclosed comment must not be swallowed: {:?}",
                p.paragraphs
            );
            assert!(
                p.paragraphs.values().any(|s| s == "after"),
                "{:?}",
                p.paragraphs
            );
        }
    }

    mod fences {
        use super::super::*;

        #[test]
        fn backtick_info_string_cannot_contain_a_backtick() {
            // CommonMark: a backtick fence's info string may not contain a
            // backtick; the line is ordinary text, not a fence opener.
            assert_eq!(open_fence("``` `not a fence`"), None);
        }

        #[test]
        fn tilde_fence_info_string_may_contain_a_backtick() {
            assert!(open_fence("~~~ `ok`").is_some());
        }

        #[test]
        fn three_or_more_markers_open_a_fence() {
            assert!(open_fence("```rust").is_some());
            assert!(open_fence("````").is_some());
        }

        #[test]
        fn extracts_mermaid_and_code_separately() {
            let md = "text\n\n```mermaid\ngraph TD; A-->B;\n```\n\n```rust\nfn x() {}\n```\n";
            let p = prepare(md, Path::new("/docs"));
            assert_eq!(p.diagrams.len(), 1);
            let id = diagram_id("graph TD; A-->B;");
            assert!(p.markdown.contains(&format!("<mermaid id=\"{id}\">")));
            assert!(!p.markdown.contains("```mermaid"));
            assert_eq!(p.code.len(), 1);
            let spec = p.code.values().next().unwrap();
            assert_eq!(spec.lang, "rust");
            assert_eq!(spec.text, "fn x() {}");
            let code = code_id("rust", "fn x() {}");
            assert!(p.markdown.contains(&format!("<mdcode id=\"{code}\">\n\n")));
            assert!(!p.markdown.contains("```"));
        }

        #[test]
        fn code_fence_without_info_has_empty_lang() {
            let p = prepare("```\nplain\n```\n", Path::new("/d"));
            let spec = p.code.values().next().unwrap();
            assert_eq!(spec.lang, "");
            assert_eq!(spec.text, "plain");
            let id = code_id("", "plain");
            assert!(p.markdown.contains(&format!("<mdcode id=\"{id}\">")));
        }

        #[test]
        fn code_text_is_verbatim_with_leading_spaces_and_blank_lines() {
            let md = "```\n    indented\n\nlast\n```\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.code.values().next().unwrap().text, "    indented\n\nlast");
        }

        #[test]
        fn tilde_code_fence_extracts() {
            let p = prepare("~~~sh\necho hi\n~~~\n", Path::new("/d"));
            let spec = p.code.values().next().unwrap();
            assert_eq!((spec.lang.as_str(), spec.text.as_str()), ("sh", "echo hi"));
            assert!(p.markdown.contains("<mdcode"));
        }

        #[test]
        fn crlf_code_fence_strips_the_trailing_newline() {
            let p = prepare("```\r\nx\r\n```\r\n", Path::new("/d"));
            assert_eq!(p.code.values().next().unwrap().text, "x");
        }

        #[test]
        fn closing_fence_must_be_bare_and_mostly_unindented() {
            // A `    ``` line inside the block is content, not the close: the
            // tail must not leak out as a paragraph.
            let p = prepare("```\n    ```\nrest\n```\n", Path::new("/d"));
            assert_eq!(p.code.len(), 1);
            let text = &p.code.values().next().unwrap().text;
            assert_eq!(text, "    ```\nrest");
            assert!(!p.markdown.contains("rest"));
        }

        #[test]
        fn closing_fence_with_trailing_text_does_not_close() {
            let p = prepare("```\ncode\n```x\n```\n", Path::new("/d"));
            assert_eq!(p.code.values().next().unwrap().text, "code\n```x");
        }

        #[test]
        fn tab_indented_fence_stays_on_the_library_path() {
            let p = prepare("\t```\n\tcode\n\t```\n", Path::new("/d"));
            assert!(p.code.is_empty());
            assert!(p.markdown.contains("\t```"));
            assert!(p.markdown.contains("\tcode"));
        }

        #[test]
        fn crlf_code_blocks_normalize_interior_newlines() {
            let p = prepare("```\r\n    a\r\n\r\nb\r\n```\r\n", Path::new("/d"));
            let text = &p.code.values().next().unwrap().text;
            assert_eq!(text, "    a\n\nb");
            assert!(!text.contains('\r'));
        }

        #[test]
        fn unclosed_code_fence_at_eof_stays_verbatim() {
            let p = prepare("text\n\n```rust\nfn x() {}", Path::new("/d"));
            assert!(p.code.is_empty());
            assert!(p.markdown.contains("```rust"));
            assert!(p.markdown.contains("fn x() {}"));
        }

        #[test]
        fn code_inside_quotes_and_indented_code_is_untouched() {
            let quoted = prepare("> ```\n> code\n> ```\n", Path::new("/d"));
            assert!(quoted.code.is_empty());
            assert!(quoted.markdown.contains("> ```"));
            let indented = prepare("    ```\n    code\n    ```\n", Path::new("/d"));
            assert!(indented.code.is_empty());
            assert!(indented.markdown.contains("    ```"));
            let listed = prepare("- item\n  ```\n  code\n  ```\n", Path::new("/d"));
            // The fence becomes a top-level code block instead of collapsing
            // into the item text; the item/list itself still extracts.
            assert_eq!(listed.code.len(), 1);
            assert_eq!(listed.lists.len(), 1);
            assert!(listed.markdown.contains("<mdcode"));
        }

        #[test]
        fn code_id_is_stable_and_content_sensitive() {
            assert_eq!(code_id("rust", "x"), code_id("rust", "x"));
            assert_ne!(code_id("rust", "x"), code_id("sh", "x"));
            assert_ne!(code_id("rust", "x"), code_id("rust", "y"));
            assert_eq!(code_id("rust", "x").len(), 16);
        }

        #[test]
        fn diagram_id_is_stable_and_content_sensitive() {
            assert_eq!(
                diagram_id("graph TD; A-->B;"),
                diagram_id("graph TD; A-->B;")
            );
            assert_ne!(
                diagram_id("graph TD; A-->B;"),
                diagram_id("graph TD; A-->C;")
            );
            assert_eq!(diagram_id("x").len(), 16);
        }

        #[test]
        fn mermaid_fence_matches_first_info_token() {
            let md = "```mermaid title=\"x\"\ngraph TD; A-->B;\n```\n";
            let p = prepare(md, Path::new("/x"));
            assert_eq!(p.diagrams.len(), 1);
            assert!(p.markdown.contains("<mermaid"));
        }

        #[test]
        fn unclosed_mermaid_fence_at_eof_keeps_content() {
            // Data-loss guard: unclosed fence must be emitted as ordinary fenced text.
            let md = "text\n\n```mermaid\ngraph TD; A-->B;";
            let p = prepare(md, Path::new("/docs"));
            assert!(p.diagrams.is_empty());
            assert!(p.markdown.contains("```mermaid"));
            assert!(p.markdown.contains("graph TD; A-->B;"));
        }

        #[test]
        fn tilde_mermaid_fences_extract() {
            let md = "~~~mermaid\ngraph TD;\n~~~\n";
            let p = prepare(md, Path::new("/x"));
            assert_eq!(p.diagrams.len(), 1);
            assert!(p.markdown.contains("<mermaid"));
        }

        #[test]
        fn extracts_two_diagrams() {
            let md = "```mermaid\nA\n```\n\n```mermaid\nB\n```\n";
            let p = prepare(md, Path::new("/x"));
            assert_eq!(p.diagrams.len(), 2);
            assert!(!p.markdown.contains("```"));
        }

        #[test]
        fn crlf_fences_extract() {
            let md = "```mermaid\r\ngraph TD;\r\n```\r\n";
            let p = prepare(md, Path::new("/x"));
            assert_eq!(p.diagrams.len(), 1);
            let id = diagram_id("graph TD;");
            assert!(p.markdown.contains(&format!("<mermaid id=\"{id}\">")));
        }
    }

    mod tables {
        use super::super::*;

        #[test]
        fn converts_a_long_table_to_a_placeholder() {
            let md = "| a | b |\n|---|---|\n| satu | dua |\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
            let id = p.tables.keys().next().unwrap();
            assert!(p.markdown.contains(&format!("<mdtable id=\"{id}\">")));
            assert!(!p.markdown.contains("| a |"));
        }

        #[test]
        fn keeps_escaped_pipes_and_uneven_rows() {
            let spec = parse_table_block(&["| a \\| b | c |", "|---|---|", "| 1 |"]).unwrap();
            assert_eq!(spec.header, vec!["a | b".to_string(), "c".to_string()]);
            assert_eq!(spec.rows, vec![vec!["1".to_string(), "".to_string()]]);
        }

        #[test]
        fn leaves_tables_inside_code_alone() {
            let md = "```\n| a | b |\n|---|---|\n```\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.tables.is_empty());
        }

        #[test]
        fn table_at_eof_without_trailing_newline_extracts() {
            let p = prepare("| a | b |\n|---|---|", Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
            assert!(p.markdown.contains("<mdtable"));
        }

        #[test]
        fn table_after_heading_extracts_and_neighbours_survive() {
            let md = "# h\n\n| a | b |\n|---|---|\n| c | d |\n\nafter\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
            assert!(p.headings.values().any(|h| h.text == "h"));
            assert!(p.paragraphs.values().any(|src| src == "after"));
            assert!(!p.markdown.contains("| a |"));
        }

        #[test]
        fn two_tables_in_a_row_extract() {
            let md = "| a |\n|---|\n| 1 |\n\n| b |\n|---|\n| 2 |\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.tables.len(), 2);
        }

        #[test]
        fn pipes_in_list_quote_indent_are_never_tables() {
            let p = prepare("a | b alone\n", Path::new("/d"));
            assert!(p.tables.is_empty());
            assert!(
                p.paragraphs.values().any(|s| s == "a | b alone"),
                "{:?}",
                p.paragraphs
            );
            let md = "- | a | b |\n  |---|---|\n> | q |\n\n    | code |\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.tables.is_empty());
            // Lists own their lines now; the quote and indented code stay verbatim.
            assert_eq!(p.lists.len(), 1);
            let spec = p.lists.values().next().unwrap();
            assert!(spec.items[0].text.contains("| a | b |"));
            assert!(p.markdown.contains("> | q |"));
            assert!(p.markdown.contains("    | code |"));
        }

        #[test]
        fn malformed_delimiter_falls_back_to_verbatim() {
            let md = "| a | b |\n|---|\n| c |\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.tables.is_empty());
            assert!(p.markdown.contains("| a | b |"));
            assert!(p.markdown.contains("|---|"));
        }

        #[test]
        fn malformed_delimiter_is_not_a_table() {
            let md = "| a | b |\n| :-: | -:- |\n| 1 | 2 |\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.tables.is_empty());
            assert!(
                p.markdown
                    .lines()
                    .any(|l| l.starts_with("    | :-: | -:- |")),
                "a rejected table must not reach the library unescaped: {:?}",
                p.markdown
            );
        }

        #[test]
        fn malformed_table_inside_a_blockquote_is_not_a_table() {
            let md = "> intro\n> | a | b |\n> | :-: | -:- |\n> | 1 | 2 |\n\nafter\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.tables.is_empty(), "{:?}", p.tables);
            assert!(
                !p.markdown.lines().any(|l| {
                    let l = l.trim_start();
                    l.starts_with('>') && l.contains("| :-: | -:- |")
                }),
                "a rejected quote table must not reach the library as a quote: {:?}",
                p.markdown
            );
            assert!(
                p.markdown
                    .lines()
                    .any(|l| l.starts_with("    | :-: | -:- |")),
                "a rejected quote table must become verbatim text: {:?}",
                p.markdown
            );
            assert!(
                p.markdown.contains("> intro\n\n    | a | b |"),
                "the verbatim block needs its own block after the quote text: {:?}",
                p.markdown
            );
            assert!(
                p.markdown.contains("<mdpara"),
                "content after the quote must survive: {:?}",
                p.markdown
            );
        }

        #[test]
        fn delimiter_with_a_different_cell_count_is_not_a_table() {
            let md = "| a | b |\n| --- | --- | --- |\n| 1 | 2 |\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.tables.is_empty(), "{:?}", p.tables);
            assert!(
                p.markdown
                    .lines()
                    .any(|l| l.starts_with("    | --- | --- | --- |")),
                "a wrong-count delimiter row must not reach the library: {:?}",
                p.markdown
            );
        }

        #[test]
        fn empty_delimiter_cell_is_not_a_table() {
            let md = "| a | b |\n| --- |  |\n| 1 | 2 |\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.tables.is_empty(), "{:?}", p.tables);
            assert!(
                p.markdown.lines().any(|l| l.starts_with("    | --- |  |")),
                "the empty delimiter cell must not reach the library: {:?}",
                p.markdown
            );
        }

        #[test]
        fn rejected_table_after_a_blank_line_keeps_its_own_block() {
            let md = "intro\n\n| a | b |\n| :-: | -:- |\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.tables.is_empty(), "{:?}", p.tables);
            let lines: Vec<&str> = p.markdown.lines().collect();
            let k = lines
                .iter()
                .position(|l| l.starts_with("    | a | b |"))
                .unwrap_or_else(|| panic!("indented block missing: {:?}", p.markdown));
            assert!(
                lines[k - 1].is_empty(),
                "the indented block must not merge into the previous block: {:?}",
                p.markdown
            );
        }

        #[test]
        fn crlf_table_extracts() {
            let md = "| a |\r\n|---|\r\n| b |\r\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
            let spec = p.tables.values().next().unwrap();
            assert_eq!(spec.header, vec!["a".to_string()]);
            assert_eq!(spec.rows, vec![vec!["b".to_string()]]);
        }

        #[test]
        fn extra_cells_are_dropped_per_gfm() {
            let spec = parse_table_block(&["| a | b |", "|---|---|", "| 1 | 2 | 3 |"]).unwrap();
            assert_eq!(spec.rows, vec![vec!["1".to_string(), "2".to_string()]]);
        }

        #[test]
        fn delimiter_cells_must_be_hyphens_with_optional_edge_colons() {
            for cell in ["---", ":--", "--:", ":-:"] {
                assert!(
                    is_delim_cell(cell),
                    "{cell:?} must parse as a delimiter cell"
                );
            }
            for cell in ["-:-", "", "--x"] {
                assert!(
                    !is_delim_cell(cell),
                    "{cell:?} must not parse as a delimiter cell"
                );
            }
        }

        #[test]
        fn is_delimiter_row_shape_agrees_with_split_row_and_is_delim_cell() {
            for line in [
                "--- | ---",
                "| --- | --- |",
                "| :-: | -:- |",
                "-:- | :-:",
                "---",
                "- | x",
                "| --- |",
                "--- \\| ---",
                ":--: | --",
                "",
            ] {
                let cells = split_row(line);
                let expected = cells.len() > 1 && cells.iter().all(|c| is_delim_cell(c));
                assert_eq!(
                    is_delimiter_row_shape(line),
                    expected,
                    "{line:?} splits into {cells:?}"
                );
            }
        }

        #[test]
        fn parse_table_block_rejects_an_invalid_delimiter_cell() {
            assert_eq!(
                parse_table_block(&["| a | b |", "| :-: | -:- |", "| 1 | 2 |"]),
                None
            );
        }

        #[test]
        fn pipeless_gfm_header_table_extracts() {
            let md = "a | b\n--- | ---\n1 | 2\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
            let spec = p.tables.values().next().unwrap();
            assert_eq!(spec.header, vec!["a".to_string(), "b".to_string()]);
            assert_eq!(spec.rows, vec![vec!["1".to_string(), "2".to_string()]]);
            assert!(!p.markdown.contains("a | b"));
        }

        #[test]
        fn block_structures_stop_a_table_run() {
            let md = "| a | b |\n|---|---|\n| 1 | 2 |\n## h | x\n- list | item\n> q | r\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
            let spec = p.tables.values().next().unwrap();
            assert_eq!(spec.rows.len(), 1);
            assert!(p.headings.values().any(|h| h.text == "h | x"));
            assert_eq!(p.lists.len(), 1);
            assert_eq!(
                p.lists.values().next().unwrap().items[0].text,
                "list | item"
            );
            assert!(p.markdown.contains("> q | r"));
        }

        #[test]
        fn indented_code_after_a_row_is_not_a_data_row() {
            // Indented code after a row is a new block, not a data row.
            let p = prepare(
                "| a | b |\n|---|---|\n| 1 | 2 |\n    | code |\n",
                Path::new("/d"),
            );
            assert_eq!(p.tables.values().next().unwrap().rows.len(), 1);
            assert!(p.markdown.contains("| code |"));
        }

        #[test]
        fn images_in_cells_get_file_url_rewrite() {
            let md = "| img | txt |\n|---|---|\n| ![x](rel.png) | y |\n";
            let p = prepare(md, Path::new("/docs"));
            let spec = p.tables.values().next().unwrap();
            assert_eq!(spec.rows[0][0], "![x](file:///docs/rel.png)");
            assert_eq!(spec.rows[0][1], "y");
        }

        #[test]
        fn shallowly_indented_table_extracts() {
            let md = "  | a | b |\n  |---|---|\n  | 1 | 2 |\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
        }

        #[test]
        fn placeholder_after_paragraph_gets_blank_line() {
            let md = "intro\n| a | b |\n|---|---|\n| 1 | 2 |\n";
            let p = prepare(md, Path::new("/d"));
            // Both neighbours survive: the paragraph placeholder is followed by a
            // blank line, so the table placeholder starts its own HTML block.
            let id = p.paragraphs.keys().next().unwrap();
            assert_eq!(p.paragraphs.values().next().unwrap(), "intro");
            assert!(p
                .markdown
                .contains(&format!("<mdpara id=\"{id}\">\n\n<mdtable id=\"")));
        }
    }

    mod lists {
        use super::super::*;

        #[test]
        fn extracts_bullets_with_depth_and_numbers() {
            let md = "- satu\n- dua\n  - anak\n    1. cucu\n";
            let p = prepare(md, Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(spec.items.len(), 4);
            assert_eq!(
                (spec.items[0].depth, &spec.items[0].kind),
                (0, &ListKind::Bullet)
            );
            assert_eq!(spec.items[2].depth, 1);
            assert!(matches!(spec.items[3].kind, ListKind::Ordered(1, '.')));
            assert!(p.markdown.contains("<mdlist id="));
            assert!(!p.markdown.contains("- satu"));
        }

        #[test]
        fn two_space_indented_list_is_claimed_and_nests_from_its_base() {
            let md = "  - satu\n  - dua\n    - anak\n";
            let p = prepare(md, Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(spec.items.len(), 3);
            assert_eq!(spec.items[0].depth, 0);
            assert_eq!(spec.items[2].depth, 1);
            assert_eq!(spec.items[2].text, "anak");
            assert!(p.markdown.contains("<mdlist id="));
            assert!(!p.markdown.contains("- satu"));
        }

        #[test]
        fn joins_continuation_lines() {
            let md = "- item yang panjang\n  lanjutan baris pertama\n  dan kedua\n";
            let spec = prepare(md, Path::new("/d"))
                .lists
                .into_values()
                .next()
                .unwrap();
            assert_eq!(spec.items.len(), 1);
            assert_eq!(
                spec.items[0].text,
                "item yang panjang lanjutan baris pertama dan kedua"
            );
        }

        #[test]
        fn task_lists_and_ordered_start() {
            let md = "3. tiga\n4. empat\n- [x] selesai\n- [ ] belum\n";
            let p = prepare(md, Path::new("/d"));
            let specs: Vec<_> = p.lists.into_values().collect();
            let all: Vec<_> = specs.iter().flat_map(|s| &s.items).collect();
            assert!(matches!(all[0].kind, ListKind::Ordered(3, '.')));
            assert!(matches!(all[1].kind, ListKind::Ordered(4, '.')));
            assert_eq!(
                all[2].kind,
                ListKind::Task {
                    done: true,
                    ordered: None
                }
            );
            assert_eq!(
                all[3].kind,
                ListKind::Task {
                    done: false,
                    ordered: None
                }
            );
        }

        #[test]
        fn image_items_fall_back_to_library() {
            let md = "- biasa\n- dengan ![gambar](a.png)\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.lists.is_empty());
            assert!(p.markdown.contains("- dengan"));
        }

        #[test]
        fn blockquote_lists_are_not_extracted() {
            assert!(prepare("> - satu\n", Path::new("/d")).lists.is_empty());
        }

        #[test]
        fn html_items_fall_back_to_library() {
            let p = prepare("- a<br>b\n- c\n", Path::new("/d"));
            assert!(p.lists.is_empty());
            assert!(p.markdown.contains("- a<br>b"));
            assert!(p.markdown.contains("- c"));
        }

        #[test]
        fn angle_brackets_inside_code_keep_the_item_extracted() {
            let p = prepare(
                "- [ ] **Step 3:** `Option<FontDefinitions>` and `Vec<T>`\n- [ ] next\n",
                Path::new("/d"),
            );
            assert_eq!(p.lists.len(), 1, "{}", p.markdown);
            assert!(!p.markdown.contains("- [ ]"));
        }

        #[test]
        fn list_then_blank_line_paragraph_keeps_both() {
            let p = prepare("- a\n\nnext para\n", Path::new("/d"));
            assert_eq!(p.lists.len(), 1);
            assert_eq!(p.paragraphs.len(), 1);
            assert!(p.paragraphs.values().any(|s| s == "next para"));
            assert!(p.markdown.contains("<mdlist id="));
            assert!(p.markdown.contains("<mdpara id="));
        }

        #[test]
        fn list_after_table_extracts_both() {
            let p = prepare("| a |\n|---|\n| 1 |\n- x\n", Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
            assert_eq!(p.lists.len(), 1);
        }

        #[test]
        fn crlf_list_extracts_and_joins() {
            let p = prepare("- satu\r\n  lanjut\r\n- dua\r\n", Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(spec.items.len(), 2);
            assert_eq!(spec.items[0].text, "satu lanjut");
            assert_eq!(spec.items[1].text, "dua");
        }

        #[test]
        fn list_at_eof_without_newline_extracts() {
            let p = prepare("- satu", Path::new("/d"));
            assert_eq!(p.lists.values().next().unwrap().items.len(), 1);
        }

        #[test]
        fn star_emphasis_line_is_not_a_list() {
            let p = prepare("*emphasis*\n", Path::new("/d"));
            assert!(p.lists.is_empty());
            assert_eq!(p.paragraphs.len(), 1);
        }

        #[test]
        fn dash_inside_sentence_is_not_a_list() {
            let p = prepare("a - b\n", Path::new("/d"));
            assert!(p.lists.is_empty());
            assert_eq!(p.paragraphs.len(), 1);
        }

        #[test]
        fn odd_indent_marker_ends_the_block() {
            let p = prepare("- a\n - b\n", Path::new("/d"));
            assert_eq!(p.lists.values().next().unwrap().items.len(), 1);
            assert!(p.markdown.contains(" - b"));
        }

        #[test]
        fn unindented_line_lazily_continues_the_item() {
            let p = prepare("- item\ncontinuation line\n\nnext para\n", Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(spec.items.len(), 1);
            assert_eq!(spec.items[0].text, "item continuation line");
            assert_eq!(p.paragraphs.len(), 1, "next paragraph stays separate");
        }

        #[test]
        fn plus_bullets_and_paren_ordered_markers() {
            let p = prepare("+ a\n1) b\n", Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(spec.items[0].kind, ListKind::Bullet);
            assert_eq!(spec.items[1].kind, ListKind::Ordered(1, ')'));
        }

        #[test]
        fn task_suffix_accepts_one_to_four_spaces_or_tab() {
            let p = prepare("-  [x] a\n-\t[ ] b\n", Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(
                spec.items[0].kind,
                ListKind::Task {
                    done: true,
                    ordered: None
                }
            );
            assert_eq!(spec.items[0].text, "a");
            assert_eq!(
                spec.items[1].kind,
                ListKind::Task {
                    done: false,
                    ordered: None
                }
            );
            assert_eq!(spec.items[1].text, "b");
        }

        #[test]
        fn list_inside_fence_stays_untouched() {
            let p = prepare("```\n- a\n```\n", Path::new("/d"));
            assert!(p.lists.is_empty());
            assert!(p.code.values().any(|c| c.text == "- a"));
        }

        #[test]
        fn ordered_task_item_keeps_its_number() {
            let p = prepare("1. [x] done\n", Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(
                spec.items[0].kind,
                ListKind::Task {
                    done: true,
                    ordered: Some((1, '.'))
                }
            );
        }

        #[test]
        fn nested_bullet_inside_ordered_item_is_a_list() {
            let md = "- Infrastructure\n  1. Kubernetes\n  2. PostgreSQL\n     - pgvector\n     - Replication\n  3. Observability\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.lists.len(), 1, "{:?}", p.markdown);
            let items = &p.lists.values().next().unwrap().items;
            let shape: Vec<(u8, &str)> = items.iter().map(|i| (i.depth, i.text.as_str())).collect();
            assert_eq!(
                shape,
                vec![
                    (0, "Infrastructure"),
                    (1, "Kubernetes"),
                    (1, "PostgreSQL"),
                    (2, "pgvector"),
                    (2, "Replication"),
                    (1, "Observability"),
                ],
                "nested bullets must sit at depth 2 under the ordered item: {shape:?}"
            );
            assert!(matches!(items[1].kind, ListKind::Ordered(1, '.')));
            assert!(matches!(items[3].kind, ListKind::Bullet));
            assert!(matches!(items[4].kind, ListKind::Bullet));
            assert!(
                !p.markdown.contains("     - pgvector"),
                "nested bullet must not fall through to the library: {:?}",
                p.markdown
            );
        }

        #[test]
        fn nested_task_item_keeps_depth_and_state() {
            let p = prepare("- [ ] induk\n  - [x] anak\n", Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(
                spec.items[0].kind,
                ListKind::Task {
                    done: false,
                    ordered: None
                }
            );
            assert_eq!(
                (spec.items[1].depth, spec.items[1].kind),
                (
                    1,
                    ListKind::Task {
                        done: true,
                        ordered: None
                    }
                )
            );
        }

        #[test]
        fn depth_is_capped_at_five() {
            let p = prepare("- a\n                - b\n", Path::new("/d"));
            let spec = p.lists.values().next().unwrap();
            assert_eq!(spec.items[1].depth, 5);
        }

        #[test]
        fn list_id_is_stable_and_content_sensitive() {
            let a = ListSpec {
                items: vec![ListItem {
                    depth: 0,
                    kind: ListKind::Bullet,
                    text: "x".to_string(),
                }],
            };
            let mut b = a.clone();
            b.items[0].text = "y".to_string();
            assert_eq!(list_id(&a), list_id(&a));
            assert_ne!(list_id(&a), list_id(&b));
            assert_eq!(list_id(&a).len(), 16);
        }
    }

    mod paragraphs {
        use super::super::*;

        #[test]
        fn paragraph_after_mermaid_fence_survives() {
            // A non-blank paragraph directly after the fence must not be swallowed by
            // the placeholder's HTML block; the placeholder ends with a blank line.
            let md = "```mermaid\ngraph TD; A-->B;\n```\nThis paragraph must survive.\n";
            let p = prepare(md, Path::new("/x"));
            let id = diagram_id("graph TD; A-->B;");
            assert!(p.markdown.contains(&format!("<mermaid id=\"{id}\">\n\n")));
            assert!(p
                .paragraphs
                .values()
                .any(|src| src == "This paragraph must survive."));
        }

        #[test]
        fn extracts_a_top_level_paragraph() {
            let md =
                "# h\n\nHello *world*, this is a paragraph.\nStill the same paragraph.\n\n- list\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1);
            let id = p.paragraphs.keys().next().unwrap();
            assert!(p.markdown.contains(&format!("<mdpara id=\"{id}\">")));
            assert!(p.markdown.contains("<mdlist id="));
            assert_eq!(p.lists.len(), 1);
            assert!(!p.markdown.contains("world\", this is a paragraph"));
        }

        #[test]
        fn skips_lists_quotes_headings_and_fences() {
            let md = "- item one\n\n> quote\n\n## h\n\n```\ncode\n```\n";
            assert!(prepare(md, Path::new("/d")).paragraphs.is_empty());
        }

        #[test]
        fn keeps_blank_line_separation() {
            let md = "first para\n\nsecond para\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 2);
            assert!(p.markdown.ends_with("\n\n"));
            for id in p.paragraphs.keys() {
                assert!(p.markdown.contains(&format!("<mdpara id=\"{id}\">\n\n")));
            }
        }

        #[test]
        fn paragraph_at_eof_without_trailing_newline() {
            let p = prepare("# h\n\nlast line", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1);
            assert_eq!(p.paragraphs.values().next().unwrap(), "last line");
            assert!(p.markdown.ends_with("\n\n"));
        }

        #[test]
        fn paragraph_directly_after_heading_and_after_table() {
            let md = "## h\nbody right after\n\n| a |\n|---|\n| 1 |\nafter table\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.tables.len(), 1);
            assert_eq!(p.paragraphs.len(), 2);
            assert!(p.paragraphs.values().any(|s| s == "body right after"));
            assert!(p.paragraphs.values().any(|s| s == "after table"));
            assert!(p.headings.values().any(|h| h.text == "h"));
            assert!(!p.markdown.contains("body right after"));
        }

        #[test]
        fn crlf_paragraph_extracts() {
            let md = "alpha beta\r\ngamma\r\n\r\ndelta\r\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 2);
            assert!(p.paragraphs.values().any(|s| s == "alpha beta\ngamma"));
            assert!(p.paragraphs.values().any(|s| s == "delta"));
        }

        #[test]
        fn paragraph_id_is_stable_and_content_sensitive() {
            assert_eq!(paragraph_id("a b"), paragraph_id("a b"));
            assert_ne!(paragraph_id("a b"), paragraph_id("a c"));
            assert_eq!(paragraph_id("x").len(), 16);
        }

        #[test]
        fn thematic_break_and_indented_line_are_not_paragraphs() {
            // 4 columns is indented code; 1–3 columns is a paragraph with a
            // hanging indent and is claimed as prose (audit P-02).
            let md = "---\n\n***\n\n    indented\n";
            assert!(prepare(md, Path::new("/d")).paragraphs.is_empty());
        }

        #[test]
        fn list_and_heading_end_a_paragraph_run() {
            let md = "para\n- item\n\npara2\n# h\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 2);
            assert!(p.paragraphs.values().any(|s| s == "para"));
            assert!(p.paragraphs.values().any(|s| s == "para2"));
            assert_eq!(p.lists.len(), 1);
            assert!(p.markdown.contains("<mdlist id="));
            assert!(p.headings.values().any(|h| h.text == "h"));
        }

        #[test]
        fn setext_equals_heading_is_not_a_paragraph() {
            let md = "Title\n===\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.paragraphs.is_empty());
            assert!(p
                .headings
                .values()
                .any(|h| h.level == 1 && h.text == "Title"));
            assert!(!p.markdown.contains("==="));
        }

        #[test]
        fn setext_dash_heading_is_not_a_paragraph() {
            let md = "Title\n---\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.paragraphs.is_empty());
            assert!(p
                .headings
                .values()
                .any(|h| h.level == 2 && h.text == "Title"));
            assert!(!p.markdown.contains("Title\n---"));
        }

        #[test]
        fn hanging_indent_continuation_stays_in_the_paragraph() {
            let md = "Hello world\n  continued here\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1);
            let src = p.paragraphs.values().next().unwrap();
            assert!(src.contains("Hello world"));
            assert!(src.contains("continued here"));
        }

        #[test]
        fn hanging_indent_is_stripped_from_the_stored_source() {
            let md = "Hello world\n   continued here\n  and more\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(
                p.paragraphs.values().next().unwrap(),
                "Hello world\ncontinued here\nand more"
            );
        }

        #[test]
        fn html_comments_are_stripped_from_prose() {
            let md = "before <!-- hidden --> after\n\nuse `<!-- kept -->` literally\n\n```html\n<!-- in code -->\n```\n";
            let p = prepare(md, Path::new("/d"));
            assert!(
                p.paragraphs.values().any(|s| s == "before  after"),
                "{:?}",
                p.paragraphs
            );
            assert!(
                p.paragraphs.values().any(|s| s.contains("`<!-- kept -->`")),
                "inline code keeps the comment: {:?}",
                p.paragraphs
            );
            assert!(
                p.code.values().any(|c| c.text.contains("<!-- in code -->")),
                "fenced code keeps the comment: {:?}",
                p.code
            );
        }

        #[test]
        fn html_comments_are_stripped_from_pipe_paragraphs_and_complex_quotes() {
            let md = "> see a | pipe <!-- hidden -->\n\n\
                      Use a | b syntax <!-- hidden --> here\n\n\
                      > # Title <!-- heading -->\n\
                      > - item <!-- list -->\n\n\
                      > intro <!-- before -->\n\
                      > | a | b |\n\
                      > | - | - |\n\
                      > outro <!-- after -->\n";
            let p = prepare(md, Path::new("/d"));
            assert!(
                !p.markdown.contains("<!--"),
                "every raw prose path must strip comments: {:?}",
                p.markdown
            );
            assert!(
                p.paragraphs.values().all(|s| !s.contains("<!--")),
                "a claimed pipe paragraph must not keep a comment: {:?}",
                p.paragraphs
            );
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s.contains("Use a | b syntax")),
                "{:?}",
                p.paragraphs
            );
            assert!(p.markdown.contains("outro"), "{:?}", p.markdown);
        }

        #[test]
        fn paragraph_starting_with_inline_html_is_one_block() {
            let p = prepare("<b>bold</b> first line\nsecond line\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.markdown);
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s == "<b>bold</b> first line\nsecond line"),
                "{:?}",
                p.paragraphs
            );
        }

        #[test]
        fn leading_one_space_paragraph_is_one_block() {
            let p = prepare(" first line\nsecond line\nthird line\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.markdown);
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s == "first line\nsecond line\nthird line"),
                "{:?}",
                p.paragraphs
            );
            let p = prepare("#hashtag is a thing\nand more text\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.markdown);
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s == "#hashtag is a thing\nand more text"),
                "{:?}",
                p.paragraphs
            );
        }

        #[test]
        fn one_cell_delimiter_row_does_not_claim_a_paragraph_line() {
            // `take_table` rejects these pairs (the delimiter row does not match
            // the header), so the look-ahead must not split the paragraph (F-02).
            let p = prepare("alpha\nA | B\n---\n", Path::new("/d"));
            assert!(
                !p.paragraphs.values().any(|s| s == "alpha"),
                "the run was split before the heading: {:?}",
                p.paragraphs
            );
            let p = prepare("alpha\nsee table | below\n:-:\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.paragraphs);
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s == "alpha\nsee table | below\n:-:"),
                "{:?}",
                p.paragraphs
            );
        }

        #[test]
        fn interior_pipe_line_stays_in_one_paragraph() {
            let p = prepare("alpha\nbeta | gamma\ndelta\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.markdown);
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s == "alpha\nbeta | gamma\ndelta"),
                "{:?}",
                p.paragraphs
            );
            // A real table directly after a paragraph still wins both lines.
            let p = prepare("intro\n| a | b |\n|---|---|\n| 1 | 2 |\n", Path::new("/d"));
            assert_eq!(p.tables.len(), 1, "{:?}", p.markdown);
            assert!(
                p.paragraphs.values().any(|s| s == "intro"),
                "{:?}",
                p.paragraphs
            );
        }

        #[test]
        fn html_comments_are_stripped_from_list_fallbacks() {
            let md = "- see ![a](./pics/x.png) <!-- hidden -->\n\n\
                      - use <span>x</span> <!-- hidden -->\n";
            let p = prepare(md, Path::new("/d"));
            assert!(!p.markdown.contains("<!--"), "{:?}", p.markdown);
            assert!(p.markdown.contains("see "), "{:?}", p.markdown);
            assert!(p.markdown.contains("<span>x</span>"), "{:?}", p.markdown);
        }

        #[test]
        fn code_comments_survive_pipe_prose_and_quoted_fences() {
            let md = "Use a | `<!-- kept -->` syntax\n\n\
                      > # Title\n\
                      > ```\n\
                      > <!-- fenced -->\n\
                      > ```\n";
            let p = prepare(md, Path::new("/d"));
            let prose: String = p.paragraphs.values().cloned().collect();
            assert!(
                p.markdown.matches("<!--").count() + prose.matches("<!--").count() == 2,
                "inline code and fenced code keep their comments: {:?} / {:?}",
                p.markdown,
                p.paragraphs
            );
        }

        #[test]
        fn bare_cr_breaks_the_line() {
            let md = "T-HO-021: Bare CR line\rsecond bare CR line\r\r\nT-HO-022: next paragraph\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 2, "{:?}", p.paragraphs);
            let first = p
                .paragraphs
                .values()
                .find(|s| s.contains("T-HO-021"))
                .expect("first paragraph");
            assert_eq!(first, "T-HO-021: Bare CR line\nsecond bare CR line");
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s == "T-HO-022: next paragraph"),
                "{:?}",
                p.paragraphs
            );
        }

        #[test]
        fn four_space_indent_is_not_a_continuation() {
            let md = "Hello world\n    code\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1);
            assert_eq!(p.paragraphs.values().next().unwrap(), "Hello world");
            assert!(p.markdown.contains("    code"));
        }
    }

    mod headings {
        use super::super::*;
        use super::prose_text;

        fn only(p: &Prepared) -> &HeadingSpec {
            assert_eq!(p.headings.len(), 1, "{:?}", p.headings);
            p.headings.values().next().unwrap()
        }

        #[test]
        fn atx_levels_one_to_six() {
            let md = "# h1\n\n## h2\n\n### h3\n\n#### h4\n\n##### h5\n\n###### h6\n";
            let p = prepare(md, Path::new("/d"));
            let mut levels: Vec<(u8, String)> = p
                .headings
                .values()
                .map(|h| (h.level, h.text.clone()))
                .collect();
            levels.sort();
            assert_eq!(
                levels,
                vec![
                    (1, "h1".to_string()),
                    (2, "h2".to_string()),
                    (3, "h3".to_string()),
                    (4, "h4".to_string()),
                    (5, "h5".to_string()),
                    (6, "h6".to_string()),
                ]
            );
            for h in p.headings.values() {
                assert!(p
                    .markdown
                    .contains(&format!("<mdheading id=\"{}\">\n\n", h.id)));
            }
            assert!(!p.markdown.contains("# h1"));
        }

        #[test]
        fn atx_text_drops_closing_hashes_and_markers() {
            assert_eq!(atx_heading("# Title ###"), Some((1, "Title")));
            assert_eq!(atx_heading("### foo#bar"), Some((3, "foo#bar")));
            assert_eq!(atx_heading("  # indented"), Some((1, "indented")));
            assert_eq!(atx_heading("#no-space"), None);
            assert_eq!(atx_heading("####### seven"), None);
        }

        #[test]
        fn setext_equals_is_level_one_and_dash_level_two() {
            let p = prepare("Title\n===\n\nSub\n---\n", Path::new("/d"));
            let mut levels: Vec<(u8, String)> = p
                .headings
                .values()
                .map(|h| (h.level, h.text.clone()))
                .collect();
            levels.sort();
            assert_eq!(
                levels,
                vec![(1, "Title".to_string()), (2, "Sub".to_string())]
            );
            assert!(p.paragraphs.is_empty());
            assert!(!p.markdown.contains("==="));
        }

        #[test]
        fn multiline_setext_title_joins_with_a_space() {
            let p = prepare("Long\nTitle\n===\n", Path::new("/d"));
            assert_eq!(only(&p).text, "Long Title");
        }

        #[test]
        fn heading_at_document_start_has_no_top_gap() {
            let p = prepare("# Title\n\nbody\n", Path::new("/d"));
            let h = only(&p);
            assert!(!h.space_before);
            assert!(h.space_after);
            assert!(p.markdown.starts_with("<mdheading"));
        }

        #[test]
        fn heading_at_eof_has_no_bottom_gap() {
            for md in ["body\n\n## Last", "body\n\n## Last\n\n"] {
                let p = prepare(md, Path::new("/d"));
                let h = only_final(&p);
                assert!(h.space_before, "{md:?}");
                assert!(!h.space_after, "{md:?}");
            }
        }

        fn only_final(p: &Prepared) -> &HeadingSpec {
            p.headings.values().find(|h| h.text == "Last").unwrap()
        }

        #[test]
        fn heading_between_paragraphs_gets_gaps_on_both_sides() {
            let p = prepare("before\n\n# Title\n\nafter\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 2);
            let h = only(&p);
            assert!(h.space_before);
            assert!(h.space_after);
        }

        #[test]
        fn consecutive_headings_keep_both_gaps() {
            let p = prepare("# A\n# B\n", Path::new("/d"));
            let a = p.headings.values().find(|h| h.text == "A").unwrap();
            let b = p.headings.values().find(|h| h.text == "B").unwrap();
            assert!(a.space_after);
            assert!(b.space_before);
        }

        #[test]
        fn setext_heading_at_document_start_has_no_top_gap() {
            let p = prepare("Title\n===\n\nbody\n", Path::new("/d"));
            let h = only(&p);
            assert!(!h.space_before);
            assert!(h.space_after);
            assert!(p.markdown.starts_with("<mdheading"));
        }

        #[test]
        fn thematic_break_is_not_a_heading() {
            let p = prepare("body\n\n---\n", Path::new("/d"));
            assert!(p.headings.is_empty());
            assert!(p.markdown.contains("---"));
        }

        #[test]
        fn indented_atx_heading_becomes_a_heading() {
            let p = prepare("before\n\n  ## indented\n\nafter\n", Path::new("/d"));
            assert_eq!(only(&p).level, 2);
            assert_eq!(only(&p).text, "indented");
        }

        #[test]
        fn four_space_indented_heading_stays_code() {
            let p = prepare("before\n\n    ## code\n\nafter\n", Path::new("/d"));
            assert!(p.headings.is_empty());
            assert!(p.markdown.contains("    ## code"));
        }

        #[test]
        fn four_space_indented_dash_stays_a_paragraph() {
            let p = prepare("text\n    ---\n", Path::new("/d"));
            assert!(p.headings.is_empty(), "{:?}", p.headings);
            assert!(p.paragraphs.values().any(|s| s == "text"));
            assert!(p.markdown.contains("    ---"), "{:?}", p.markdown);
        }

        #[test]
        fn four_space_indented_equals_stays_a_paragraph() {
            let p = prepare("text\n    ===\n", Path::new("/d"));
            assert!(p.headings.is_empty(), "{:?}", p.headings);
            assert!(p.paragraphs.values().any(|s| s == "text"));
            assert!(p.markdown.contains("    ==="), "{:?}", p.markdown);
        }

        #[test]
        fn raw_html_block_keeps_hash_line_literal() {
            let p = prepare("<div>\n# not a heading\n</div>\n", Path::new("/d"));
            assert!(p.headings.is_empty());
            assert!(p.paragraphs.values().any(|s| s.contains("# not a heading")));
        }

        #[test]
        fn raw_html_block_keeps_and_escapes_its_text() {
            let p = prepare(
                "<div align=\"center\">\n  <strong>Centered bold in div</strong><br>\n  <em>emphasis</em> and <mark>mark</mark> and <abbr title=\"HyperText Markup Language\">HTML</abbr>\n</div>\n",
                Path::new("/d"),
            );
            let prose = prose_text(&p);
            for needle in ["Centered bold in div", "emphasis", "mark", "HTML"] {
                assert!(prose.contains(needle), "missing {needle:?} in {prose:?}");
            }
            assert!(!prose.contains("<div"), "{prose:?}");
            assert!(!prose.contains("<strong>"), "{prose:?}");
        }

        #[test]
        fn raw_html_details_summary_keeps_the_summary_text() {
            let p = prepare(
                "<details open>\n<summary><b>Open by default</b></summary>\n\nbody\n\n</details>\n",
                Path::new("/d"),
            );
            let prose = prose_text(&p);
            assert!(prose.contains("Open by default"), "{prose:?}");
        }

        #[test]
        fn raw_html_markdown_inside_a_div_stays_literal() {
            let p = prepare(
                "<div>\n**No blank line: should remain literal asterisks**\n</div>\n",
                Path::new("/d"),
            );
            let prose = prose_text(&p);
            assert!(
                prose.contains("\\*\\*No blank line: should remain literal asterisks\\*\\*"),
                "Markdown must stay escaped: {prose:?}"
            );
            let runs = crate::justify::parse_inline(&prose);
            assert!(
                runs.iter()
                    .all(|r| matches!(r.kind, crate::justify::RunKind::Text)),
                "no emphasis run may come back: {runs:?}"
            );
        }

        #[test]
        fn raw_html_adjacent_cells_and_paragraphs_stay_separated() {
            let p = prepare(
                "<table>\n<tr><td>H1</td><td>Cell</td></tr>\n</table>\n",
                Path::new("/d"),
            );
            let prose = prose_text(&p);
            assert!(prose.contains("H1\nCell"), "cells ran together: {prose:?}");

            let p = prepare("<p>one</p><p>two</p>\n", Path::new("/d"));
            let prose = prose_text(&p);
            assert!(
                prose.contains("one\ntwo"),
                "paragraphs ran together: {prose:?}"
            );
        }

        #[test]
        fn raw_html_block_drops_dangerous_content() {
            for md in [
                "<script>window.__xss_script = 1</script>\n",
                "<style>body { background: red !important; }</style>\n",
                "<iframe src=\"javascript:x\">iframe text</iframe>\n",
                "<object data=\"javascript:x\">object text</object>\n",
                "<embed src=\"javascript:x\">embed text</embed>\n",
                "<math><mtext>math text</mtext></math>\n",
                "<noscript>noscript text</noscript>\n",
                "<!-- secret comment -->\n",
                "<![CDATA[ cdata text ]]>\n",
                "<?php echo \"processing instruction\"; ?>\n",
                "<!DOCTYPE html>\n",
                "<div class=\"never-closed\"\n<!-- unclosed comment? no, closed -->\n<![CDATA[ cdata block ]]>\n<?php echo \"processing instruction\"; ?>\n<!DOCTYPE html>\n",
            ] {
                let p = prepare(md, Path::new("/d"));
                let prose = prose_text(&p);
                for needle in [
                    "__xss_script",
                    "background: red",
                    "iframe text",
                    "object text",
                    "embed text",
                    "math text",
                    "noscript text",
                    "secret comment",
                    "cdata",
                    "processing instruction",
                    "DOCTYPE",
                ] {
                    assert!(!prose.contains(needle), "{md:?} leaked {needle:?}: {prose:?}");
                }
            }
        }

        #[test]
        fn heading_inside_a_fence_is_untouched() {
            let p = prepare("```\n# not a heading\n```\n", Path::new("/d"));
            assert!(p.headings.is_empty());
            assert!(p.code.values().any(|c| c.text == "# not a heading"));
        }

        #[test]
        fn headings_in_quotes_lists_and_indented_code_are_untouched() {
            let p = prepare("> # q\n\n- # item\n\n    # code\n", Path::new("/d"));
            assert!(p.headings.is_empty());
            assert!(p.markdown.contains("> # q"));
            assert!(p.markdown.contains("    # code"));
            assert_eq!(p.lists.values().next().unwrap().items[0].text, "# item");
        }

        #[test]
        fn heading_id_is_stable_and_content_sensitive() {
            assert_eq!(heading_id(1, "x", 0), heading_id(1, "x", 0));
            assert_ne!(heading_id(1, "x", 0), heading_id(2, "x", 0));
            assert_ne!(heading_id(1, "x", 0), heading_id(1, "y", 0));
            assert_ne!(heading_id(1, "x", 0), heading_id(1, "x", 1));
            assert_eq!(heading_id(1, "x", 0).len(), 16);
        }

        /// Heading ids in placeholder order (the map itself is unordered).
        fn ids_in_order(markdown: &str) -> Vec<String> {
            let mut ids = Vec::new();
            let mut rest = markdown;
            while let Some(k) = rest.find("<mdheading id=\"") {
                rest = &rest[k + "<mdheading id=\"".len()..];
                let end = rest.find('"').unwrap();
                ids.push(rest[..end].to_string());
            }
            ids
        }

        #[test]
        fn repeated_heading_at_start_keeps_both_gap_flags() {
            let p = prepare("# A\n\nbody\n\n# A", Path::new("/d"));
            assert_eq!(p.headings.len(), 2, "{:?}", p.headings);
            let ids = ids_in_order(&p.markdown);
            assert_eq!(ids.len(), 2);
            assert_ne!(ids[0], ids[1]);
            let first = &p.headings[&ids[0]];
            let second = &p.headings[&ids[1]];
            // Document start: no top gap. The second occurrence is not the
            // first's overwritten record.
            assert!(!first.space_before);
            assert!(first.space_after);
            assert!(second.space_before);
            assert!(!second.space_after);
        }

        #[test]
        fn repeated_heading_keeps_first_space_after() {
            let p = prepare("body\n\n# A\n\n# A", Path::new("/d"));
            let ids = ids_in_order(&p.markdown);
            assert_eq!(ids.len(), 2);
            assert_ne!(ids[0], ids[1]);
            assert!(p.headings[&ids[0]].space_after);
            assert!(!p.headings[&ids[1]].space_after);
        }

        #[test]
        fn crlf_heading_text_has_no_carriage_returns() {
            let p = prepare("Title\r\n===\r\n", Path::new("/d"));
            let h = only(&p);
            assert_eq!(h.text, "Title");
            assert!(!h.text.contains('\r'));
        }
    }

    mod links {
        use super::super::*;
        use super::prose_text;

        #[test]
        fn reference_links_resolve_and_definitions_disappear() {
            let md = "[full][r], [r], [collapsed][] and `[r]`\n\n[r]: https://example.com \"t\"\n[collapsed]: https://example.com/c\n";
            let p = prepare(md, Path::new("/d"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(out.contains("[full](https://example.com)"), "{out}");
            assert!(out.contains("[r](https://example.com)"), "{out}");
            assert!(out.contains("[collapsed](https://example.com/c)"), "{out}");
            assert!(out.contains("`[r]`"), "code span untouched: {out}");
            assert!(!p.markdown.contains("[r]:"), "{:?}", p.markdown);
        }

        #[test]
        fn mermaid_inside_a_blockquote_is_extracted() {
            let md = "> ```mermaid\n> graph TD; A-->B;\n> ```\n\nafter\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.diagrams.len(), 1, "{:?}", p.markdown);
            assert!(p.diagrams.values().any(|s| s.contains("graph TD; A-->B;")));
            assert!(!p.markdown.contains("```mermaid"));
            assert!(p.markdown.contains("<mdpara"), "{:?}", p.markdown);
        }

        #[test]
        fn reference_images_resolve() {
            let md = "![alt][img]\n\n[img]: pic.png\n";
            let p = prepare(md, Path::new("/d"));
            let spec = p.images.values().next().expect("reference image extracted");
            assert_eq!(spec.src, "/d/pic.png");
            assert_eq!(spec.alt, "alt");
        }

        #[test]
        fn bare_urls_and_emails_are_linkified() {
            let md = "see https://x.test/p. and www.example.com, mail a@b.co now\n";
            let p = prepare(md, Path::new("/d"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(
                out.contains("[https://x.test/p](https://x.test/p)"),
                "{out}"
            );
            assert!(
                out.contains("[www.example.com](https://www.example.com)"),
                "{out}"
            );
            assert!(out.contains("[a@b.co](mailto:a@b.co)"), "{out}");
        }

        #[test]
        fn email_autolinks_trim_sentence_punctuation() {
            let md = "mail a@b.co. and c@d.co, done\n";
            let p = prepare(md, Path::new("/d"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(out.contains("[a@b.co](mailto:a@b.co)."), "{out}");
            assert!(out.contains("[c@d.co](mailto:c@d.co),"), "{out}");
        }

        #[test]
        fn definitions_need_a_block_start_and_may_follow_each_other() {
            // Line 0 is a block start; the second definition follows the first.
            let p = prepare(
                "[a]: https://a\n[b]: https://b\n\nuse [a] and [b]\n",
                Path::new("/d"),
            );
            let out = p.paragraphs.values().next().unwrap();
            assert_eq!(out, "use [a](https://a) and [b](https://b)");
            assert!(!p.markdown.contains("[a]:"), "{:?}", p.markdown);

            // A definition-looking line that continues a paragraph is text.
            let p = prepare("text\n[r]: note\n", Path::new("/d"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(out.contains("[r]: note"), "{out}");
        }

        #[test]
        fn footnote_definitions_are_not_code() {
            let md = "first[^1] and second[^long].\n\n[^1]: Simple footnote.\n[^long]: Footnote with multiple blocks.\n\n    Indented continuation paragraph.\n";
            let p = prepare(md, Path::new("/d"));
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s.contains("Simple footnote.")),
                "definition text must stay visible: {:?}",
                p.markdown
            );
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s.contains("Footnote with multiple blocks.")),
                "second definition text must stay visible: {:?}",
                p.markdown
            );
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s.contains("Indented continuation paragraph.")),
                "the definition's continuation must not be dropped: {:?}",
                p.markdown
            );
        }

        #[test]
        fn footnote_definition_with_fenced_continuation_renders_as_prose() {
            let md = "first[^1], second[^long].\n\n[^1]: Simple footnote.\n[^long]: Footnote with multiple blocks.\n\n    Indented continuation paragraph.\n\n    ```js\n    console.log(\"code in footnote\");\n    ```\n";
            let p = prepare(md, Path::new("/d"));
            let prose = prose_text(&p);
            for needle in [
                "[^1]: Simple footnote.",
                "[^long]: Footnote with multiple blocks.",
                "Indented continuation paragraph.",
                "console.log(\"code in footnote\");",
            ] {
                assert!(prose.contains(needle), "missing {needle:?} in {prose:?}");
            }
            assert!(
                !p.markdown.contains("    ```js") && !p.markdown.contains("\n```js"),
                "definition must not reach the library as a fence: {:?}",
                p.markdown
            );
        }

        #[test]
        fn cyclic_footnote_markers_stay_inert() {
            let md = "a[^x] b[^y]\n\n[^x]: see [^y]\n[^y]: see [^x]\n";
            let p = prepare(md, Path::new("/d"));
            assert!(p.paragraphs.values().any(|s| s.contains("[^x]")));
            assert!(p.paragraphs.values().any(|s| s.contains("[^y]")));
        }

        #[test]
        fn code_spans_skip_reference_and_autolink_rewriting() {
            let md = "see ``[r] https://x.test`` and [r]\n\n[r]: https://example.com\n";
            let p = prepare(md, Path::new("/d"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(out.contains("``[r] https://x.test``"), "{out}");
            assert!(out.contains("[r](https://example.com)"), "{out}");
        }

        #[test]
        fn angle_bracket_prose_does_not_hide_later_autolinks() {
            // `a < b` is prose, not a tag: the URL inside the span must link.
            let p = prepare(
                "values < 10 and see https://x.test > here\n",
                Path::new("/d"),
            );
            let out = p.paragraphs.values().next().unwrap();
            assert!(out.contains("[https://x.test](https://x.test)"), "{out}");
        }

        #[test]
        fn inline_html_attribute_urls_stay_verbatim() {
            let md = "before <a href=\"https://x.test\">x</a> after\n";
            let out = prepare(md, Path::new("/d"))
                .paragraphs
                .into_values()
                .next()
                .unwrap();
            assert!(out.contains("<a href=\"https://x.test\">"), "{out}");
        }

        #[test]
        fn reference_title_on_the_next_line_is_consumed() {
            let p = prepare(
                "[foo]: /url\n  \"the title\"\n\nsee [foo]\n",
                Path::new("/d"),
            );
            assert!(
                p.paragraphs.values().any(|s| s.contains("[foo](/url)")),
                "{:?}",
                p.paragraphs
            );
            assert!(
                !p.paragraphs.values().any(|s| s.contains("the title")),
                "{:?}",
                p.paragraphs
            );
            assert!(!p.markdown.contains("the title"), "{:?}", p.markdown);
            // A definition that already has a title keeps the next line.
            let p = prepare("[f]: /u \"t\"\n\"quoted prose\"\n", Path::new("/d"));
            assert!(
                p.paragraphs.values().any(|s| s.contains("quoted prose")),
                "{:?}",
                p.paragraphs
            );
        }

        #[test]
        fn autolink_after_punctuation() {
            // GFM 6.9: recognised at the beginning of a line, after whitespace,
            // or after one of `*`, `_`, `~`, `(`.
            for (md, want) in [
                (
                    "see (https://x.test) here\n",
                    "[https://x.test](https://x.test)",
                ),
                (
                    "see (www.x.test) here\n",
                    "[www.x.test](https://www.x.test)",
                ),
                ("**https://x.test**\n", "[https://x.test](https://x.test)"),
            ] {
                let p = prepare(md, Path::new("/d"));
                let src = p.paragraphs.values().next().expect("paragraph");
                assert!(src.contains(want), "{md:?} -> {src:?}");
            }
            // `:` is not a GFM delimiter, so this stays literal text.
            let p = prepare("see:https://x.test\n", Path::new("/d"));
            let src = p.paragraphs.values().next().expect("paragraph");
            assert_eq!(src, "see:https://x.test");
        }

        #[test]
        fn angle_reference_destination_keeps_its_brackets() {
            let p = prepare("[bar]: <my file.md>\n\nsee [bar]\n", Path::new("/d"));
            let src = p.paragraphs.values().next().expect("paragraph");
            assert!(src.contains("[bar](<my file.md>)"), "{src:?}");
            // A destination without spaces is emitted bare.
            let p = prepare("[baz]: /plain\n\nsee [baz]\n", Path::new("/d"));
            let src = p.paragraphs.values().next().expect("paragraph");
            assert!(src.contains("[baz](/plain)"), "{src:?}");
        }

        #[test]
        fn angle_reference_destination_stays_bare_when_it_holds_an_angle() {
            // A bare destination may contain `<`/`>`; angle-bracketing it makes
            // pulldown stop at the first `>` and spill the rest as text (F-01).
            let p = prepare("[b]: a>b\n\nsee [b]\n", Path::new("/d"));
            let src = p.paragraphs.values().next().expect("paragraph");
            assert!(src.contains("[b](a>b)"), "{src:?}");
        }

        #[test]
        fn standalone_angle_autolink_stays_in_a_paragraph() {
            let p = prepare("<https://example.com>\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.markdown);
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s.contains("<https://example.com>")),
                "{:?}",
                p.paragraphs
            );
            let p = prepare("See the docs at\n<https://example.com>\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.markdown);
            assert!(
                p.paragraphs
                    .values()
                    .any(|s| s.contains("<https://example.com>")),
                "{:?}",
                p.paragraphs
            );
            let p = prepare("<mailto:test@example.com>\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.markdown);
            let p = prepare("<test@example.com>\n", Path::new("/d"));
            assert_eq!(p.paragraphs.len(), 1, "{:?}", p.markdown);
        }

        #[test]
        fn unclosed_angle_run_is_not_rescanned() {
            use std::time::{Duration, Instant};

            let refs = std::collections::HashMap::new();
            assert_eq!(expand_links("x<a<a> y", &refs), "x<a<a> y");
            // No `>` at all: every `<a` used to scan the whole tail.
            let src = format!("x{}", "<a".repeat(500_000));
            let started = Instant::now();
            let out = expand_links(&src, &refs);
            let links_elapsed = started.elapsed();
            assert_eq!(out.len(), src.len());
            let started = Instant::now();
            let slugged = slug(&src);
            let slug_elapsed = started.elapsed();
            assert!(!slugged.is_empty());
            // Generous ceiling: the cached scan is linear, the rescanning one
            // took seconds for this size on the audit machine.
            assert!(
                links_elapsed < Duration::from_secs(2),
                "expand_links rescanned the tail per `<`: {links_elapsed:?}"
            );
            assert!(
                slug_elapsed < Duration::from_secs(2),
                "slug rescanned the tail per `<`: {slug_elapsed:?}"
            );
        }
    }

    mod images {
        use super::super::*;

        #[test]
        fn rewrites_relative_images_only() {
            let md = "![a](img/x.png) ![b](/abs.png) ![c](https://h/c.png)";
            let p = prepare(md, Path::new("/docs"));
            // An image-only line is a paragraph now; its source is rewritten.
            let out = p.paragraphs.values().next().unwrap();
            assert!(out.contains("![a](file:///docs/img/x.png)"));
            // Never fetched: absolute and remote images show their alt text.
            assert!(out.contains('b'));
            assert!(out.contains('c'));
            assert!(!out.contains("https://h/c.png"));
            assert!(!out.contains("/abs.png"));
        }

        #[test]
        fn balanced_parens_and_title_in_image_targets() {
            let md = "![a](x(1).png \"caption\") ![b](a#b.png)";
            let p = prepare(md, Path::new("/docs"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(out.contains("![a](file:///docs/x(1).png)"));
            assert!(out.contains("![b](file:///docs/a#b.png)"));
        }

        #[test]
        fn fragment_and_query_in_image_targets_do_not_break_the_image() {
            let md = "![a](pics/x.png#frag) ![b](pics/y.png?raw=1)\n";
            let p = prepare(md, Path::new("/docs"));
            let out = p.paragraphs.values().next().unwrap();
            assert!(
                out.contains("![a](file:///docs/pics/x.png#frag)"),
                "{out:?}"
            );
            assert!(
                out.contains("![b](file:///docs/pics/y.png?raw=1)"),
                "{out:?}"
            );
        }

        #[test]
        fn image_syntax_inside_inline_code_is_left_verbatim() {
            let md = "use `![x](a.png)` literally\n";
            let p = prepare(md, Path::new("/docs"));
            let out = p.paragraphs.values().next().unwrap();
            assert_eq!(out, "use `![x](a.png)` literally");
        }
    }

    mod local_images {
        use super::super::*;

        #[test]
        fn standalone_local_image_becomes_a_placeholder() {
            let md = "intro\n\n![the cat](pics/cat.png \"A cat\")\n\nafter\n";
            let p = prepare(md, Path::new("/docs"));
            assert_eq!(p.images.len(), 1);
            let spec = p.images.values().next().unwrap();
            assert_eq!(spec.src, "/docs/pics/cat.png");
            assert_eq!(spec.alt, "the cat");
            let id = image_id_with_title("/docs/pics/cat.png", "the cat", "A cat");
            assert!(p.markdown.contains(&format!("<mdimg id=\"{id}\">\n\n")));
            assert!(!p.markdown.contains("![the cat]"));
            assert!(p.paragraphs.values().any(|s| s == "intro"));
            assert!(p.paragraphs.values().any(|s| s == "after"));
        }

        #[test]
        fn inline_images_stay_on_the_library_path() {
            let md = "before ![x](a.png) after\n";
            let p = prepare(md, Path::new("/docs"));
            assert!(p.images.is_empty());
            let source = p.paragraphs.values().next().unwrap();
            assert!(source.contains("![x](file:///docs/a.png)"));
            assert!(source.contains("before"));
        }

        #[test]
        fn remote_data_and_absolute_images_show_alt_text() {
            for target in [
                "https://example.com/x.png",
                "http://example.com/x.png",
                "data:image/png;base64,AAAA",
                "/abs/x.png",
            ] {
                let md = format!("![x]({target})\n");
                let p = prepare(&md, Path::new("/docs"));
                assert!(p.images.is_empty(), "{target} is never fetched");
                assert!(
                    p.paragraphs.values().all(|s| !s.contains(target)),
                    "{target} target must not be rendered"
                );
                assert!(
                    p.paragraphs.values().any(|s| s.contains('x')),
                    "{target} must show its alt text"
                );
            }
        }

        #[test]
        fn title_is_stripped_and_alt_is_captured() {
            let p = prepare("![a *b*](x.png \"title here\")\n", Path::new("/d"));
            let spec = p.images.values().next().unwrap();
            assert_eq!(spec.src, "/d/x.png");
            assert_eq!(spec.alt, "a *b*");
            assert_eq!(spec.title, "title here");
        }

        #[test]
        fn single_quoted_title_parses_and_titleless_is_empty() {
            let p = prepare("![x](a.png 'quoted')\n", Path::new("/d"));
            let spec = p.images.values().next().unwrap();
            assert_eq!(spec.title, "quoted");
            let p = prepare("![x](a.png)\n", Path::new("/d"));
            let spec = p.images.values().next().unwrap();
            assert_eq!(spec.title, "");
        }

        #[test]
        fn images_differing_only_in_title_both_survive() {
            let md = "![same](a.png \"first\")\n\n![same](a.png \"second\")\n";
            let p = prepare(md, Path::new("/d"));
            assert_eq!(p.images.len(), 2);
            let mut titles: Vec<&str> = p.images.values().map(|s| s.title.as_str()).collect();
            titles.sort_unstable();
            assert_eq!(titles, ["first", "second"]);
        }

        #[test]
        fn image_id_is_stable_and_content_sensitive() {
            assert_eq!(image_id("/d/a.png", "x"), image_id("/d/a.png", "x"));
            assert_ne!(image_id("/d/a.png", "x"), image_id("/d/a.png", "y"));
            assert_ne!(image_id("/d/a.png", "x"), image_id("/d/b.png", "x"));
            assert_eq!(image_id("/d/a.png", "x").len(), 16);
        }

        #[test]
        fn crlf_and_surrounding_whitespace_extract() {
            let md = "text\r\n\r\n  ![alt](pic.png)  \r\n\r\nmore\r\n";
            let p = prepare(md, Path::new("/docs"));
            assert_eq!(p.images.len(), 1);
            let spec = p.images.values().next().unwrap();
            assert_eq!(spec.src, "/docs/pic.png");
            assert_eq!(spec.alt, "alt");
            assert!(p.markdown.contains("<mdimg id="));
        }

        #[test]
        fn image_inside_list_table_or_quote_is_untouched() {
            let md = "- ![x](a.png)\n\n> ![q](b.png)\n\n| i |\n|---|\n| ![t](c.png) |\n";
            let p = prepare(md, Path::new("/docs"));
            assert!(p.images.is_empty());
        }

        #[test]
        fn four_space_indented_image_is_code_not_an_image() {
            let p = prepare("    ![x](a.png)\n", Path::new("/docs"));
            assert!(p.images.is_empty());
            assert!(p.markdown.contains("    ![x](file:///docs/a.png)"));
        }

        #[test]
        fn tab_indented_image_stays_on_the_library_path() {
            let p = prepare("\t![x](a.png)\n", Path::new("/docs"));
            assert!(p.images.is_empty());
            assert!(p.markdown.contains("\t![x](file:///docs/a.png)"));
        }

        #[test]
        fn angle_bracket_destination_keeps_its_spaces() {
            let md = "![x](<a b.png> \"title\")\n";
            let p = prepare(md, Path::new("/docs"));
            let spec = p.images.values().next().unwrap();
            assert_eq!(spec.src, "/docs/a b.png");
            assert_eq!(spec.alt, "x");
            assert_eq!(spec.title, "title");
            assert!(p.markdown.contains("<mdimg id="));
        }

        #[test]
        fn inline_angle_bracket_destination_is_rewritten_not_truncated() {
            let md = "before ![x](<a b.png>) after\n";
            let p = prepare(md, Path::new("/docs"));
            assert!(p.images.is_empty());
            let source = p.paragraphs.values().next().unwrap();
            assert!(source.contains("![x](<file:///docs/a b.png>)"));
        }
    }

    mod read {
        use super::super::*;

        #[test]
        fn read_doc_missing_file_message_is_unchanged() {
            let path = Path::new("/nope/missing.md");
            let io = std::fs::read(path).unwrap_err();
            let err = read_doc(path).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("cannot read {}: {io}", path.display())
            );
        }

        #[test]
        fn read_doc_invalid_utf8_message_is_unchanged() {
            let path =
                std::env::temp_dir().join(format!("jiaoren-bad-utf8-{}.md", std::process::id()));
            std::fs::write(&path, [0xff, 0xfe]).unwrap();
            let err = read_doc(&path).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("{} is not valid UTF-8", path.display())
            );
            let _ = std::fs::remove_file(&path);
        }

        #[test]
        fn oversized_document_is_rejected_before_reading() {
            let path =
                std::env::temp_dir().join(format!("jiaoren-too-big-{}.md", std::process::id()));
            // Sparse file: the length is a lie, which is exactly what the
            // metadata check is for — nothing is ever allocated.
            let file = std::fs::File::create(&path).unwrap();
            file.set_len(MAX_DOC_BYTES + 1).unwrap();
            drop(file);
            let err = read_doc(&path).unwrap_err();
            assert!(matches!(err, DocError::TooLarge { .. }), "{err:?}");
            assert!(
                err.to_string().contains(&MAX_DOC_BYTES.to_string()),
                "{err}"
            );
            let _ = std::fs::remove_file(&path);
        }

        #[test]
        fn document_at_the_limit_still_opens() {
            let path =
                std::env::temp_dir().join(format!("jiaoren-at-limit-{}.md", std::process::id()));
            // Sparse file of exactly the limit: nothing is written to disk, and
            // the boundary (`>` vs `>=`) is what the read actually exercises.
            let file = std::fs::File::create(&path).unwrap();
            file.set_len(MAX_DOC_BYTES).unwrap();
            drop(file);
            let text = read_doc(&path).unwrap();
            let _ = std::fs::remove_file(&path);
            assert_eq!(text.len() as u64, MAX_DOC_BYTES);
        }

        #[cfg(unix)]
        #[test]
        fn fifo_document_is_rejected_instead_of_blocking() {
            let dir = std::env::temp_dir().join(format!("jiaoren-fifo-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let fifo = dir.join("pipe.md");
            // Unix only: a missing `mkfifo` is a broken environment, not a skip.
            // Passing here without asserting would hide the guard this covers.
            let status = std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .expect("mkfifo is required to create the FIFO under test");
            assert!(
                status.success(),
                "mkfifo failed to create the FIFO under test"
            );
            let err = read_doc(&fifo).unwrap_err();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(
                err.to_string().contains("not a regular file"),
                "FIFO must be rejected before opening it: {err}"
            );
        }
    }
}

#[cfg(test)]
mod audit_regressions {
    use super::tests::prose_text;
    use super::{prepare, quote_id, read_doc, QuoteSpec};
    use std::path::Path;

    #[test]
    fn mermaid_after_a_plain_line_gets_a_leading_blank_line() {
        // A `|` line is emitted verbatim, so `out` ends with one `\n`; without
        // the extra blank line pulldown-cmark inlines the tag instead of making
        // an HTML block, and the diagram disappears.
        let p = prepare("a | b\n```mermaid\ngraph TD;\n```\n", Path::new("/d"));
        assert!(p.markdown.contains("\n\n<mermaid id="), "{:?}", p.markdown);
    }

    #[test]
    fn indented_reference_like_line_is_kept_as_content() {
        // Four spaces is an indented code block, not a link definition.
        let p = prepare("    [note]: see docs\n", Path::new("/d"));
        assert!(p.markdown.contains("[note]: see docs"), "{:?}", p.markdown);
    }

    #[test]
    fn conformance_fixture_raw_html_and_footnotes_keep_their_text() {
        let md = include_str!("../docs/audit/audit-01-conformance.md");
        let p = prepare(md, Path::new("/d"));
        let prose = prose_text(&p);
        for needle in [
            "Centered bold in div",               // T-CM-090
            "No blank line",                      // T-CM-091
            "Open by default",                    // T-CM-092
            "H1",                                 // T-CM-093
            "Indented continuation paragraph.",   // T-GF-011
            "console.log(\"code in footnote\");", // T-GF-011
        ] {
            assert!(prose.contains(needle), "missing {needle:?}");
        }
        for needle in [
            "__xss_script", // T-SC-001
            "__xss_iframe", // T-SC-007
            "__xss_object",
            "__xss_embed",
            "background: red", // T-SC-007 <style>
        ] {
            assert!(!prose.contains(needle), "leaked {needle:?}");
        }
    }

    #[test]
    fn read_doc_strips_the_utf8_bom() {
        let path = std::env::temp_dir().join(format!("jiaoren-bom-{}.md", std::process::id()));
        std::fs::write(&path, "\u{feff}# Title\n").unwrap();
        let text = read_doc(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(text, "# Title\n");
    }

    #[test]
    fn three_tildes_are_not_strikethrough() {
        let line =
            "T-GF-010: ~~one tilde~~ and ~~~three tildes inline~~~ (spec: only 1 or 2 tildes).";
        let p = prepare(line, std::path::Path::new("/d"));
        let prose = p.paragraphs.values().next().expect("paragraph");
        let runs = crate::justify::parse_inline(prose);
        assert!(
            runs.iter()
                .all(|run| !matches!(run.kind, crate::justify::RunKind::Strike)
                    || !run.text.contains("three")),
            "{runs:?}"
        );
        let visible: String = runs.iter().map(|run| run.text.as_str()).collect();
        assert!(visible.contains("~~~three tildes inline~~~"), "{visible:?}");
    }

    #[test]
    fn single_tilde_is_not_strikethrough() {
        let line = "T-GF-010: a ~single tilde~ stays literal; ~~two~~ strike.";
        let p = prepare(line, std::path::Path::new("/d"));
        let prose = p.paragraphs.values().next().expect("paragraph");
        let runs = crate::justify::parse_inline(prose);
        assert!(
            runs.iter()
                .all(|run| !matches!(run.kind, crate::justify::RunKind::Strike)
                    || !run.text.contains("single")),
            "{runs:?}"
        );
        let visible: String = runs.iter().map(|run| run.text.as_str()).collect();
        assert!(visible.contains("~single tilde~"), "{visible:?}");
        assert!(
            runs.iter()
                .any(|run| matches!(run.kind, crate::justify::RunKind::Strike)
                    && run.text == "two"),
            "{runs:?}"
        );
    }

    #[test]
    fn quote_ids_distinguish_depths_above_nine() {
        let one = QuoteSpec {
            lines: vec![(1, "same".to_string())],
        };
        let eleven = QuoteSpec {
            lines: vec![(11, "same".to_string())],
        };
        assert_ne!(quote_id(&one), quote_id(&eleven));
    }
}
