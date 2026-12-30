use super::client::{CurseForge, GAME};
use super::dto::{Paged, Project, ProjectClass, SearchResponse, SearchSort, loader_number};
use super::error::CurseForgeError;

pub const MAX_PAGE_SIZE: u32 = 50;
/// CurseForge answers nothing beyond this.
pub const MAX_RESULTS: u32 = 10_000;
const MAX_GAME_VERSIONS: usize = 4;
const MAX_LOADERS: usize = 5;
const MAX_CATEGORIES: usize = 10;

/// Values of one kind are alternatives; different kinds have to fit all.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SearchOptions {
    pub query: Option<String>,
    pub class: Option<ProjectClass>,
    pub game_versions: Vec<String>,
    /// CurseForge takes them only together with `game_versions`.
    pub loaders: Vec<String>,
    /// Numbers from [`CurseForge::categories`].
    pub categories: Vec<u32>,
    pub sort: Option<SearchSort>,
    /// From 1.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

fn invalid<T>(message: impl Into<String>) -> Result<T, CurseForgeError> {
    Err(CurseForgeError::InvalidArgument(message.into()))
}

/// The index of the first result of a page and how many to ask for.
pub(super) fn page_range(page: u32, limit: u32) -> Result<(u32, u32), CurseForgeError> {
    let limit = limit.clamp(1, MAX_PAGE_SIZE);
    let index = page.max(1).saturating_sub(1).saturating_mul(limit);
    if index >= MAX_RESULTS {
        return invalid(format!(
            "CurseForge shows only the first {MAX_RESULTS} results; narrow the search"
        ));
    }
    Ok((index, limit.min(MAX_RESULTS - index)))
}

pub(super) fn loader_numbers(names: &[String]) -> Result<Vec<u32>, CurseForgeError> {
    let number = |name: &String| match loader_number(name) {
        Some(number) => Ok(number),
        None => invalid(format!("CurseForge has no loader {name:?}")),
    };
    names.iter().map(number).collect()
}

pub(super) fn by_slug(slug: &str, class: Option<ProjectClass>) -> Vec<(&'static str, String)> {
    let mut query = vec![("gameId", GAME.to_string()), ("slug", slug.to_string())];
    query.extend(class.map(|class| ("classId", class.id().to_string())));
    query
}

impl SearchOptions {
    fn to_query(&self) -> Result<Vec<(&'static str, String)>, CurseForgeError> {
        let mut query = vec![("gameId", GAME.to_string())];
        query.extend(self.class.map(|class| ("classId", class.id().to_string())));
        let text = self.query.as_deref().map(str::trim);
        let text = text.filter(|text| !text.is_empty());
        query.extend(text.map(|text| ("searchFilter", text.to_string())));

        for (count, most, what) in [
            (
                self.game_versions.len(),
                MAX_GAME_VERSIONS,
                "Minecraft versions",
            ),
            (self.loaders.len(), MAX_LOADERS, "loaders"),
            (self.categories.len(), MAX_CATEGORIES, "categories"),
        ] {
            if count > most {
                return invalid(format!(
                    "CurseForge takes at most {most} {what} in a search"
                ));
            }
        }
        if !self.loaders.is_empty() && self.game_versions.is_empty() {
            return invalid("CurseForge filters by loader only together with a Minecraft version");
        }
        match &self.game_versions[..] {
            [] => {}
            [one] => query.push(("gameVersion", one.clone())),
            several => query.push(("gameVersions", serde_json::to_string(several)?)),
        }
        match &loader_numbers(&self.loaders)?[..] {
            [] => {}
            [one] => query.push(("modLoaderType", one.to_string())),
            several => query.push(("modLoaderTypes", serde_json::to_string(several)?)),
        }
        match &self.categories[..] {
            [] => {}
            [one] => query.push(("categoryId", one.to_string())),
            several => query.push(("categoryIds", serde_json::to_string(several)?)),
        }
        if let Some((field, order)) = self.sort.map(SearchSort::query) {
            query.push(("sortField", field.to_string()));
            query.push(("sortOrder", order.to_string()));
        }
        let page = self.page.unwrap_or(1);
        let (index, size) = page_range(page, self.limit.unwrap_or(MAX_PAGE_SIZE))?;
        query.push(("index", index.to_string()));
        query.push(("pageSize", size.to_string()));
        Ok(query)
    }
}

impl CurseForge {
    pub async fn search(&self, options: &SearchOptions) -> Result<SearchResponse, CurseForgeError> {
        let query = options.to_query()?;
        let found: Paged<Project> = self.get("/v1/mods/search", &query).await?;
        Ok(SearchResponse {
            hits: found.data,
            offset: found.pagination.index,
            limit: found.pagination.page_size,
            total_hits: found.pagination.total_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(options: &SearchOptions) -> String {
        let query = options.to_query().unwrap();
        let pairs = query.iter().map(|(key, value)| format!("{key}={value}"));
        pairs.collect::<Vec<_>>().join("&")
    }

    #[test]
    fn one_value_and_several_have_their_own_parameters() {
        let mut options = SearchOptions::default();
        assert_eq!(query(&options), "gameId=432&index=0&pageSize=50");
        options.query = Some(" jei ".into());
        options.class = Some(ProjectClass::Mod);
        options.game_versions = vec!["1.21.1".into()];
        options.loaders = vec!["NeoForge".into()];
        options.categories = vec![420];
        options.sort = Some(SearchSort::Downloads);
        options.page = Some(3);
        options.limit = Some(20);
        assert_eq!(
            query(&options),
            "gameId=432&classId=6&searchFilter=jei&gameVersion=1.21.1&modLoaderType=6\
             &categoryId=420&sortField=6&sortOrder=desc&index=40&pageSize=20"
        );
        options.game_versions.push("1.21".into());
        options.loaders = vec!["quilt".into(), "fabric".into()];
        options.categories.push(421);
        options.sort = Some(SearchSort::Name);
        let text = query(&options);
        assert!(text.contains(r#"&gameVersions=["1.21.1","1.21"]&modLoaderTypes=[5,4]"#));
        assert!(text.contains("&categoryIds=[420,421]&sortField=4&sortOrder=asc&"));
    }

    #[test]
    fn what_curseforge_does_not_answer_is_refused() {
        let refused = |change: fn(&mut SearchOptions)| {
            let mut options = SearchOptions::default();
            change(&mut options);
            options.to_query().unwrap_err().to_string()
        };
        assert!(refused(|o| o.loaders = vec!["fabric".into()]).contains("Minecraft version"));
        assert!(refused(|o| o.game_versions = vec!["1".into(); 5]).contains("at most 4"));
        assert!(refused(|o| o.categories = vec![1; 11]).contains("at most 10"));
        let unknown = refused(|o| {
            o.game_versions = vec!["1.21".into()];
            o.loaders = vec!["risugami".into()];
        });
        assert!(unknown.contains("risugami"));
        assert!(refused(|o| o.page = Some(201)).contains("first 10000"));
        assert!(refused(|o| o.page = Some(u32::MAX)).contains("first 10000"));
    }

    #[test]
    fn the_last_page_ends_at_the_limit() {
        assert_eq!(page_range(1, 0).unwrap(), (0, 1));
        assert_eq!(page_range(0, 500).unwrap(), (0, 50));
        assert_eq!(page_range(200, 50).unwrap(), (9950, 50));
        assert_eq!(page_range(334, 30).unwrap(), (9990, 10));
    }
}
