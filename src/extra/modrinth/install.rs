use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::download::{self, Hashes, Policy};
use super::dto::{
    InstallParams, InstallResult, InstallSource, InstalledFile, Project, ProjectType, SkipReason,
    SkippedDependency, Version, VersionDependency, VersionFile, VersionFilters,
};
use super::error::ModrinthError;
use super::hash;
use super::loaders::{FABRIC_API, QUILT, QUILTED_FABRIC_API, prefer_loader};
use super::project;
use super::version;
use crate::core::disk::{Needed, check_space};

const DATAPACK_LOADER: &str = "datapack";

fn accepted_loaders(params: &InstallParams) -> Option<Vec<String>> {
    let loader = params.loader.iter();
    params
        .loader
        .is_some()
        .then(|| loader.chain(&params.fallback_loaders).cloned().collect())
}

/// The newest version that fits; its build for the loader itself if there is one.
fn select_version<'a>(versions: &'a [Version], params: &InstallParams) -> Option<&'a Version> {
    let fits = |v: &Version, loader: Option<&str>| {
        version::select_compatible_version(
            std::slice::from_ref(v),
            params.minecraft_version.as_deref(),
            loader,
            params.version_type,
        )
        .is_some()
    };
    let Some(loader) = params.loader.as_deref() else {
        return versions.iter().find(|v| fits(v, None));
    };
    let newest = versions.iter().find(|v| {
        fits(v, Some(loader)) || params.fallback_loaders.iter().any(|l| fits(v, Some(l)))
    })?;
    let builds = versions.iter().filter(|v| fits(v, Some(loader)));
    Some(prefer_loader(builds, newest, loader))
}

pub async fn install_project(
    id_or_slug: &str,
    params: &InstallParams,
) -> Result<InstallResult, ModrinthError> {
    let proj = project::get_project(id_or_slug).await?;
    let filters = VersionFilters {
        game_versions: params.minecraft_version.clone().map(|v| vec![v]),
        loaders: accepted_loaders(params),
        version_type: params.version_type,
    };
    let versions = version::get_project_versions(&proj.id, &filters).await?;
    let selected = select_version(&versions, params).ok_or_else(|| {
        ModrinthError::NoCompatibleVersion(format!(
            "project {} for mc={:?} loader={:?}",
            proj.slug, params.minecraft_version, params.loader
        ))
    })?;
    let selected = selected.clone();

    let project_type = content_type(&proj, &selected);
    let target_dir = resolve_install_dir(project_type, params)?;

    let installed = install_version_files(&selected, &target_dir, params).await?;
    let mut all_installed = installed;
    let mut skipped: Vec<SkippedDependency> = Vec::new();

    if params.install_required_dependencies {
        let mut visited: HashSet<String> = HashSet::new();
        visited.insert(proj.id.clone());
        install_dependencies(
            &selected,
            project_type,
            params,
            &mut visited,
            &mut all_installed,
            &mut skipped,
        )
        .await?;
    }

    Ok(InstallResult {
        source: InstallSource::Project,
        project_type: Some(project_type),
        installed: all_installed,
        skipped,
    })
}

pub async fn install_version(
    version_id: &str,
    params: &InstallParams,
) -> Result<InstallResult, ModrinthError> {
    let ver = version::get_version(version_id).await?;
    let proj = project::get_project(&ver.project_id).await?;
    let project_type = content_type(&proj, &ver);
    let target_dir = resolve_install_dir(project_type, params)?;
    let mut installed = install_version_files(&ver, &target_dir, params).await?;
    let mut skipped = Vec::new();
    if params.install_required_dependencies {
        let mut visited = HashSet::from([proj.id.clone()]);
        install_dependencies(
            &ver,
            project_type,
            params,
            &mut visited,
            &mut installed,
            &mut skipped,
        )
        .await?;
    }
    Ok(InstallResult {
        source: InstallSource::Version,
        project_type: Some(project_type),
        installed,
        skipped,
    })
}

pub async fn install_from_hash(
    hash: &str,
    params: &InstallParams,
) -> Result<InstallResult, ModrinthError> {
    let ver = version::get_version_by_hash(hash).await?;
    let proj = project::get_project(&ver.project_id).await?;
    let project_type = content_type(&proj, &ver);
    let target_dir = resolve_install_dir(project_type, params)?;
    let installed = install_version_files(&ver, &target_dir, params).await?;
    Ok(InstallResult {
        source: InstallSource::Hash,
        project_type: Some(project_type),
        installed,
        skipped: Vec::new(),
    })
}

