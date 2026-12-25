//! Versions and ranges of Maven, as NeoForge compares them: `[1.0,2.0)`.

use std::cmp::Ordering;

#[derive(Debug, PartialEq)]
enum Item {
    /// Without leading zeros; empty is zero.
    Number(String),
    Word(String),
    List(Vec<Item>),
}

/// Words by age; the empty one is the release, unknown ones come after all.
const WORDS: [&str; 7] = ["alpha", "beta", "milestone", "rc", "snapshot", "", "sp"];
const RELEASE: usize = 5;

fn number(digits: &str) -> Item {
    Item::Number(digits.trim_start_matches('0').to_string())
}

fn word(text: &str, before_digit: bool) -> Item {
    let text = match text {
        "a" if before_digit => "alpha",
        "b" if before_digit => "beta",
        "m" if before_digit => "milestone",
        "ga" | "final" | "release" => "",
        "cr" => "rc",
        text => text,
    };
    Item::Word(text.to_string())
}

fn age(word: &str) -> (usize, &str) {
    match WORDS.iter().position(|w| *w == word) {
        Some(at) => (at, ""),
        None => (WORDS.len(), word),
    }
}

impl Item {
    fn is_null(&self) -> bool {
        match self {
            Item::Number(digits) => digits.is_empty(),
            Item::Word(word) => age(word).0 == RELEASE,
            Item::List(items) => items.is_empty(),
        }
    }

    fn compare(&self, other: Option<&Item>) -> Ordering {
        use Item::{List, Number, Word};
        match (self, other) {
            (Number(digits), None) => digits.is_empty().cmp(&true).reverse(),
            (Word(word), None) => age(word).cmp(&(RELEASE, "")),
            (List(items), None) => first_difference(items.iter().map(|item| item.compare(None))),
            (Number(a), Some(Number(b))) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
            (Number(_), Some(_)) => Ordering::Greater,
            (Word(a), Some(Word(b))) => age(a).cmp(&age(b)),
            (Word(_), Some(_)) => Ordering::Less,
            (List(_), Some(Number(_))) => Ordering::Less,
            (List(_), Some(Word(_))) => Ordering::Greater,
            (List(a), Some(List(b))) => compare(a, b),
        }
    }
}

fn first_difference(mut compared: impl Iterator<Item = Ordering>) -> Ordering {
    compared.find(|c| c.is_ne()).unwrap_or(Ordering::Equal)
}

fn compare(a: &[Item], b: &[Item]) -> Ordering {
    first_difference(
        (0..a.len().max(b.len())).map(|at| match (a.get(at), b.get(at)) {
            (Some(a), b) => a.compare(b),
            (None, Some(b)) => b.compare(None).reverse(),
            (None, None) => Ordering::Equal,
        }),
    )
}

/// Every list is the last item of the one before it.
fn parse(version: &str) -> Vec<Item> {
    let version = version.to_lowercase();
    let mut lists = vec![Vec::new()];
    let mut start = 0;
    let mut in_number = false;
    fn add(lists: &mut [Vec<Item>], item: Item) {
        if let Some(list) = lists.last_mut() {
            list.push(item);
        }
    }
    let item = |text: &str, in_number: bool| match in_number {
        true => number(text),
        false => word(text, false),
    };
    for (at, c) in version.char_indices() {
        if c == '.' || c == '-' {
            let found = match at == start {
                true => number(""),
                false => item(&version[start..at], in_number),
            };
            add(&mut lists, found);
            start = at + 1;
            // Lists are compared and dropped by recursion: a jar must not choose the depth
            if c == '-' && lists.len() < 64 {
                lists.push(Vec::new());
            }
        } else if c.is_ascii_digit() {
            if !in_number && at > start {
                // `1.x1` is read as `1-x1`
                if lists.last().is_some_and(|list| !list.is_empty()) {
                    lists.push(Vec::new());
                }
                add(&mut lists, word(&version[start..at], true));
                start = at;
                lists.push(Vec::new());
            }
            in_number = true;
        } else {
            if in_number && at > start {
                add(&mut lists, number(&version[start..at]));
                start = at;
                lists.push(Vec::new());
            }
            in_number = false;
        }
    }
    if version.len() > start {
        if !in_number && lists.last().is_some_and(|list| !list.is_empty()) {
            lists.push(Vec::new());
        }
        add(&mut lists, item(&version[start..], in_number));
    }
    lists.into_iter().rev().fold(Vec::new(), |inner, mut list| {
        while list.last().is_some_and(Item::is_null) {
            list.pop();
        }
        if !inner.is_empty() {
            list.push(Item::List(inner));
        }
        list
    })
}

