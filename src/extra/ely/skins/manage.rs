use reqwest::Method;
use reqwest::multipart::{Form, Part};
use serde_json::Value;

use super::client::{ElySkins, send_json};
use super::dto::*;
use super::error::ElySkinsError;

/// Upload limit enforced by the site, in bytes.
pub const MAX_SKIN_SIZE: usize = 196_608;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

pub(super) fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(PNG_SIGNATURE)
}

/// Check that `bytes` can be uploaded and return the image width and height.
///
/// Dimensions are not restricted here: the site accepts 64x64 and decides about the rest.
pub fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32), ElySkinsError> {
    let invalid = |message: String| Err(ElySkinsError::InvalidArgument(message));
    if !is_png(bytes) || bytes.get(12..16) != Some(b"IHDR".as_slice()) || bytes.len() < 24 {
        return invalid("the skin must be a PNG image".into());
    }
    if bytes.len() > MAX_SKIN_SIZE {
        return invalid(format!("the skin is larger than {MAX_SKIN_SIZE} bytes"));
    }
    let number = |at: usize| u32::from_be_bytes([0, 1, 2, 3].map(|i| bytes[at + i]));
    Ok((number(16), number(20)))
}

pub(super) fn normalize_color(color: &str) -> Result<String, ElySkinsError> {
    let hex = color.trim_start_matches('#');
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ElySkinsError::InvalidArgument(format!(
            "expected a color like 3c8c78, got {color:?}"
        )));
    }
    Ok(hex.to_string())
}

/// Skin ID and ownership from an upload response URL: `/skins/s{id}` or `/skins/s{id}/edit`.
fn parse_upload_url(url: &str) -> Option<(u64, bool)> {
    let rest = url.strip_prefix("/skins/s")?;
    let (id, mine) = match rest.strip_suffix("/edit") {
        Some(id) => (id, true),
        None => (rest, false),
    };
    Some((id.parse().ok()?, mine))
}

fn merge_edit(skin: SkinInfo, edit: &SkinEdit) -> Result<SkinFields, ElySkinsError> {
    let invalid = |message: &str| Err(ElySkinsError::InvalidArgument(message.into()));
    if *edit == SkinEdit::default() {
        return invalid("nothing to change");
    }
    if edit.name.as_ref().is_some_and(|s| s.chars().count() > 50) {
        return invalid("the name is longer than 50 characters");
    }
    if edit
        .description
        .as_ref()
        .is_some_and(|s| s.chars().count() > 500)
    {
        return invalid("the description is longer than 500 characters");
    }
    if let Some(tags) = &edit.tags {
        if tags.len() > 5 {
            return invalid("a skin can have at most 5 tags");
        }
        if tags.iter().any(|t| t.contains(',') || t.trim().is_empty()) {
            return invalid("tags cannot be empty or contain commas");
        }
    }
    let color = match &edit.color {
        Some(color) => normalize_color(color)?,
        None => skin
            .color
            .unwrap_or_default()
            .trim_start_matches('#')
            .to_string(),
    };
    Ok(SkinFields {
        name: edit.name.clone().or(skin.name).unwrap_or_default(),
        description: edit
            .description
            .clone()
            .or(skin.description)
            .unwrap_or_default(),
        kind: edit.kind.map(SkinKind::id).or(skin.kind).unwrap_or(0),
        color,
        tags: edit.tags.as_ref().unwrap_or(&skin.tags).join(","),
        is_slim: u8::from(edit.slim.unwrap_or(skin.is_slim)),
    })
}

impl ElySkins {
    /// Upload a PNG. The site detects the arm model itself; fix it with [`ElySkins::edit`].
    ///
    /// If the image already exists, no new skin is created: check [`UploadResult::mine`].
    pub async fn upload(&self, png: Vec<u8>) -> Result<UploadResult, ElySkinsError> {
        png_dimensions(&png)?;
        let path = "/api/legacy/skins";
        let part = Part::bytes(png)
            .file_name("skin.png")
            .mime_str("image/png")?;
        let request = self
            .request(Method::POST, path, true)?
            .multipart(Form::new().part("file", part));
        let response: Value = send_json(request, path).await?;
        let (id, mine) = response
            .get("url")
            .and_then(Value::as_str)
            .and_then(parse_upload_url)
            .ok_or_else(|| {
                ElySkinsError::InvalidResponse("the upload response has no skin URL".into())
            })?;
        let skin = self.info(id).await?;
        Ok(UploadResult { id, mine, skin })
    }

