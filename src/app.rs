//! Identity, shared state and startup of the app.

use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use base64::{Engine, prelude::BASE64_STANDARD};
use regex::Regex;

use crate::{
    api::GithubRelease,
    bootstrapper::Bootstrapper,
    enums::WebEnvironment,
    error::{Error, Result},
    fastflags::FAST_FLAGS,
    frontend, http,
    i18n::{self, keys as S, tr},
    installer::Installer,
    json::JsonManager,
    launch_handler,
    launch_settings::LaunchSettings,
    logger, paths,
    settings::{DistributionState, Settings, State},
    ui,
    util::{
        self,
        registry::{Key, Root},
        time::DateTime,
    },
};

pub const PROJECT_NAME: &str = if cfg!(feature = "qa") { "CarbonStrap-QA" } else { "CarbonStrap" };
pub const PROJECT_OWNER: &str = "CarbonStrap";
/// Where updates are looked for
pub const PROJECT_REPOSITORY: &str = "BudioustheIII/CarbonStrap";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const ROBLOX_PLAYER_APP_NAME: &str = "RobloxPlayerBeta";
pub const ROBLOX_STUDIO_APP_NAME: &str = "RobloxStudioBeta";

/// Below HKEY_CURRENT_USER
pub const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\CarbonStrap";

pub mod urls {
    pub const WEBSITE: &str = "https://itsbud.is-a.dev/CarbonStrap/";
    pub const DOWNLOAD: &str = "https://itsbud.is-a.dev/CarbonStrap/#download";
    /// The documentation and the news are still those of Corestrap
    pub const DOCS: &str = "https://corestrap.app";
    pub const HELP: &str = "https://corestrap.app/wiki/help/";
    pub const NEWSFEED: &str = "https://corestrap.app/newsletter/rss.xml";
    pub const NEWS: &str = "https://corestrap.app/newsletter/";
}

pub mod build {
    pub const MACHINE: &str = env!("BUILD_MACHINE");
    pub const COMMIT_HASH: &str = env!("BUILD_COMMITHASH");
    pub const COMMIT_REF: &str = env!("BUILD_COMMITREF");

    pub fn timestamp() -> crate::util::time::DateTime {
        crate::util::time::DateTime::from_unix(env!("BUILD_TIMESTAMP").parse().unwrap_or(0))
    }

    /// Built by a workflow
    pub fn is_action() -> bool {
        !COMMIT_REF.is_empty()
    }

    /// Built by a workflow for a release
    pub fn is_production() -> bool {
        COMMIT_REF.starts_with("tag")
    }
}

pub static SETTINGS: LazyLock<JsonManager<Settings>> = LazyLock::new(|| {
    JsonManager::new("Settings", || paths::base().join("Settings.json")).with_load_failed_message(S::JsonManager_SettingsLoadFailed)
});
pub static STATE: LazyLock<JsonManager<State>> = LazyLock::new(|| JsonManager::new("State", || paths::base().join("State.json")));
pub static PLAYER_STATE: LazyLock<JsonManager<DistributionState>> =
    LazyLock::new(|| JsonManager::new("PlayerState", || paths::base().join("PlayerState.json")).lazy());
pub static STUDIO_STATE: LazyLock<JsonManager<DistributionState>> =
    LazyLock::new(|| JsonManager::new("StudioState", || paths::base().join("StudioState.json")).lazy());

static LAUNCH: LazyLock<RwLock<Arc<LaunchSettings>>> = LazyLock::new(|| RwLock::new(Arc::new(LaunchSettings::empty())));
static BOOTSTRAPPER: Mutex<Option<Arc<Bootstrapper>>> = Mutex::new(None);

pub fn launch() -> Arc<LaunchSettings> {
    LAUNCH.read().unwrap().clone()
}

pub fn update_launch(change: impl FnOnce(&mut LaunchSettings)) {
    change(Arc::make_mut(&mut LAUNCH.write().unwrap()));
}

pub fn quiet() -> bool {
    launch().quiet.active
}

pub fn set_bootstrapper(bootstrapper: Arc<Bootstrapper>) {
    *BOOTSTRAPPER.lock().unwrap() = Some(bootstrapper);
}

