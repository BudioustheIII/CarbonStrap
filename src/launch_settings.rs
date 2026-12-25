//! What the command line asks for.

use crate::{enums::LaunchMode, logger, util};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Flag {
    pub active: bool,
    pub data: Option<String>,
}

impl Flag {
    /// The value given after the flag, if it isn't empty
    pub fn value(&self) -> Option<&str> {
        self.data.as_deref().filter(|d| self.active && !d.is_empty())
    }
}

#[derive(Clone, Debug)]
pub struct LaunchSettings {
    pub menu: Flag,
    pub watcher: Flag,
    pub background_updater: Flag,
    pub quiet: Flag,
    pub uninstall: Flag,
    pub no_launch: Flag,
    pub test_mode: Flag,
    pub no_gpu: Flag,
    pub upgrade: Flag,
    pub player: Flag,
    pub studio: Flag,
    pub version: Flag,
    pub channel: Flag,
    pub force: Flag,
    /// These are for quiet installations
    pub location: Flag,
    pub no_desktop_shortcut: Flag,
    pub no_start_menu_shortcut: Flag,
    pub no_analytics: Flag,

    pub roblox_launch_mode: LaunchMode,
    pub roblox_launch_args: String,

    /// Original launch arguments
    pub args: Vec<String>,
}

impl LaunchSettings {
    pub const fn empty() -> Self {
        const NONE: Flag = Flag { active: false, data: None };
        Self {
            menu: NONE,
            watcher: NONE,
            background_updater: NONE,
            quiet: NONE,
            uninstall: NONE,
            no_launch: NONE,
            test_mode: NONE,
            no_gpu: NONE,
            upgrade: NONE,
            player: NONE,
            studio: NONE,
            version: NONE,
            channel: NONE,
            force: NONE,
            location: NONE,
            no_desktop_shortcut: NONE,
            no_start_menu_shortcut: NONE,
            no_analytics: NONE,
            roblox_launch_mode: LaunchMode::None,
            roblox_launch_args: String::new(),
            args: Vec::new(),
        }
    }

    pub fn bypass_update_check(&self) -> bool {
        cfg!(debug_assertions) || self.uninstall.active || self.watcher.active
    }

    fn flag(&mut self, identifier: &str) -> Option<&mut Flag> {
        Some(match identifier {
            "preferences" | "menu" | "settings" => &mut self.menu,
            "watcher" => &mut self.watcher,
            "backgroundupdater" => &mut self.background_updater,
            "quiet" => &mut self.quiet,
            "uninstall" => &mut self.uninstall,
            "nolaunch" => &mut self.no_launch,
            "testmode" => &mut self.test_mode,
            "nogpu" => &mut self.no_gpu,
            "upgrade" => &mut self.upgrade,
            "player" => &mut self.player,
            "studio" => &mut self.studio,
            "version" => &mut self.version,
            "channel" => &mut self.channel,
            "force" => &mut self.force,
            "location" => &mut self.location,
            "nodesktopshortcut" => &mut self.no_desktop_shortcut,
            "nostartmenushortcut" => &mut self.no_start_menu_shortcut,
            "noanalytics" => &mut self.no_analytics,
            _ => return None,
        })
    }

    pub fn parse(args: Vec<String>) -> Self {
        const LOG_IDENT: &str = "LaunchSettings::LaunchSettings";

        if cfg!(debug_assertions) {
            logger::write_line(LOG_IDENT, format!("Launched with arguments: {}", args.join(" ")));
        }

        let mut settings = Self { args: args.clone(), ..Self::empty() };
        let mut i = 0;

        // infer roblox launch uris
        if let Some(arg) = args.first() {
            if util::starts_with_ignore_case(arg, "roblox:") || util::starts_with_ignore_case(arg, "roblox-player:") {
                logger::write_line(LOG_IDENT, "Got Roblox player argument");
                settings.roblox_launch_mode = LaunchMode::Player;
                settings.roblox_launch_args = arg.clone();
                i = 1;
            } else if arg.starts_with("version-") {
                logger::write_line(LOG_IDENT, "Got version argument");
                settings.version = Flag { active: true, data: Some(arg.clone()) };
                i = 1;
            }
        }

        while let Some(arg) = args.get(i) {
            i += 1;

            let Some(identifier) = arg.strip_prefix('-') else {
                logger::write_line(LOG_IDENT, format!("Invalid argument: {arg}"));
                continue;
            };

            let Some(flag) = settings.flag(identifier) else {
                logger::write_line(LOG_IDENT, format!("Unknown argument: {identifier}"));
                continue;
            };

            if flag.active {
                logger::write_line(LOG_IDENT, format!("Tried to set {identifier} flag twice"));
                continue;
            }

            flag.active = true;

            if let Some(next) = args.get(i).filter(|a| !a.starts_with('-')) {
                flag.data = Some(next.clone());
                i += 1;
                logger::write_line(LOG_IDENT, format!("Identifier '{identifier}' is active with data"));
            } else {
                logger::write_line(LOG_IDENT, format!("Identifier '{identifier}' is active"));
            }
        }

        if settings.version.active {
            settings.roblox_launch_mode = LaunchMode::Unknown; // determine in bootstrapper
        }

        if settings.player.active {
            settings.parse_player();
        } else if settings.studio.active {
            settings.parse_studio();
        }

        settings
    }

