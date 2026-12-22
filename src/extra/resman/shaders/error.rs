#[derive(Debug)]
pub enum ShaderError {
    Io(std::io::Error),
    NotFound(String),
    InvalidArgument(String),
}
impl std::fmt::Display for ShaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::NotFound(e) | Self::InvalidArgument(e) => f.write_str(e),
        }
    }
}
impl std::error::Error for ShaderError {}
impl From<std::io::Error> for ShaderError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