pub async fn install_datapack(
    id_or_slug: &str,
    world_name: &str,
    game_path: &Path,
    params: &InstallParams,
) -> Result<InstallResult, ModrinthError> {
    validate_world_name(world_name)?;
    let world_dir = game_path.join("saves").join(world_name);
    if !world_dir.exists() {
        return Err(ModrinthError::InvalidArgument(format!(
            "world directory does not exist: {}",
            world_dir.display()
        )));
    }
    install_datapack_into(id_or_slug, &world_dir, params).await
}

/// Like [`install_datapack`] for a world anywhere, such as that of a server. The
/// folder of the world does not have to exist yet.
pub async fn install_datapack_into(
    id_or_slug: &str,
    world_dir: &Path,
    params: &InstallParams,
) -> Result<InstallResult, ModrinthError> {
    let target = world_dir.join("datapacks");

    let proj = project::get_project(id_or_slug).await?;
    if !is_datapack(&proj) {
        return Err(ModrinthError::UnsupportedContentType(
            proj.project_type.clone(),
        ));
    }
    let filters = VersionFilters {
        game_versions: params.minecraft_version.clone().map(|v| vec![v]),
        loaders: Some(vec![DATAPACK_LOADER.to_string()]),
        version_type: params.version_type,
    };
    let versions = version::get_project_versions(&proj.id, &filters).await?;
    let selected = version::select_compatible_version(
        &versions,
        params.minecraft_version.as_deref(),
        Some(DATAPACK_LOADER),
        params.version_type,
    )
    .ok_or_else(|| {
        ModrinthError::NoCompatibleVersion(format!(
            "datapack {} for mc={:?}",
            proj.slug, params.minecraft_version
        ))
    })?
    .clone();
    let installed = install_version_files(&selected, &target, params).await?;
    let skipped = if params.install_required_dependencies {
        required_dependencies(&selected)
    } else {
        Vec::new()
    };
    Ok(InstallResult {
        source: InstallSource::Datapack,
        project_type: Some(ProjectType::Datapack),
        installed,
        skipped,
    })
}

// Modrinth reports data packs as `mod`: only the loaders tell them apart
fn is_datapack(project: &Project) -> bool {
    parse_project_type(&project.project_type) == ProjectType::Datapack
        || project.loaders.iter().any(|l| l == DATAPACK_LOADER)
}

// `minecraft` is a resource pack in the same file
fn content_type(project: &Project, version: &Version) -> ProjectType {
    let only_datapack = version.supports_loader(DATAPACK_LOADER)
        && version
            .loaders
            .iter()
            .all(|l| l == DATAPACK_LOADER || l == "minecraft");
    match parse_project_type(&project.project_type) {
        ProjectType::Mod if only_datapack => ProjectType::Datapack,
        project_type => project_type,
    }
}

fn required_dependencies(version: &Version) -> Vec<SkippedDependency> {
    version
        .dependencies
        .iter()
        .filter(|d| d.is_required())
        .filter_map(|d| d.project_id.clone())
        .map(|project_id| SkippedDependency {
            project_id,
            reason: SkipReason::UnsupportedContentType,
        })
        .collect()
}

pub fn resolve_install_dir(
    project_type: ProjectType,
    params: &InstallParams,
) -> Result<PathBuf, ModrinthError> {
    if let Some(dir) = &params.install_dir {
        return Ok(dir.clone());
    }
    let Some(game_path) = &params.game_path else {
        return Err(ModrinthError::InvalidArgument(
            "either install_dir or game_path is required".to_string(),
        ));
    };
    match project_type {
        ProjectType::Mod => Ok(game_path.join("mods")),
        ProjectType::Resourcepack => Ok(game_path.join("resourcepacks")),
        ProjectType::Shader => Ok(game_path.join("shaderpacks")),
        ProjectType::Datapack => Err(ModrinthError::UnsupportedContentType(
            "datapack requires a world; use install_datapack".to_string(),
        )),
        ProjectType::Modpack | ProjectType::World | ProjectType::Plugin | ProjectType::Unknown => {
            Err(ModrinthError::UnsupportedContentType(format!(
                "{} requires an explicit install_dir",
                project_type.as_str()
            )))
        }
    }
}

pub fn parse_project_type(s: &str) -> ProjectType {
    match s {
        "mod" => ProjectType::Mod,
        "modpack" => ProjectType::Modpack,
        "resourcepack" => ProjectType::Resourcepack,
        "shader" => ProjectType::Shader,
        "datapack" => ProjectType::Datapack,
        "world" => ProjectType::World,
        "plugin" => ProjectType::Plugin,
        _ => ProjectType::Unknown,
    }
}

