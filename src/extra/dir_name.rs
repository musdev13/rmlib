//! What makes a plain directory name that works on every system.

pub(super) const MAX_CHARS: usize = 64;
// Characters that are separators or cannot be in a file name on Windows
pub(super) const FORBIDDEN: &[char] = &['/', '\\', ':', '<', '>', '"', '|', '?', '*'];

pub(super) fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c))
        })
}

pub(super) fn problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("it is empty")
    } else if name.chars().count() > MAX_CHARS {
        Some("it is longer than 64 characters")
    } else if name.chars().any(char::is_control) {
        Some("it has control characters")
    } else if name.contains(FORBIDDEN) {
        Some("it has one of / \\ : < > \" | ? *")
    } else if name.contains("..") {
        Some("it has '..'")
    } else if name.starts_with(['.', '-', ' ']) {
        Some("it starts with a dot, a dash or a space")
    } else if name.ends_with(['.', ' ']) {
        Some("it ends with a dot or a space")
    } else if is_reserved(name) {
        Some("it is a reserved name on Windows")
    } else {
        None
    }
}
