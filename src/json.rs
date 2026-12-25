//! Settings files that are loaded into memory and written back as JSON.

use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};

use serde::{Serialize, de::DeserializeOwned};

use crate::{
    error::{Error, Kind, Result},
    fmt, frontend,
    i18n::{Key, keys as S, tr},
    logger,
    util::{self, hash},
};

struct Inner<T> {
    prop: T,
    loaded: bool,
    /// Hash of the file when it was last read or written
    last_file_hash: Option<String>,
}

pub struct JsonManager<T> {
    inner: Mutex<Inner<T>>,
    class_name: &'static str,
    log_name: String,
    location: fn() -> PathBuf,
    /// Loads by itself on first use
    lazy: bool,
    load_failed_message: Option<Key>,
}

impl<T: Default + Clone + Serialize + DeserializeOwned> JsonManager<T> {
    pub fn new(class_name: &'static str, location: fn() -> PathBuf) -> Self {
        Self {
            inner: Mutex::new(Inner { prop: T::default(), loaded: false, last_file_hash: None }),
            class_name,
            log_name: format!("JsonManager<{class_name}>"),
            location,
            lazy: false,
            load_failed_message: None,
        }
    }

    pub fn lazy(mut self) -> Self {
        self.lazy = true;
        self
    }

    /// Shown together with the error if the file cannot be read
    pub fn with_load_failed_message(mut self, message: Key) -> Self {
        self.load_failed_message = Some(message);
        self
    }

    pub fn with_log_name(mut self, name: &str) -> Self {
        self.log_name = name.to_owned();
        self
    }

    fn lock(&self) -> MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_loaded(&self) -> MutexGuard<'_, Inner<T>> {
        let inner = self.lock();
        if self.lazy && !inner.loaded {
            drop(inner);
            self.load(true);
            return self.lock();
        }
        inner
    }

    pub fn file_location(&self) -> PathBuf {
        (self.location)()
    }

    pub fn is_saved(&self) -> bool {
        self.file_location().is_file()
    }

    pub fn loaded(&self) -> bool {
        self.lock().loaded
    }

    /// Reads from the data. Don't show dialogs in here, the data is locked.
    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        read(&self.lock_loaded().prop)
    }

    /// Changes the data in memory. Don't show dialogs in here, the data is locked.
    pub fn update<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        change(&mut self.lock_loaded().prop)
    }

    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    fn read_file(&self) -> Result<Option<(T, String)>> {
        let location = self.file_location();
        if !location.is_file() {
            return Ok(None);
        }

        let bytes = fs::read(&location)?;
        let contents = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let prop = serde_json::from_slice::<Option<T>>(contents)?
            .ok_or_else(|| Error::new(Kind::ArgumentNull, "Value cannot be null. (Parameter 'Deserialization returned null')"))?;
        Ok(Some((prop, hash::from_bytes(&bytes))))
    }

    /// False if there was no file or it couldn't be read, in which case the file is replaced by the defaults
    pub fn load(&self, alert_failure: bool) -> bool {
        let log_ident = format!("{}::Load", self.log_name);
        let location = self.file_location();

        logger::write_line(&log_ident, format!("Loading from {}...", location.display()));

        match self.read_file() {
            Ok(Some((prop, file_hash))) => {
                *self.lock() = Inner { prop, loaded: true, last_file_hash: Some(file_hash) };
                logger::write_line(&log_ident, "Loaded successfully!");
                true
            }
            Ok(None) => {
                logger::write_line(&log_ident, format!("Could not find {}.", location.display()));
                self.lock().loaded = true;
                false
            }
            Err(e) => {
                logger::write_line(&log_ident, "Failed to load!");
                logger::write_exception(&log_ident, &e);

                if alert_failure {
                    if let Some(message) = self.load_failed_message {
                        frontend::show_message_box(
                            &format!("{}\n\n{}", tr(message), e.message),
                            frontend::Image::Warning,
                            frontend::Buttons::Ok,
                        );
                    }

                    let mut backup = location.clone().into_os_string();
                    backup.push(".bak");
                    if let Err(e) = fs::copy(&location, &backup) {
                        logger::write_line(&log_ident, format!("Failed to create backup file: {}", backup.to_string_lossy()));
                        logger::write_exception(&log_ident, &e.into());
                    }
                }

                self.lock().loaded = true;
                self.save();
                false
            }
        }
    }

    pub fn save(&self) {
        let log_ident = format!("{}::Save", self.log_name);
        let location = self.file_location();

        logger::write_line(&log_ident, format!("Saving to {}...", location.display()));

        let result = {
            let mut inner = self.lock_loaded();
            to_json(&inner.prop).and_then(|contents| {
                if let Some(directory) = location.parent() {
                    fs::create_dir_all(directory)?;
                }
                fs::write(&location, &contents)?;
                inner.last_file_hash = Some(hash::from_string(&contents));
                Ok(())
            })
        };

        if let Err(e) = result {
            logger::write_line(&log_ident, "Failed to save");
            logger::write_exception(&log_ident, &e);
            frontend::show_message_box(
                &fmt!(S::Bootstrapper_JsonManagerSaveFailed, self.class_name, e.message),
                frontend::Image::Warning,
                frontend::Buttons::Ok,
            );
            return;
        }

        logger::write_line(&log_ident, "Save complete!");
    }

    pub fn delete(&self) {
        let log_ident = format!("{}::Delete", self.log_name);

        if !self.is_saved() {
            logger::write_line(&log_ident, "File does not exist on disk");
            return;
        }

        match util::filesystem::delete_file(&self.file_location()) {
            Ok(()) => {
                self.lock().loaded = false;
                logger::write_line(&log_ident, "Delete complete!");
            }
            Err(e) => {
                logger::write_line(&log_ident, "Failed to delete");
                logger::write_exception(&log_ident, &e);
            }
        }
    }

    /// Is the file on disk different to the one read or written during this session?
    pub fn has_file_on_disk_changed(&self) -> bool {
        self.lock().last_file_hash != hash::from_file(&self.file_location()).ok()
    }
}

/// Indented, with Windows line endings
pub fn to_json(value: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string_pretty(value)?.replace('\n', "\r\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::State;

    fn location() -> PathBuf {
        std::env::temp_dir().join(format!("corestrap-json-{}", std::process::id())).join("State.json")
    }

    #[test]
    fn round_trip_and_damage() {
        let folder = location().parent().unwrap().to_owned();
        let manager = JsonManager::<State>::new("State", location);

        assert!(!manager.load(true));
        assert!(manager.loaded() && !manager.has_file_on_disk_changed());

        manager.update(|s| s.force_reinstall = true);
        manager.save();
        assert!(!manager.has_file_on_disk_changed());

        let other = JsonManager::<State>::new("State", location).lazy();
        assert!(other.has_file_on_disk_changed());
        assert!(other.get().force_reinstall);

        // a byte order mark is fine
        fs::write(location(), "\u{feff}{\"ForceReinstall\":false}").unwrap();
        assert!(manager.has_file_on_disk_changed());
        assert!(manager.load(true) && !manager.get().force_reinstall);

        fs::write(location(), "{ nonsense").unwrap();
        assert!(!manager.load(true));
        assert!(folder.join("State.json.bak").exists());
        assert!(manager.load(true));

        manager.delete();
        assert!(!manager.is_saved());
        fs::remove_dir_all(folder).unwrap();
    }
}
