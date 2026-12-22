#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Table,
    Plain,
}
impl Format {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "json" => Ok(Self::Json),
            "table" => Ok(Self::Table),
            "plain" => Ok(Self::Plain),
            _ => Err(format!("unknown format {s:?}")),
        }
    }
}
pub fn render(list: &[super::ShaderInfo], format: Format) -> String {
    match format {
        Format::Json => serde_json::to_string_pretty(list).unwrap_or_default(),
        Format::Plain => list
            .iter()
            .map(|x| {
                format!(
                    "{}\t{}\t{}",
                    x.filename,
                    if x.enabled { "enabled" } else { "disabled" },
                    x.path.display()
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Format::Table => {
            let mut s = format!("{:<32} {:<8} {:>12} PATH\n", "SHADER", "STATE", "SIZE");
            for x in list {
                s.push_str(&format!(
                    "{:<32} {:<8} {:>12} {}\n",
                    x.filename,
                    if x.enabled { "enabled" } else { "disabled" },
                    x.size,
                    x.path.display()
                ));
            }
            s
        }
    }
}
pub fn info_as(i: &super::ShaderInfo, format: Format) -> String {
    render(std::slice::from_ref(i), format)
}
