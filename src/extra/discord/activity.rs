use std::time::{SystemTime, UNIX_EPOCH};

use discord_rich_presence::activity;
use reqwest::Url;

/// In UTF-16 units. Over one line out of these bounds Discord refuses the whole activity.
const SHORTEST: usize = 2;
const LONGEST: usize = 128;
const LONGEST_LABEL: usize = 32;
const LONGEST_LINK: usize = 512;
const LONGEST_IMAGE: usize = 256;
const MOST_BUTTONS: usize = 2;

/// What is shown under the name of the application. The texts are made to fit, and a
/// picture or a button Discord would refuse is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Activity {
    /// The first line.
    pub details: String,
    /// The second line.
    pub state: String,
    pub since: Option<SystemTime>,
    pub large: Option<Picture>,
    pub small: Option<Picture>,
    /// The first two are shown, and only to others.
    pub buttons: Vec<Button>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Picture {
    /// An `https://` link, or the name of a picture uploaded to the application.
    pub image: String,
    /// Shown under the mouse.
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Button {
    pub label: String,
    pub url: String,
}

impl Picture {
    pub fn new(image: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            image: image.into(),
            text: text.into(),
        }
    }

    pub fn is_valid(&self) -> bool {
        self.payload().is_some()
    }

    fn payload(&self) -> Option<(String, Option<String>)> {
        let name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
        let image = if !self.image.is_empty() && self.image.chars().all(name) {
            Some(self.image.clone()).filter(|image| image.len() <= LONGEST_IMAGE)
        } else {
            link(&self.image, LONGEST_IMAGE)
        };
        Some((image?, fit(&self.text, LONGEST)))
    }
}

impl Button {
    pub fn new(label: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            url: url.into(),
        }
    }

    pub fn is_valid(&self) -> bool {
        self.payload().is_some()
    }

    fn payload(&self) -> Option<activity::Button<'static>> {
        let label = fit(&self.label, LONGEST_LABEL)?;
        Some(activity::Button::new(label, link(&self.url, LONGEST_LINK)?))
    }
}

impl Activity {
    pub fn new(details: impl Into<String>, state: impl Into<String>) -> Self {
        Self {
            details: details.into(),
            state: state.into(),
            ..Self::default()
        }
    }

    pub(super) fn payload(&self) -> activity::Activity<'static> {
        let mut out = activity::Activity::new();
        if let Some(details) = fit(&self.details, LONGEST) {
            out = out.details(details);
        }
        if let Some(state) = fit(&self.state, LONGEST) {
            out = out.state(state);
        }
        let since = self.since.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        if let Some(since) = since.and_then(|since| i64::try_from(since.as_secs()).ok()) {
            out = out.timestamps(activity::Timestamps::new().start(since));
        }
        let large = self.large.as_ref().and_then(Picture::payload);
        let small = self.small.as_ref().and_then(Picture::payload);
        if large.is_some() || small.is_some() {
            let mut assets = activity::Assets::new();
            if let Some((image, text)) = large {
                assets = assets.large_image(image);
                if let Some(text) = text {
                    assets = assets.large_text(text);
                }
            }
            if let Some((image, text)) = small {
                assets = assets.small_image(image);
                if let Some(text) = text {
                    assets = assets.small_text(text);
                }
            }
            out = out.assets(assets);
        }
        let buttons = self.buttons.iter().filter_map(Button::payload);
        out.buttons(buttons.take(MOST_BUTTONS).collect())
    }
}

/// Marks that change the direction of the text around them.
fn directs(c: char) -> bool {
    matches!(
        c,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn fit(text: &str, longest: usize) -> Option<String> {
    let blank = |c: char| if c.is_control() { ' ' } else { c };
    let text: String = text.chars().filter(|c| !directs(*c)).map(blank).collect();
    let mut line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    if length(&line) < SHORTEST {
        return Some(format!("\"{line}\""));
    }
    if length(&line) > longest {
        while length(&line) >= longest {
            line.pop();
        }
        line.truncate(line.trim_end().len());
        line.push('…');
    }
    Some(line)
}

fn link(text: &str, longest: usize) -> Option<String> {
    let url = Url::parse(text).ok()?;
    let safe = url.scheme() == "https"
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none();
    let url = String::from(url);
    (safe && url.len() <= longest).then_some(url)
}
