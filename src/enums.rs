//! Choices that are stored in the settings or shown in lists.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::i18n::tr_name;

/// How an enum value is named in the interface
pub enum Label {
    Fixed(&'static str),
    /// A key of the translation files
    Translated(&'static str),
}

impl Label {
    pub fn text(&self) -> String {
        match self {
            Label::Fixed(text) => (*text).to_owned(),
            Label::Translated(key) => tr_name(key),
        }
    }
}

pub trait Choice: Copy + PartialEq + Default + 'static {
    /// In the order of their stored numbers
    const ALL: &'static [Self];

    fn label(self) -> Label;

    fn name(self) -> String {
        self.label().text()
    }
}

/// Stored as a number. Numbers without a meaning become the default.
macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $label:expr),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
        pub enum $name { $($variant),+ }

        impl Choice for $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            fn label(self) -> Label {
                match self { $(Self::$variant => $label),+ }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_i32(*self as i32)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let number = i32::deserialize(deserializer)?;
                Ok(usize::try_from(number).ok().and_then(|i| Self::ALL.get(i).copied()).unwrap_or_default())
            }
        }
    };
}

use Label::{Fixed, Translated};

choice!(BootstrapperStyle {
    VistaDialog = Translated("Enums.BootstrapperStyle.VistaDialog"),
    LegacyDialog2008 = Translated("Enums.BootstrapperStyle.LegacyDialog2008"),
    LegacyDialog2011 = Translated("Enums.BootstrapperStyle.LegacyDialog2011"),
    ProgressDialog = Translated("Enums.BootstrapperStyle.ProgressDialog"),
    ClassicFluentDialog = Translated("Enums.BootstrapperStyle.ClassicFluentDialog"),
    ByfronDialog = Translated("Enums.BootstrapperStyle.ByfronDialog"),
    FluentDialog = Fixed("CarbonStrap"),
    FluentAeroDialog = Translated("Enums.BootstrapperStyle.FluentAeroDialog"),
    CustomDialog = Translated("Enums.BootstrapperStyle.CustomDialog"),
    // new ones have to be added at the end, because the settings contain the numbers
    TimelineDialog = Translated("Enums.BootstrapperStyle.TimelineDialog"),
});

impl Default for BootstrapperStyle {
    fn default() -> Self {
        Self::TimelineDialog
    }
}

impl BootstrapperStyle {
    /// In the order they are offered
    pub const SELECTIONS: [Self; 10] = [
        Self::TimelineDialog,
        Self::FluentDialog,
        Self::FluentAeroDialog,
        Self::ClassicFluentDialog,
        Self::ByfronDialog,
        Self::ProgressDialog,
        Self::LegacyDialog2011,
        Self::LegacyDialog2008,
        Self::VistaDialog,
        Self::CustomDialog,
    ];
}

choice!(BootstrapperIcon {
    IconBloxstrap = Fixed("CarbonStrap"),
    Icon2008 = Fixed("2008"),
    Icon2011 = Fixed("2011"),
    IconEarly2015 = Translated("Enums.BootstrapperIcon.IconEarly2015"),
    IconLate2015 = Translated("Enums.BootstrapperIcon.IconLate2015"),
    Icon2017 = Fixed("2017"),
    Icon2019 = Fixed("2019"),
    Icon2022 = Fixed("2022"),
    IconCustom = Translated("Common.Custom"),
});

impl Default for BootstrapperIcon {
    fn default() -> Self {
        Self::IconBloxstrap
    }
}

impl BootstrapperIcon {
    /// In the order they are offered
    pub const SELECTIONS: [Self; 9] = [
        Self::IconBloxstrap,
        Self::Icon2022,
        Self::Icon2019,
        Self::Icon2017,
        Self::IconLate2015,
        Self::IconEarly2015,
        Self::Icon2011,
        Self::Icon2008,
        Self::IconCustom,
    ];
}

choice!(Theme {
    Default = Translated("Common.SystemDefault"),
    Light = Translated("Enums.Theme.Light"),
    Dark = Translated("Enums.Theme.Dark"),
});

impl Default for Theme {
    fn default() -> Self {
        Self::Dark
    }
}

impl Theme {
    /// Resolves the system default to one of the actual themes
    pub fn is_dark(self) -> bool {
        use crate::util::registry::{Key, Root};

        match self {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Default => Key::open(Root::CurrentUser, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
                .is_some_and(|k| k.get_dword("AppsUseLightTheme") == Some(0)),
        }
    }
}

choice!(CursorType {
    Default = Translated("Common.Default"),
    From2006 = Translated("Enums.CursorType.From2006"),
    From2013 = Translated("Enums.CursorType.From2013"),
});

impl Default for CursorType {
    fn default() -> Self {
        Self::Default
    }
}

impl CursorType {
    pub const SELECTIONS: [Self; 3] = [Self::Default, Self::From2013, Self::From2006];
}

choice!(EmojiType {
    Default = Translated("Enums.EmojiType.Default"),
    Catmoji = Translated("Enums.EmojiType.Catmoji"),
    Windows11 = Translated("Enums.EmojiType.Windows11"),
    Windows10 = Translated("Enums.EmojiType.Windows10"),
    Windows8 = Translated("Enums.EmojiType.Windows8"),
});

impl Default for EmojiType {
    fn default() -> Self {
        Self::Default
    }
}

impl EmojiType {
    /// MD5 hash and download location of the font
    pub fn file(self) -> Option<(&'static str, String)> {
        let (hash, name) = match self {
            Self::Default => return None,
            Self::Catmoji => ("98138f398a8cde897074dd2b8d53eca0", "Catmoji.ttf"),
            Self::Windows11 => ("d50758427673578ddf6c9edcdbf367f5", "Win1122H2SegoeUIEmoji.ttf"),
            Self::Windows10 => ("d8a7eecbebf9dfdf622db8ccda63aff5", "Win10April2018SegoeUIEmoji.ttf"),
            Self::Windows8 => ("2b01c6caabbe95afc92aa63b9bf100f3", "Win8.1SegoeUIEmoji.ttf"),
        };
        Some((hash, format!("https://github.com/selvoxel/rbxcustom-fontemojis/releases/download/my-phone-is-78-percent/{name}")))
    }
}

choice!(CustomThemeTemplate {
    Blank = Translated("Enums.CustomThemeTemplate.Blank"),
    Simple = Translated("Enums.CustomThemeTemplate.Simple"),
});

impl Default for CustomThemeTemplate {
    fn default() -> Self {
        Self::Blank
    }
}

choice!(MsaaMode {
    Default = Translated("Common.Automatic"),
    X1 = Fixed("1x"),
    X2 = Fixed("2x"),
    X4 = Fixed("4x"),
});

impl Default for MsaaMode {
    fn default() -> Self {
        Self::Default
    }
}

impl MsaaMode {
    pub fn flag_value(self) -> Option<&'static str> {
        [None, Some("1"), Some("2"), Some("4")][self as usize]
    }
}

