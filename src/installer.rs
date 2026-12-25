//! Installs, upgrades and uninstalls the app itself.

use std::{fs, path::{Path, PathBuf}, time::Duration};

use crate::{
    app::{
        self, ErrorCode, PLAYER_STATE, PROJECT_NAME, PROJECT_OWNER, PROJECT_REPOSITORY, ROBLOX_PLAYER_APP_NAME, ROBLOX_STUDIO_APP_NAME, SETTINGS,
        STATE, STUDIO_STATE, UNINSTALL_KEY, VERSION, launch, terminate,
    },
    enums::{BootstrapperStyle, LaunchMode},
    error::{Kind, Result},
    fastflags::FAST_FLAGS,
    fmt,
    frontend::{self, Answer, Buttons, Image},
    i18n::{keys as S, tr},
    json::JsonManager,
    logger, paths,
    settings::RobloxState,
    util::{
        self,
        filesystem::{assert_read_only, delete_file},
        hash,
        process::{self, Start},
        protocols,
        registry::{self, Key, Root},
        shortcut,
        sync::InterProcessLock,
        version,
    },
};

/// Should the release notes open when updating to this version?
const OPEN_RELEASE_NOTES: bool = false;
/// Which version's release notes to open. Leave blank to use the current version.
const FORCED_RELEASE_NOTES_VERSION: &str = "2.11.2";

fn desktop_shortcut() -> PathBuf {
    paths::desktop().join(format!("{PROJECT_NAME}.lnk"))
}

fn start_menu_shortcut() -> PathBuf {
    paths::windows_start_menu().join(format!("{PROJECT_NAME}.lnk"))
}

pub struct Installer {
    pub install_location: String,
    pub create_desktop_shortcuts: bool,
    pub create_start_menu_shortcuts: bool,
    pub enable_analytics: bool,
    /// Only registers the location, without copying the app or asking anything
    pub is_implicit_install: bool,
    pub install_location_error: String,
}

impl Default for Installer {
    fn default() -> Self {
        Self {
            install_location: paths::local_app_data().join(PROJECT_NAME).to_string_lossy().into_owned(),
            create_desktop_shortcuts: true,
            create_start_menu_shortcuts: true,
            enable_analytics: true,
            is_implicit_install: false,
            install_location_error: String::new(),
        }
    }
}

/// Arguments for cmd.exe that delete the app, and its folder if that is given.
///
/// It tries once per second for a while, and stops as soon as it is done so that a new installation is safe.
fn deletion_command(application: &Path, folder: Option<&Path>) -> String {
    let application = application.display();
    let delete = match folder {
        Some(folder) => format!("del /Q \"{0}\\*\" & rmdir \"{0}\"", folder.display()),
        None => format!("del /Q \"{application}\""),
    };
    format!("/c for /L %i in (1,1,30) do @(ping -n 2 127.0.0.1 >nul & {delete} & if not exist \"{application}\" exit)")
}

impl Installer {
    pub fn existing_data_present(&self) -> bool {
        Path::new(&self.install_location).join("Settings.json").is_file()
    }

