use super::error::ShaderError;
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Local,
    Modrinth,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Priority(Vec<Source>);
impl Default for Priority {
    fn default() -> Self {
        Self(vec![Source::Local])
    }
}
impl Priority {
    pub fn parse(s: &str) -> Result<Self, ShaderError> {
        let mut v = Vec::new();
        for p in s.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let x = match p {
                "local" => Source::Local,
                "modrinth" if cfg!(feature = "modrinth") => Source::Modrinth,
                "modrinth" => {
                    return Err(ShaderError::InvalidArgument(
                        "priority source modrinth requires the rmlib `modrinth` feature".into(),
                    ));
                }
                _ => {
                    return Err(ShaderError::InvalidArgument(format!(
                        "unknown priority source {p:?}"
                    )));
                }
            };
            if !v.contains(&x) {
                v.push(x)
            }
        }
        if v.is_empty() {
            return Err(ShaderError::InvalidArgument(
                "priority must contain at least one source".into(),
            ));
        }
        Ok(Self(v))
    }
    pub fn sources(&self) -> &[Source] {
        &self.0
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FallbackPolicy {
    #[default]
    Placeholder,
    Skip,
}