choice!(TextureQuality {
    Default = Translated("Common.Automatic"),
    Level0 = Translated("Enums.FlagPresets.TextureQuality.Level0"),
    Level1 = Translated("Enums.FlagPresets.TextureQuality.Level1"),
    Level2 = Translated("Enums.FlagPresets.TextureQuality.Level2"),
    Level3 = Translated("Enums.FlagPresets.TextureQuality.Level3"),
});

impl Default for TextureQuality {
    fn default() -> Self {
        Self::Default
    }
}

impl TextureQuality {
    pub fn flag_value(self) -> Option<&'static str> {
        [None, Some("0"), Some("1"), Some("2"), Some("3")][self as usize]
    }
}

/// Stored by name, unlike the others
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WebEnvironment {
    #[default]
    Production,
    Staging,
    Dev,
    DevPizza,
    DevMatt,
    Local,
}

impl Choice for WebEnvironment {
    const ALL: &'static [Self] = &[Self::Production, Self::Staging, Self::Dev, Self::DevPizza, Self::DevMatt, Self::Local];

    fn label(self) -> Label {
        Fixed(self.stored_name())
    }
}

impl WebEnvironment {
    fn stored_name(self) -> &'static str {
        match self {
            Self::Production => "Production",
            Self::Staging => "Staging",
            Self::Dev => "Dev",
            Self::DevPizza => "DevPizza",
            Self::DevMatt => "DevMatt",
            Self::Local => "Local",
        }
    }

    pub fn subdomain(self) -> &'static str {
        match self {
            Self::Production => "prod",
            Self::Staging => "stage",
            Self::Dev => "dev",
            Self::DevPizza => "pizza",
            Self::DevMatt => "matt",
            Self::Local => "local",
        }
    }
}

impl Serialize for WebEnvironment {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.stored_name())
    }
}

impl<'de> Deserialize<'de> for WebEnvironment {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let found = match &value {
            serde_json::Value::String(s) => Self::ALL.iter().find(|e| e.stored_name().eq_ignore_ascii_case(s)),
            serde_json::Value::Number(n) => n.as_u64().and_then(|n| Self::ALL.get(n as usize)),
            _ => None,
        };
        found.copied().ok_or_else(|| serde::de::Error::custom(format!("{value} is not a web environment")))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LaunchMode {
    None,
    /// Decided in the bootstrapper, from the version that was asked for
    Unknown,
    Player,
    Studio,
    StudioAuth,
}

impl LaunchMode {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "None" | "0" => Self::None,
            "Unknown" | "1" => Self::Unknown,
            "Player" | "2" => Self::Player,
            "Studio" | "3" => Self::Studio,
            "StudioAuth" | "4" => Self::StudioAuth,
            _ => return None,
        })
    }
}

impl std::fmt::Display for LaunchMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NextAction {
    #[default]
    Terminate,
    LaunchSettings,
    LaunchRoblox,
    LaunchRobloxStudio,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ServerType {
    #[default]
    Public,
    Private,
    Reserved,
}

impl ServerType {
    pub fn name(self) -> String {
        tr_name(match self {
            Self::Public => "Enums.ServerType.Public",
            Self::Private => "Enums.ServerType.Private",
            Self::Reserved => "Enums.ServerType.Reserved",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tr_name` returns the key itself if there is no such string
    #[test]
    fn labels_exist() {
        fn check<T: Choice>() {
            for value in T::ALL {
                if let Label::Translated(key) = value.label() {
                    assert!(crate::i18n::KEY_NAMES.contains(&key), "{key}");
                }
            }
        }
        check::<BootstrapperStyle>();
        check::<BootstrapperIcon>();
        check::<Theme>();
        check::<CursorType>();
        check::<EmojiType>();
        check::<CustomThemeTemplate>();
        check::<MsaaMode>();
        check::<TextureQuality>();
    }

    #[test]
    fn storage() {
        assert_eq!(serde_json::to_string(&BootstrapperStyle::FluentDialog).unwrap(), "6");
        assert_eq!(serde_json::from_str::<BootstrapperIcon>("8").unwrap(), BootstrapperIcon::IconCustom);
        assert_eq!(serde_json::from_str::<Theme>("99").unwrap(), Theme::Dark);
        assert_eq!(serde_json::to_string(&WebEnvironment::DevMatt).unwrap(), "\"DevMatt\"");
        assert_eq!(serde_json::from_str::<WebEnvironment>("\"staging\"").unwrap(), WebEnvironment::Staging);
    }
}
