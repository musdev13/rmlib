//! Keeping secrets and user names out of what is printed.

const SECRET_KEYS: [&str; 6] = [
    "--accessToken",
    "accessToken",
    "access_token",
    "refresh_token",
    "--uuid",
    "--xuid",
];
const HOMES: [&str; 4] = ["/home/", "/Users/", "\\Users\\", "\\\\Users\\\\"];

fn is_secret_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-_.~+/=".contains(c)
}

fn replace_after(text: &mut String, key: &str) {
    let mut from = 0;
    while let Some(found) = text[from..].find(key) {
        let after = from + found + key.len();
        let rest = &text[after..];
        let skipped = rest.len()
            - rest
                .trim_start_matches([' ', '=', ':', '"', '\'', ','])
                .len();
        let start = after + skipped;
        let length = text[start..]
            .find(|c| !is_secret_char(c))
            .unwrap_or(text.len() - start);
        // Short values and words after a key in prose are no secrets
        if skipped > 0 && length >= 16 {
            text.replace_range(start..start + length, "<hidden>");
        }
        from = after;
    }
}

/// JSON web tokens, wherever they stand.
fn hide_jwt(text: &mut String) {
    let mut from = 0;
    while let Some(found) = text[from..].find("eyJ") {
        let start = from + found;
        let length = text[start..]
            .find(|c| !is_secret_char(c))
            .unwrap_or(text.len() - start);
        if length >= 24 {
            text.replace_range(start..start + length, "<token>");
        }
        from = start + 3;
    }
}

/// Words that announce a token in logs of mods and servers, in any case. After
/// `token=` any long value is one; after the others it must also hold a digit, or
/// it is prose or a class name.
const ANNOUNCING: [(&str, bool); 4] = [
    ("token=", false),
    ("token:", true),
    ("session token", true),
    ("bearer", true),
];

fn hide_announced(text: &mut String) {
    for (key, needs_digit) in ANNOUNCING {
        let mut from = 0;
        // Only ASCII is lowered, so the positions stay those of `text`
        while let Some(found) = text.to_ascii_lowercase()[from..].find(key) {
            let after = from + found + key.len();
            let rest = &text[after..];
            let skipped = rest.len() - rest.trim_start_matches([' ', '=', ':', '"', '\'']).len();
            let start = after + skipped;
            let length = text[start..]
                .find(|c| !is_secret_char(c))
                .unwrap_or(text.len() - start);
            let value = &text[start..start + length];
            let apart = skipped > 0 || key.ends_with(['=', ':']);
            if apart && length >= 16 && (!needs_digit || value.bytes().any(|b| b.is_ascii_digit()))
            {
                text.replace_range(start..start + length, "<hidden>");
            }
            from = after;
        }
    }
}

/// `token:<access token>:<uuid>`, as the game prints its session.
fn hide_session(text: &mut String) {
    let mut from = 0;
    while let Some(found) = text[from..].find("token:") {
        let start = from + found + "token:".len();
        let length = text[start..]
            .find(|c| !(is_secret_char(c) || c == ':'))
            .unwrap_or(text.len() - start);
        if length >= 16 {
            text.replace_range(start..start + length, "<hidden>");
        }
        from = start;
    }
}

fn hide_users(text: &mut String) {
    let home =
        std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    let home = home.trim_end_matches(['/', '\\']);
    if home.len() > 3 {
        let mut from = 0;
        while let Some(found) = text[from..].find(home) {
            let start = from + found;
            let end = start + home.len();
            // `/home/ann` must not eat into `/home/anna`
            if text[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_' && c != '-')
            {
                text.replace_range(start..end, "~");
                from = start + 1;
            } else {
                from = end;
            }
        }
    }
    for marker in HOMES {
        let mut from = 0;
        while let Some(found) = text[from..].find(marker) {
            let start = from + found + marker.len();
            let length = text[start..]
                .find(['/', '\\', ':', '"', '\'', ' ', ')', ']', ',', ';'])
                .unwrap_or(text.len() - start);
            if length > 0 && &text[start..start + length] != "<user>" {
                text.replace_range(start..start + length, "<user>");
            }
            from = start;
        }
    }
}

/// Hides access tokens and account ids, turns the home directory into `~`, hides
/// other user names and drops control characters.
pub fn mask(text: &str) -> String {
    let mut out: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\t' || *c == '\n')
        .collect();
    for key in SECRET_KEYS {
        replace_after(&mut out, key);
    }
    hide_session(&mut out);
    hide_jwt(&mut out);
    hide_announced(&mut out);
    hide_users(&mut out);
    out
}
