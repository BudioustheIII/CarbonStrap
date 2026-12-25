//! Roblox engine settings, stored as a mod so that they end up in the client folder.

use std::sync::{LazyLock, Mutex};

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    i18n::keys as S,
    json::JsonManager,
    logger, paths,
};

/// Flag values, all of them as text
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Flags(pub IndexMap<String, String>);

/// How a JSON value reads as text
pub fn value_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Null => None,
        serde_json::Value::Bool(b) => Some(if *b { "True" } else { "False" }.to_owned()),
        serde_json::Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

impl Serialize for Flags {
    fn serialize<Ser: Serializer>(&self, serializer: Ser) -> Result<Ser::Ok, Ser::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Flags {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let values = IndexMap::<String, serde_json::Value>::deserialize(deserializer)?;
        Ok(Self(values.into_iter().filter_map(|(k, v)| Some((k, value_text(&v)?))).collect()))
    }
}

pub struct FastFlagManager {
    manager: JsonManager<Flags>,
    original: Mutex<Flags>,
}

pub static FAST_FLAGS: LazyLock<FastFlagManager> = LazyLock::new(|| FastFlagManager {
    manager: JsonManager::new("FastFlagManager", || paths::modifications().join("ClientSettings").join("ClientAppSettings.json"))
        .with_log_name("FastFlagManager")
        .with_load_failed_message(S::JsonManager_FastFlagsLoadFailed),
    original: Mutex::new(Flags::default()),
});

pub const MANUAL_FULLSCREEN: &str = "FFlagHandleAltEnterFullscreenManually";
pub const DISABLE_SCALING: &str = "DFFlagDisableDPIScale";
pub const MSAA: &str = "FIntDebugForceMSAASamples";
pub const TEXTURE_QUALITY_OVERRIDE: &str = "DFFlagTextureQualityOverrideEnabled";
pub const TEXTURE_QUALITY_LEVEL: &str = "DFIntTextureQualityOverride";

/// Flags that have a control of their own in the settings
pub const PRESET_FLAGS: [&str; 5] = [MANUAL_FULLSCREEN, DISABLE_SCALING, MSAA, TEXTURE_QUALITY_OVERRIDE, TEXTURE_QUALITY_LEVEL];

impl FastFlagManager {
    pub fn load(&self, alert_failure: bool) -> bool {
        let result = self.manager.load(alert_failure);
        self.remember_original();

        if self.get(MANUAL_FULLSCREEN).as_deref() != Some("False") {
            self.set(MANUAL_FULLSCREEN, Some("False"));
        }

        result
    }

    pub fn save(&self) {
        self.manager.save();
        self.remember_original();
    }

    fn remember_original(&self) {
        *self.original.lock().unwrap() = self.manager.get();
    }

    /// Are there changes that haven't been saved?
    pub fn changed(&self) -> bool {
        self.manager.with(|flags| *flags != *self.original.lock().unwrap())
    }

    pub fn all(&self) -> IndexMap<String, String> {
        self.manager.get().0
    }

    pub fn contains(&self, name: &str) -> bool {
        self.manager.with(|flags| flags.0.contains_key(name))
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.manager.with(|flags| flags.0.get(name).cloned())
    }

    /// Changes a flag in memory, or removes it if there is no value
    pub fn set(&self, name: &str, value: Option<&str>) {
        const LOG_IDENT: &str = "FastFlagManager::SetValue";

        let message = self.manager.update(|flags| match (value, flags.0.get(name)) {
            (None, None) => None,
            (None, Some(_)) => {
                flags.0.shift_remove(name);
                Some(format!("Deletion of '{name}' is pending"))
            }
            (Some(new), Some(old)) if new == old => None,
            (Some(new), old) => {
                let message = match old {
                    Some(old) => format!("Changing of '{name}' from '{old}' to '{new}' is pending"),
                    None => format!("Setting of '{name}' to '{new}' is pending"),
                };
                flags.0.insert(name.to_owned(), new.to_owned());
                Some(message)
            }
        });

        if let Some(message) = message {
            logger::write_line(LOG_IDENT, message);
        }
    }

    pub fn replace_all(&self, flags: IndexMap<String, String>) {
        self.manager.update(|f| f.0 = flags);
    }

    pub fn file_location(&self) -> std::path::PathBuf {
        self.manager.file_location()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_become_text() {
        let flags: Flags = serde_json::from_str(r#"{"FFlagA":true,"DFIntB":12,"FStringC":"x","FFlagD":null}"#).unwrap();
        assert_eq!(serde_json::to_string(&flags).unwrap(), r#"{"FFlagA":"True","DFIntB":"12","FStringC":"x"}"#);
    }

    #[test]
    fn tracks_changes() {
        let flags = &FAST_FLAGS;
        flags.set("FFlagTestA", Some("1"));
        flags.remember_original();
        assert!(!flags.changed());
        flags.set("FFlagTestA", Some("1"));
        assert!(!flags.changed());
        flags.set("FFlagTestA", None);
        assert!(flags.changed());
        flags.set("FFlagTestA", Some("1"));
        assert!(!flags.changed());
        flags.set("FFlagTestA", None);
    }
}
