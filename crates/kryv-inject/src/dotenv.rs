//! Dotenv parser that keeps the original text, so that editing a value changes nothing else.
//!
//! Accepted syntax, one assignment per line:
//!
//! - `KEY=value`, optionally indented or after `export`. Keys use letters, digits, `_`, `.`, `-`.
//! - Unquoted values end at the line end or at a `#` preceded by a space, and are trimmed.
//! - `'single'` and `` `backtick` `` values are literal and may span lines.
//! - `"double"` values may span lines and understand `\n`, `\r`, `\t`, `\"`, `\\` and `\$`.
//!   Any other backslash is literal.
//! - `${OTHER}` is never expanded.
//!
//! Anything else is an error, rather than a guess that could drop or alter a secret.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use crate::rules::split;
use crate::{Error, Result};

const BLANK: [char; 2] = [' ', '\t'];

/// Why a line is not valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParseErrorKind {
    /// The line is not a comment or a `KEY=value` assignment.
    ExpectedAssignment,
    /// The closing quote is missing.
    UnclosedQuote,
    /// There is something other than a comment after the closing quote.
    TextAfterQuote,
    /// The line contains a NUL character.
    Nul,
}

/// A syntax error. Reports the line but never its content, which may be a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseError {
    /// Line number, starting at 1.
    pub line: usize,
    /// What is wrong with it.
    pub kind: ParseErrorKind,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self.kind {
            ParseErrorKind::ExpectedAssignment => "expected KEY=value or a comment",
            ParseErrorKind::UnclosedQuote => "the quote is never closed",
            ParseErrorKind::TextAfterQuote => "unexpected text after the closing quote",
            ParseErrorKind::Nul => "unexpected NUL character",
        };
        write!(f, "line {}: {reason}", self.line)
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quote {
    None,
    Single,
    Double,
    Backtick,
}

/// An assignment.
#[derive(Clone)]
pub struct Entry {
    key: String,
    value: SecretString,
    line: usize,
    quote: Quote,
    /// Text up to the value: indentation, `export`, key, `=` and spaces.
    prefix: String,
    /// The value as written, with its quotes.
    raw: Zeroizing<String>,
    /// Text after the value: spaces, comment and line end. A comment may hold an old value.
    suffix: Zeroizing<String>,
}

impl Entry {
    /// Name of the variable.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Value without quotes or escapes.
    pub fn value(&self) -> &SecretString {
        &self.value
    }

    /// Line where it starts, counting from 1.
    pub fn line(&self) -> usize {
        self.line
    }
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("key", &self.key)
            .field("line", &self.line)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
enum Item {
    /// Blank lines and comments. Zeroized because a commented-out line may hold a secret.
    Other(Zeroizing<String>),
    Entry(Entry),
}

/// A key assigned more than once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    /// Name of the variable.
    pub key: String,
    /// Lines where it is assigned. The last one wins.
    pub lines: Vec<usize>,
}

/// A parsed dotenv file.
#[derive(Clone, Default)]
pub struct Document {
    items: Vec<Item>,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.entries()).finish()
    }
}