pub fn validate_world_name(name: &str) -> Result<(), ModrinthError> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Err(ModrinthError::InvalidArgument(format!(
            "invalid world name: {name:?}"
        )));
    }
    Ok(())
}

pub(crate) async fn install_version_files(
    ver: &Version,
    target_dir: &Path,
    params: &InstallParams,
) -> Result<Vec<InstalledFile>, ModrinthError> {
    let file = ver
        .primary_file()
        .ok_or_else(|| ModrinthError::InvalidResponse("version has no files".to_string()))?;
    let installed = download_file(ver, file, target_dir, params).await?;
    Ok(vec![installed])
}

async fn download_file(
    ver: &Version,
    file: &VersionFile,
    target_dir: &Path,
    params: &InstallParams,
) -> Result<InstalledFile, ModrinthError> {
    if file.url.is_empty() || !crate::core::safe_name(&file.filename) {
        return Err(ModrinthError::InvalidResponse(
            "version file missing url or filename".to_string(),
        ));
    }
    std::fs::create_dir_all(target_dir)?;

    let candidate = target_dir.join(&file.filename);
    if !params.overwrite
        && candidate.exists()
        && let Some(expected) = &file.hashes.sha1
        && let Ok(actual) = hash::sha1_file(&candidate)
        && actual.eq_ignore_ascii_case(expected)
    {
        let bytes = std::fs::metadata(&candidate)
            .map(|m| m.len())
            .unwrap_or(file.size);
        return Ok(InstalledFile {
            path: candidate,
            filename: file.filename.clone(),
            bytes,
            sha1: file.hashes.sha1.clone(),
            sha512: file.hashes.sha512.clone(),
            project_id: Some(ver.project_id.clone()),
            version_id: Some(ver.id.clone()),
        });
    }

    let (final_path, actual_filename) =
        resolve_conflict(&candidate, params.overwrite, file.hashes.sha1.as_deref())?;

    check_space(target_dir, file.size)?;
    let hashes = Hashes {
        sha1: file.hashes.sha1.clone(),
        sha256: None,
        sha512: file.hashes.sha512.clone(),
    };
    let (temp, bytes) = download::fetch(
        &Policy::default(),
        std::slice::from_ref(&file.url),
        target_dir,
        true,
        &hashes,
    )
    .await?;
    if params.overwrite {
        temp.persist(&final_path)
    } else {
        temp.persist_noclobber(&final_path)
    }
    .map_err(|e| e.error)?;
    Ok(InstalledFile {
        path: final_path,
        filename: actual_filename,
        bytes,
        sha1: file.hashes.sha1.clone(),
        sha512: file.hashes.sha512.clone(),
        project_id: Some(ver.project_id.clone()),
        version_id: Some(ver.id.clone()),
    })
}

fn resolve_conflict(
    path: &Path,
    overwrite: bool,
    sha1: Option<&str>,
) -> Result<(PathBuf, String), ModrinthError> {
    if !path.exists() {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Ok((path.to_path_buf(), name));
    }
    if overwrite {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Ok((path.to_path_buf(), name));
    }
    if let Some(expected) = sha1
        && let Ok(actual) = hash::sha1_file(path)
        && actual.eq_ignore_ascii_case(expected)
    {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Ok((path.to_path_buf(), name));
    }

    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for i in 1..1000 {
        let candidate = if ext.is_empty() {
            path.with_file_name(format!("{stem} ({i})"))
        } else {
            path.with_file_name(format!("{stem} ({i}).{ext}"))
        };
        if !candidate.exists() {
            let name = candidate
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            return Ok((candidate, name));
        }
    }
    Err(ModrinthError::InvalidArgument(format!(
        "could not resolve filename conflict for {}",
        path.display()
    )))
}

/// Whether mods for Fabric are taken for Quilt.
fn fabric_on_quilt(params: &InstallParams) -> bool {
    params.loader.as_deref() == Some(QUILT) && !params.fallback_loaders.is_empty()
}

/// Whether the directory for mods has a file of the project.
async fn has_project(project_id: &str, params: &InstallParams) -> Result<bool, ModrinthError> {
    let dir = resolve_install_dir(ProjectType::Mod, params)?;
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let mut hashes = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "jar") && path.is_file() {
            hashes.push(hash::sha1_file(&path)?);
        }
    }
    if hashes.is_empty() {
        return Ok(false);
    }
    let hashes: Vec<&str> = hashes.iter().map(String::as_str).collect();
    let known = version::versions_from_hashes(&hashes).await?;
    Ok(known.values().any(|v| v.project_id == project_id))
}

