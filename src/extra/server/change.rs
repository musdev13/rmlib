//! Changing the Minecraft version, the core and its build of a stopped server.

use std::fmt;
use std::path::{Path, PathBuf};

use super::ServerCore;
use super::core::{CoreChoice, resolve};
use super::error::ServerError;
use super::install::{
    Context, Events, Installed, ServerEvent, Wanted, is_downgrade, is_installed, keep_own_jar,
    prepare,
};
use super::store::{Server, Servers, write_choice};
use crate::extra::resman::worlds::{BackupInfo, BackupOptions, BackupReason};

/// What [`Servers::change`] is to change; the rest stays.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct ServerChange {
    /// The Minecraft version.
    pub version: Option<String>,
    pub core: Option<ServerCore>,
    /// `None` for the newest stable build, also if that of the server is older. Only
    /// a chosen version of Fabric or Quilt Loader stays with another Minecraft
    /// version, if it supports that too.
    pub build: Option<String>,
    /// Without it a Minecraft version that is not newer is refused.
    pub allow_downgrade: bool,
    /// The Java of the settings, or `None` in it for the one the version needs. The
    /// change is made with it, and it is stored if that succeeds.
    pub java: Option<Option<PathBuf>>,
    /// Another jar in the directory of a custom server, or the one to become custom
    /// with. `None` keeps it.
    pub jar: Option<String>,
}

/// What [`Servers::change`] and [`Servers::change_version`] did.
#[derive(Debug)]
#[non_exhaustive]
pub struct VersionChange {
    pub from: String,
    pub to: String,
    /// The world as it was, if there was one.
    pub backup: Option<BackupInfo>,
    pub from_core: ServerCore,
    pub to_core: ServerCore,
    /// The build that was installed; `None` for vanilla, and if none was.
    pub from_build: Option<String>,
    pub to_build: Option<String>,
    /// False if the core has no stable build for the version, or another was chosen.
    pub stable: bool,
    pub warnings: Vec<ChangeWarning>,
}

/// What the user has to look after. Nothing was moved or deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChangeWarning {
    /// The new core does not load the `files` jars in this directory.
    UnusedContent { dir: PathBuf, files: usize },
    /// The jars in it were made for another core or Minecraft version.
    ContentMayNotFit { dir: PathBuf, files: usize },
    /// The Nether or End in these directories is not where the new core looks for it:
    /// it makes new ones.
    UnseenDimensions(Vec<PathBuf>),
    /// The world has its Nether or End in these directories and once more in itself.
    /// The new core wants to join them and refuses to start.
    DoubledDimensions(Vec<PathBuf>),
    /// Other worlds, as plugins make them, or the `world-container` of `bukkit.yml`:
    /// a Bukkit core may convert them, and they are not in the backup.
    WorldsNotBackedUp(Vec<PathBuf>),
}

impl fmt::Display for ChangeWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |paths: &[PathBuf]| {
            let paths: Vec<_> = paths.iter().map(|p| p.display().to_string()).collect();
            paths.join(", ")
        };
        match self {
            ChangeWarning::UnusedContent { dir, files } => write!(
                f,
                "the new core does not load what is in {}: {files} files",
                dir.display()
            ),
            ChangeWarning::ContentMayNotFit { dir, files } => write!(
                f,
                "what is in {} was made for another core or version and may not work: {files} files",
                dir.display()
            ),
            ChangeWarning::UnseenDimensions(paths) => write!(
                f,
                "the new core does not look for the Nether and the End in {} and makes new ones",
                list(paths)
            ),
            ChangeWarning::DoubledDimensions(paths) => write!(
                f,
                "the Nether or the End is in the world and also in {}: move one of them away, or the server does not start",
                list(paths)
            ),
            ChangeWarning::WorldsNotBackedUp(paths) => {
                write!(f, "these worlds are not in the backup: {}", list(paths))
            }
        }
    }
}