fn is_installed(state: &JsonManager<DistributionState>) -> bool {
    state.is_saved() && state.with(|s| !s.version_guid.is_empty())
}

pub fn is_player_installed() -> bool {
    is_installed(&PLAYER_STATE)
}

pub fn is_studio_installed() -> bool {
    is_installed(&STUDIO_STATE)
}

#[derive(Clone, Copy, Debug)]
pub enum ErrorCode {
    Success = 0,
    InvalidFunction = 1,
    FileNotFound = 2,
    Cancelled = 1223,
    InstallUserExit = 1602,
    InstallFailure = 1603,
}

impl ErrorCode {
    fn name(self) -> &'static str {
        match self {
            Self::Success => "ERROR_SUCCESS",
            Self::InvalidFunction => "ERROR_INVALID_FUNCTION",
            Self::FileNotFound => "ERROR_FILE_NOT_FOUND",
            Self::Cancelled => "ERROR_CANCELLED",
            Self::InstallUserExit => "ERROR_INSTALL_USEREXIT",
            Self::InstallFailure => "ERROR_INSTALL_FAILURE",
        }
    }
}

/// Ends the process at once.
///
/// The usual way ends all other threads first and then releases what this one has. Graphics drivers
/// can wait for their threads there, which are gone, so the process would run forever and keep its file in use.
pub fn end_process(code: i32) -> ! {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), code as u32);
    }
    std::process::exit(code)
}

pub fn terminate(code: ErrorCode) -> ! {
    logger::write_line("App::Terminate", format!("Terminating with exit code {} ({})", code as i32, code.name()));
    end_process(code as i32)
}

/// Ends the app from a window or the bootstrapper, without a result anyone waits for
pub fn soft_terminate(code: ErrorCode) -> ! {
    logger::write_line("App::SoftTerminate", format!("Terminating with exit code {} ({})", code as i32, code.name()));
    end_process(code as i32)
}

/// Shows an unexpected error and ends the app
pub fn finalize_exception_handling(error: &Error) {
    static SHOWING_EXCEPTION_DIALOG: AtomicBool = AtomicBool::new(false);

    logger::write_exception("App::FinalizeExceptionHandling", error);

    if SHOWING_EXCEPTION_DIALOG.swap(true, Ordering::SeqCst) {
        return;
    }

    send_log();

    let bootstrapper = BOOTSTRAPPER.lock().unwrap().clone();
    if let Some(dialog) = bootstrapper.as_ref().and_then(|b| b.dialog()) {
        dialog.show_error_in_taskbar();
    }

    frontend::show_exception_dialog(error);

    terminate(ErrorCode::InstallFailure);
}

/// Turns a panic into an error for the exception dialog
pub fn panic_error(payload: Box<dyn std::any::Any + Send>) -> Error {
    let message = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "Unknown error".to_owned());
    Error::new(crate::error::Kind::Panic, message)
}

fn web_url() -> String {
    // dont let user switch web environment if debug mode is not on
    SETTINGS.with(|s| {
        if s.web_environment == WebEnvironment::Production || !s.developer_mode {
            "services.corestrap.app".to_owned()
        } else {
            format!("services-{}.corestrap.app", s.web_environment.subdomain())
        }
    })
}

pub fn can_send_logs() -> bool {
    // non developer mode always uses production
    if SETTINGS.with(|s| !s.developer_mode || s.web_environment == WebEnvironment::Production) {
        return build::is_production();
    }
    true
}

pub fn get_latest_release() -> Option<GithubRelease> {
    const LOG_IDENT: &str = "App::GetLatestRelease";

    match http::get_json::<GithubRelease>(&format!("https://api.github.com/repos/{PROJECT_REPOSITORY}/releases/latest")) {
        Ok(release) if release.assets.is_some() => Some(release),
        Ok(_) => {
            logger::write_line(LOG_IDENT, "Encountered invalid data");
            None
        }
        Err(e) => {
            logger::write_exception(LOG_IDENT, &e);
            None
        }
    }
}