/// [`collect_dependencies`], with Fabric API on Quilt at the end: Quilted Fabric API,
/// installed before or by another dependency, takes its place.
async fn install_dependencies(
    ver: &Version,
    parent_type: ProjectType,
    params: &InstallParams,
    visited: &mut HashSet<String>,
    installed: &mut Vec<InstalledFile>,
    skipped: &mut Vec<SkippedDependency>,
) -> Result<(), ModrinthError> {
    let postponed = fabric_on_quilt(params) && visited.insert(FABRIC_API.to_string());
    let met = collect_dependencies(ver, parent_type, params, visited, installed, skipped).await?;
    if !(postponed && met.contains(FABRIC_API)) {
        return Ok(());
    }
    if visited.contains(QUILTED_FABRIC_API) || has_project(QUILTED_FABRIC_API, params).await? {
        return Ok(());
    }
    visited.remove(FABRIC_API);
    let only = Version {
        dependencies: vec![VersionDependency {
            project_id: Some(FABRIC_API.to_string()),
            dependency_type: "required".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };
    collect_dependencies(&only, parent_type, params, visited, installed, skipped).await?;
    Ok(())
}

/// Returns the required projects that were in `visited` already.
async fn collect_dependencies(
    ver: &Version,
    parent_type: ProjectType,
    params: &InstallParams,
    visited: &mut HashSet<String>,
    installed: &mut Vec<InstalledFile>,
    skipped: &mut Vec<SkippedDependency>,
) -> Result<HashSet<String>, ModrinthError> {
    let mut met = HashSet::new();
    for dep in &ver.dependencies {
        if !dep.is_required() {
            continue;
        }
        let Some(pid) = &dep.project_id else {
            continue;
        };
        if !visited.insert(pid.clone()) {
            met.insert(pid.clone());
            continue;
        }
        let dep_project = match project::get_project(pid).await {
            Ok(p) => p,
            Err(_) => {
                skipped.push(SkippedDependency {
                    project_id: pid.clone(),
                    reason: SkipReason::ProjectUnresolved,
                });
                continue;
            }
        };
        let dep_type = parse_project_type(&dep_project.project_type);
        if dep_type != parent_type && !is_compatible_install(dep_type) {
            skipped.push(SkippedDependency {
                project_id: pid.clone(),
                reason: SkipReason::UnsupportedContentType,
            });
            continue;
        }
        let filters = VersionFilters {
            game_versions: params.minecraft_version.clone().map(|v| vec![v]),
            loaders: accepted_loaders(params),
            version_type: params.version_type,
        };
        let versions = match version::get_project_versions(pid, &filters).await {
            Ok(v) => v,
            Err(_) => {
                skipped.push(SkippedDependency {
                    project_id: pid.clone(),
                    reason: SkipReason::ProjectUnresolved,
                });
                continue;
            }
        };
        let Some(selected) = select_version(&versions, params) else {
            skipped.push(SkippedDependency {
                project_id: pid.clone(),
                reason: SkipReason::NoCompatibleVersion,
            });
            continue;
        };
        let selected = selected.clone();
        let dep_type = content_type(&dep_project, &selected);
        let target_dir = match resolve_install_dir(dep_type, params) {
            Ok(d) => d,
            Err(_) => {
                skipped.push(SkippedDependency {
                    project_id: pid.clone(),
                    reason: SkipReason::UnsupportedContentType,
                });
                continue;
            }
        };
        let files = install_version_files(&selected, &target_dir, params).await?;
        installed.extend(files);
        let deeper = Box::pin(collect_dependencies(
            &selected, dep_type, params, visited, installed, skipped,
        ));
        met.extend(deeper.await?);
    }
    Ok(met)
}

fn is_compatible_install(t: ProjectType) -> bool {
    matches!(
        t,
        ProjectType::Mod | ProjectType::Resourcepack | ProjectType::Shader
    )
}

const MRPACK_CONCURRENCY: usize = 8;

pub(crate) struct PackJob {
    target: PathBuf,
    urls: Vec<String>,
    hashes: Hashes,
}

impl PackJob {
    pub fn new(file: MrpackFile, target: PathBuf) -> Self {
        Self {
            target,
            urls: file.downloads,
            hashes: Hashes {
                sha1: Some(file.sha1),
                sha256: file.sha256,
                sha512: file.sha512,
            },
        }
    }

    async fn run(self, policy: Policy) -> Result<(), ModrinthError> {
        let parent = self.target.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let (temp, _) = download::fetch(&policy, &self.urls, parent, false, &self.hashes).await?;
        temp.persist(&self.target).map_err(|e| e.error)?;
        Ok(())
    }
}

/// Runs at most [`MRPACK_CONCURRENCY`] downloads; the first failure stops the rest.
pub(crate) async fn download_pack(
    jobs: Vec<PackJob>,
    on_progress: &(dyn Fn(usize, usize) + Send + Sync),
) -> Result<(), ModrinthError> {
    let policy = Policy::default();
    let total = jobs.len();
    let mut done = 0;
    let mut jobs = jobs.into_iter();
    let mut running = tokio::task::JoinSet::new();
    loop {
        while running.len() < MRPACK_CONCURRENCY
            && let Some(job) = jobs.next()
        {
            running.spawn(job.run(policy.clone()));
        }
        let Some(finished) = running.join_next().await else {
            return Ok(());
        };
        let result = finished.unwrap_or_else(|e| Err(std::io::Error::other(e).into()));
        if let Err(error) = result {
            // Waits for the aborted tasks, so their temporary files are gone on return
            running.shutdown().await;
            return Err(error);
        }
        done += 1;
        on_progress(done, total);
    }
}

/// What an `.mrpack` says about itself and the game it needs.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MrpackInfo {
    pub name: String,
    pub version_id: String,
    /// `minecraft` and the loader, e.g. `fabric-loader`, with their versions.
    pub dependencies: std::collections::BTreeMap<String, String>,
}

/// A file that an `.mrpack` downloads for the client.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct MrpackFile {
    /// Inside the game directory, with `/` between the names.
    pub path: String,
    /// Tried in order.
    pub downloads: Vec<String>,
    pub size: Option<u64>,
    pub sha1: String,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
    pub optional: bool,
}