impl Servers {
    /// Changes the Minecraft version of a stopped server, and with it the build of its
    /// core. See [`Servers::change`].
    pub async fn change_version(
        &self,
        name: &str,
        version: &str,
        allow_downgrade: bool,
        on_event: impl Fn(ServerEvent) + Send + Sync,
    ) -> Result<VersionChange, ServerError> {
        let server = self.get(name)?;
        if server.config.version_id == version {
            let choice = server.core()?;
            let build = server.installed_build(&choice);
            return Ok(VersionChange {
                from: version.to_string(),
                to: version.to_string(),
                backup: None,
                from_core: choice.core,
                to_core: choice.core,
                from_build: build.clone(),
                to_build: build,
                stable: Installed::read(&server).is_none_or(|known| known.stable),
                warnings: Vec::new(),
            });
        }
        let change = ServerChange {
            version: Some(version.to_string()),
            allow_downgrade,
            ..ServerChange::default()
        };
        self.change(name, &change, on_event).await
    }

    /// Changes the Minecraft version, the core and its build of a stopped server, any
    /// of them or all at once. The new files and Java are downloaded first, then the
    /// world is backed up, and only then anything is replaced: if something fails the
    /// server stays as it was. With nothing to change but a newer build of the core,
    /// this is how to update it.
    ///
    /// Mods and plugins stay where they are, and so do the Nether and the End:
    /// see [`VersionChange::warnings`].
    pub async fn change(
        &self,
        name: &str,
        change: &ServerChange,
        on_event: impl Fn(ServerEvent) + Send + Sync,
    ) -> Result<VersionChange, ServerError> {
        self.change_from(&Context::load()?, name, change, &on_event)
            .await
    }

    pub(super) async fn change_from(
        &self,
        context: &Context,
        name: &str,
        change: &ServerChange,
        events: Events<'_>,
    ) -> Result<VersionChange, ServerError> {
        let mut server = self.get(name)?;
        let _stopped = self.stopped(&server)?;
        // Read again: it may have been changed before it was held
        server = self.get(name)?;
        if let Some(java) = &change.java {
            server.config.java.clone_from(java);
        }
        let current = server.core()?;
        let from = server.config.version_id.clone();
        let to = change.version.clone().unwrap_or_else(|| from.clone());
        let core = change.core.unwrap_or(current.core);
        let mut choice = CoreChoice {
            core,
            build: change.build.clone(),
            jar: change.jar.clone(),
        };
        if core == ServerCore::Custom && choice.jar.is_none() {
            choice.jar.clone_from(&current.jar);
        }
        choice.check()?;
        keep_own_jar(&server, core)?;
        let mut config = server.config.clone();
        config.version_id = to.clone();
        config.check()?;
        if !change.allow_downgrade && is_downgrade(context, &server, &to).await? {
            return Err(ServerError::Downgrade { from, to });
        }
        // A loader is the same for all Minecraft versions, a build of the others is not
        let loader = matches!(core, ServerCore::Fabric | ServerCore::Quilt);
        if choice.build.is_none() && loader && current.core == core && from != to {
            let sources = &context.sources;
            match resolve(sources, core, &to, current.build.as_deref()).await {
                Ok(_) => choice.build = current.build.clone(),
                Err(ServerError::NoCoreBuild { .. }) => {}
                Err(e) => return Err(e),
            }
        }

        let installed = Installed::read(&server);
        let from_build = server.installed_build(&current);
        // The build that this comes to, to tell whether there is anything to do
        let build = match (core, &choice.build) {
            (ServerCore::Vanilla | ServerCore::Custom, _) => None,
            (_, Some(build)) => Some(build.clone()),
            _ => {
                let found = resolve(&context.sources, core, &to, None).await?;
                Some(found.build.id)
            }
        };
        // Read again: other settings may have been saved during the downloads
        let store = |server: &Server| {
            let mut config = self.get(name)?.config;
            config.version_id.clone_from(&to);
            if let Some(java) = &change.java {
                config.java.clone_from(java);
            }
            write_choice(&server.dir, &config, &choice)
        };
        let exactly = CoreChoice {
            core,
            build: build.clone(),
            jar: choice.jar.clone(),
        };
        if is_installed(&server, &to, &exactly).await {
            // Only whether the build is chosen can still differ
            store(&server)?;
            return Ok(VersionChange {
                from,
                to,
                backup: None,
                from_core: current.core,
                to_core: core,
                from_build,
                to_build: build,
                stable: installed.is_none_or(|known| known.stable),
                warnings: Vec::new(),
            });
        }
        let wanted = Wanted {
            version: &to,
            core,
            build: build.as_deref(),
            jar: choice.jar.as_deref(),
        };
        let staged = prepare(context, &server, &wanted, events).await?;

        let mut warnings = content_warnings(&server.dir, (current.core, &from), (core, &to));
        let time = &staged.installed.release_time;
        warnings.extend(dimension_warning(
            &server.world()?,
            current.core,
            core,
            time,
        ));
        if core.is_bukkit() && from != to {
            warnings.extend(world_warning(&server.dir, &server.world_name()?));
        }
        let worlds = server.worlds();
        worlds.recover();
        let backup = if server.world()?.join("level.dat").is_file() {
            let options = BackupOptions {
                reason: BackupReason::Update,
                ..Default::default()
            };
            Some(worlds.backup(&server.world_name()?, &options)?)
        } else {
            None
        };
        let stable = staged.installed.stable;
        staged.commit(&server, || store(&server))?;
        Ok(VersionChange {
            from,
            to,
            backup,
            from_core: current.core,
            to_core: core,
            from_build,
            to_build: build,
            stable,
            warnings,
        })
    }
}

