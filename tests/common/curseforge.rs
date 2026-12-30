//! A local stand-in for the CurseForge API and the servers of its files.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};
use sha1::Digest;

pub const KEY: &str = "$2a$10$test-key";

#[derive(Default)]
pub struct Data {
    pub projects: Vec<Value>,
    pub files: Vec<Value>,
    pub contents: HashMap<String, Vec<u8>>,
    /// Addresses that answer with this status and `Retry-After`.
    pub fail: HashMap<String, (u16, Option<u32>)>,
    /// Addresses that send only a half of the content, this many times.
    pub cut: HashMap<String, usize>,
    /// The method and address of each request, and the key that came with it.
    pub seen: Vec<(String, Option<String>)>,
    /// The fingerprints of each request about them.
    pub prints: Vec<Vec<u64>>,
}

/// `BASE` in an answer is the address of this server, `OTHER` that of a foreign one.
#[derive(Clone)]
pub struct Site {
    pub base: String,
    pub data: Arc<Mutex<Data>>,
    /// What the foreign server was asked for.
    pub foreign: Arc<Mutex<Data>>,
}

pub fn sha1(bytes: &[u8]) -> String {
    let hash = sha1::Sha1::digest(bytes);
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    key: Option<String>,
    body: Value,
}

fn read(stream: &std::net::TcpStream) -> Request {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let (mut length, mut key) = (0, None);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() <= 2 {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or_default();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap(),
            "x-api-key" => key = Some(value.trim().to_string()),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let mut words = first.split(' ');
    let method = words.next().unwrap_or_default().to_string();
    let address = words.next().unwrap_or_default();
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let query = query.split('&').filter_map(|pair| pair.split_once('='));
    Request {
        method,
        path: path.to_string(),
        query: query.map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        key,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    }
}

impl Data {
    fn page(&self, request: &Request, all: Vec<Value>) -> Value {
        let number = |name: &str, other| {
            let value = request.query.get(name);
            value.map_or(other, |value| value.parse::<usize>().unwrap())
        };
        let (index, size) = (number("index", 0), number("pageSize", 50));
        assert!(size <= 50 && index + size <= 10_000, "{index} {size}");
        let total = all.len();
        let page: Vec<Value> = all.into_iter().skip(index).take(size).collect();
        json!({"pagination": {
            "index": index, "pageSize": size, "resultCount": page.len(), "totalCount": total,
        }, "data": page})
    }

    fn project(&self, id: &Value) -> Option<Value> {
        let mut project = self.projects.iter().find(|p| p["id"] == *id)?.clone();
        let mut indexes = Vec::new();
        for file in self.files.iter().filter(|f| f["modId"] == *id) {
            let names: Vec<&str> = file["gameVersions"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let loaders = names.iter().filter_map(|n| loader(n)).map(Some);
            let mut loaders: Vec<Option<u32>> = loaders.collect();
            if loaders.is_empty() {
                loaders.push(None);
            }
            for game in names.iter().filter(|n| loader(n).is_none()) {
                for loader in &loaders {
                    let entry = json!({
                        "gameVersion": game, "fileId": file["id"], "modLoader": loader,
                        "filename": file["fileName"], "releaseType": file["releaseType"],
                    });
                    // The newest one, whatever its release type is
                    indexes.retain(|old: &Value| {
                        (&old["gameVersion"], &old["modLoader"])
                            != (&entry["gameVersion"], &entry["modLoader"])
                    });
                    indexes.push(entry);
                }
            }
        }
        project["latestFilesIndexes"] = Value::Array(indexes);
        Some(project)
    }

    fn known(&self, ids: &Value, key: &str) -> Vec<Value> {
        let ids = ids.as_array().cloned().unwrap_or_default();
        match key {
            "file" => {
                let known = |f: &&Value| ids.contains(&f["id"]);
                self.files.iter().filter(known).cloned().collect()
            }
            _ => ids.iter().filter_map(|id| self.project(id)).collect(),
        }
    }

    fn answer(&self, request: &Request) -> Option<Value> {
        let number = |text: &str| Some(json!(text.parse::<u32>().ok()?));
        let parts: Vec<&str> = request.path.trim_matches('/').split('/').collect();
        let query = |name: &str| request.query.get(name).map(String::as_str);
        Some(match (request.method.as_str(), &parts[..]) {
            ("GET", ["v1", "mods", "search"]) => {
                assert_eq!(query("gameId"), Some("432"));
                let fits = |p: &&Value| {
                    query("slug").is_none_or(|slug| p["slug"] == slug)
                        && query("classId")
                            .is_none_or(|class| p["classId"].as_u64() == class.parse().ok())
                        && query("searchFilter").is_none_or(|text| {
                            let name = p["name"].as_str().unwrap().to_lowercase();
                            name.contains(&text.to_lowercase())
                        })
                };
                let found = self.projects.iter().filter(fits);
                let found = found.filter_map(|p| self.project(&p["id"])).collect();
                self.page(request, found)
            }
            ("GET", ["v1", "mods", id]) => json!({"data": self.project(&number(id)?)?}),
            ("POST", ["v1", "mods"]) => json!({"data": self.known(&request.body["modIds"], "mod")}),
            ("GET", ["v1", "mods", id, "files"]) => {
                let id = number(id)?;
                let fits = |f: &&Value| {
                    let names = f["gameVersions"].as_array().unwrap();
                    let has = |wanted: &str| names.iter().any(|n| n == wanted);
                    f["modId"] == id
                        && query("gameVersion").is_none_or(has)
                        && query("modLoaderType").is_none_or(|wanted| {
                            let known = names.iter().filter_map(|n| loader(n.as_str()?));
                            known.map(|n| n.to_string()).any(|n| n == wanted)
                        })
                };
                self.page(request, self.files.iter().filter(fits).cloned().collect())
            }
            ("POST", ["v1", "mods", "files"]) => {
                json!({"data": self.known(&request.body["fileIds"], "file")})
            }
            ("GET", ["v1", "mods", _, "files", id]) => {
                let found = self.known(&json!([number(id)?]), "file").pop()?;
                json!({ "data": found })
            }
            ("GET", ["v1", "mods", _, "files", _, "changelog"]) => {
                json!({"data": "<p>Fixed <b>it</b></p>"})
            }
            ("GET", ["v1", "mods", _, "description"]) => {
                json!({"data": "<h2>About</h2><p>A &amp; B<br>next</p><script>bad()</script>"})
            }
            ("GET", ["v1", "categories"]) => json!({"data": [
                {"id": 6, "name": "Mods", "slug": "mc-mods", "isClass": true, "classId": null},
                {"id": 420, "name": "Storage", "slug": "storage", "classId": 6},
            ]}),
            ("POST", ["v1", "fingerprints", "432"]) => {
                let wanted = request.body["fingerprints"].as_array()?;
                let found = self.files.iter();
                let found = found.filter(|f| wanted.contains(&f["fileFingerprint"]));
                let found = found.map(|f| json!({"id": f["modId"], "file": f, "latestFiles": []}));
                json!({"data": {
                    "isCacheBuilt": true, "exactMatches": found.collect::<Vec<_>>(),
                    "partialMatches": [], "unmatchedFingerprints": null,
                }})
            }
            _ => return None,
        })
    }
}

fn loader(name: &str) -> Option<u32> {
    Some(match name {
        "Forge" => 1,
        "Fabric" => 4,
        "Quilt" => 5,
        "NeoForge" => 6,
        _ => return None,
    })
}

fn listen(data: Arc<Mutex<Data>>, foreign: Option<String>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let own = base.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (data, own, foreign) = (Arc::clone(&data), own.clone(), foreign.clone());
            let mut stream = stream.unwrap();
            std::thread::spawn(move || {
                let request = read(&stream);
                let mut data = data.lock().unwrap_or_else(|e| e.into_inner());
                let line = format!("{} {}", request.method, request.path);
                data.seen.push((line, request.key.clone()));
                if let Some(prints) = request.body["fingerprints"].as_array() {
                    let prints = prints.iter().filter_map(Value::as_u64).collect();
                    data.prints.push(prints);
                }
                let mut send = |status: u16, more: &str, body: &[u8], length: usize| {
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\n{more}Connection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body);
                };
                if let Some((status, after)) = data.fail.get(&request.path) {
                    let after = after.map(|s| format!("Retry-After: {s}\r\n"));
                    return send(*status, &after.unwrap_or_default(), b"no", 2);
                }
                if let Some(content) = data.contents.get(&request.path).cloned() {
                    if let Some(to) = content.strip_prefix(b"-> ") {
                        let to = String::from_utf8_lossy(to).replace("BASE", &own);
                        let to = to.replace("OTHER", foreign.as_deref().unwrap_or_default());
                        return send(302, &format!("Location: {to}\r\n"), b"", 0);
                    }
                    let half = match data.cut.get_mut(&request.path) {
                        Some(left) if *left > 0 => {
                            *left -= 1;
                            content.len() / 2
                        }
                        _ => content.len(),
                    };
                    return send(200, "", &content[..half], content.len());
                }
                if request.key.as_deref() != Some(KEY) {
                    return send(403, "", b"Forbidden", 9);
                }
                match data.answer(&request) {
                    Some(answer) => {
                        let text = answer.to_string().replace("BASE", &own);
                        send(200, "", text.as_bytes(), text.len())
                    }
                    None => send(404, "", b"", 0),
                }
            });
        }
    });
    base
}