// A small archive can unpack into gigabytes
const MAX_MANIFEST_SIZE: u64 = 8 * 1024 * 1024;

type PackArchive = zip::ZipArchive<std::fs::File>;

fn zip_error(error: zip::result::ZipError) -> ModrinthError {
    ModrinthError::InvalidArgument(error.to_string())
}

fn open_pack<T: serde::de::DeserializeOwned>(
    archive: &Path,
) -> Result<(PackArchive, T), ModrinthError> {
    use std::io::Read;

    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?).map_err(zip_error)?;
    let mut manifest = Vec::new();
    zip.by_name("modrinth.index.json")
        .map_err(|e| ModrinthError::InvalidArgument(format!("missing modrinth.index.json: {e}")))?
        .take(MAX_MANIFEST_SIZE + 1)
        .read_to_end(&mut manifest)?;
    if manifest.len() as u64 > MAX_MANIFEST_SIZE {
        return Err(ModrinthError::InvalidArgument(
            "modrinth.index.json is over 8 MiB".to_string(),
        ));
    }
    let manifest = serde_json::from_slice(&manifest)?;
    Ok((zip, manifest))
}

/// Reads the manifest of an `.mrpack` without downloading or writing anything.
pub fn read_mrpack_info(archive: &Path) -> Result<MrpackInfo, ModrinthError> {
    Ok(open_pack(archive)?.1)
}

/// The files an `.mrpack` downloads for the client, without those inside the archive.
/// Downloads and writes nothing.
pub fn read_mrpack_files(archive: &Path) -> Result<Vec<MrpackFile>, ModrinthError> {
    side_files(
        open_pack::<PackManifest>(archive)?.1.files,
        PackSide::Client,
        &[],
    )
}

/// Paths of the manifest that are left out on the client.
#[cfg(feature = "instances")]
pub(crate) fn server_only_files(archive: &Path) -> Result<Vec<String>, ModrinthError> {
    let files = open_pack::<PackManifest>(archive)?.1.files;
    Ok(files
        .into_iter()
        .filter(|file| {
            let client = file.env.as_ref().and_then(|env| env.client.as_deref());
            client == Some("unsupported")
        })
        .map(|file| file.path)
        .collect())
}

/// Who a pack is installed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PackSide {
    Client,
    #[cfg(feature = "server")]
    Server,
}

pub(crate) struct PackOverride {
    pub index: usize,
    pub path: PathBuf,
    pub dir: bool,
    pub size: u64,
}

#[cfg_attr(not(feature = "instances"), allow(dead_code))]
pub(crate) struct Pack {
    archive: PackArchive,
    pub info: MrpackInfo,
    pub files: Vec<MrpackFile>,
    /// A later one replaces an earlier one with the same path.
    pub overrides: Vec<PackOverride>,
}