pub(super) fn order(a: &str, b: &str) -> Ordering {
    compare(&parse(a), &parse(b))
}

pub(super) fn fits(range: &str, version: &str) -> Option<bool> {
    let version = parse(version);
    let mut rest = range;
    if rest.trim().is_empty() {
        return None;
    }
    if !rest.starts_with(['[', '(']) {
        // Only a recommendation
        return Some(true);
    }
    let mut fits = false;
    while !rest.is_empty() {
        let from_start = rest.starts_with('[');
        let inner = rest.strip_prefix(['[', '('])?;
        let end = inner.find([']', ')'])?;
        let to_end = inner[end..].starts_with(']');
        fits |= match inner[..end].split_once(',') {
            None if from_start && to_end => compare(&parse(inner[..end].trim()), &version).is_eq(),
            None => return None,
            Some((from, to)) => {
                let beyond = |bound: &str, inclusive: bool, wrong: Ordering| {
                    let bound = bound.trim();
                    let compared = compare(&parse(bound), &version);
                    !bound.is_empty() && (compared == wrong || (compared.is_eq() && !inclusive))
                };
                !beyond(from, from_start, Ordering::Greater) && !beyond(to, to_end, Ordering::Less)
            }
        };
        rest = inner[end + 1..].trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    }
    Some(fits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered_as_by_maven() {
        let ordered = [
            "1-alpha2snapshot",
            "1-alpha2",
            "1-alpha-123",
            "1-beta-2",
            "1-beta123",
            "1-m2",
            "1-m11",
            "1-rc",
            "1-cr2",
            "1-rc123",
            "1-SNAPSHOT",
            "1",
            "1-sp",
            "1-sp2",
            "1-abc",
            "1-1",
            "1-2",
            "1.1",
            "1.1.1",
            "1.10",
            "2",
            "21.1.9",
            "21.1.200",
        ];
        for (at, a) in ordered.iter().enumerate() {
            for b in &ordered[at + 1..] {
                assert_eq!(compare(&parse(a), &parse(b)), Ordering::Less, "{a} {b}");
                assert_eq!(compare(&parse(b), &parse(a)), Ordering::Greater, "{b} {a}");
            }
        }
        for (a, b) in [
            ("1", "1.0.0"),
            ("1.0", "1-ga"),
            ("1.0.0-rc1", "1-cr1"),
            ("1x", "1.0-x"),
        ] {
            assert_eq!(compare(&parse(a), &parse(b)), Ordering::Equal, "{a} {b}");
        }
    }

    #[test]
    fn ranges() {
        for (range, version, expected) in [
            ("[1.0,2.0)", "1.0", true),
            ("[1.0,2.0)", "2.0", false),
            ("(1.0,2.0]", "1.0", false),
            ("(1.0, 2.0]", "2.0", true),
            ("[21.1.0,)", "21.1.200", true),
            ("[21.1.0,)", "21.0.9", false),
            ("(,1.0]", "0.5", true),
            ("[1.21.1]", "1.21.1", true),
            ("[1.21.1]", "1.21.2", false),
            ("[1.0,1.2),[1.4,)", "1.3", false),
            ("[1.0,1.2), [1.4,)", "1.5", true),
            ("1.0", "0.1", true),
        ] {
            assert_eq!(fits(range, version), Some(expected), "{range} {version}");
        }
        for range in ["", "(1.0]", "[1.0", "[1.0] and more"] {
            assert_eq!(fits(range, "1.0"), None, "{range}");
        }
    }
}
