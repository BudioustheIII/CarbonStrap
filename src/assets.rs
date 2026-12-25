//! Files that are built into the executable.

macro_rules! assets {
    ($($name:ident = $path:literal),+ $(,)?) => {
        $(pub const $name: &[u8] = include_bytes!(concat!("../assets/", $path));)+
    };
}

assets! {
    BYFRON_LOGO_DARK = "BootstrapperStyles/ByfronDialog/ByfronLogoDark.jpg",
    BYFRON_LOGO_LIGHT = "BootstrapperStyles/ByfronDialog/ByfronLogoLight.jpg",
    MATT = "BootstrapperStyles/ByfronDialog/Matt.png",
    CANCEL_BUTTON = "CancelButton.png",
    CANCEL_BUTTON_HOVER = "CancelButtonHover.png",
    DARK_CANCEL_BUTTON = "DarkCancelButton.png",
    DARK_CANCEL_BUTTON_HOVER = "DarkCancelButtonHover.png",
    MESSAGE_BOX_ERROR = "MessageBox/Error.png",
    MESSAGE_BOX_INFORMATION = "MessageBox/Information.png",
    MESSAGE_BOX_QUESTION = "MessageBox/Question.png",
    MESSAGE_BOX_WARNING = "MessageBox/Warning.png",
    ROBLOX_PLAYER = "RobloxPlayer.png",
    ROBLOX_STUDIO = "RobloxStudio.png",

    FONT_SYMBOLS_FILLED = "fonts/FluentSystemIcons-Filled.ttf",
    FONT_SYMBOLS_REGULAR = "fonts/FluentSystemIcons-Regular.ttf",
    FONT_NOTO_SANS_THAI = "fonts/NotoSansThai-VariableFont_wdth,wght.ttf",
    FONT_RUBIK = "fonts/Rubik-VariableFont_wght.ttf",

    CURSOR_2006 = "Mods/Cursor/From2006/ArrowCursor.png",
    CURSOR_2006_FAR = "Mods/Cursor/From2006/ArrowFarCursor.png",
    CURSOR_2013 = "Mods/Cursor/From2013/ArrowCursor.png",
    CURSOR_2013_FAR = "Mods/Cursor/From2013/ArrowFarCursor.png",
    OLD_AVATAR_BACKGROUND = "Mods/OldAvatarBackground.rbxl",
    SOUND_EMPTY = "Mods/Sounds/Empty.mp3",
    SOUND_OLD_GET_UP = "Mods/Sounds/OldGetUp.mp3",
    SOUND_OLD_JUMP = "Mods/Sounds/OldJump.mp3",
    SOUND_OLD_WALK = "Mods/Sounds/OldWalk.mp3",

    APP_ICON = "App.ico",
    ICON_BLOXSTRAP = "IconCarbonStrap.ico",
}

/// File names and contents of the icons, which can be extracted
pub const ICONS: [(&str, &[u8]); 8] = [
    ("IconCarbonStrap.ico", ICON_BLOXSTRAP),
    ("Icon2008.ico", include_bytes!("../assets/Icon2008.ico")),
    ("Icon2011.ico", include_bytes!("../assets/Icon2011.ico")),
    ("IconEarly2015.ico", include_bytes!("../assets/IconEarly2015.ico")),
    ("IconLate2015.ico", include_bytes!("../assets/IconLate2015.ico")),
    ("Icon2017.ico", include_bytes!("../assets/Icon2017.ico")),
    ("Icon2019.ico", include_bytes!("../assets/Icon2019.ico")),
    ("Icon2022.ico", include_bytes!("../assets/Icon2022.ico")),
];

pub const CUSTOM_BOOTSTRAPPER_SCHEMA: &str = include_str!("../assets/CustomBootstrapperSchema.json");
pub const CUSTOM_BOOTSTRAPPER_TEMPLATE_BLANK: &str = include_str!("../assets/CustomBootstrapperTemplate_Blank.xml");
pub const CUSTOM_BOOTSTRAPPER_TEMPLATE_SIMPLE: &str = include_str!("../assets/CustomBootstrapperTemplate_Simple.xml");
pub const EDITOR_THEME_DARK: &str = include_str!("../assets/Editor-Theme-Dark.xshd");
pub const EDITOR_THEME_LIGHT: &str = include_str!("../assets/Editor-Theme-Light.xshd");