impl Pack {
    pub fn open(archive: &Path, side: PackSide, reserved: &[&str]) -> Result<Self, ModrinthError> {
        let (mut archive, manifest) = open_pack::<PackManifest>(archive)?;
        let files = side_files(manifest.files, side, reserved)?;
        let common = safe_path(manifest.overrides.as_deref().unwrap_or("overrides"))?;
        let own = PathBuf::from(match side {
            PackSide::Client => "client-overrides",
            #[cfg(feature = "server")]
            PackSide::Server => "server-overrides",
        });
        // Order matters: an override of the side replaces a common one
        let mut prefixes = vec![&common];
        if common != own {
            prefixes.push(&own);
        }
        let mut overrides = Vec::new();
        for prefix in prefixes {
            for index in 0..archive.len() {
                let entry = archive.by_index(index).map_err(zip_error)?;
                let Some(enclosed) = entry.enclosed_name() else {
                    continue;
                };
                let Some(relative) = enclosed.strip_prefix(prefix).ok() else {
                    continue;
                };
                if relative.as_os_str().is_empty() {
                    continue;
                }
                let path = safe_path(&relative.to_string_lossy())?;
                check_reserved(&path, reserved)?;
                overrides.push(PackOverride {
                    index,
                    path,
                    dir: entry.is_dir(),
                    size: entry.size(),
                });
            }
        }
        Ok(Self {
            archive,
            info: manifest.info,
            files,
            overrides,
        })
    }

    #[cfg(feature = "instances")]
    pub fn sha1(&mut self, index: usize) -> Result<String, ModrinthError> {
        let entry = self.archive.by_index(index).map_err(zip_error)?;
        hash::sha1_reader(entry)
    }

    pub fn extract(
        &mut self,
        index: usize,
        dir: &Path,
    ) -> Result<tempfile::TempPath, ModrinthError> {
        let mut entry = self.archive.by_index(index).map_err(zip_error)?;
        let mut temp = download::temp_file(dir, false)?;
        std::io::copy(&mut entry, temp.as_file_mut())?;
        temp.as_file().sync_all()?;
        Ok(temp.into_temp_path())
    }
}

#[derive(serde::Deserialize)]
struct PackManifest {
    #[serde(flatten)]
    info: MrpackInfo,
    files: Vec<PackFile>,
    overrides: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackFile {
    path: String,
    downloads: Vec<String>,
    hashes: std::collections::HashMap<String, String>,
    file_size: Option<u64>,
    env: Option<PackEnv>,
}

#[derive(serde::Deserialize)]
struct PackEnv {
    client: Option<String>,
    #[cfg(feature = "server")]
    server: Option<String>,
}

fn safe_path(raw: &str) -> Result<PathBuf, ModrinthError> {
    let p = Path::new(raw);
    if p.as_os_str().is_empty()
        || p.components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(ModrinthError::InvalidArgument(format!(
            "unsafe mrpack path: {raw}"
        )));
    }
    Ok(p.to_path_buf())
}

pub(crate) fn with_slashes(path: &Path) -> String {
    let parts: Vec<_> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

fn side_files(
    entries: Vec<PackFile>,
    side: PackSide,
    reserved: &[&str],
) -> Result<Vec<MrpackFile>, ModrinthError> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for mut entry in entries {
        let support = entry.env.and_then(|env| match side {
            PackSide::Client => env.client,
            #[cfg(feature = "server")]
            PackSide::Server => env.server,
        });
        if support.as_deref() == Some("unsupported") {
            continue;
        }
        let relative = safe_path(&entry.path)?;
        check_reserved(&relative, reserved)?;
        let path = with_slashes(&relative);
        // Windows and macOS ignore case; components also drop `//` and `/./`
        if !seen.insert(path.to_ascii_lowercase()) {
            return Err(ModrinthError::InvalidArgument(format!(
                "duplicate mrpack path: {}",
                entry.path
            )));
        }
        if entry.downloads.is_empty() {
            return Err(ModrinthError::InvalidResponse(format!(
                "no download URL for {}",
                entry.path
            )));
        }
        let Some(sha1) = entry.hashes.remove("sha1") else {
            return Err(ModrinthError::InvalidResponse(format!(
                "missing SHA-1 for mrpack file {}",
                entry.path
            )));
        };
        files.push(MrpackFile {
            path,
            downloads: entry.downloads,
            size: entry.file_size,
            sha1,
            sha256: entry.hashes.remove("sha256"),
            sha512: entry.hashes.remove("sha512"),
            optional: support.as_deref() == Some("optional"),
        });
    }
    Ok(files)
}