/// The jars in a directory of mods or plugins; what they store is beside them.
fn jars(dir: &Path) -> usize {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            name.ends_with(".jar") && entry.path().is_file()
        })
        .count()
}

fn content_warnings(
    server: &Path,
    (from, from_version): (ServerCore, &str),
    (to, to_version): (ServerCore, &str),
) -> Vec<ChangeWarning> {
    let takes_all = from.loaders().iter().all(|l| to.loaders().contains(l));
    let fits = from_version == to_version
        && takes_all
        // Vanilla loaded none of it, so nothing tells whether it fits
        && (from == to || !matches!(from, ServerCore::Vanilla | ServerCore::Custom));
    let mut warnings = Vec::new();
    for name in ["mods", "plugins"] {
        let dir = server.join(name);
        let files = jars(&dir);
        if files == 0 {
            continue;
        }
        // Nothing tells what a jar of the user's own loads
        if to != ServerCore::Custom && to.content_dir() != Some(name) {
            warnings.push(ChangeWarning::UnusedContent { dir, files });
        } else if !fits {
            warnings.push(ChangeWarning::ContentMayNotFit { dir, files });
        }
    }
    warnings
}

/// Until 1.21.11 servers made from Bukkit have the Nether in `world_nether/DIM-1` and
/// the End in `world_the_end/DIM1`, others in `world/DIM-1` and `world/DIM1`. When they
/// start they move the latter to the former, but only where there is nothing yet, and
/// the others never look beside the world. Since 26.1 all have them in
/// `world/dimensions`; those made from Bukkit move there what is beside the world, but
/// never onto files that exist.
fn dimension_warning(
    world: &Path,
    from: ServerCore,
    to: ServerCore,
    release_time: &str,
) -> Option<ChangeWarning> {
    let beside = |suffix: &str, dimension: &str| {
        let mut name = world.file_name().unwrap_or_default().to_os_string();
        name.push(suffix);
        world.with_file_name(name).join(dimension)
    };
    let dimensions = [
        ("_nether", "DIM-1", "the_nether"),
        ("_the_end", "DIM1", "the_end"),
    ];
    let (mut unseen, mut doubled) = (Vec::new(), Vec::new());
    for (suffix, old, new) in dimensions {
        let sibling = beside(suffix, old);
        let inside = world.join(old);
        let joined = world.join("dimensions/minecraft").join(new);
        if !to.is_bukkit() {
            // A jar of the user's own may have been made from Bukkit
            let bukkit = from.is_bukkit() || (from == ServerCore::Custom && to != from);
            if bukkit && has_chunks(&sibling) {
                unseen.push(sibling);
            }
        } else if release_time < "2026" {
            if sibling.is_dir() && has_chunks(&inside) && !from.is_bukkit() {
                unseen.push(inside);
            }
        } else if has_chunks(&sibling) && (has_chunks(&inside) || has_chunks(&joined)) {
            doubled.push(sibling);
        }
    }
    if !unseen.is_empty() {
        Some(ChangeWarning::UnseenDimensions(unseen))
    } else if !doubled.is_empty() {
        Some(ChangeWarning::DoubledDimensions(doubled))
    } else {
        None
    }
}

