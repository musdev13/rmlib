//! A local stand-in for the Modrinth API.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use rmlib::extra::modrinth::hash;
use serde_json::{Value, json};

/// A Modrinth that knows the given versions; `latest` maps old to new ids.
#[derive(Default)]
pub struct Catalog {
    pub versions: Vec<Value>,
    pub latest: HashMap<String, String>,
    pub files: HashMap<String, Vec<u8>>,
    /// Projects that do not run on servers.
    pub client_only: HashSet<String>,
    /// Those that are not mods.
    pub types: HashMap<String, String>,
    /// Requests with this in their path get an error.
    pub down: Option<&'static str>,
    /// The paths of all requests.
    pub asked: Vec<String>,
}

impl Catalog {
    /// `jar` is both the name and the content of the only file.
    pub fn version(&mut self, id: &str, project: &str, date: u32, jar: &str, deps: Value) {
        self.files.insert(format!("/files/{jar}"), jar.into());
        self.versions.push(json!({
            "id": id, "project_id": project, "version_number": id,
            "version_type": "release",
            "date_published": format!("2024-01-{date:02}T00:00:00Z"),
            "game_versions": ["1.21.1"], "loaders": ["fabric"],
            "dependencies": deps,
            "files": [{
                "filename": jar, "primary": true, "url": format!("BASE/files/{jar}"),
                "hashes": {
                    "sha1": hash::sha1_bytes(jar.as_bytes()),
                    "sha512": hash::sha512_bytes(jar.as_bytes()),
                },
            }],
        }));
    }

    pub fn set(&mut self, id: &str, key: &str, value: Value) {
        let version = self.versions.iter_mut().find(|v| v["id"] == id).unwrap();
        version[key] = value;
    }

    pub fn by_id(&self, id: &str) -> Option<&Value> {
        self.versions.iter().find(|v| v["id"] == id)
    }

    fn project(&self, id: &str) -> Option<Value> {
        let known = |v: &&Value| v["project_id"] == id;
        let loaders = &self.versions.iter().find(known)?["loaders"];
        let kind = self.types.get(id).map_or("mod", String::as_str);
        Some(json!({"id": id, "slug": id, "project_type": kind,
            "title": format!("Mod {id}"), "loaders": loaders,
            "server_side": if self.client_only.contains(id) { "unsupported" } else { "optional" }}))
    }

    fn answer(&self, path: &str, body: &Value) -> Option<Vec<u8>> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        if let Some(file) = self.files.get(path) {
            return Some(file.clone());
        }
        let by_hashes = |update: bool| {
            let mut found = serde_json::Map::new();
            for wanted in body["hashes"].as_array()? {
                let installed = self
                    .versions
                    .iter()
                    .find(|v| v["files"][0]["hashes"]["sha1"] == *wanted);
                let Some(version) = installed else {
                    continue;
                };
                let answer = if update {
                    let id = version["id"].as_str()?;
                    // Asked for Quilt alone: `<id>@quilt` or nothing
                    if body["loaders"] == json!(["quilt"]) {
                        if let Some(id) = self.latest.get(&format!("{id}@quilt")) {
                            let version = self.by_id(id)?.clone();
                            found.insert(wanted.as_str()?.to_string(), version);
                        }
                        continue;
                    }
                    self.latest
                        .get(id)
                        .map_or(Some(version), |id| self.by_id(id))?
                } else {
                    version
                };
                found.insert(wanted.as_str()?.to_string(), answer.clone());
            }
            Some(Value::Object(found))
        };
        // `ids=["A","B"]` in percent-encoding
        let ids = || query.split("%22").skip(1).step_by(2);
        let value = if path == "/version_files" {
            by_hashes(false)?
        } else if path == "/version_files/update" {
            by_hashes(true)?
        } else if let Some(id) = path.strip_prefix("/version/") {
            self.by_id(id)?.clone()
        } else if let Some(sha1) = path.strip_prefix("/version_file/") {
            let has = |v: &&Value| v["files"][0]["hashes"]["sha1"] == sha1;
            self.versions.iter().find(has)?.clone()
        } else if path == "/projects" {
            Value::Array(ids().filter_map(|id| self.project(id)).collect())
        } else if path == "/versions" {
            Value::Array(ids().filter_map(|id| self.by_id(id).cloned()).collect())
        } else if let Some(project) = path.strip_prefix("/project/").filter(|p| !p.contains('/')) {
            self.project(project)?
        } else {
            let project = path.strip_prefix("/project/")?.strip_suffix("/version")?;
            let all = self.versions.iter().filter(|v| v["project_id"] == project);
            Value::Array(all.cloned().collect())
        };
        Some(serde_json::to_vec(&value).unwrap())
    }
}

pub fn serve(catalog: Arc<Mutex<Catalog>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let url = base.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let catalog = Arc::clone(&catalog);
            let base = url.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() <= 2 {
                        break;
                    }
                    let line = line.to_ascii_lowercase();
                    if let Some(value) = line.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let path = request.split(' ').nth(1).unwrap_or_default();
                let mut catalog = catalog.lock().unwrap();
                catalog.asked.push(path.to_string());
                let down = catalog.down.is_some_and(|part| path.contains(part));
                let found = catalog.answer(path, &body).filter(|_| !down);
                let status = match found {
                    _ if down => 503,
                    Some(_) => 200,
                    None => 404,
                };
                drop(catalog);
                let mut data = found.unwrap_or_default();
                if data.first() == Some(&b'{') || data.first() == Some(&b'[') {
                    data = String::from_utf8(data)
                        .unwrap()
                        .replace("BASE", &base)
                        .into_bytes();
                }
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&data);
            });
        }
    });
    base
}
