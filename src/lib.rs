// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 3 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, see <https://www.gnu.org/licenses/>.

#[cfg(feature = "core")]
pub mod core;
#[cfg(any(
    feature = "ely",
    feature = "fabric",
    feature = "quilt",
    feature = "neoforge",
    feature = "forge",
    feature = "profiles",
    feature = "modrinth",
    feature = "curseforge",
    feature = "resman",
    feature = "ingame"
))]
pub mod extra;
#[cfg(feature = "ffi")]
pub mod ffi;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const NAME: &str = env!("CARGO_PKG_NAME");
pub const CLIENT_TOKEN: &str = "93301754-cd11-4a00-bd50-f69dffaf4b0b";
pub const CLIENT_ID: &str = "00000000402b5328";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleInfo {
    pub name: &'static str,
}

#[allow(clippy::vec_init_then_push)]
pub fn available_modules() -> Vec<ModuleInfo> {
    let mut out = Vec::new();

    #[cfg(feature = "core")]
    out.push(ModuleInfo { name: "core" });

    #[cfg(feature = "ely")]
    out.push(ModuleInfo { name: "ely" });

    #[cfg(feature = "fabric")]
    out.push(ModuleInfo { name: "fabric" });

    #[cfg(feature = "quilt")]
    out.push(ModuleInfo { name: "quilt" });

    #[cfg(feature = "neoforge")]
    out.push(ModuleInfo { name: "neoforge" });

    #[cfg(feature = "forge")]
    out.push(ModuleInfo { name: "forge" });

    #[cfg(feature = "profiles")]
    out.push(ModuleInfo { name: "profiles" });

    #[cfg(feature = "modrinth")]
    out.push(ModuleInfo { name: "modrinth" });

    #[cfg(feature = "curseforge")]
    out.push(ModuleInfo { name: "curseforge" });

    #[cfg(feature = "instances")]
    out.push(ModuleInfo { name: "instances" });

    #[cfg(feature = "resman")]
    out.push(ModuleInfo { name: "resman" });

    #[cfg(feature = "resman-mods")]
    out.push(ModuleInfo {
        name: "resman-mods",
    });

    #[cfg(feature = "resman-resourcepacks")]
    out.push(ModuleInfo {
        name: "resman-resourcepacks",
    });

    #[cfg(feature = "resman-shaders")]
    out.push(ModuleInfo {
        name: "resman-shaders",
    });

    #[cfg(feature = "resman-worlds")]
    out.push(ModuleInfo {
        name: "resman-worlds",
    });

    #[cfg(feature = "resman-screenshots")]
    out.push(ModuleInfo {
        name: "resman-screenshots",
    });

    #[cfg(feature = "resman-servers")]
    out.push(ModuleInfo {
        name: "resman-servers",
    });

    #[cfg(feature = "resman-plugins")]
    out.push(ModuleInfo {
        name: "resman-plugins",
    });

    #[cfg(feature = "server")]
    out.push(ModuleInfo { name: "server" });

    #[cfg(feature = "discord")]
    out.push(ModuleInfo { name: "discord" });

    #[cfg(feature = "ingame")]
    out.push(ModuleInfo { name: "ingame" });

    out
}
