use serde::{Deserialize, Serialize};

use super::file::{FileIndex, ProjectFile};
use super::kind::ProjectClass;
use super::or_default;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Links {
    #[serde(deserialize_with = "or_default")]
    pub website_url: String,
    #[serde(deserialize_with = "or_default")]
    pub wiki_url: String,
    #[serde(deserialize_with = "or_default")]
    pub issues_url: String,
    #[serde(deserialize_with = "or_default")]
    pub source_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Author {
    pub id: u32,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub url: String,
}

/// A picture of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Asset {
    pub id: u32,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub description: String,
    #[serde(deserialize_with = "or_default")]
    pub thumbnail_url: String,
    #[serde(deserialize_with = "or_default")]
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Category {
    pub id: u32,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub slug: String,
    /// It is a section such as Mods, see [`ProjectClass`].
    pub is_class: Option<bool>,
    pub class_id: Option<u32>,
    pub parent_category_id: Option<u32>,
}

/// A mod, a modpack or other content. The API calls all of them mods.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Project {
    pub id: u32,
    #[serde(default)]
    pub game_id: u32,
    #[serde(default, deserialize_with = "or_default")]
    pub name: String,
    #[serde(default, deserialize_with = "or_default")]
    pub slug: String,
    #[serde(default, deserialize_with = "or_default")]
    pub links: Links,
    #[serde(default, deserialize_with = "or_default")]
    pub summary: String,
    #[serde(default, deserialize_with = "or_default")]
    pub download_count: u64,
    #[serde(default, deserialize_with = "or_default")]
    pub thumbs_up_count: u64,
    #[serde(default, deserialize_with = "or_default")]
    pub categories: Vec<Category>,
    #[serde(default)]
    pub class_id: Option<u32>,
    #[serde(default, deserialize_with = "or_default")]
    pub authors: Vec<Author>,
    #[serde(default)]
    pub logo: Option<Asset>,
    #[serde(default, deserialize_with = "or_default")]
    pub screenshots: Vec<Asset>,
    /// The newest files for each Minecraft version and loader.
    #[serde(default, deserialize_with = "or_default")]
    pub latest_files_indexes: Vec<FileIndex>,
    #[serde(default, deserialize_with = "or_default")]
    pub date_created: String,
    #[serde(default, deserialize_with = "or_default")]
    pub date_modified: String,
    #[serde(default, deserialize_with = "or_default")]
    pub date_released: String,
    /// `Some(false)`: only a browser may download its files.
    #[serde(default)]
    pub allow_mod_distribution: Option<bool>,
}

impl Project {
    /// `None` for a section that rmlib does not know.
    pub fn class(&self) -> Option<ProjectClass> {
        self.class_id.and_then(ProjectClass::from_id)
    }

    /// `None` if the author lets only a browser download it.
    pub fn download_url<'a>(&self, file: &'a ProjectFile) -> Option<&'a str> {
        let allowed = self.allow_mod_distribution != Some(false);
        Some(file.download_url.as_str()).filter(|url| allowed && !url.is_empty())
    }

    /// The page of a file on the site.
    pub fn file_page(&self, file_id: u32) -> String {
        const SITE: &str = "https://www.curseforge.com/";
        let page = self.links.website_url.trim_end_matches('/');
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:%".contains(c);
        match page.starts_with(SITE) && page.chars().all(plain) {
            true => format!("{page}/files/{file_id}"),
            // Leads to the page of the project
            false => format!("{SITE}projects/{}", self.id),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[non_exhaustive]
pub struct SearchResponse {
    pub hits: Vec<Project>,
    pub offset: u32,
    pub limit: u32,
    /// All that match; only the first [`MAX_RESULTS`](super::super::MAX_RESULTS) can be
    /// asked for.
    pub total_hits: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct FingerprintMatch {
    /// Of the project.
    pub id: u32,
    pub file: ProjectFile,
}
