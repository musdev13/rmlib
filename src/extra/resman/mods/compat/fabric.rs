//! Versions and ranges as Fabric Loader and Quilt Loader compare them.

use std::cmp::Ordering;

/// `1.2.3-rc.1+build`; the build never counts.
struct Version {
    numbers: Vec<i32>,
    prerelease: Option<String>,
    /// Ends with `.x`, which is not among the numbers.
    wildcard: bool,
}

impl Version {
    fn parse(text: &str, wildcards: bool) -> Option<Self> {
        let text = text.split('+').next()?;
        let (numbers, prerelease) = match text.split_once('-') {
            Some((numbers, prerelease)) => (numbers, Some(prerelease)),
            None => (text, None),
        };
        let word =
            |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if prerelease.is_some_and(|p| !p.is_empty() && !p.split('.').all(word)) {
            return None;
        }
        let mut version = Version {
            numbers: Vec::new(),
            prerelease: prerelease.map(str::to_string),
            wildcard: false,
        };
        for part in numbers.split('.') {
            if wildcards && matches!(part, "x" | "X" | "*") {
                version.wildcard = true;
            } else if version.wildcard {
                return None;
            } else {
                version.numbers.push(part.parse().ok().filter(|n| *n >= 0)?);
            }
        }
        let invalid = version.wildcard && (version.numbers.is_empty() || prerelease.is_some());
        (!invalid).then_some(version)
    }

    fn number(&self, at: usize) -> i32 {
        self.numbers.get(at).copied().unwrap_or(0)
    }