impl Document {
    /// Returns the assignments in file order, duplicates included.
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.items.iter().filter_map(|item| match item {
            Item::Entry(entry) => Some(entry),
            Item::Other(_) => None,
        })
    }

    /// Returns the assignment that defines a key, which is the last one.
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries().rev().find(|entry| entry.key == key)
    }

    /// Returns the keys that are assigned more than once, in file order.
    pub fn duplicates(&self) -> Vec<Duplicate> {
        let mut seen: Vec<Duplicate> = Vec::new();
        // A search in the list would take minutes with a hostile file of many short keys.
        let mut positions = HashMap::new();
        for entry in self.entries() {
            let at = *positions.entry(entry.key.as_str()).or_insert(seen.len());
            match seen.get_mut(at) {
                Some(found) => found.lines.push(entry.line),
                None => seen.push(Duplicate {
                    key: entry.key.clone(),
                    lines: vec![entry.line],
                }),
            }
        }
        seen.retain(|found| found.lines.len() > 1);
        seen
    }

    /// Drops every assignment that a later one overrides.
    pub fn keep_last(&mut self) {
        let mut later = HashSet::new();
        self.items.reverse();
        self.items.retain(|item| match item {
            Item::Entry(entry) => later.insert(entry.key.clone()),
            Item::Other(_) => true,
        });
        self.items.reverse();
    }

    /// Changes the value of a key, keeping its quotes if they can hold the new value. Adds it at
    /// the end, under an optional comment, if it is not there.
    pub fn set(&mut self, key: &str, value: &SecretString, comment: Option<&str>) -> Result<()> {
        let existing = self.items.iter_mut().rev().find_map(|item| match item {
            Item::Entry(entry) if entry.key == key => Some(entry),
            _ => None,
        });
        if let Some(entry) = existing {
            return assign(entry, value);
        }
        if key.is_empty() || !key.chars().all(is_key_char) {
            return Err(Error::InvalidKey(key.to_owned()));
        }
        let newline = self.newline();
        let mut entry = Entry {
            key: key.to_owned(),
            value: SecretString::default(),
            line: 0,
            quote: Quote::None,
            prefix: format!("{key}="),
            raw: Zeroizing::default(),
            suffix: newline.to_owned().into(),
        };
        if !is_plain(value.expose_secret()) {
            entry.quote = preferred_quotes(value.expose_secret())[0];
        }
        assign(&mut entry, value)?;

        let unfinished = self.items.last().is_some_and(|item| {
            let text = match item {
                Item::Other(text) => text.as_str(),
                Item::Entry(entry) => &entry.suffix,
            };
            !text.ends_with('\n') && text != BOM
        });
        if unfinished {
            self.items.push(Item::Other(newline.to_owned().into()));
        }
        for line in comment.into_iter().flat_map(str::lines) {
            let line = line.replace(|c: char| c.is_control(), " ");
            let line = format!("# {}{newline}", line.trim());
            self.items.push(Item::Other(line.into()));
        }
        self.items.push(Item::Entry(entry));
        Ok(())
    }

    /// Removes every assignment of the keys that `keep` rejects.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.items.retain(|item| match item {
            Item::Entry(entry) => keep(&entry.key),
            Item::Other(_) => true,
        });
    }

    /// Returns the text of the file. Unless something was changed, it is the original text.
    pub fn render(&self) -> SecretString {
        let parts = || {
            self.items.iter().flat_map(|item| match item {
                Item::Other(text) => [text.as_str(), "", ""],
                Item::Entry(entry) => [entry.prefix.as_str(), &entry.raw, &entry.suffix],
            })
        };
        let mut text = Zeroizing::new(String::with_capacity(parts().map(str::len).sum()));
        text.extend(parts());
        SecretString::from(text.as_str())
    }

    /// Returns the file with every value emptied: comments, order and quotes only. A commented-out
    /// line can still hold a value.
    pub fn layout(&self) -> Zeroizing<String> {
        let parts = || {
            self.items.iter().flat_map(|item| match item {
                Item::Other(text) => [text.as_str(), "", ""],
                Item::Entry(entry) => {
                    let quotes = match entry.quote {
                        Quote::None => "",
                        Quote::Single => "''",
                        Quote::Double => "\"\"",
                        Quote::Backtick => "``",
                    };
                    [entry.prefix.as_str(), quotes, &entry.suffix]
                }
            })
        };
        let mut text = Zeroizing::new(String::with_capacity(parts().map(str::len).sum()));
        text.extend(parts());
        text
    }

    fn newline(&self) -> &'static str {
        let windows = self.items.iter().any(|item| match item {
            Item::Other(text) => text.ends_with("\r\n"),
            Item::Entry(entry) => entry.suffix.ends_with("\r\n"),
        });
        if windows { "\r\n" } else { "\n" }
    }
}

const BOM: &str = "\u{feff}";

/// Parses a dotenv file.
pub fn parse(text: &str) -> std::result::Result<Document, ParseError> {
    let fail = |line, kind| Err(ParseError { line, kind });
    if let Some(at) = text.find('\0') {
        return fail(1 + count_lines(&text[..at]), ParseErrorKind::Nul);
    }
    let mut items = Vec::new();
    let mut rest = text;
    if let Some(after) = rest.strip_prefix(BOM) {
        items.push(Item::Other(BOM.to_owned().into()));
        rest = after;
    }
    let mut line = 1;
    while !rest.is_empty() {
        let end = line_end(rest);
        let content = rest[..end].trim_matches([' ', '\t', '\r', '\n']);
        let used = if content.is_empty() || content.starts_with('#') {
            items.push(Item::Other(rest[..end].to_owned().into()));
            end
        } else {
            match parse_entry(rest, line) {
                Ok((entry, used)) => {
                    items.push(Item::Entry(entry));
                    used
                }
                Err(kind) => return fail(line, kind),
            }
        };
        line += count_lines(&rest[..used]);
        rest = &rest[used..];
    }
    Ok(Document { items })
}

