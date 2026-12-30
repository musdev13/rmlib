use super::client::CurseForge;
use super::dto::{Data, Paged, Project, ProjectClass};
use super::error::CurseForgeError;
use super::search::by_slug;

const BATCH: usize = 1000;

impl CurseForge {
    pub async fn project(&self, id: u32) -> Result<Project, CurseForgeError> {
        let found: Data<Project> = self.get(&format!("/v1/mods/{id}"), &[]).await?;
        Ok(found.data)
    }

    /// Many at once. Those that are not there are absent.
    pub async fn projects(&self, ids: &[u32]) -> Result<Vec<Project>, CurseForgeError> {
        let mut all = Vec::new();
        for batch in ids.chunks(BATCH) {
            let body = serde_json::json!({ "modIds": batch });
            let found: Data<Vec<Project>> = self.post("/v1/mods", &body).await?;
            all.extend(found.data);
        }
        Ok(all)
    }

    /// By the number or the name in the address. Of projects that share a name a mod wins.
    pub async fn find_project(
        &self,
        id_or_slug: &str,
        class: Option<ProjectClass>,
    ) -> Result<Project, CurseForgeError> {
        if let Ok(id) = id_or_slug.parse() {
            return self.project(id).await;
        }
        let valid = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
        if id_or_slug.is_empty() || !id_or_slug.chars().all(valid) {
            return Err(CurseForgeError::InvalidArgument(format!(
                "{id_or_slug:?} is neither a project number nor a name from an address"
            )));
        }
        let query = by_slug(id_or_slug, class);
        let found: Paged<Project> = self.get("/v1/mods/search", &query).await?;
        let mut found = found.data;
        found.retain(|project| project.slug.eq_ignore_ascii_case(id_or_slug));
        found.sort_by_key(|project| project.class() != Some(ProjectClass::Mod));
        let first = found.into_iter().next();
        first.ok_or_else(|| CurseForgeError::NotFound(id_or_slug.to_string()))
    }

    /// HTML written by the author.
    pub async fn description(&self, id: u32) -> Result<String, CurseForgeError> {
        let found: Data<String> = self.get(&format!("/v1/mods/{id}/description"), &[]).await?;
        Ok(found.data)
    }
}