pub fn send_stat(key: &str, value: &str) {
    // the tests must not count as usage
    if cfg!(test) || !SETTINGS.with(|s| s.enable_analytics) {
        return;
    }

    let url = format!("https://{}/metrics/post?key={key}&value={value}", web_url());
    std::thread::spawn(move || {
        if let Err(e) = http::get_any_status(&url) {
            logger::write_exception("App::SendStat", &e);
        }
    });
}

pub fn send_log() {
    if cfg!(test) || !SETTINGS.with(|s| s.enable_analytics) || !can_send_logs() {
        return;
    }

    let url = format!("https://{}/metrics/post-exception", web_url());
    std::thread::spawn(move || {
        if let Err(e) = http::post_text(&url, logger::as_document()) {
            logger::write_exception("App::SendLog", &e);
        }
    });
}

/// Major, minor and build number of Windows
pub fn os_version() -> (u32, u32, u32) {
    use windows::Win32::System::SystemInformation::{GetVersionExW, OSVERSIONINFOW};

    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    #[allow(deprecated)]
    unsafe {
        let _ = GetVersionExW(&mut info);
    }
    (info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber)
}

fn os_version_text() -> String {
    let (major, minor, build) = os_version();
    format!("{major}.{minor}.{build}.0")
}

pub fn assert_windows_os_version() {
    if os_version().0 < 10 {
        logger::write_line("App::AssertWindowsOSVersion", format!("Detected unsupported Windows version ({}).", os_version_text()));

        if !quiet() {
            frontend::show_message_box(&tr(S::App_OSDeprecation_Win7_81), frontend::Image::Error, frontend::Buttons::Ok);
        }

        terminate(ErrorCode::InvalidFunction);
    }
}

fn user_agent() -> String {
    let mut user_agent = format!("{PROJECT_NAME}/{VERSION}");
    if build::is_production() {
        user_agent += " (Production)";
    } else if build::is_action() {
        user_agent += &format!(" (Artifact {}, {})", build::COMMIT_HASH, build::COMMIT_REF);
    } else if cfg!(feature = "qa") {
        user_agent += " (QA)";
    } else {
        user_agent += &format!(" (Build {})", BASE64_STANDARD.encode(build::MACHINE));
    }
    user_agent
}

/// If the user's profile folder has been renamed, this is where the app is now
fn relocate_to_profile(location: &str, user_profile: &str) -> Option<String> {
    let pattern = Regex::new(r"(?i)^[a-zA-Z]:\\Users\\([^\\]+)").unwrap();
    let old_profile = pattern.find(location)?;
    Some(util::replace_ignore_case(location, old_profile.as_str(), user_profile))
}

/// Finds the install location. The second value is true if the registry needs to be corrected.
fn find_install_location() -> Option<(PathBuf, bool)> {
    let registered = Key::open(Root::CurrentUser, UNINSTALL_KEY).and_then(|k| k.get_string("InstallLocation"));

    if let Some(value) = registered {
        if PathBuf::from(&value).is_dir() {
            return Some((value.into(), false));
        }
        if let Some(new) = relocate_to_profile(&value, &paths::user_profile().to_string_lossy()).map(PathBuf::from)
            && new.is_dir()
        {
            return Some((new, true));
        }
    }

    // silently change install location if we detect a portable run
    let process = paths::process();
    let directory = process.parent()?;
    let files: Vec<String> = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();

    // check if settings.json and state.json are the only files in the folder
    let has = |name: &str| files.iter().any(|f| f == name);
    (files.len() <= 3 && has("Settings.json") && has("State.json")).then(|| (directory.to_owned(), true))
}

