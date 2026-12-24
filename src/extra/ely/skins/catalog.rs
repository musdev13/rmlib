use std::path::Path;

use reqwest::Method;

use super::client::{ElySkins, send, send_json};
use super::dto::*;
use super::error::ElySkinsError;
use super::manage::{is_png, normalize_color};

impl ElySkins {
    /// Browse the public catalogue.
    pub async fn list(&self, filter: &SkinFilter) -> Result<SkinPage, ElySkinsError> {
        let path = "/api/legacy/skins";
        let request = self
            .request(Method::GET, path, false)?
            .query(&build_query(filter)?);
        send_json(request, path).await
    }

    /// Skins uploaded by the current account. `filter.uploader` is ignored.
    pub async fn mine(&self, filter: &SkinFilter) -> Result<SkinPage, ElySkinsError> {
        let filter = SkinFilter {
            uploader: Some(self.whoami().await?.nickname),
            ..filter.clone()
        };
        self.list(&filter).await
    }

    /// Skins the current account saved ("cubed"), including other people's.
    pub async fn stored(&self, filter: &SkinFilter) -> Result<SkinPage, ElySkinsError> {
        self.whoami().await?;
        let query = build_query(filter)?;
        Ok(self
            .page_data("/skins/stored", &query, "skins", true)
            .await?
            .1)
    }

    /// Tag suggestions for a search term.
    pub async fn tags(&self, term: &str) -> Result<Vec<String>, ElySkinsError> {
        let path = "/api/legacy/tags";
        let request = self.request(Method::GET, path, false)?;
        send_json(request.query(&[("term", term)]), path).await
    }

    /// User suggestions for a search term.
    pub async fn users(&self, term: &str) -> Result<Vec<ElyUser>, ElySkinsError> {
        let path = "/api/legacy/search";
        let request = self.request(Method::GET, path, false)?;
        send_json(request.query(&[("term", term)]), path).await
    }

    pub async fn info(&self, id: u64) -> Result<SkinInfo, ElySkinsError> {
        let path = format!("/skins/s{id}");
        Ok(self.page_data(&path, &[], "skin", false).await?.1)
    }

    /// Download the PNG texture of a skin.
    pub async fn download(&self, id: u64, format: SkinFormat) -> Result<Vec<u8>, ElySkinsError> {
        let path = format!("/skins/s{id}/download");
        let format = match format {
            SkinFormat::Original => "original",
            SkinFormat::Convert => "convert",
        };
        let request = self.request(Method::GET, &path, false)?;
        let bytes = send(request.query(&[("format", format)]), &path)
            .await?
            .bytes()
            .await?;
        if !is_png(&bytes) {
            return Err(ElySkinsError::InvalidResponse("expected a PNG".into()));
        }
        Ok(bytes.to_vec())
    }

    /// The account and the skin it wears.
    pub async fn whoami(&self) -> Result<ElyAccount, ElySkinsError> {
        let (_, user): (_, ElyAccount) = self.page_data("/skins", &[], "currentUser", true).await?;
        if user.id == 0 {
            return Err(ElySkinsError::NotAuthenticated(
                "Ely.by does not accept this key; sign in on the site and import it again".into(),
            ));
        }
        Ok(user)
    }
}

/// Write a texture to disk, refusing to replace an existing file unless `overwrite` is set.
pub fn save_png(path: &Path, bytes: &[u8], overwrite: bool) -> Result<(), ElySkinsError> {
    if !overwrite && path.exists() {
        return Err(ElySkinsError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", path.display()),
        )));
    }
    Ok(musutils::fs::write_atomic(path, bytes)?)
}

fn build_query(filter: &SkinFilter) -> Result<Vec<(&'static str, String)>, ElySkinsError> {
    let mut query = vec![("page", filter.page.max(1).to_string())];
    if let Some(sort) = filter.sort {
        let sort = match sort {
            SkinSort::Best => "best",
            SkinSort::Time => "time",
        };
        query.push(("sort", sort.into()));
    }
    if let Some(skin_type) = filter.skin_type {
        let skin_type = match skin_type {
            SkinType::Old => "old",
            SkinType::New => "new",
            SkinType::Slim => "slim",
        };
        query.push(("type", skin_type.into()));
    }
    if let Some(kind) = filter.kind {
        query.push(("kind", kind.name().into()));
    }
    if let Some(color) = &filter.color {
        query.push(("color", normalize_color(color)?));
    }
    if filter.sensitive {
        query.push(("showSensitiveContent", "1".into()));
    }
    for tag in &filter.tags {
        query.push(("tags[]", tag.clone()));
    }
    if let Some(uploader) = &filter.uploader {
        query.push(("uploader", uploader.clone()));
    }
    Ok(query)
}