    /// Combine `edit` with the current values without sending anything.
    pub async fn prepare_edit(
        &self,
        id: u64,
        edit: &SkinEdit,
    ) -> Result<SkinFields, ElySkinsError> {
        self.whoami().await?;
        let path = format!("/skins/s{id}/edit");
        let (final_path, skin) = self.page_data::<SkinInfo>(&path, &[], "skin", true).await?;
        // The edit page of someone else's skin redirects to its public page.
        if !final_path.ends_with("/edit") {
            return Err(ElySkinsError::NotOwner(id));
        }
        merge_edit(skin, edit)
    }

    /// Edit a skin of the current account.
    pub async fn edit(&self, id: u64, edit: &SkinEdit) -> Result<SkinInfo, ElySkinsError> {
        let fields = self.prepare_edit(id, edit).await?;
        let path = format!("/api/legacy/skins/{id}");
        let request = self.request(Method::PUT, &path, true)?.form(&fields);
        send_json::<Value>(request, &path).await?;
        self.info(id).await
    }

    /// Check that a skin can be deleted, without deleting it.
    pub async fn prepare_delete(&self, id: u64) -> Result<SkinInfo, ElySkinsError> {
        let account = self.whoami().await?;
        let skin = self.info(id).await?;
        if skin.uploader.as_ref().map(|u| u.id) != Some(account.id) {
            return Err(ElySkinsError::NotOwner(id));
        }
        if account.skin_id() == Some(id) {
            return Err(ElySkinsError::InvalidArgument(format!(
                "skin {id} is being worn; wear another one or take it off first"
            )));
        }
        Ok(skin)
    }

    /// Permanently delete a skin of the current account. Returns what was deleted.
    pub async fn delete(&self, id: u64) -> Result<SkinInfo, ElySkinsError> {
        let skin = self.prepare_delete(id).await?;
        let path = format!("/api/legacy/skins/{id}");
        let request = self.request(Method::DELETE, &path, true)?;
        send_json::<Value>(request, &path).await?;
        Ok(skin)
    }

    /// Wear any skin from the catalogue.
    pub async fn apply(&self, id: u64) -> Result<ApplyResult, ElySkinsError> {
        if id == 0 {
            return Err(ElySkinsError::InvalidArgument(
                "skin ID cannot be 0; use takeoff to remove the skin".into(),
            ));
        }
        self.wear(id).await
    }

    /// Remove the current skin from the account; it is not deleted.
    pub async fn takeoff(&self) -> Result<ApplyResult, ElySkinsError> {
        self.wear(0).await
    }

    async fn wear(&self, id: u64) -> Result<ApplyResult, ElySkinsError> {
        let previous = self.whoami().await?.skin_id();
        let path = "/api/legacy/users/skin";
        let request = self
            .request(Method::PUT, path, true)?
            .form(&[("skinId", id)]);
        send_json::<Value>(request, &format!("skin {id}")).await?;
        let current = self.whoami().await?.skin_id();
        if current.unwrap_or(0) != id {
            return Err(ElySkinsError::InvalidResponse(format!(
                "the request succeeded but the worn skin is {}",
                current.unwrap_or(0)
            )));
        }
        Ok(ApplyResult { previous, current })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_url_tells_ownership() {
        assert_eq!(parse_upload_url("/skins/s12/edit"), Some((12, true)));
        assert_eq!(parse_upload_url("/skins/s12"), Some((12, false)));
        assert_eq!(parse_upload_url("/skins/s12/other"), None);
        assert_eq!(parse_upload_url("https://evil/skins/s1"), None);
    }

    #[test]
    fn png_checks() {
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(b"\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x20");
        assert_eq!(png_dimensions(&png).unwrap(), (64, 32));
        assert!(png_dimensions(&png[..20]).is_err());
        assert!(png_dimensions(b"GIF89a").is_err());
        png.resize(MAX_SKIN_SIZE + 1, 0);
        assert!(png_dimensions(&png).is_err());
    }
}