/// Parses the assignment at the start of `text` and returns how many bytes it takes.
fn parse_entry(text: &str, line: usize) -> std::result::Result<(Entry, usize), ParseErrorKind> {
    let (key, value_at) = parse_key(text).ok_or(ParseErrorKind::ExpectedAssignment)?;
    let rest = &text[value_at..];
    let quote = match rest.chars().next() {
        Some('\'') => Quote::Single,
        Some('"') => Quote::Double,
        Some('`') => Quote::Backtick,
        _ => Quote::None,
    };
    let raw_len = match quote {
        Quote::None => unquoted_len(rest, text[..value_at].ends_with(BLANK)),
        _ => quoted_len(rest).ok_or(ParseErrorKind::UnclosedQuote)?,
    };
    let (raw, after) = rest.split_at(raw_len);
    let suffix = &after[..line_end(after)];
    let comment = suffix.trim_matches([' ', '\t', '\r', '\n']);
    if !comment.is_empty() && !comment.starts_with('#') {
        return Err(ParseErrorKind::TextAfterQuote);
    }
    let value = match quote {
        Quote::None => SecretString::from(raw),
        Quote::Double => unescape(&raw[1..raw_len - 1]),
        Quote::Single | Quote::Backtick => SecretString::from(&raw[1..raw_len - 1]),
    };
    let entry = Entry {
        key: key.to_owned(),
        value,
        line,
        quote,
        prefix: text[..value_at].to_owned(),
        raw: raw.to_owned().into(),
        suffix: suffix.to_owned().into(),
    };
    Ok((entry, value_at + raw_len + suffix.len()))
}

/// Returns the key and the position where the value starts.
fn parse_key(text: &str) -> Option<(&str, usize)> {
    let unindented = text.trim_start_matches(BLANK);
    let after_export = unindented
        .strip_prefix("export")
        .filter(|rest| rest.starts_with(BLANK))
        .map(|rest| rest.trim_start_matches(BLANK))
        // `export = x` assigns a variable called `export`.
        .filter(|rest| !rest.starts_with('='));
    let start = after_export.unwrap_or(unindented);
    let key_len = start.find(|c| !is_key_char(c)).unwrap_or(start.len());
    let (key, rest) = start.split_at(key_len);
    let value = rest.trim_start_matches(BLANK).strip_prefix('=')?;
    let value = value.trim_start_matches(BLANK);
    (!key.is_empty()).then_some((key, text.len() - value.len()))
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')
}

fn unquoted_len(text: &str, mut after_blank: bool) -> usize {
    let line = &text[..line_end(text)];
    let comment = line.char_indices().find(|(_, c)| {
        let starts = *c == '#' && after_blank;
        after_blank = BLANK.contains(c);
        starts
    });
    let value = comment.map_or(line, |(at, _)| &line[..at]);
    value.trim_end_matches([' ', '\t', '\r', '\n']).len()
}

/// Returns the length of a quoted value with its quotes, or `None` if it is never closed.
fn quoted_len(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    let (_, quote) = chars.next()?;
    while let Some((at, c)) = chars.next() {
        if c == quote {
            return Some(at + 1);
        }
        if c == '\\' && quote == '"' {
            chars.next();
        }
    }
    None
}

fn unescape(raw: &str) -> SecretString {
    let mut value = Zeroizing::new(String::with_capacity(raw.len()));
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            value.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => value.push('\n'),
            Some('r') => value.push('\r'),
            Some('t') => value.push('\t'),
            Some(c @ ('"' | '\\' | '$')) => value.push(c),
            Some(c) => value.extend(['\\', c]),
            None => value.push('\\'),
        }
    }
    SecretString::from(value.as_str())
}

