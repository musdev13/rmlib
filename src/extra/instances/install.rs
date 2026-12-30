//! Finding out what an instance still needs, and installing only that.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::error::InstanceError;
use super::launch::PlayEvent;
use crate::core::run::legacy_assets::LegacyAssets;
use crate::core::run::{dto::LaunchContext, resolve_environment, verify_libraries::artifacts};
use crate::core::version::install::{InstallOptions, install_with};

pub(crate) type Events<'a> = &'a (dyn Fn(PlayEvent) + Send + Sync);

/// The shared directories of one launch.
pub(crate) struct Shared {
    pub versions: PathBuf,
    pub assets: PathBuf,
    pub libs: PathBuf,
    pub runtime: PathBuf,
    pub offline: bool,
}

/// The Java named in the settings of an instance or a server.
pub(crate) fn chosen_java(java: &Path, runtime: &Path) -> Result<PathBuf, InstanceError> {
    crate::core::java::resolve_java(&java.to_string_lossy(), runtime)
        // A relative path must work from another directory too
        .map(|path| {
            if path.components().count() > 1 {
                musutils::fs::expand(path)
            } else {
                path
            }
        })
        .map_err(InstanceError::Java)
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn context() -> LaunchContext {
    let env = resolve_environment();
    LaunchContext {
        my_os: env.my_os,
        my_arch: env.my_arch,
        placeholders: Default::default(),
    }
}

/// Whether a library is absent, and whether there are natives to unpack.
fn check_libraries(json: &Value, libs: &Path) -> Result<(bool, bool), InstanceError> {
    let items = artifacts(json, &context()).map_err(InstanceError::io(libs))?;
    let missing = items.iter().any(|a| !libs.join(&a.path).is_file());
    Ok((missing, items.iter().any(|a| a.native)))
}

fn assets_missing(json: &Value, assets: &Path) -> bool {
    let Some(index_id) = json["assetIndex"]["id"].as_str() else {
        return false;
    };
    let index_path = assets.join("indexes").join(format!("{index_id}.json"));
    let Some(index) = read_json(&index_path) else {
        return true;
    };
    let Some(objects) = index["objects"].as_object() else {
        return true;
    };
    // Assets before 1.6 have no copies here: they are copied into the game at launch
    let legacy = LegacyAssets::of(json) == Some(LegacyAssets::Virtual);
    objects.iter().any(|(name, object)| {
        let Some(hash) = object["hash"]
            .as_str()
            .filter(|h| h.is_ascii() && h.len() > 2)
        else {
            return true;
        };
        !assets.join("objects").join(&hash[..2]).join(hash).is_file()
            || (legacy && !assets.join("virtual/legacy").join(name).is_file())
    })
}

async fn run_install(opts: InstallOptions, events: Events<'_>) -> Result<(), InstanceError> {
    Ok(install_with(&opts, |event| events(PlayEvent::Install(event))).await?)
}

impl Shared {
    fn version_json(&self, id: &str) -> PathBuf {
        self.versions.join(id).join(format!("{id}.json"))
    }

    fn options(&self) -> InstallOptions {
        InstallOptions {
            versions_path: Some(self.versions.clone()),
            libs_path: Some(self.libs.clone()),
            assets_path: Some(self.assets.clone()),
            // Java has its own step: an instance may bring its own
            ijava: false,
            ..InstallOptions::default()
        }
    }

    /// Installs what the version and the versions it inherits from lack.
    /// Returns the version JSON with `javaVersion` taken along the chain.
    pub(super) async fn minecraft(
        &self,
        version: &str,
        events: Events<'_>,
    ) -> Result<Value, InstanceError> {
        let mut id = version.to_string();
        let mut seen = HashSet::new();
        let mut java = Value::Null;
        loop {
            if !crate::core::safe_name(&id) || !seen.insert(id.clone()) || seen.len() > 32 {
                return Err(InstanceError::InvalidSettings(
                    "invalid version inheritance".into(),
                ));
            }
            let json = self.one_version(&id, events).await?;
            if java.is_null() {
                java = json["javaVersion"].clone();
            }
            match json["inheritsFrom"].as_str() {
                Some(parent) => id = parent.to_string(),
                None => break,
            }
        }
        Ok(serde_json::json!({ "javaVersion": java }))
    }

    async fn one_version(&self, id: &str, events: Events<'_>) -> Result<Value, InstanceError> {
        let path = self.version_json(id);
        let announce = || {
            events(PlayEvent::InstallingMinecraft {
                version: id.to_string(),
            })
        };
        let Some(json) = read_json(&path) else {
            if self.offline {
                return Err(InstanceError::NotInstalled(format!("Minecraft {id}")));
            }
            announce();
            let opts = InstallOptions {
                version_id: Some(id.to_string()),
                ..self.options()
            };
            run_install(opts, events).await?;
            return read_json(&path)
                .ok_or_else(|| InstanceError::NotInstalled(format!("Minecraft {id}")));
        };

        let client = json["downloads"]["client"].is_object()
            && !self.versions.join(id).join(format!("{id}.jar")).is_file();
        let (libraries, natives) = check_libraries(&json, &self.libs)?;
        let libraries = libraries || (natives && !self.libs.join("natives").join(id).is_dir());
        let assets = assets_missing(&json, &self.assets);
        if !(client || libraries || assets) {
            return Ok(json);
        }
        if self.offline {
            events(PlayEvent::MissingFiles(format!("Minecraft {id}")));
            return Ok(json);
        }
        if json["id"].as_str() != Some(id) {
            return Err(InstanceError::NotInstalled(format!(
                "a part of the custom version {id}"
            )));
        }
        announce();
        // The local JSON: the version manifest is not needed
        let opts = InstallOptions {
            json_path: Some(path),
            iclient: client,
            ilibs: libraries,
            iassets: assets,
            ..self.options()
        };
        run_install(opts, events).await?;
        Ok(json)
    }

    /// Fabric or Quilt.
    #[cfg(any(feature = "fabric", feature = "quilt"))]
    pub(super) async fn meta_loader(
        &self,
        loader: super::store::Loader,
        meta: &crate::extra::fabric_meta::MetaLoader,
        minecraft: &str,
        version: &str,
        events: Events<'_>,
    ) -> Result<(), InstanceError> {
        let path = self
            .versions
            .join("modloaders")
            .join(meta.dir)
            .join(minecraft)
            .join(format!("{version}.json"));
        let libs = self.libs.join("modloaders").join(meta.dir);
        let announce = || {
            events(PlayEvent::InstallingLoader {
                loader,
                version: version.to_string(),
            })
        };
        let what = || format!("{} Loader {version} for Minecraft {minecraft}", meta.title);
        if let Some(json) = read_json(&path) {
            if !check_libraries(&json, &libs)?.0 {
                return Ok(());
            }
            if self.offline {
                events(PlayEvent::MissingFiles(what()));
                return Ok(());
            }
            announce();
            return crate::core::version::install::download_loader_libraries(&json, &libs)
                .await
                .map_err(Into::into);
        }
        if self.offline {
            return Err(InstanceError::NotInstalled(what()));
        }
        announce();
        crate::extra::fabric_meta::install_loader(
            meta,
            &self.versions,
            &self.libs,
            minecraft,
            version,
        )
        .await?;
        Ok(())
    }

    #[cfg(feature = "neoforge")]
    pub(super) async fn neoforge(
        &self,
        minecraft: &str,
        version: &str,
        java: &Path,
        events: Events<'_>,
    ) -> Result<(), InstanceError> {
        use super::store::Loader;
        use crate::extra::installer::InstallerOutput;
        use crate::extra::neoforge::{MAVEN_URL, install_loader};

        let path = self
            .versions
            .join("modloaders/neoforge")
            .join(minecraft)
            .join(version)
            .join(format!("{version}.json"));
        let libs = self.libs.join("modloaders/neoforge");
        let what = || format!("NeoForge {version} for Minecraft {minecraft}");
        if let Some(json) = read_json(&path) {
            if !check_libraries(&json, &libs)?.0 {
                return Ok(());
            }
            if self.offline {
                events(PlayEvent::MissingFiles(what()));
                return Ok(());
            }
        } else if self.offline {
            return Err(InstanceError::NotInstalled(what()));
        }
        events(PlayEvent::InstallingLoader {
            loader: Loader::NeoForge,
            version: version.to_string(),
        });
        install_loader(
            &self.versions,
            &self.libs,
            minecraft,
            version,
            java,
            MAVEN_URL,
            InstallerOutput::Silent,
        )
        .await?;
        Ok(())
    }

    #[cfg(feature = "forge")]
    pub(super) async fn forge(
        &self,
        minecraft: &str,
        version: &str,
        java: &Path,
        events: Events<'_>,
    ) -> Result<(), InstanceError> {
        use super::store::Loader;
        use crate::extra::forge::{MAVEN_URL, install_loader, lacks_files};
        use crate::extra::installer::InstallerOutput;

        let path = self
            .versions
            .join("modloaders/forge")
            .join(minecraft)
            .join(format!("{version}.json"));
        let libs = self.libs.join("modloaders/forge");
        let what = || format!("Forge {version} for Minecraft {minecraft}");
        if let Some(json) = read_json(&path) {
            if !check_libraries(&json, &libs)?.0 && !lacks_files(&json, &libs) {
                return Ok(());
            }
            if self.offline {
                events(PlayEvent::MissingFiles(what()));
                return Ok(());
            }
        } else if self.offline {
            return Err(InstanceError::NotInstalled(what()));
        }
        events(PlayEvent::InstallingLoader {
            loader: Loader::Forge,
            version: version.to_string(),
        });
        install_loader(
            &self.versions,
            &self.libs,
            minecraft,
            version,
            java,
            MAVEN_URL,
            InstallerOutput::Silent,
        )
        .await?;
        Ok(())
    }

    /// The Java that runs a server or a loader installer when the settings name none.
    #[cfg(any(feature = "neoforge", feature = "forge", feature = "server"))]
    pub(crate) fn installed_java(&self, json: &Value) -> PathBuf {
        let req = crate::core::java::required_java(json);
        crate::core::java::find_java(&req.component, &self.runtime)
            .or_else(|| crate::core::java::find_system_java(req.major))
            .unwrap_or_else(|| "java".into())
    }

    /// Installs the Java the version asks for, unless one is already there.
    pub(crate) async fn java(&self, json: &Value, events: Events<'_>) -> Result<(), InstanceError> {
        let req = crate::core::java::required_java(json);
        if crate::core::java::find_java(&req.component, &self.runtime).is_some()
            || crate::core::java::find_system_java(req.major).is_some()
        {
            return Ok(());
        }
        if self.offline {
            events(PlayEvent::MissingFiles(format!("Java {}", req.major)));
            return Ok(());
        }
        events(PlayEvent::InstallingJava { major: req.major });
        let install = crate::core::java::install_java(&req, &self.runtime, true, 16, |event| {
            events(PlayEvent::Install(event))
        });
        install.await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::assets_missing;

    #[test]
    fn only_legacy_assets_need_copies_by_name() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path();
        let hash = "a9993e364706816aba3e25717850c26c9cd0d89d";
        std::fs::create_dir_all(assets.join("indexes")).unwrap();
        std::fs::create_dir_all(assets.join("objects/a9")).unwrap();
        std::fs::write(assets.join("objects/a9").join(hash), b"abc").unwrap();
        let index = serde_json::json!({"objects": {"a.ogg": {"hash": hash}}}).to_string();
        for (id, missing) in [("legacy", true), ("pre-1.6", false), ("1.7.4", false)] {
            std::fs::write(assets.join(format!("indexes/{id}.json")), &index).unwrap();
            let json = serde_json::json!({"assets": id, "assetIndex": {"id": id}});
            assert_eq!(assets_missing(&json, assets), missing, "{id}");
        }
    }
}
