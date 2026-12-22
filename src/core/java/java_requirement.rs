use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaRequirement {
    // Mojang runtime name, also the directory name under runtime_path
    pub component: String,
    pub major: u32,
}

// Version files without javaVersion are old ones, the official launcher runs them on Java 8
pub fn required_java(version_json: &Value) -> JavaRequirement {
    let java = version_json.get("javaVersion");
    let component = java
        .and_then(|j| j.get("component"))
        .and_then(Value::as_str)
        .unwrap_or("jre-legacy");
    let major = java
        .and_then(|j| j.get("majorVersion"))
        .and_then(Value::as_u64)
        .unwrap_or(8);
    JavaRequirement {
        component: component.to_string(),
        major: major as u32,
    }
}