    pub fn do_install(&self) -> Result<()> {
        const LOG_IDENT: &str = "Installer::DoInstall";

        logger::write_line(LOG_IDENT, "Beginning installation");

        // should've been created earlier from the write test anyway
        fs::create_dir_all(&self.install_location)?;

        paths::initialize(Path::new(&self.install_location));

        let application = paths::application();

        if !self.is_implicit_install && !util::same_path(&paths::process(), &application) {
            assert_read_only(&application);

            if let Err(e) = fs::copy(paths::process(), &application) {
                logger::write_line(LOG_IDENT, "Could not overwrite executable");
                logger::write_exception(LOG_IDENT, &e.into());

                frontend::show_message_box(&tr(S::Installer_Install_CannotOverwrite), Image::Error, Buttons::Ok);
                terminate(ErrorCode::InstallFailure);
            }
        }

        {
            let key = Key::create(Root::CurrentUser, UNINSTALL_KEY)?;
            let application = application.display();

            key.set_string_safe("DisplayIcon", &format!("{application},0"))?;
            key.set_string_safe("DisplayName", PROJECT_NAME)?;
            key.set_string_safe("DisplayVersion", VERSION)?;

            if !key.exists("InstallDate") {
                key.set_string_safe("InstallDate", &app::today_compact())?;
            }

            key.set_string_safe("InstallLocation", &paths::base().to_string_lossy())?;
            key.set_dword_safe("NoRepair", 1)?;
            key.set_string_safe("Publisher", PROJECT_OWNER)?;
            key.set_string_safe("ModifyPath", &format!("\"{application}\" -settings"))?;
            key.set_string_safe("QuietUninstallString", &format!("\"{application}\" -uninstall -quiet"))?;
            key.set_string_safe("UninstallString", &format!("\"{application}\" -uninstall"))?;
        }

        // only register player, for the scenario where the user installs the app, closes it,
        // and then launches from the website expecting it to work
        // studio can be implicitly registered when it's first launched manually or if its configuration files are present
        protocols::register_player()?;

        if app::is_studio_installed() {
            protocols::register_studio()?;
        }

        if self.create_desktop_shortcuts {
            shortcut::create(&application, "", &desktop_shortcut());
        }

        if self.create_start_menu_shortcuts {
            shortcut::create(&application, "", &start_menu_shortcut());
        }

        // existing configuration persisting from an earlier install
        SETTINGS.load(false);
        STATE.load(false);
        FAST_FLAGS.load(false);

        SETTINGS.update(|s| s.enable_analytics = self.enable_analytics);
        SETTINGS.save();

        logger::write_line(LOG_IDENT, "Installation finished");

        if !self.is_implicit_install {
            app::send_stat("installAction", "install");
        }

        Ok(())
    }

    fn validate_location(&self) -> bool {
        let location = &self.install_location;

        // prevent from installing to the root of a drive
        if location.chars().count() <= 3 {
            return false;
        }

        // unc path, just to be safe
        if location.starts_with("\\\\") {
            return false;
        }

        if util::starts_with_ignore_case(location, &std::env::temp_dir().to_string_lossy()) || util::contains_ignore_case(location, "\\Temp\\") {
            return false;
        }

        // prevent from installing to a onedrive folder
        if util::contains_ignore_case(location, "OneDrive") {
            return false;
        }

        // prevent from installing to an essential user profile folder (e.g. Documents, Downloads, Contacts idk)
        if Path::new(location).parent().is_some_and(|p| util::same_path(p, &paths::user_profile())) {
            return false;
        }

        // prevent from installing into the program files folder
        !location.contains("Program Files")
    }

    pub fn check_install_location(&mut self) -> bool {
        if self.install_location.is_empty() {
            self.install_location_error = tr(S::Menu_InstallLocation_NotSet);
        } else if !self.validate_location() {
            self.install_location_error = tr(S::Menu_InstallLocation_CantInstall);
        } else {
            let is_occupied = |location: &str| fs::read_dir(location).is_ok_and(|mut entries| entries.next().is_some());

            if !self.is_implicit_install
                && !self.install_location.to_lowercase().ends_with(&PROJECT_NAME.to_lowercase())
                && is_occupied(&self.install_location)
            {
                let suggested = Path::new(&self.install_location).join(PROJECT_NAME).to_string_lossy().into_owned();

                let answer = frontend::show_message_box_or(
                    &fmt!(S::Menu_InstallLocation_NotEmpty, suggested),
                    Image::Warning,
                    Buttons::YesNoCancel,
                    Answer::Yes,
                );

                match answer {
                    Answer::Yes => self.install_location = suggested,
                    Answer::Cancel | Answer::None => return false,
                    _ => {}
                }
            }

            // check if we can write to the directory (a bit hacky but eh)
            let test_file = Path::new(&self.install_location).join(format!("{PROJECT_NAME}WriteTest.txt"));
            let result = fs::create_dir_all(&self.install_location)
                .and_then(|()| fs::write(&test_file, ""))
                .and_then(|()| fs::remove_file(&test_file))
                .map_err(crate::error::Error::from);

            match result {
                Ok(()) => {}
                Err(e) if e.kind == Kind::UnauthorizedAccess => self.install_location_error = tr(S::Menu_InstallLocation_NoWritePerms),
                Err(e) => self.install_location_error = e.message,
            }
        }

        self.install_location_error.is_empty()
    }