/// Replaces the value of an entry using the first quotes that can represent it.
fn assign(entry: &mut Entry, value: &SecretString) -> Result<()> {
    let text = value.expose_secret();
    if entry.value.expose_secret() == text {
        return Ok(());
    }
    let mut candidate = entry.clone();
    if candidate.suffix.starts_with('#') {
        candidate.suffix.insert(0, ' ');
    }
    // Several parsers take a lone carriage return for the end of the line, so without quotes what
    // follows it would be another variable for them.
    let is_split = entry.quote == Quote::None && text.contains('\r');
    let current = (!is_split).then_some(entry.quote);
    for quote in current.into_iter().chain(preferred_quotes(text)) {
        candidate.quote = quote;
        candidate.raw = write_value(text, quote);
        // Parsing it back is the only check that cannot disagree with the parser.
        let line = Document {
            items: vec![Item::Entry(candidate.clone())],
        };
        if let Ok(parsed) = parse(line.render().expose_secret())
            && let [Item::Entry(read)] = parsed.items.as_slice()
            && read.key == entry.key
            && read.value.expose_secret() == text
        {
            candidate.value = value.clone();
            *entry = candidate;
            return Ok(());
        }
    }
    Err(Error::InvalidValue(entry.key.clone()))
}

fn write_value(value: &str, quote: Quote) -> Zeroizing<String> {
    let quote = match quote {
        Quote::None => return value.to_owned().into(),
        Quote::Single => '\'',
        Quote::Double => '"',
        Quote::Backtick => '`',
    };
    // Enough for a value in which every character is escaped.
    let mut raw = Zeroizing::new(String::with_capacity(2 * value.len() + 2));
    raw.push(quote);
    for c in value.chars() {
        match c {
            '"' | '\\' if quote == '"' => raw.extend(['\\', c]),
            '\n' if quote == '"' => raw.push_str("\\n"),
            '\r' if quote == '"' => raw.push_str("\\r"),
            '\t' if quote == '"' => raw.push_str("\\t"),
            c => raw.push(c),
        }
    }
    raw.push(quote);
    raw
}

/// Single quotes come first because other parsers expand `$` inside double ones, but they do not
/// agree on single-quoted values that span lines.
fn preferred_quotes(value: &str) -> [Quote; 2] {
    if value.contains(['\n', '\r']) {
        [Quote::Double, Quote::Single]
    } else {
        [Quote::Single, Quote::Double]
    }
}

/// Whether every dotenv parser reads the value the same way without quotes.
fn is_plain(value: &str) -> bool {
    value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-./:@+,=%".contains(c))
}

fn line_end(text: &str) -> usize {
    text.find('\n').map_or(text.len(), |at| at + 1)
}

fn count_lines(text: &str) -> usize {
    text.bytes().filter(|byte| *byte == b'\n').count()
}

/// Reads what each variable is for from the comments of a `.env.example`: the lines right above
/// it, or else the comment after its value. Rules for the values are left out.
pub fn descriptions(example: &Document) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for (key, mut lines) in comments(example) {
        let beside = lines.pop().unwrap_or_default();
        let lines: Vec<&str> = lines.into_iter().map(|line| split(line).1).collect();
        let above = lines.join(" ");
        let above = above.trim();
        let description = if above.is_empty() {
            split(beside).1
        } else {
            above
        };
        if !description.is_empty() {
            found.insert(key.to_owned(), description.to_owned());
        }
    }
    found
}

/// Returns the comments of every variable: the lines right above it and, last, the one after its
/// value, which may be empty.
pub(crate) fn comments(example: &Document) -> Vec<(&str, Vec<&str>)> {
    let mut found = Vec::new();
    let mut above: Vec<&str> = Vec::new();
    for item in &example.items {
        match item {
            Item::Other(text) => match comment_text(text) {
                Some(comment) => above.push(comment),
                None => above.clear(),
            },
            Item::Entry(entry) => {
                let mut lines = std::mem::take(&mut above);
                lines.push(comment_text(&entry.suffix).unwrap_or_default());
                found.push((entry.key.as_str(), lines));
            }
        }
    }
    found
}

/// Returns the text of a comment. Section titles and separators such as `# --- Title ---` do not
/// describe any variable, so they do not count.
fn comment_text(line: &str) -> Option<&str> {
    let comment = line.trim().strip_prefix('#')?;
    let comment = comment.trim_start_matches('#').trim();
    let is_separator = ["--", "==", "**"]
        .iter()
        .any(|mark| comment.starts_with(mark))
        || !comment.chars().any(char::is_alphanumeric);
    (!is_separator).then_some(comment)
}