    fn compare(&self, other: &Self) -> Ordering {
        for at in 0..self.numbers.len().max(other.numbers.len()) {
            match self.number(at).cmp(&other.number(at)) {
                Ordering::Equal => {}
                different => return different,
            }
        }
        match (&self.prerelease, &other.prerelease) {
            (Some(a), Some(b)) => compare_prereleases(a, b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }

    /// The first version after those that share the numbers up to `at`.
    fn next(&self, at: usize) -> Self {
        let mut numbers: Vec<i32> = (0..=at).map(|at| self.number(at)).collect();
        numbers[at] = numbers[at].saturating_add(1);
        Version {
            numbers,
            prerelease: None,
            wildcard: false,
        }
    }
}

fn compare_prereleases(a: &str, b: &str) -> Ordering {
    let is_number =
        |s: &str| s == "0" || !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
    let mut a = a.split('.').filter(|s| !s.is_empty());
    let mut b = b.split('.').filter(|s| !s.is_empty());
    loop {
        let (a, b) = match (a.next(), b.next()) {
            (Some(a), Some(b)) => (a, b),
            (a, b) => return a.is_some().cmp(&b.is_some()),
        };
        let compared = match (is_number(a), is_number(b)) {
            (true, true) => a.len().cmp(&b.len()).then(a.cmp(b)),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => a.cmp(b),
        };
        if compared != Ordering::Equal {
            return compared;
        }
    }
}

pub(super) fn is_semantic(version: &str) -> bool {
    Version::parse(version, false).is_some()
}

/// `None` if the range cannot be read.
pub(super) fn fits(range: &str, version: &str) -> Option<bool> {
    let mut all = true;
    for term in range.split(' ').map(str::trim) {
        if !matches!(term, "" | "*") {
            all &= term_fits(term, version)?;
        }
    }
    Some(all)
}

fn term_fits(term: &str, version: &str) -> Option<bool> {
    let operator = [">=", "<=", ">", "<", "=", "~", "^"]
        .into_iter()
        .find(|operator| term.starts_with(operator));
    let wanted_text = &term[operator.unwrap_or_default().len()..];
    let operator = operator.unwrap_or("=");
    if wanted_text.is_empty() {
        return None;
    }
    let wanted = Version::parse(wanted_text, true);
    if matches!(operator, ">" | "<") && wanted.is_none() {
        return None;
    }
    let (Some(mut wanted), Some(version)) = (wanted, Version::parse(version, false)) else {
        // Not numbers: only the same text fits
        return Some(!matches!(operator, ">" | "<") && wanted_text == version);
    };
    let same = |numbers| (0..numbers).all(|at| version.number(at) == wanted.number(at));
    if wanted.wildcard {
        if operator != "=" {
            return None;
        }
        let fixed = wanted.numbers.len();
        let same = same(fixed);
        // Prereleases of the first version count too
        wanted.prerelease = Some(String::new());
        return Some(same && version.compare(&wanted).is_ge());
    }
    let compared = version.compare(&wanted);
    Some(match operator {
        ">=" => compared.is_ge(),
        "<=" => compared.is_le(),
        ">" => compared.is_gt(),
        "<" => compared.is_lt(),
        "~" => compared.is_ge() && same(2),
        "^" => compared.is_ge() && same(1),
        _ => compared.is_eq(),
    })
}

/// A range of `quilt.mod.json`: one term, where a bare version means `^` and the
/// upper bounds take the prereleases of the next version. `None` as in [`fits`].
pub(super) fn fits_quilt(range: &str, version: &str) -> Option<bool> {
    if range == "*" {
        return Some(true);
    }
    let bare = range.starts_with(|c: char| c.is_ascii_digit());
    if !bare && !range.starts_with(['~', '^']) {
        let number = range.trim_start_matches(['>', '<', '=']);
        Version::parse(number, false).and(Version::parse(version, false))?;
        return term_fits(range, version);
    }
    let wanted = Version::parse(range.trim_start_matches(['~', '^']), bare)?;
    let version = Version::parse(version, false)?;
    let end = if wanted.wildcard {
        wanted.next(wanted.numbers.len() - 1)
    } else if range.starts_with('~') {
        wanted.next(1)
    } else {
        wanted.next(0)
    };
    Some(version.compare(&wanted).is_ge() && version.compare(&end).is_lt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fabric_ranges() {
        for (range, version, expected) in [
            ("*", "anything", true),
            ("", "1", true),
            (">=0.9.2", "0.9.4+mc26.2", true),
            ("0.9.2+mc26.2", "0.9.4+mc26.2", false),
            ("=0.9.2+mc26.2", "0.9.2+mc26.3", true),
            ("<=1.11.4", "1.11.4+mc26.2", true),
            ("<1.11.4", "1.11.4", false),
            (">=1.0 <2.0", "1.9.9", true),
            (">=1.0 <2.0", "2", false),
            ("~1.2.3", "1.2.9", true),
            ("~1.2.3", "1.3.0", false),
            ("~1.2", "1.2.0-rc.1", false),
            ("~1.2-", "1.2.0-rc.1", true),
            ("^1.2.3", "1.9", true),
            ("^1.2.3", "2.0-beta.1", false),
            ("1.x", "1.21", true),
            ("0.9.x", "0.9.0-beta.1", true),
            ("0.9.x", "0.10.0", false),
            ("1.2.3.x", "1.2.3.9", true),
            ("1.2.3.x", "1.2.4", false),
            (">=1.0.0-beta.2", "1.0.0-beta.10", true),
            (">=1.0.0-beta.2", "1.0.0-beta", false),
            (">1.0.0-1", "1.0.0-alpha", true),
            (">=1.0", "1.0-rc.1", false),
            ("mc1.8-a", "mc1.8-a", true),
            (">=1.0", "mc1.8-a", false),
        ] {
            assert_eq!(fits(range, version), Some(expected), "{range:?} {version}");
        }
        for range in [">", "<mc1.8-a", ">=1.x"] {
            assert_eq!(fits(range, "1.0"), None, "{range:?}");
        }
    }

    #[test]
    fn quilt_ranges() {
        for (range, version, expected) in [
            ("*", "anything", true),
            ("1.2.0", "1.9", true),
            ("1.2.0", "1.1", false),
            ("1.2.0", "2.0.0", false),
            ("=1.2.0", "1.2.1", false),
            ("~1.2.0", "1.2.9", true),
            ("~1.2.0", "1.3.0", false),
            ("^1.2.0", "2.0.0-beta.1", true),
            ("1.2.x", "1.2.5", true),
            ("1.2.x", "1.3.0", false),
            ("<=1.2", "1.2", true),
        ] {
            assert_eq!(
                fits_quilt(range, version),
                Some(expected),
                "{range:?} {version}"
            );
        }
        assert_eq!(fits_quilt(">=1.0 <2.0", "1.5"), None);
        assert_eq!(fits_quilt("1.0", "text"), None);
    }
}