impl Site {
    /// Also makes the library ask it instead of CurseForge: hold the environment lock.
    pub fn start() -> Self {
        let foreign: Arc<Mutex<Data>> = Arc::default();
        let other = listen(Arc::clone(&foreign), None);
        let data: Arc<Mutex<Data>> = Arc::default();
        let base = listen(Arc::clone(&data), Some(other));
        // SAFETY: the caller holds the environment lock
        unsafe { std::env::set_var("RML_CURSEFORGE_API", &base) };
        Self {
            base,
            data,
            foreign,
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap()
    }

    /// `class` is 6 for a mod, 12 for a resource pack, 4471 for a modpack.
    pub fn project(&self, id: u32, class: u32, slug: &str) -> &Self {
        let section = if class == 6 { "mc-mods" } else { "other" };
        self.lock().projects.push(json!({
            "id": id, "gameId": 432, "classId": class, "slug": slug,
            "name": format!("Project {slug}"), "summary": "About it", "downloadCount": id * 10,
            "authors": [{"id": 1, "name": "someone", "url": ""}],
            "links": {
                "websiteUrl": format!("https://www.curseforge.com/minecraft/{section}/{slug}"),
                "wikiUrl": null, "issuesUrl": null, "sourceUrl": null,
            },
            "logo": null, "allowModDistribution": true,
        }));
        self
    }

    /// The number is also the day it was made on; `versions` are separated by spaces.
    pub fn file(&self, id: u32, project: u32, name: &str, content: &[u8], versions: &str) -> &Self {
        let path = format!("/files/{id}/{name}");
        let mut data = self.lock();
        data.contents.insert(path.clone(), content.to_vec());
        data.files.push(json!({
            "id": id, "gameId": 432, "modId": project, "isAvailable": true,
            "displayName": format!("v{id}"), "fileName": name, "releaseType": 1,
            "hashes": [
                {"value": "d41d8cd98f00b204e9800998ecf8427e", "algo": 2},
                {"value": sha1(content), "algo": 1},
            ],
            "fileDate": format!("2024-01-01T00:{:02}:{:02}.5Z", id / 60 % 60, id % 60),
            "fileLength": content.len(),
            "downloadUrl": format!("BASE{path}"),
            "gameVersions": versions.split(' ').collect::<Vec<_>>(),
            "dependencies": [], "isServerPack": false,
            "fileFingerprint": rmlib::extra::curseforge::fingerprint(content),
        }));
        self
    }

    pub fn set(&self, file: u32, key: &str, value: Value) -> &Self {
        let mut data = self.lock();
        let found = data.files.iter_mut().find(|f| f["id"] == file);
        found.unwrap()[key] = value;
        drop(data);
        self
    }

    pub fn requires(&self, file: u32, projects: &[u32]) -> &Self {
        let all = projects
            .iter()
            .map(|id| json!({"modId": id, "relationType": 3}));
        self.set(file, "dependencies", all.collect())
    }

    /// The author of the project lets only a browser download its files.
    pub fn forbid(&self, project: u32) -> &Self {
        let mut data = self.lock();
        for file in data.files.iter_mut().filter(|f| f["modId"] == project) {
            file["downloadUrl"] = Value::Null;
        }
        let found = data.projects.iter_mut().find(|p| p["id"] == project);
        found.unwrap()["allowModDistribution"] = json!(false);
        drop(data);
        self
    }

    pub fn requests(&self) -> Vec<String> {
        let data = self.lock();
        data.seen
            .iter()
            .map(|(request, _)| request.clone())
            .collect()
    }
}
