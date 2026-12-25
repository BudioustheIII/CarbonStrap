use std::{
    path::{Path, PathBuf},
    sync::{LazyLock, RwLock},
};

use windows::{
    Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_Programs, FOLDERID_System, KF_FLAG_DONT_VERIFY,
            SHGetKnownFolderPath,
        },
    },
    core::GUID,
};

use crate::app;

fn known_folder(id: &GUID) -> PathBuf {
    unsafe {
        let Ok(raw) = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) else { return PathBuf::new() };
        let path = PathBuf::from(raw.to_string().unwrap_or_default());
        CoTaskMemFree(Some(raw.0 as _));
        path
    }
}

macro_rules! fixed {
    ($($name:ident = $value:expr;)*) => {$(
        pub fn $name() -> PathBuf {
            static PATH: LazyLock<PathBuf> = LazyLock::new(|| $value);
            PATH.clone()
        }
    )*};
}

// these aren't tethered to the base directory, so they can be used before initialization
fixed! {
    temp = std::env::temp_dir().join(app::PROJECT_NAME);
    user_profile = known_folder(&FOLDERID_Profile);
    local_app_data = known_folder(&FOLDERID_LocalAppData);
    desktop = known_folder(&FOLDERID_Desktop);
    windows_start_menu = known_folder(&FOLDERID_Programs);
    system = known_folder(&FOLDERID_System);
    process = std::env::current_exe().unwrap_or_default();
    temp_updates = temp().join("Updates");
    temp_logs = temp().join("Logs");
}

static BASE: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn initialize(base_directory: &Path) {
    *BASE.write().unwrap() = Some(base_directory.to_owned());
}

pub fn initialized() -> bool {
    BASE.read().unwrap().is_some()
}

pub fn base() -> PathBuf {
    let known = BASE.read().unwrap().clone();
    if cfg!(test) {
        // tests must never write into a real installation or the source folder
        return known.unwrap_or_else(|| temp().join(format!("Tests-{}", std::process::id())));
    }
    known.unwrap_or_default()
}

pub fn downloads() -> PathBuf {
    base().join("Downloads")
}

pub fn logs() -> PathBuf {
    base().join("Logs")
}

pub fn integrations() -> PathBuf {
    base().join("Integrations")
}

pub fn versions() -> PathBuf {
    base().join("Versions")
}

pub fn modifications() -> PathBuf {
    base().join("Modifications")
}

pub fn custom_themes() -> PathBuf {
    base().join("CustomThemes")
}

pub fn application() -> PathBuf {
    base().join(format!("{}.exe", app::PROJECT_NAME))
}

pub fn custom_font() -> PathBuf {
    modifications().join("content\\fonts\\CustomFont.ttf")
}
