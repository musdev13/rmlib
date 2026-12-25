//! As much of YAML as `plugin.yml` and `paper-plugin.yml` use: top-level scalars,
//! inline and `- item` lists, and `dependencies: server:`. What it does not
//! understand is left out.

use std::collections::HashMap;

pub(super) enum Entry {
    Text(String),
    List(Vec<String>),
}

#[derive(Default)]
pub(super) struct Document {
    entries: HashMap<String, Entry>,
    /// Of `dependencies: server:`
    pub required: Vec<String>,
    pub optional: Vec<String>,
}

impl Document {
    pub fn text(&self, key: &str) -> Option<String> {
        match self.entries.get(key)? {
            Entry::Text(text) => Some(text.clone()),
            Entry::List(_) => None,
        }
    }

    /// A single text counts as a list of one.
    pub fn list(&self, key: &str) -> Vec<String> {
        match self.entries.get(key) {
            Some(Entry::Text(text)) => vec![text.clone()],
            Some(Entry::List(list)) => list.clone(),
            None => Vec::new(),
        }
    }
}

/// Without a comment, which starts with `#` after a space, outside quotes.
fn uncomment(line: &str) -> &str {
    let mut quote = None;
    let mut before = ' ';
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            // A quote within a word is an apostrophe
            None if matches!(c, '"' | '\'') && " \t[,:".contains(before) => quote = Some(c),
            None if c == '#' && before.is_whitespace() => return line[..i].trim_end(),
            None => {}
        }
        before = c;
    }
    line.trim_end()
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    let inside = |q: char| text.strip_prefix(q)?.strip_suffix(q);
    if let Some(inner) = inside('"') {
        inner
            .replace("\\\"", "\"")
            .replace("\\n", "\n")
            .replace("\\\\", "\\")
    } else if let Some(inner) = inside('\'') {
        inner.replace("''", "'")
    } else {
        text.to_string()
    }
}

/// The items of `[a, "b, c"]` without the brackets.
fn items(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let (mut quote, mut start) = (None, 0);
    for (i, c) in text.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') && text[start..i].trim().is_empty() => quote = Some(c),
            None if c == ',' => {
                found.push(unquote(&text[start..i]));
                start = i + 1;
            }
            None => {}
        }
    }
    found.push(unquote(&text[start..]));
    found.retain(|item| !item.is_empty());
    found
}

fn key_value(line: &str) -> Option<(String, &str)> {
    let (key, value) = match line.split_once(": ") {
        Some(pair) => pair,
        None => (line.strip_suffix(':')?, ""),
    };
    Some((unquote(key), value.trim()))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

pub(super) fn parse(text: &str) -> Document {
    let mut document = Document::default();
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = uncomment(lines[i]);
        i += 1;
        if line.is_empty() || indent(line) > 0 {
            continue;
        }
        let Some((key, value)) = key_value(line) else {
            continue;
        };
        // What belongs to it: indented lines, and items at the margin
        let start = i;
        while i < lines.len() {
            let next = lines[i];
            let item = value.is_empty() && (next.starts_with("- ") || next.trim_end() == "-");
            let skipped = next.trim().is_empty() || next.starts_with('#');
            if !(item || skipped || indent(next) > 0) {
                break;
            }
            i += 1;
        }
        let block = &lines[start..i];
        if key == "dependencies" {
            dependencies(block, &mut document);
        } else if let Some(entry) = entry(value, block) {
            document.entries.insert(key, entry);
        }
    }
    document
}

fn entry(value: &str, block: &[&str]) -> Option<Entry> {
    let content = || {
        let lines = block.iter().map(|l| uncomment(l).trim());
        lines.filter(|l| !l.is_empty())
    };
    // A block of text, `|` keeps the lines and `>` joins them
    if let Some(style) = value.chars().next().filter(|c| matches!(c, '|' | '>')) {
        let separator = if style == '|' { "\n" } else { " " };
        let lines: Vec<&str> = block.iter().map(|l| l.trim()).collect();
        let text = lines.join(separator).trim().to_string();
        return (!text.is_empty()).then_some(Entry::Text(text));
    }
    if value.is_empty() {
        let list: Vec<String> = content()
            .filter_map(|line| line.strip_prefix("- "))
            .map(unquote)
            .collect();
        return (!list.is_empty()).then_some(Entry::List(list));
    }
    // Both lists and texts may go on in the next lines
    let whole = std::iter::once(value)
        .chain(content())
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(list) = whole.strip_prefix('[') {
        let list = list.strip_suffix(']')?;
        return Some(Entry::List(items(list)));
    }
    let text = unquote(&whole);
    (!["", "~", "null"].contains(&text.as_str())).then_some(Entry::Text(text))
}

/// `server:` maps names to their settings; `required` is true unless said otherwise.
fn dependencies(block: &[&str], document: &mut Document) {
    let mut lines = block.iter().map(|l| uncomment(l)).filter(|l| !l.is_empty());
    let Some(server) = lines.find(|l| l.trim() == "server:") else {
        return;
    };
    let mut names: Vec<(String, bool)> = Vec::new();
    let mut level = None;
    for line in lines.take_while(|l| indent(l) > indent(server)) {
        let depth = *level.get_or_insert(indent(line));
        let Some((key, value)) = key_value(line.trim()) else {
            continue;
        };
        if indent(line) == depth {
            names.push((key, !value.contains("required: false")));
        } else if key == "required"
            && let Some(last) = names.last_mut()
        {
            last.1 = !value.eq_ignore_ascii_case("false");
        }
    }
    for (name, required) in names {
        match required {
            true => document.required.push(name),
            false => document.optional.push(name),
        }
    }
}