    pub fn do_uninstall(keep_data: bool) -> Result<()> {
        const LOG_IDENT: &str = "Installer::DoUninstall";

        let mut processes = Vec::new();

        if PLAYER_STATE.with(|s| !s.version_guid.is_empty()) {
            processes.extend(process::by_name(ROBLOX_PLAYER_APP_NAME));
        }

        if app::is_studio_installed() {
            processes.extend(process::by_name(ROBLOX_STUDIO_APP_NAME));
        }

        // prompt to shutdown roblox if its currently running
        if !processes.is_empty() {
            let answer = frontend::show_message_box_or(
                &tr(S::Bootstrapper_Uninstall_RobloxRunning),
                Image::Information,
                Buttons::OkCancel,
                Answer::Ok,
            );

            if answer != Answer::Ok {
                terminate(ErrorCode::Cancelled);
            }

            for process in processes {
                if let Err(e) = process::kill(process.id) {
                    logger::write_line(LOG_IDENT, format!("Failed to close process! {e}"));
                }
            }
        }

        let roblox_folder = paths::local_app_data().join("Roblox");

        // check if stock bootstrapper is still installed
        let stock_folder = |name: &str| {
            Key::open(Root::CurrentUser, &format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{name}"))
                .and_then(|k| k.get_string("InstallLocation"))
                .map(PathBuf::from)
        };

        let player_folder = stock_folder("roblox-player");
        match &player_folder {
            None => {
                protocols::unregister("roblox");
                protocols::unregister("roblox-player");
            }
            Some(folder) => protocols::register_player_with(&folder.join("RobloxPlayerBeta.exe"), "%1")?,
        }

        let studio_folder = stock_folder("roblox-studio");
        match &studio_folder {
            None => {
                for key in ["roblox-studio", "roblox-studio-auth", "Roblox.Place", ".rbxl", ".rbxlx"] {
                    protocols::unregister(key);
                }
            }
            Some(folder) => {
                let studio_path = folder.join("RobloxStudioBeta.exe");
                protocols::register_studio_protocol(&studio_path, "%1")?;
                protocols::register_studio_file_class(&studio_path, "-ide \"%1\"")?;
            }
        }

        type Step = Box<dyn FnOnce() -> Result<()>>;
        let delete_directory = |path: PathBuf| -> Step { Box::new(move || Ok(fs::remove_dir_all(path)?)) };
        let delete = |path: PathBuf| -> Step { Box::new(move || delete_file(&path)) };

        let mut cleanup: Vec<Step> = vec![
            Box::new(|| {
                for entry in fs::read_dir(paths::desktop())?.flatten() {
                    let path = entry.path();
                    if path.to_string_lossy().ends_with("lnk") && shortcut::target(&path).is_some_and(|t| util::same_path(&t, &paths::application())) {
                        fs::remove_file(path)?;
                    }
                }
                Ok(())
            }),
            delete(start_menu_shortcut()),
            delete_directory(paths::versions()),
            delete_directory(paths::downloads()),
            delete(STATE.file_location()),
        ];

        if !keep_data {
            cleanup.push(delete_directory(paths::modifications()));
            cleanup.push(delete_directory(paths::logs()));
            cleanup.push(delete(SETTINGS.file_location()));
        }

        let file_count = fs::read_dir(paths::base())?.flatten().filter(|e| e.path().is_file()).count();
        let delete_folder = !keep_data && file_count <= 3;

        if delete_folder {
            cleanup.push(delete_directory(paths::base()));
        }

        if player_folder.is_none() && studio_folder.is_none() && roblox_folder.is_dir() {
            cleanup.push(delete_directory(roblox_folder));
        }

        cleanup.push(Box::new(|| registry::delete_tree(UNINSTALL_KEY)));

        for (i, step) in cleanup.into_iter().enumerate() {
            if let Err(e) = step() {
                logger::write_line(LOG_IDENT, format!("Encountered exception when running cleanup sequence (#{i})"));
                logger::write_exception(LOG_IDENT, &e);
            }
        }

        if paths::base().is_dir() {
            // the executable can't be deleted while it runs, so leave that to a command that waits first
            let arguments = deletion_command(&paths::application(), delete_folder.then(paths::base).as_deref());
            // a folder that is the current one of a program can't be deleted
            let directory = paths::system();
            process::start(Start {
                file: "cmd.exe",
                arguments: &arguments,
                working_directory: Some(&directory),
                hidden: true,
                ..Default::default()
            })?;
        }

        app::send_stat("installAction", "uninstall");
        Ok(())
    }

    pub fn handle_upgrade() -> Result<()> {
        const LOG_IDENT: &str = "Installer::HandleUpgrade";

        let (process, application) = (paths::process(), paths::application());

        if !application.is_file() || util::same_path(&process, &application) {
            return Ok(());
        }

        // 2.0.0 downloads updates to <BaseFolder>/Updates so lol
        let is_auto_upgrade = launch().upgrade.active
            || process.starts_with(paths::base().join("Updates"))
            || process.starts_with(paths::local_app_data().join("Temp"))
            || process.starts_with(paths::temp_updates());

        let existing_version = version::product_version(&application);
        let current_version = version::product_version(&process);

        if hash::from_file(&process)? == hash::from_file(&application)? {
            return Ok(());
        }

        let confirm = |message| frontend::show_message_box(&tr(message), Image::Question, Buttons::YesNo) == Answer::Yes;

        if let (Some(current), Some(existing)) = (&current_version, &existing_version)
            && version::compare(current, existing)?.is_lt()
            && !confirm(S::InstallChecker_VersionLessThanInstalled)
        {
            return Ok(());
        }

        // silently upgrade version if the command line flag is set or if we're launching from an auto update
        if !is_auto_upgrade && !confirm(S::InstallChecker_VersionDifferentThanInstalled) {
            return Ok(());
        }

        logger::write_line(LOG_IDENT, "Doing upgrade");

        assert_read_only(&application);

        if !InterProcessLock::with_timeout("AutoUpdater", Duration::from_secs(5)).is_acquired() {
            logger::write_line(LOG_IDENT, "Failed to update! (Could not obtain singleton mutex)");
            return Ok(());
        }

        // prior to 2.8.0, auto-updating was handled with this... bruteforce method
        // now it's handled with the system mutex you see above, but we need to keep this logic for <2.8.0 versions
        for i in 1..=10 {
            let Err(e) = fs::copy(&process, &application) else { break };

            if i == 1 {
                logger::write_line(LOG_IDENT, "Waiting for write permissions to update version");
            } else if i == 10 {
                logger::write_line(LOG_IDENT, "Failed to update! (Could not get write permissions after 10 tries/5 seconds)");
                logger::write_exception(LOG_IDENT, &e.into());
                return Ok(());
            }

            std::thread::sleep(Duration::from_millis(500));
        }

        {
            let key = Key::create(Root::CurrentUser, UNINSTALL_KEY)?;
            key.set_string_safe("DisplayVersion", VERSION)?;
            key.set_string_safe("Publisher", PROJECT_OWNER)?;
        }

        if let Some(existing) = &existing_version {
            Self::migrate(existing, is_auto_upgrade)?;
        }

        let Some(current_version) = current_version else { return Ok(()) };

        app::send_stat("installAction", "upgrade");

        if !is_auto_upgrade {
            frontend::show_message_box(&fmt!(S::InstallChecker_Updated, current_version), Image::Information, Buttons::Ok);
        } else if OPEN_RELEASE_NOTES {
            let release_notes_version = if version::Version::parse(FORCED_RELEASE_NOTES_VERSION).is_some() {
                // dont show release notes if they are for a version that was installed already
                if let Some(existing) = existing_version.as_deref().filter(|v| !v.is_empty())
                    && version::compare(existing, FORCED_RELEASE_NOTES_VERSION)?.is_ge()
                {
                    return Ok(());
                }
                FORCED_RELEASE_NOTES_VERSION.to_owned()
            } else {
                current_version
            };

            util::shell_execute(&format!("https://github.com/{PROJECT_REPOSITORY}/wiki/Release-notes-for-CarbonStrap-v{release_notes_version}"))?;
        }

        Ok(())
    }

    /// Changes what older versions have left behind
    fn migrate(existing: &str, is_auto_upgrade: bool) -> Result<()> {
        const LOG_IDENT: &str = "Installer::HandleUpgrade";

        let older_than = |v: &str| version::compare(existing, v).map(|o| o.is_lt());
        let delete_directory_logged = |path: &Path| {
            if path.is_dir()
                && let Err(e) = fs::remove_dir_all(path)
            {
                logger::write_exception(LOG_IDENT, &e.into());
            }
        };

        if older_than("2.2.0")? {
            delete_directory_logged(&paths::integrations().join("rbxfpsunlocker"));
        }

        if older_than("2.3.0")? {
            delete_file(&paths::modifications().join("dxgi.dll"))?;
            delete_file(&paths::modifications().join("ReShade.ini"))?;
        }

        if older_than("2.6.0")? {
            if SETTINGS.with(|s| s.use_disable_app_patch) {
                if let Err(e) = delete_file(&paths::modifications().join("ExtraContent\\places\\Mobile.rbxl")) {
                    logger::write_exception(LOG_IDENT, &e);
                }
                SETTINGS.update(|s| s.enable_activity_tracking = true);
            }

            SETTINGS.update(|s| {
                if s.bootstrapper_style == BootstrapperStyle::ClassicFluentDialog {
                    s.bootstrapper_style = BootstrapperStyle::FluentDialog;
                }
            });
        }

        if older_than("2.8.0")? {
            if is_auto_upgrade {
                app::update_launch(|l| {
                    if l.args.is_empty() {
                        l.roblox_launch_mode = LaunchMode::Player;
                    }
                    if let Some(query) = l.args.iter().find(|a| a.contains("roblox")).cloned() {
                        l.roblox_launch_mode = LaunchMode::Player;
                        l.roblox_launch_args = query;
                    }
                });
            }

            let old_desktop_path = paths::desktop().join("Play Roblox.lnk");
            let old_start_path = paths::windows_start_menu().join("Bloxstrap");

            if old_desktop_path.is_file() {
                fs::rename(old_desktop_path, desktop_shortcut())?;
            }

            if old_start_path.is_dir() {
                delete_directory_logged(&old_start_path);
                shortcut::create(&paths::application(), "", &start_menu_shortcut());
            }

            registry::delete_tree_if_exists("Software\\Bloxstrap")?;

            protocols::register_player()?;
        }

        if older_than("2.8.2")? {
            delete_directory_logged(&paths::base().join("Roblox"));
        }

        if older_than("2.11.0")? {
            let legacy = JsonManager::<RobloxState>::new("RobloxState", || paths::base().join("RobloxState.json"));

            if legacy.is_saved() {
                if legacy.load(false) {
                    let old = legacy.get();
                    PLAYER_STATE.update(|s| {
                        s.version_guid = old.player.version_guid;
                        s.package_hashes = old.player.package_hashes;
                        s.size = old.player.size;
                        s.mod_manifest = old.mod_manifest;
                    });
                    STUDIO_STATE.update(|s| {
                        s.version_guid = old.studio.version_guid;
                        s.package_hashes = old.studio.package_hashes;
                        s.size = old.studio.size;
                    });
                }

                legacy.delete();
            }
        }

        if older_than("2.11.3")? {
            FAST_FLAGS.set("FFlagDebugGraphicsPreferD3D11", None);
            FAST_FLAGS.set("FFlagDebugGraphicsPreferD3D11FL10", None);
        }

        if older_than("2.12.0")? {
            // v2.12.0 --- the rename from Bloxstrap to Corestrap (oh man)

            // these are read again from the files below, so don't lose what was changed above
            SETTINGS.save();
            FAST_FLAGS.save();

            // do an effective re-install; create new shortcuts and update the reg key
            let installer = Installer {
                install_location: paths::base().to_string_lossy().into_owned(),
                is_implicit_install: true,
                // leave the user's choice alone
                enable_analytics: SETTINGS.with(|s| s.enable_analytics),
                ..Default::default()
            };
            installer.do_install()?;

            SETTINGS.update(|s| {
                if s.bootstrapper_title == "Bloxstrap" {
                    s.bootstrapper_title = PROJECT_NAME.to_owned();
                }
            });

            // clean up old version remnants that'll get left behind with the old name
            for path in [paths::application(), desktop_shortcut(), start_menu_shortcut()] {
                let _ = delete_file(&path.with_file_name(util::file_name(&path).replace(PROJECT_NAME, "Bloxstrap")));
            }

        }

        SETTINGS.save();
        FAST_FLAGS.save();
        STATE.save();

        if PLAYER_STATE.loaded() {
            PLAYER_STATE.save();
        }

        if STUDIO_STATE.loaded() {
            STUDIO_STATE.save();
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletion_waits_until_the_app_has_ended() {
        use std::os::windows::fs::OpenOptionsExt;

        let folder = std::env::temp_dir().join(format!("carbonstrap uninstall-test-{}", std::process::id()));
        let application = folder.join("App.exe");
        let run = |base: Option<&Path>| {
            let arguments = deletion_command(&application, base);
            process::start(Start { file: "cmd.exe", arguments: &arguments, hidden: true, ..Default::default() }).unwrap();
        };
        let gone = |path: &Path| (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            !path.exists()
        });

        fs::create_dir_all(&folder).unwrap();
        fs::write(&application, "x").unwrap();
        fs::write(folder.join("Settings.json"), "{}").unwrap();
        run(None);
        assert!(gone(&application) && folder.join("Settings.json").is_file());

        fs::write(&application, "x").unwrap();
        // like a program that still runs
        let in_use = fs::OpenOptions::new().read(true).share_mode(1).open(&application).unwrap();
        run(Some(&folder));
        std::thread::sleep(Duration::from_millis(2500));
        assert!(application.is_file());
        drop(in_use);
        assert!(gone(&folder));
    }

    #[test]
    fn locations() {
        let valid = |location: &str| Installer { install_location: location.to_owned(), ..Default::default() }.validate_location();
        assert!(valid("D:\\Games\\Corestrap"));
        assert!(Installer::default().validate_location());
        assert!(!valid("D:\\") && !valid("\\\\server\\share\\x") && !valid("D:\\temp\\x"));
        assert!(!valid("D:\\onedrive\\x") && !valid("C:\\Program Files\\x"));
        assert!(!valid(&paths::user_profile().join("Documents").to_string_lossy()));
        assert!(!valid(&std::env::temp_dir().join("x").to_string_lossy()));
    }
}
