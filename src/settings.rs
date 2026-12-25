//! What is stored in the JSON files of the install folder.

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    app::PROJECT_NAME,
    enums::{BootstrapperIcon, BootstrapperStyle, Theme, WebEnvironment},
};

/// Treats `null` the same as a missing value
fn null_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct CustomIntegration {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub location: String,
    #[serde(deserialize_with = "null_default")]
    pub launch_args: String,
    pub auto_close: bool,
}

impl Default for CustomIntegration {
    fn default() -> Self {
        Self { name: String::new(), location: String::new(), launch_args: String::new(), auto_close: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    // app configuration
    pub bootstrapper_style: BootstrapperStyle,
    pub bootstrapper_icon: BootstrapperIcon,
    #[serde(deserialize_with = "null_default")]
    pub bootstrapper_title: String,
    #[serde(deserialize_with = "null_default")]
    pub bootstrapper_icon_custom_location: String,
    pub theme: Theme,
    #[serde(skip_serializing_if = "is_false")]
    pub developer_mode: bool,
    pub check_for_updates: bool,
    pub confirm_launches: bool,
    #[serde(deserialize_with = "null_default")]
    pub locale: String,
    pub use_fast_flag_manager: bool,
    #[serde(rename = "WPFSoftwareRender")]
    pub software_render: bool,
    pub enable_analytics: bool,
    pub background_updates_enabled: bool,
    pub debug_disable_version_package_cleanup: bool,
    pub selected_custom_theme: Option<String>,
    pub web_environment: WebEnvironment,
    pub show_newsfeed: bool,

    // integration configuration
    pub enable_activity_tracking: bool,
    pub use_discord_rich_presence: bool,
    #[serde(rename = "HideRPCButtons")]
    pub hide_rpc_buttons: bool,
    pub show_account_on_rich_presence: bool,
    pub show_server_details: bool,
    #[serde(deserialize_with = "null_default")]
    pub custom_integrations: Vec<CustomIntegration>,

    // mod preset configuration
    pub use_disable_app_patch: bool,

    // deployment configuration, empty for what Roblox decides
    #[serde(deserialize_with = "null_default")]
    pub player_version: String,
    #[serde(deserialize_with = "null_default")]
    pub studio_version: String,
    #[serde(deserialize_with = "null_default")]
    pub channel: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bootstrapper_style: BootstrapperStyle::TimelineDialog,
            bootstrapper_icon: BootstrapperIcon::IconBloxstrap,
            bootstrapper_title: PROJECT_NAME.to_owned(),
            bootstrapper_icon_custom_location: String::new(),
            theme: Theme::Dark,
            developer_mode: false,
            check_for_updates: true,
            confirm_launches: false,
            locale: "nil".to_owned(),
            use_fast_flag_manager: true,
            software_render: false,
            enable_analytics: true,
            background_updates_enabled: false,
            debug_disable_version_package_cleanup: false,
            selected_custom_theme: None,
            web_environment: WebEnvironment::Production,
            show_newsfeed: true,
            enable_activity_tracking: true,
            use_discord_rich_presence: true,
            hide_rpc_buttons: true,
            show_account_on_rich_presence: false,
            show_server_details: false,
            custom_integrations: Vec::new(),
            use_disable_app_patch: false,
            player_version: String::new(),
            studio_version: String::new(),
            channel: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct WindowState {
    pub width: f64,
    pub height: f64,
    pub left: f64,
    pub top: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct State {
    pub prompt_web_view2_install: bool,
    pub force_reinstall: bool,
    #[serde(deserialize_with = "null_default")]
    pub settings_window: WindowState,
    /// The channel from the settings that was given to Roblox
    #[serde(deserialize_with = "null_default")]
    pub applied_channel: String,
}

impl Default for State {
    fn default() -> Self {
        Self { prompt_web_view2_install: true, force_reinstall: false, settings_window: WindowState::default(), applied_channel: String::new() }
    }
}

/// What is installed of Roblox Player or Roblox Studio
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct DistributionState {
    #[serde(deserialize_with = "null_default")]
    pub version_guid: String,
    #[serde(deserialize_with = "null_default")]
    pub package_hashes: IndexMap<String, String>,
    pub size: i32,
    #[serde(deserialize_with = "null_default")]
    pub mod_manifest: Vec<String>,
}

/// Held the state of both before v2.11.0
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct RobloxState {
    #[serde(deserialize_with = "null_default")]
    pub player: DistributionState,
    #[serde(deserialize_with = "null_default")]
    pub studio: DistributionState,
    #[serde(deserialize_with = "null_default")]
    pub mod_manifest: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_existing_files() {
        let json = serde_json::to_value(Settings::default()).unwrap();
        let names: Vec<_> = json.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "BootstrapperStyle", "BootstrapperIcon", "BootstrapperTitle", "BootstrapperIconCustomLocation", "Theme", "CheckForUpdates",
                "ConfirmLaunches", "Locale", "UseFastFlagManager", "WPFSoftwareRender", "EnableAnalytics", "BackgroundUpdatesEnabled",
                "DebugDisableVersionPackageCleanup", "SelectedCustomTheme", "WebEnvironment", "ShowNewsfeed", "EnableActivityTracking",
                "UseDiscordRichPresence", "HideRPCButtons", "ShowAccountOnRichPresence", "ShowServerDetails", "CustomIntegrations",
                "UseDisableAppPatch", "PlayerVersion", "StudioVersion", "Channel",
            ]
        );
        let json = serde_json::to_value(State::default()).unwrap();
        assert_eq!(json["PromptWebView2Install"], true);
        assert_eq!(json["SettingsWindow"]["Width"], 0.0);
    }

    #[test]
    fn partial_and_foreign_files_load() {
        let text = r#"{"Theme":2,"Unknown":[1],"BootstrapperTitle":null,"DeveloperMode":true,"CustomIntegrations":[{"Name":"x"}]}"#;
        let settings: Settings = serde_json::from_str(text).unwrap();
        assert_eq!(settings.theme, Theme::Dark);
        assert!(settings.developer_mode && settings.check_for_updates && settings.custom_integrations[0].auto_close);
        assert!(serde_json::to_string(&settings).unwrap().contains("DeveloperMode"));
    }
}
