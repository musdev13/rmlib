use super::client::{CurseForge, GAME};
use super::dto::{Category, Data, ProjectClass};
use super::error::CurseForgeError;

impl CurseForge {
    /// The categories of a section, or all with the sections among them.
    pub async fn categories(
        &self,
        class: Option<ProjectClass>,
    ) -> Result<Vec<Category>, CurseForgeError> {
        let mut query = vec![("gameId", GAME.to_string())];
        query.extend(class.map(|class| ("classId", class.id().to_string())));
        let found: Data<Vec<Category>> = self.get("/v1/categories", &query).await?;
        Ok(found.data)
    }
}
