use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::error::ElySkinsError;

/// Skin category. The site filters by name but stores the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkinKind {
    Other,
    Comics,
    Adventure,
    Heroes,
    Evildoers,
    Weekend,
    Characters,
    Historical,
    Fantasy,
    Scientific,
}

impl SkinKind {
    /// Category names; the position of each one is its numeric ID on the site.
    pub const NAMES: [&'static str; 10] = [
        "Other",
        "Comics",
        "Adventure",
        "Heroes",
        "Evildoers",
        "Weekend",
        "Characters",
        "Historical",
        "Fantasy",
        "Scientific",
    ];
    const ALL: [Self; 10] = [
        Self::Other,
        Self::Comics,
        Self::Adventure,
        Self::Heroes,
        Self::Evildoers,
        Self::Weekend,
        Self::Characters,
        Self::Historical,
        Self::Fantasy,
        Self::Scientific,
    ];

    pub fn id(self) -> u8 {
        self as u8
    }

    pub fn from_id(id: u8) -> Option<Self> {
        Self::ALL.get(usize::from(id)).copied()
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[usize::from(self.id())]
    }
}

impl FromStr for SkinKind {
    type Err = ElySkinsError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.name().eq_ignore_ascii_case(s))
            .ok_or_else(|| ElySkinsError::InvalidArgument(format!("unknown skin kind: {s}")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkinSort {
    Best,
    /// Newest first.
    Time,
}

/// Texture layout used as a catalogue filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkinType {
    /// 64x32.
    Old,
    /// 64x64 with classic arms.
    New,
    /// 64x64 with slim arms.
    Slim,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkinFormat {
    #[default]
    Original,
    /// The legacy 64x32 layout for classic skins; slim skins may come back unchanged.
    Convert,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SkinFilter {
    /// 1-based page of 40 skins; 0 is treated as 1.
    pub page: u32,
    pub sort: Option<SkinSort>,
    #[serde(rename = "type")]
    pub skin_type: Option<SkinType>,
    pub kind: Option<SkinKind>,
    /// Skins matching any of the tags.
    pub tags: Vec<String>,
    /// Hex color, with or without `#`.
    pub color: Option<String>,
    pub uploader: Option<String>,
    pub sensitive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinPage {
    pub items: Vec<SkinSummary>,
    pub total_items: u64,
    pub limit: u32,
    pub first: u32,
    pub previous: u32,
    pub current: u32,
    pub next: u32,
    pub last: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinSummary {
    pub id: u64,
    pub skin_url: Option<String>,
    #[serde(default)]
    pub is_slim: bool,
    #[serde(default)]
    pub is_processed: bool,
    #[serde(default)]
    pub is_cubed: bool,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub count_comments: u64,
    #[serde(default)]
    pub count_cubes: u64,
    #[serde(default)]
    pub count_wearers: u64,
    #[serde(default)]
    pub count_views_total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinUploader {
    pub id: u64,
    pub nickname: String,
    #[serde(default)]
    pub href: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinInfo {
    pub id: u64,
    pub skin_url: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub uploader: Option<SkinUploader>,
    #[serde(default)]
    pub is_1_8: bool,
    #[serde(default)]
    pub is_slim: bool,
    #[serde(default)]
    pub is_sensitive: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Numeric category, see [`SkinKind::from_id`].
    #[serde(default)]
    pub kind: Option<u8>,
    #[serde(default)]
    pub color: Option<String>,
    /// Upload time, Unix seconds.
    #[serde(default)]
    pub timestamp: Option<i64>,
    #[serde(default)]
    pub count_comments: u64,
    #[serde(default)]
    pub count_cubes: u64,
    #[serde(default)]
    pub count_wearers: u64,
    #[serde(default)]
    pub count_views_total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WornSkin {
    pub id: u64,
    pub skin_url: Option<String>,
}

/// The account a session belongs to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElyAccount {
    pub id: u64,
    pub nickname: String,
    #[serde(default)]
    pub skin: Option<WornSkin>,
}

impl ElyAccount {
    /// ID of the skin currently worn, or `None` without one.
    pub fn skin_id(&self) -> Option<u64> {
        self.skin.as_ref().map(|s| s.id).filter(|id| *id != 0)
    }
}

/// A user suggested by the site's search box.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElyUser {
    pub nickname: String,
    #[serde(default)]
    pub href: Option<String>,
    #[serde(default)]
    pub skin_url: Option<String>,
    /// Unix seconds.
    #[serde(default, rename(serialize = "last_action", deserialize = "lastAction"))]
    pub last_action: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UploadResult {
    pub id: u64,
    /// `false` when the same image already belongs to someone else: it can be worn, not edited.
    pub mine: bool,
    pub skin: SkinInfo,
}

/// Changes to a skin; fields left as `None` keep their current value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkinEdit {
    pub name: Option<String>,
    pub description: Option<String>,
    pub kind: Option<SkinKind>,
    pub color: Option<String>,
    pub tags: Option<Vec<String>>,
    pub slim: Option<bool>,
}

/// The complete form the site expects when a skin is edited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkinFields {
    pub name: String,
    pub description: String,
    pub kind: u8,
    pub color: String,
    /// Comma-separated.
    pub tags: String,
    #[serde(rename = "isSlim")]
    pub is_slim: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyResult {
    pub previous: Option<u64>,
    pub current: Option<u64>,
}
