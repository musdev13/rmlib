use super::error::InstanceError;
use crate::extra::dir_name::{FORBIDDEN, MAX_CHARS, is_reserved, problem};

/// Checks that `name` is a plain directory name that works on every system.
pub fn validate_name(name: &str) -> Result<(), InstanceError> {
    match problem(name) {
        None => Ok(()),
        Some(reason) => Err(InstanceError::InvalidName {
            name: name.to_string(),
            reason,
        }),
    }
}

/// Turns any text, such as a modpack title, into a valid instance name.
pub fn sanitize_name(text: &str) -> String {
    let mut name: String = text
        .chars()
        .map(|c| {
            if c.is_control() || FORBIDDEN.contains(&c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    while name.contains("..") {
        name = name.replace("..", ".");
    }
    let name: String = name
        .trim_start_matches(['.', '-', ' '])
        .chars()
        .take(MAX_CHARS)
        .collect();
    let name = name.trim_end_matches(['.', '-', ' ']);
    if name.is_empty() {
        "modpack".to_string()
    } else if is_reserved(name) {
        format!("pack-{name}").chars().take(MAX_CHARS).collect()
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        for good in [
            "fun",
            "My pack 2",
            "1.21.1",
            "Сборка",
            "console",
            "com10",
            "a-b_c (1)",
        ] {
            assert!(validate_name(good).is_ok(), "{good}");
        }
        let long = "a".repeat(65);
        for bad in [
            "", ".", "..", ".hidden", "-x", " x", "x ", "x.", "a/b", "a\\b", "a:b", "a..b", "a\nb",
            "a\0", "a*", "con", "Nul.txt", "COM1", "lpt9", &long,
        ] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn sanitized_names_are_valid() {
        let long = "ы".repeat(100);
        for text in [
            "",
            "...",
            "../../etc",
            "Fabulously: Optimized!",
            "CON",
            "a\tb",
            "  -x-  ",
            &long,
        ] {
            let name = sanitize_name(text);
            assert!(validate_name(&name).is_ok(), "{text:?} -> {name:?}");
        }
        assert_eq!(sanitize_name("Fun: pack/2"), "Fun- pack-2");
        assert_eq!(sanitize_name("../.."), "modpack");
    }
}