/// What may hold worlds besides the one that is backed up, with its Nether and End.
fn world_warning(server: &Path, world: &str) -> Option<ChangeWarning> {
    let own = ["", "_nether", "_the_end"].map(|suffix| server.join(format!("{world}{suffix}")));
    let entries = std::fs::read_dir(server).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = entries
        .map(|entry| entry.path())
        .filter(|path| !own.contains(path) && path.join("level.dat").is_file())
        .collect();
    found.sort();
    let yml = std::fs::read_to_string(server.join("bukkit.yml")).unwrap_or_default();
    let container = yml.lines().find_map(|line| {
        let value = line.trim().strip_prefix("world-container:")?;
        let value = value.split(" #").next()?.trim().trim_matches(['"', '\'']);
        (!["", ".", "./", "~", "null"].contains(&value)).then(|| server.join(value))
    });
    found.extend(container);
    (!found.is_empty()).then_some(ChangeWarning::WorldsNotBackedUp(found))
}

fn has_chunks(dimension: &Path) -> bool {
    let files = std::fs::read_dir(dimension.join("region"));
    files.is_ok_and(|mut files| files.next().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worlds_that_are_not_backed_up_are_told() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for world in ["w", "w_nether", "w_the_end", "plugins", "creative"] {
            std::fs::create_dir(dir.join(world)).unwrap();
            if world != "plugins" {
                std::fs::write(dir.join(world).join("level.dat"), "x").unwrap();
            }
        }
        let told = || match world_warning(dir, "w") {
            Some(ChangeWarning::WorldsNotBackedUp(paths)) => paths,
            None => Vec::new(),
            Some(other) => panic!("{other:?}"),
        };
        assert_eq!(told(), [dir.join("creative")]);
        std::fs::remove_dir_all(dir.join("creative")).unwrap();
        for (yml, container) in [
            ("settings:\n  world-container: .\n", None),
            ("settings:\n  # world-container: no\n", None),
            ("settings:\n  world-container: 'all' # why\n", Some("all")),
        ] {
            std::fs::write(dir.join("bukkit.yml"), yml).unwrap();
            let expected: Vec<_> = container.map(|c| dir.join(c)).into_iter().collect();
            assert_eq!(told(), expected, "{yml}");
        }
    }

    #[test]
    fn dimensions_in_another_place_are_told() {
        const OLD: &str = "2024-08-08";
        const NEW: &str = "2026-03-24";
        let warning = |chunks: &[&str], from, to, time| {
            let tmp = tempfile::tempdir().unwrap();
            for dimension in chunks {
                let region = tmp.path().join(dimension).join("region");
                std::fs::create_dir_all(&region).unwrap();
                std::fs::write(region.join("r.0.0.mca"), "x").unwrap();
            }
            let short = |paths: Vec<PathBuf>| -> Vec<String> {
                let names = paths.iter().map(|p| p.strip_prefix(tmp.path()).unwrap());
                names
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .collect()
            };
            match dimension_warning(&tmp.path().join("w"), from, to, time) {
                None => (' ', Vec::new()),
                Some(ChangeWarning::UnseenDimensions(paths)) => ('u', short(paths)),
                Some(ChangeWarning::DoubledDimensions(paths)) => ('d', short(paths)),
                Some(other) => panic!("{other:?}"),
            }
        };
        let (vanilla, paper, purpur) = (ServerCore::Vanilla, ServerCore::Paper, ServerCore::Purpur);
        let (inside, beside) = ("w/DIM-1", "w_nether/DIM-1");
        let end = "w_the_end/DIM1";
        let none = (' ', Vec::new());
        // Moved by Paper itself
        assert_eq!(warning(&[inside], vanilla, paper, OLD), none);
        assert_eq!(warning(&[inside], vanilla, paper, NEW), none);
        assert_eq!(warning(&[beside], paper, paper, NEW), none);
        assert_eq!(warning(&[beside], paper, purpur, OLD), none);
        assert_eq!(
            warning(&[inside, beside], vanilla, paper, OLD),
            ('u', vec![inside.to_string()])
        );
        for time in [OLD, NEW] {
            assert_eq!(
                warning(&[beside, end], paper, ServerCore::Fabric, time),
                ('u', vec![beside.to_string(), end.to_string()])
            );
        }
        let joined = "w/dimensions/minecraft/the_nether";
        assert_eq!(
            warning(&[joined, beside], vanilla, paper, NEW),
            ('d', vec![beside.to_string()])
        );
        assert_eq!(warning(&[joined], paper, vanilla, NEW), none);
    }
}