pub(crate) fn skip_files(
    files: &mut Vec<MrpackFile>,
    skip: &[String],
) -> Result<(), ModrinthError> {
    for path in skip {
        match files.iter().find(|f| f.path == *path) {
            Some(file) if file.optional => {}
            Some(_) => {
                return Err(ModrinthError::InvalidArgument(format!(
                    "mrpack file is not optional: {path}"
                )));
            }
            None => {
                return Err(ModrinthError::InvalidArgument(format!(
                    "no such file in the mrpack: {path}"
                )));
            }
        }
    }
    files.retain(|f| !skip.contains(&f.path));
    Ok(())
}

/// Install a Modrinth `.mrpack` archive into a Minecraft game directory.
/// Downloads client-side files and copies the archive's `overrides` tree,
/// then `client-overrides` on top of it.
///
/// Every path in the archive is validated before anything is downloaded.
/// Files are downloaded concurrently; the returned paths follow the manifest
/// order, then the archive order of the overrides.
pub async fn install_mrpack(
    archive: &Path,
    game_dir: &Path,
) -> Result<Vec<PathBuf>, ModrinthError> {
    install_mrpack_with(archive, game_dir, |_, _| {}).await
}

/// Like [`install_mrpack`]; `on_progress(done, total)` follows the downloads.
pub async fn install_mrpack_with(
    archive: &Path,
    game_dir: &Path,
    on_progress: impl Fn(usize, usize) + Send + Sync,
) -> Result<Vec<PathBuf>, ModrinthError> {
    install_mrpack_without(archive, game_dir, &[], on_progress).await
}

/// Like [`install_mrpack_with`], without the optional files in `skip`. A path that the
/// pack does not have, or that is not optional, is an error before anything is downloaded.
pub async fn install_mrpack_without(
    archive: &Path,
    game_dir: &Path,
    skip: &[String],
    on_progress: impl Fn(usize, usize) + Send + Sync,
) -> Result<Vec<PathBuf>, ModrinthError> {
    let mut pack = Pack::open(archive, PackSide::Client, &[])?;
    skip_files(&mut pack.files, skip)?;
    install_pack(pack, game_dir, &on_progress).await
}

/// [`install_mrpack_with`] for one side. A pack with a path that begins with a
/// name in `reserved` is refused before anything is downloaded.
#[cfg(feature = "server")]
pub(crate) async fn install_side(
    archive: &Path,
    game_dir: &Path,
    side: PackSide,
    reserved: &[&str],
    on_progress: &(dyn Fn(usize, usize) + Send + Sync),
) -> Result<Vec<PathBuf>, ModrinthError> {
    install_pack(Pack::open(archive, side, reserved)?, game_dir, on_progress).await
}

async fn install_pack(
    mut pack: Pack,
    game_dir: &Path,
    on_progress: &(dyn Fn(usize, usize) + Send + Sync),
) -> Result<Vec<PathBuf>, ModrinthError> {
    let mut needed = Needed::default();
    let mut installed = Vec::new();
    let mut known = HashSet::new();
    let mut jobs: Vec<PackJob> = Vec::new();
    for file in std::mem::take(&mut pack.files) {
        let target = game_dir.join(&file.path);
        needed.replace(&target, file.size.unwrap_or(0));
        jobs.push(PackJob::new(file, target.clone()));
        known.insert(target.clone());
        installed.push(target);
    }
    let overrides = std::mem::take(&mut pack.overrides);
    for entry in &overrides {
        needed.replace(&game_dir.join(&entry.path), entry.size);
    }
    needed.check()?;

    download_pack(jobs, on_progress).await?;

    for entry in overrides {
        let target = game_dir.join(&entry.path);
        if entry.dir {
            std::fs::create_dir_all(&target)?;
        } else {
            let parent = target.parent().unwrap_or_else(|| Path::new("."));
            std::fs::create_dir_all(parent)?;
            let temp = pack.extract(entry.index, parent)?;
            temp.persist(&target).map_err(|e| e.error)?;
        }
        if known.insert(target.clone()) {
            installed.push(target);
        }
    }
    Ok(installed)
}

