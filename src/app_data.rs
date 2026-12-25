//! What differs between Roblox Player and Roblox Studio.

use std::path::PathBuf;

use crate::{
    app::{PLAYER_STATE, STUDIO_STATE},
    json::JsonManager,
    paths,
    settings::DistributionState,
    util::version::{self, Version},
};

/// Folders that packages are extracted to. If a package is added, its folder can be found
/// by opening the stock bootstrapper in a hex editor.
const COMMON_MAP: &[(&str, &str)] = &[
    ("Libraries.zip", ""),
    ("redist.zip", ""),
    ("shaders.zip", "shaders\\"),
    ("ssl.zip", "ssl\\"),
    // the runtime installer is only extracted if it needs installing
    ("WebView2.zip", ""),
    ("WebView2RuntimeInstaller.zip", "WebView2RuntimeInstaller\\"),
    ("content-avatar.zip", "content\\avatar\\"),
    ("content-configs.zip", "content\\configs\\"),
    ("content-fonts.zip", "content\\fonts\\"),
    ("content-sky.zip", "content\\sky\\"),
    ("content-sounds.zip", "content\\sounds\\"),
    ("content-textures2.zip", "content\\textures\\"),
    ("content-models.zip", "content\\models\\"),
    ("content-textures3.zip", "PlatformContent\\pc\\textures\\"),
    ("content-terrain.zip", "PlatformContent\\pc\\terrain\\"),
    ("content-platform-fonts.zip", "PlatformContent\\pc\\fonts\\"),
    ("content-platform-dictionaries.zip", "PlatformContent\\pc\\shared_compression_dictionaries\\"),
    ("extracontent-luapackages.zip", "ExtraContent\\LuaPackages\\"),
    ("extracontent-translations.zip", "ExtraContent\\translations\\"),
    ("extracontent-models.zip", "ExtraContent\\models\\"),
    ("extracontent-textures.zip", "ExtraContent\\textures\\"),
    ("extracontent-places.zip", "ExtraContent\\places\\"),
];

const PLAYER_MAP: &[(&str, &str)] = &[("RobloxApp.zip", "")];

const STUDIO_MAP: &[(&str, &str)] = &[
    ("RobloxStudio.zip", ""),
    ("LibrariesQt5.zip", ""),
    ("content-studio_svg_textures.zip", "content\\studio_svg_textures\\"),
    ("content-qt_translations.zip", "content\\qt_translations\\"),
    ("content-api-docs.zip", "content\\api_docs\\"),
    ("extracontent-scripts.zip", "ExtraContent\\scripts\\"),
    ("studiocontent-models.zip", "StudioContent\\models\\"),
    ("studiocontent-textures.zip", "StudioContent\\textures\\"),
    ("BuiltInPlugins.zip", "BuiltInPlugins\\"),
    ("BuiltInStandalonePlugins.zip", "BuiltInStandalonePlugins\\"),
    ("ApplicationConfig.zip", "ApplicationConfig\\"),
    ("Plugins.zip", "Plugins\\"),
    ("Qml.zip", "Qml\\"),
    ("StudioFonts.zip", "StudioFonts\\"),
    ("RibbonConfig.zip", "RibbonConfig\\"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppData {
    Player,
    Studio,
}

impl AppData {
    pub fn product_name(self) -> &'static str {
        match self {
            Self::Player => "Roblox",
            Self::Studio => "Roblox Studio",
        }
    }

    pub fn binary_type(self) -> &'static str {
        match self {
            Self::Player => "WindowsPlayer",
            Self::Studio => "WindowsStudio64",
        }
    }

    pub fn registry_name(self) -> &'static str {
        match self {
            Self::Player => "RobloxPlayer",
            Self::Studio => "RobloxStudio",
        }
    }

    pub fn process_name(self) -> &'static str {
        match self {
            Self::Player => "RobloxPlayerBeta",
            Self::Studio => "RobloxStudioBeta",
        }
    }

    pub fn executable_name(self) -> &'static str {
        match self {
            Self::Player => "RobloxPlayerBeta.exe",
            Self::Studio => "RobloxStudioBeta.exe",
        }
    }

    pub fn state(self) -> &'static JsonManager<DistributionState> {
        match self {
            Self::Player => &PLAYER_STATE,
            Self::Studio => &STUDIO_STATE,
        }
    }

    pub fn directory(self) -> PathBuf {
        paths::versions().join(self.state().with(|s| s.version_guid.clone()))
    }

    pub fn executable_path(self) -> PathBuf {
        self.directory().join(self.executable_name())
    }

    /// Folder of a package, relative to the version folder
    pub fn package_directory(self, package: &str) -> Option<&'static str> {
        self.package_directories().find(|(name, _)| *name == package).map(|(_, directory)| directory)
    }

    pub fn package_directories(self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let own = match self {
            Self::Player => PLAYER_MAP,
            Self::Studio => STUDIO_MAP,
        };
        COMMON_MAP.iter().chain(own).copied()
    }

    /// Version number of the installed executable
    pub fn installed_version(self) -> Option<Version> {
        let text = version::product_version(&self.executable_path()).unwrap_or_default().replace(", ", ".");
        version::parse_safe(&text)
    }
}