pub fn on_startup(args: Vec<String>) -> Result<()> {
    const LOG_IDENT: &str = "App::OnStartup";

    i18n::set_locale("nil");

    logger::write_line(LOG_IDENT, format!("Starting {PROJECT_NAME} v{VERSION}"));

    let compiled = build::timestamp().format_friendly();
    if build::is_action() {
        logger::write_line(LOG_IDENT, format!("Compiled {compiled} from commit {} ({})", build::COMMIT_HASH, build::COMMIT_REF));
    } else {
        logger::write_line(LOG_IDENT, format!("Compiled {compiled} from {}", build::MACHINE));
    }

    logger::write_line(LOG_IDENT, format!("OSVersion: Microsoft Windows NT {}", os_version_text()));
    logger::write_line(LOG_IDENT, format!("Loaded from {}", paths::process().display()));
    logger::write_line(LOG_IDENT, format!("Temp path is {}", paths::temp().display()));
    logger::write_line(LOG_IDENT, format!("WindowsStartMenu path is {}", paths::windows_start_menu().display()));

    http::set_user_agent(user_agent());

    *LAUNCH.write().unwrap() = Arc::new(LaunchSettings::parse(args));

    // installation check begins here
    let mut install_location = find_install_location();

    if let Some((location, true)) = &install_location {
        let mut installer = Installer { install_location: location.to_string_lossy().into_owned(), is_implicit_install: true, ..Default::default() };

        if installer.check_install_location() {
            logger::write_line(LOG_IDENT, format!("Changing install location to '{}'", location.display()));
            installer.do_install()?;
        } else {
            // force reinstall
            install_location = None;
        }
    }

    let Some((install_location, _)) = install_location else {
        logger::initialize(true);
        logger::write_line(LOG_IDENT, "Not installed, launching the installer");
        assert_windows_os_version(); // prevent new installs from unsupported operating systems
        ui::loading::start(&[tr(S::Startup_Stage_Installation), tr(S::Startup_Stage_Installer)]);
        launch_handler::launch_installer()?;
        return Ok(());
    };

    paths::initialize(&install_location);

    logger::write_line(LOG_IDENT, "Entering main logic");

    // ensure executable is in the install directory
    if !util::same_path(&paths::process(), &paths::application()) && !paths::application().is_file() {
        logger::write_line(LOG_IDENT, "Copying to install directory");
        fs::copy(paths::process(), paths::application())?;
    }

    logger::initialize(launch().uninstall.active);

    if !logger::initialized() && !logger::no_write_mode() {
        logger::write_line(LOG_IDENT, "Possible duplicate launch detected, terminating.");
        terminate(ErrorCode::Success);
    }

    SETTINGS.load(true);
    STATE.load(true);
    FAST_FLAGS.load(true);

    let settings = SETTINGS.get();
    if !i18n::is_supported(&settings.locale) {
        SETTINGS.update(|s| s.locale = "nil".to_owned());
        SETTINGS.save();
    }

    logger::write_line(LOG_IDENT, format!("Developer mode: {}", if settings.developer_mode { "True" } else { "False" }));
    logger::write_line(LOG_IDENT, format!("Web environment: {:?}", settings.web_environment));

    i18n::set_locale(&settings.locale);

    // it needs the language and the theme, and everything until here only takes a moment
    ui::loading::start(&[tr(S::Startup_Stage_Installation), tr(S::Startup_Stage_Settings), tr(S::Startup_Stage_FastFlags)]);

    if !launch().bypass_update_check() {
        ui::loading::step(&tr(S::Startup_Stage_Version));
        Installer::handle_upgrade()?;
    }

    launch_handler::process_launch_args()?;

    // you must *explicitly* call terminate when everything is done, it won't be called implicitly
    logger::write_line(LOG_IDENT, "Startup finished");
    Ok(())
}

/// Used by names that contain the current day
pub fn today_compact() -> String {
    DateTime::now_utc().format_date_compact_local()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renamed_profile() {
        let relocate = |l| relocate_to_profile(l, "C:\\Users\\New");
        assert_eq!(relocate("c:\\users\\Old Name\\AppData\\Local\\Corestrap").as_deref(), Some("C:\\Users\\New\\AppData\\Local\\Corestrap"));
        assert_eq!(relocate("D:\\Games\\Corestrap"), None);
    }

    #[test]
    fn urls_match() {
        assert!(urls::DOWNLOAD.starts_with(urls::WEBSITE) && urls::HELP.starts_with(urls::DOCS) && urls::NEWSFEED.starts_with(urls::NEWS));
        assert_eq!(web_url(), "services.corestrap.app");
        assert!(os_version().0 >= 6);
    }
}