fn check_reserved(path: &Path, reserved: &[&str]) -> Result<(), ModrinthError> {
    let first = path.components().next().map(|c| c.as_os_str());
    let first = first.unwrap_or_default().to_string_lossy();
    // Windows drops dots and spaces at the end, and ignores case
    let first = first.trim_end_matches(['.', ' ']);
    if reserved.iter().any(|name| first.eq_ignore_ascii_case(name)) {
        return Err(ModrinthError::InvalidArgument(format!(
            "the pack must not bring {first}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod mrpack_tests {
    use super::install_mrpack;
    use std::io::Write;

    // The `zip` crate does this; the check of free space relies on it
    #[test]
    fn extract_stops_at_the_declared_size() {
        let manifest = r#"{"name":"x","versionId":"1","dependencies":{},"files":[]}"#;
        let file = pack(manifest, "overrides/bomb", &[0; 100_000]);
        let mut bytes = std::fs::read(file.path()).unwrap();
        // Make both headers of the entry declare 10 bytes: the size is at 22 of the
        // local header, whose name is at 30, and at 24 of the central one, name at 46
        let name = b"overrides/bomb";
        let headers: Vec<usize> = (0..bytes.len() - 46 - name.len())
            .filter_map(|at| match &bytes[at..at + 4] {
                b"PK\x03\x04" if bytes[at + 30..].starts_with(name) => Some(at + 22),
                b"PK\x01\x02" if bytes[at + 46..].starts_with(name) => Some(at + 24),
                _ => None,
            })
            .collect();
        assert_eq!(headers.len(), 2);
        for at in headers {
            assert_eq!(bytes[at..at + 4], 100_000u32.to_le_bytes());
            bytes[at..at + 4].copy_from_slice(&10u32.to_le_bytes());
        }
        std::fs::write(file.path(), bytes).unwrap();
        let out = tempfile::tempdir().unwrap();
        let mut pack = super::Pack::open(file.path(), super::PackSide::Client, &[]).unwrap();
        let index = pack.overrides[0].index;
        let error = pack.extract(index, out.path()).unwrap_err().to_string();
        assert!(error.contains("larger than its declared"), "{error}");
        assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
    }

    fn pack(manifest: &str, extra_path: &str, extra: &[u8]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
        zip.start_file(
            "modrinth.index.json",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(manifest.as_bytes()).unwrap();
        zip.start_file(extra_path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(extra).unwrap();
        zip.finish().unwrap();
        file
    }

    #[tokio::test]
    async fn copies_overrides_from_local_pack() {
        let file = pack(
            r#"{"files":[],"overrides":"overrides"}"#,
            "overrides/config/example.txt",
            b"ok",
        );
        let dir = tempfile::tempdir().unwrap();
        let installed = install_mrpack(file.path(), dir.path()).await.unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("config/example.txt")).unwrap(),
            b"ok"
        );
        assert_eq!(installed.len(), 1);
    }

    #[tokio::test]
    async fn rejects_traversal_in_manifest() {
        let file = pack(
            r#"{"files":[{"path":"../escape","downloads":["https://invalid"],"hashes":{}}],"overrides":"overrides"}"#,
            "ignored",
            b"",
        );
        let dir = tempfile::tempdir().unwrap();
        assert!(install_mrpack(file.path(), dir.path()).await.is_err());
        assert!(!dir.path().parent().unwrap().join("escape").exists());
    }
}

#[cfg(test)]
mod datapack_tests {
    use super::*;

    fn project(project_type: &str, loaders: &[&str]) -> Project {
        Project {
            project_type: project_type.to_string(),
            loaders: loaders.iter().map(|l| l.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn datapack_is_recognised_by_loader() {
        assert!(is_datapack(&project("mod", &["datapack", "fabric"])));
        assert!(is_datapack(&project("datapack", &[])));
        assert!(!is_datapack(&project("mod", &["fabric", "neoforge"])));
        assert!(!is_datapack(&project("resourcepack", &["minecraft"])));
    }

    #[test]
    fn datapack_version_is_not_a_mod() {
        let content_type = |project_type: &str, loaders: &[&str]| {
            let project = project(project_type, &["datapack", "fabric", "minecraft"]);
            let version = Version {
                loaders: loaders.iter().map(|l| l.to_string()).collect(),
                ..Default::default()
            };
            content_type(&project, &version)
        };
        assert_eq!(content_type("mod", &["datapack"]), ProjectType::Datapack);
        assert_eq!(
            content_type("mod", &["datapack", "minecraft"]),
            ProjectType::Datapack
        );
        assert_eq!(content_type("mod", &["fabric"]), ProjectType::Mod);
        assert_eq!(
            content_type("mod", &["datapack", "fabric"]),
            ProjectType::Mod
        );
        let resourcepack = content_type("resourcepack", &["datapack", "minecraft"]);
        assert_eq!(resourcepack, ProjectType::Resourcepack);
    }

    #[test]
    fn required_dependencies_of_a_datapack_are_reported() {
        let version: Version = serde_json::from_value(serde_json::json!({
            "id": "v",
            "dependencies": [
                { "project_id": "needed", "dependency_type": "required" },
                { "project_id": "extra", "dependency_type": "optional" }
            ]
        }))
        .unwrap();
        let skipped = required_dependencies(&version);
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].project_id, "needed");
        assert_eq!(skipped[0].reason, SkipReason::UnsupportedContentType);
    }
}