    fn parse_player(&mut self) {
        const LOG_IDENT: &str = "LaunchSettings::ParsePlayer";

        self.roblox_launch_mode = LaunchMode::Player;

        if let Some(data) = self.player.value() {
            logger::write_line(LOG_IDENT, "Got Roblox launch arguments");
            self.roblox_launch_args = data.to_owned();
        } else {
            logger::write_line(LOG_IDENT, "No Roblox launch arguments were provided");
        }
    }

    fn parse_studio(&mut self) {
        const LOG_IDENT: &str = "LaunchSettings::ParseStudio";

        self.roblox_launch_mode = LaunchMode::Studio;

        let Some(data) = self.studio.value() else {
            logger::write_line(LOG_IDENT, "No Roblox launch arguments were provided");
            return;
        };

        if data.starts_with("roblox-studio:") {
            logger::write_line(LOG_IDENT, "Got Roblox Studio launch arguments");
            self.roblox_launch_args = data.to_owned();
        } else if data.starts_with("roblox-studio-auth:") {
            logger::write_line(LOG_IDENT, "Got Roblox Studio Auth launch arguments");
            self.roblox_launch_mode = LaunchMode::StudioAuth;
            self.roblox_launch_args = data.to_owned();
        } else {
            // likely a local path
            logger::write_line(LOG_IDENT, "Got Roblox Studio local place file");
            self.roblox_launch_args = format!("-task EditFile -localPlaceFile \"{data}\"");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> LaunchSettings {
        LaunchSettings::parse(args.iter().map(|a| (*a).to_owned()).collect())
    }

    #[test]
    fn player() {
        let s = parse(&["roblox-player:1+launchmode:play"]);
        assert_eq!((s.roblox_launch_mode, s.roblox_launch_args.as_str()), (LaunchMode::Player, "roblox-player:1+launchmode:play"));
        let s = parse(&["-player", "roblox://x", "-quiet"]);
        assert_eq!(s.roblox_launch_args, "roblox://x");
        assert!(s.quiet.active && !s.menu.active);
        let s = parse(&["-player", "-channel", "zflag"]);
        assert_eq!((s.roblox_launch_args.as_str(), s.channel.value()), ("", Some("zflag")));
    }

    #[test]
    fn studio() {
        assert_eq!(parse(&["-studio", "C:\\a b.rbxl"]).roblox_launch_args, "-task EditFile -localPlaceFile \"C:\\a b.rbxl\"");
        assert_eq!(parse(&["-studio", "roblox-studio-auth:x"]).roblox_launch_mode, LaunchMode::StudioAuth);
        assert_eq!(parse(&["-studio"]).roblox_launch_mode, LaunchMode::Studio);
    }

    #[test]
    fn others() {
        let s = parse(&["version-abc", "junk", "-unknown", "-force", "-force"]);
        assert_eq!((s.roblox_launch_mode, s.version.value()), (LaunchMode::Unknown, Some("version-abc")));
        assert!(s.force.active);
        assert!(parse(&["-preferences"]).menu.active && parse(&["-settings"]).menu.active);
        assert_eq!(parse(&[]).roblox_launch_mode, LaunchMode::None);
        let s = parse(&["-quiet", "-noanalytics", "-location", "C:\\a b\\CarbonStrap"]);
        assert!(s.quiet.active && s.no_analytics.active && !s.no_desktop_shortcut.active);
        assert_eq!(s.location.value(), Some("C:\\a b\\CarbonStrap"));
        assert_eq!(parse(&["-version", "version-1", "-player"]).roblox_launch_mode, LaunchMode::Player);
    }
}
