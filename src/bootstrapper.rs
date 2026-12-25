//! Installs and updates Roblox, applies modifications and launches it.

use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use indexmap::IndexMap;
use md5::{Digest, Md5};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    app::{self, ErrorCode, PLAYER_STATE, PROJECT_NAME, SETTINGS, STATE, STUDIO_STATE, UNINSTALL_KEY, VERSION, launch, soft_terminate, terminate, urls},
    app_data::AppData,
    builds,
    deployment,
    enums::LaunchMode,
    error::{Error, Kind, Result},
    fmt,
    frontend::{self, Answer, BalloonIcon, Buttons, Image},
    http,
    i18n::{keys as S, tr},
    logger,
    manifest::{self, Package},
    paths,
    ui::bootstrapper::{DialogHandle, ProgressStyle, TaskbarState},
    util::{
        self, filesystem, hash,
        process::{self, Start},
        protocols,
        registry::{Key, Root},
        sync::{Event, InterProcessLock, ThreadMutex, mutex_exists},
        version::{self, Version},
    },
    watcher::WatcherData,
};

pub const PROGRESS_MAXIMUM: i32 = 10000;

pub const BACKGROUND_UPDATER_KILL_EVENT: &str = "CarbonStrap-BackgroundUpdaterKillEvent";

pub const APP_SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<Settings>\r\n\t<ContentFolder>content</ContentFolder>\r\n\t<BaseUrl>http://www.roblox.com</BaseUrl>\r\n</Settings>\r\n";

const WEBVIEW2_INSTALLER_PACKAGE: &str = "WebView2RuntimeInstaller.zip";

#[derive(Serialize, Deserialize)]
struct FontFamily {
    name: Option<String>,
    faces: Vec<FontFace>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct FontFace {
    name: Option<String>,
    weight: i32,
    style: Option<String>,
    asset_id: Option<String>,
}

/// What only the thread that runs the bootstrapper needs
#[derive(Default)]
struct Work {
    latest_version: Option<Version>,
    latest_version_guid: Option<String>,
    manifest: Vec<Package>,
    channel_fetched: bool,
    /// The version from the settings doesn't exist anymore
    chosen_version_missing: bool,
    total_packed_size: i64,
    total_downloaded_bytes: i64,
}

pub struct Bootstrapper {
    launch_mode: Mutex<LaunchMode>,
    dialog: OnceLock<Arc<DialogHandle>>,
    cancel: Arc<Event>,
    mutex: Mutex<Option<ThreadMutex>>,
    latest_version_directory: Mutex<PathBuf>,
    is_installing: AtomicBool,
    no_connection: AtomicBool,
    app_pid: AtomicU32,
    package_extraction_failed: AtomicBool,
    mutex_name_prefix: &'static str,
    quit_if_mutex_exists: bool,
}

impl Bootstrapper {
    pub fn new(launch_mode: LaunchMode) -> Self {
        let bootstrapper = Self {
            launch_mode: Mutex::new(launch_mode),
            dialog: OnceLock::new(),
            cancel: Arc::new(Event::manual()),
            mutex: Mutex::new(None),
            latest_version_directory: Mutex::default(),
            is_installing: AtomicBool::new(false),
            no_connection: AtomicBool::new(false),
            app_pid: AtomicU32::new(0),
            package_extraction_failed: AtomicBool::new(false),
            mutex_name_prefix: "CarbonStrap-Bootstrapper",
            quit_if_mutex_exists: false,
        };
        bootstrapper.set_up_app_data();
        bootstrapper
    }

    pub fn background_updater(launch_mode: LaunchMode) -> Self {
        Self { mutex_name_prefix: "CarbonStrap-BackgroundUpdater", quit_if_mutex_exists: true, ..Self::new(launch_mode) }
    }

    pub fn set_dialog(&self, dialog: Arc<DialogHandle>) {
        let _ = self.dialog.set(dialog);
    }

    pub fn dialog(&self) -> Option<&Arc<DialogHandle>> {
        self.dialog.get()
    }

    fn launch_mode(&self) -> LaunchMode {
        *self.launch_mode.lock().unwrap()
    }

    pub fn is_studio_launch(&self) -> bool {
        self.launch_mode() != LaunchMode::Player
    }

    fn app_data(&self) -> AppData {
        if self.is_studio_launch() { AppData::Studio } else { AppData::Player }
    }

    fn set_up_app_data(&self) {
        deployment::set_binary_type(self.app_data().binary_type());
    }

    fn latest_version_directory(&self) -> PathBuf {
        self.latest_version_directory.lock().unwrap().clone()
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.is_set()
    }

    fn no_connection(&self) -> bool {
        self.no_connection.load(Ordering::SeqCst)
    }

    fn must_upgrade(&self) -> bool {
        let app_data = self.app_data();
        launch().force.active
            || STATE.with(|s| s.force_reinstall)
            || app_data.state().with(|s| s.version_guid.is_empty())
            || !app_data.executable_path().is_file()
    }

    fn set_status(&self, message: &str) {
        logger::write_line("Bootstrapper::SetStatus", message);

        if let Some(dialog) = self.dialog() {
            dialog.set_message(&message.replace("{product}", self.app_data().product_name()));
        }
    }

    fn update_progress_bar(&self, work: &Work) {
        let Some(dialog) = self.dialog() else { return };
        if work.total_packed_size == 0 {
            return;
        }

        // if we're restoring a file from a package, this would go beyond the end
        let progress = (work.total_downloaded_bytes as f64 / work.total_packed_size as f64).clamp(0.0, 1.0);
        dialog.set_progress((progress * PROGRESS_MAXIMUM as f64) as i32, progress);
    }

    fn handle_connection_error(&self, error: &Error) {
        const LOG_IDENT: &str = "Bootstrapper::HandleConnectionError";

        // only for a version from the arguments, where nothing else would be right
        if error.kind == Kind::VersionNotFound {
            logger::write_exception(LOG_IDENT, error);
            frontend::show_message_box(&error.message, Image::Error, Buttons::Ok);
            terminate(ErrorCode::Cancelled);
        }

        self.no_connection.store(true, Ordering::SeqCst);

        logger::write_line(LOG_IDENT, "Connectivity check failed");
        logger::write_exception(LOG_IDENT, error);

        // https://gist.github.com/pizzaboxer/4b58303589ee5b14cc64397460a8f386
        // a status means that there is a connection, but that the service isn't working
        let mut message = match error.kind {
            Kind::Http(Some(_)) => fmt!(S::Dialog_Connectivity_RobloxDown, "[status.roblox.com](https://status.roblox.com)"),
            _ => tr(S::Dialog_Connectivity_BadConnection),
        };

        let must_upgrade = self.must_upgrade();

        if must_upgrade {
            message += &format!("\n\n{}\n\n{}", tr(S::Dialog_Connectivity_RobloxUpgradeNeeded), tr(S::Dialog_Connectivity_TryAgainLater));
        } else {
            message += &format!("\n\n{}", tr(S::Dialog_Connectivity_RobloxUpgradeSkip));
        }

        frontend::show_connectivity_dialog(
            &fmt!(S::Dialog_Connectivity_UnableToConnect, "Roblox"),
            &message,
            if must_upgrade { Image::Error } else { Image::Warning },
            error,
        );

        if must_upgrade {
            terminate(ErrorCode::Cancelled);
        }
    }

    pub fn run(&self) -> Result<()> {
        const LOG_IDENT: &str = "Bootstrapper::Run";

        let mut work = Work::default();

        logger::write_line(LOG_IDENT, "Running bootstrapper");

        if let Some(dialog) = self.dialog() {
            dialog.set_cancel_enabled(true);
        }

        // anything else would look like a connection problem later on
        if let Some(version) = launch().version.value()
            && let Err(message) = builds::parse_name(version)
        {
            logger::write_line(LOG_IDENT, format!("Invalid version argument: {version}"));
            frontend::show_message_box(&message, Image::Error, Buttons::Ok);
            terminate(ErrorCode::Cancelled);
        }

        self.set_status(&tr(S::Bootstrapper_Status_Connecting));

        let connection_result = deployment::initialize_connectivity();

        logger::write_line(LOG_IDENT, "Connectivity check finished");

        if let Err(e) = connection_result {
            self.handle_connection_error(&e);
        }

        if !cfg!(debug_assertions)
            && !cfg!(feature = "qa")
            && SETTINGS.with(|s| s.check_for_updates)
            && !launch().upgrade.active
            && self.check_for_updates()
        {
            return Ok(());
        }

        app::assert_windows_os_version();

        // if we dont know our launch type, find out now!
        if self.launch_mode() == LaunchMode::Unknown {
            self.safe_get_latest_version_info(&mut work);

            if self.launch_mode() == LaunchMode::Unknown {
                return Err(Error::new(Kind::Application, "Failed to deduce launch type"));
            }
        }

        // ensure only one instance of the bootstrapper is running at the time
        // so that we don't have stuff like two updates happening simultaneously

        let mutex_name = format!("{}-{}", self.mutex_name_prefix, self.launch_mode());
        let existed = mutex_exists(&mutex_name);

        if existed {
            if self.quit_if_mutex_exists {
                logger::write_line(LOG_IDENT, format!("{mutex_name} mutex exists, exiting!"));
                return Ok(());
            }
            logger::write_line(LOG_IDENT, format!("{mutex_name} mutex exists, waiting..."));
            self.set_status(&tr(S::Bootstrapper_Status_WaitingOtherInstances));
        }

        // wait for mutex to be released if it's not yet
        *self.mutex.lock().unwrap() = Some(ThreadMutex::acquire(&mutex_name, self.cancel.clone())?);

        // reload our configs since they've likely changed by now
        if existed {
            SETTINGS.load(true);
            STATE.load(true);
            self.app_data().state().load(true);
        }

        self.safe_get_latest_version_info(&mut work);

        cleanup_versions_folder(); // cleanup after background updater

        let mut all_modifications_applied = true;

        if !self.no_connection() {
            let installed = self.app_data().state().with(|s| s.version_guid.clone());

            if Some(&installed) != work.latest_version_guid.as_ref() || self.must_upgrade() {
                let updater_mutex_name = self.background_updater_mutex_name();
                let mut updater_running = !launch().background_updater.active && mutex_exists(&updater_mutex_name);

                logger::write_line(LOG_IDENT, format!("Background updater running: {updater_running}"));

                if updater_running && self.must_upgrade() {
                    // I am Forced Upgrade, killer of Background Updates
                    Event::named(BACKGROUND_UPDATER_KILL_EVENT)?.set();
                    updater_running = false;
                }

                if !updater_running {
                    if self.is_eligible_for_background_update(&work) {
                        self.start_background_updater()?;
                    } else {
                        self.upgrade_roblox(&mut work)?;
                    }
                }
            }

            if self.is_cancelled() {
                return Ok(());
            }

            // we require deployment details for applying modifications for a worst case scenario,
            // where we'd need to restore files from a package that isn't present on disk and needs to be redownloaded
            all_modifications_applied = self.apply_modifications(&mut work)?;
        }

        // check registry entries for every launch, just in case the stock bootstrapper changes it back

        if self.is_studio_launch() {
            protocols::register_studio()?;
        } else {
            protocols::register_player()?;
        }

        if self.launch_mode() != LaunchMode::Player {
            self.release_mutex();
        }

        if !launch().no_launch.active && !self.is_cancelled() {
            if !app::quiet() {
                // show some balloon tips
                if self.package_extraction_failed.load(Ordering::SeqCst) {
                    frontend::show_balloon_tip(
                        &tr(S::Bootstrapper_ExtractionFailed_Title),
                        &tr(S::Bootstrapper_ExtractionFailed_Message),
                        BalloonIcon::Warning,
                    );
                } else if !all_modifications_applied {
                    frontend::show_balloon_tip(
                        &tr(S::Bootstrapper_ModificationsFailed_Title),
                        &tr(S::Bootstrapper_ModificationsFailed_Message),
                        BalloonIcon::Warning,
                    );
                }
            }

            self.start_roblox()?;
        }

        self.release_mutex();

        if let Some(dialog) = self.dialog() {
            dialog.close();
        }

        Ok(())
    }

    fn release_mutex(&self) {
        self.mutex.lock().unwrap().take();
    }

    fn background_updater_mutex_name(&self) -> String {
        format!("CarbonStrap-BackgroundUpdater-{}", self.launch_mode())
    }

    fn channel_registry_key(&self) -> Result<Key> {
        Key::create(
            Root::CurrentUser,
            &format!("SOFTWARE\\ROBLOX Corporation\\Environments\\{}\\Channel", self.app_data().registry_name()),
        )
    }

    fn current_channel(&self) -> Result<Option<String>> {
        const LOG_IDENT: &str = "Bootstrapper::GetCurrentChannelFromArgs";

        let launch = launch();

        if let Some(channel) = launch.channel.value() {
            logger::write_line(LOG_IDENT, "Got from channel arg");
            return Ok(Some(channel.to_lowercase()));
        }

        let chosen = SETTINGS.with(|s| s.channel.clone());
        if !chosen.is_empty() {
            logger::write_line(LOG_IDENT, "Got from settings");
            return Ok(Some(chosen));
        }

        if let Some(channel) = channel_from_uri(&launch.roblox_launch_args) {
            logger::write_line(LOG_IDENT, "Got from launch URI");
            return Ok(Some(channel));
        }

        if self.launch_mode() == LaunchMode::Unknown {
            logger::write_line(LOG_IDENT, "Skipping registry check, unknown launch");
        } else if let Some(channel) = self
            .channel_registry_key()?
            .get_string("www.roblox.com")
            // one that only was there because of the settings must not stay
            .filter(|c| !c.is_empty() && !STATE.with(|s| s.applied_channel.eq_ignore_ascii_case(c)))
        {
            logger::write_line(LOG_IDENT, format!("Got from registry ({})", self.app_data().registry_name()));
            return Ok(Some(channel));
        }

        logger::write_line(LOG_IDENT, "Could not find channel");
        Ok(None)
    }

    fn fetch_current_channel(&self, work: &mut Work) -> Result<()> {
        const LOG_IDENT: &str = "Bootstrapper::FetchCurrentChannel";

        if work.channel_fetched {
            logger::write_line(LOG_IDENT, "Channel has already been fetched");
            return Ok(());
        }

        match self.current_channel()? {
            Some(channel) => {
                logger::write_line(LOG_IDENT, format!("Got channel as {channel}"));
                deployment::set_channel(&channel);

                if !deployment::is_default_channel() {
                    app::send_stat("robloxChannel", &channel);
                }
            }
            None => {
                logger::write_line(LOG_IDENT, format!("Could not get channel, defaulting to {}", deployment::DEFAULT_CHANNEL));
                deployment::set_channel(deployment::DEFAULT_CHANNEL);
            }
        }

        work.channel_fetched = true;
        Ok(())
    }

    fn update_channel_registry(&self) -> Result<()> {
        let channel = if deployment::is_default_channel() { String::new() } else { deployment::channel() };
        if !channel.is_empty() && SETTINGS.with(|s| s.channel == channel) && STATE.with(|s| s.applied_channel != channel) {
            STATE.update(|s| s.applied_channel = channel.clone());
            STATE.save();
        }
        self.channel_registry_key()?.set_string_safe("www.roblox.com", &channel)
    }

    /// The version from the arguments or the settings, if it isn't simply the latest
    fn chosen_version(&self, work: &mut Work) -> Result<Option<String>> {
        const LOG_IDENT: &str = "Bootstrapper::GetChosenVersion";

        if let Some(version) = launch().version.value() {
            logger::write_line(LOG_IDENT, format!("Version set to {version} from arguments"));
            let name = builds::parse_name(version).map_err(|message| Error::new(Kind::Format, message))?;
            if work.latest_version_guid.as_ref() != Some(&name) {
                let product = (self.launch_mode() != LaunchMode::Unknown).then(|| self.app_data());
                builds::find(&name, product)?;
            }
            return Ok(Some(name));
        }
        if self.launch_mode() == LaunchMode::Unknown || work.chosen_version_missing {
            return Ok(None);
        }

        let product = self.app_data();
        let chosen = SETTINGS.with(|s| if product == AppData::Player { s.player_version.clone() } else { s.studio_version.clone() });
        if chosen.is_empty() {
            return Ok(None);
        }
        logger::write_line(LOG_IDENT, format!("Version set to {chosen} from settings"));
        if work.latest_version_guid.as_ref() == Some(&chosen) {
            return Ok(Some(chosen));
        }

        // the settings file can be edited, and Roblox can remove versions
        match builds::find(&chosen, Some(product)) {
            Ok(build) => Ok(Some(build.name)),
            Err(e) if builds::is_missing(&e) || e.kind == Kind::Format => {
                logger::write_exception(LOG_IDENT, &e);
                work.chosen_version_missing = true;
                frontend::show_message_box(&fmt!(S::Bootstrapper_ChosenVersionMissing, e.message), Image::Warning, Buttons::Ok);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    fn get_latest_version_info(&self, work: &mut Work) -> Result<()> {
        const LOG_IDENT: &str = "Bootstrapper::GetLatestVersionInfo";

        // before we do anything, we need to query our channel
        // if it's set in the launch uri, we need to use it and set the registry key for it
        // else, check if the registry key for it exists, and use it
        self.fetch_current_channel(work)?;

        let chosen = self.chosen_version(work)?;
        let (version_guid, version) = if let Some(version_guid) = chosen {
            // we can't determine the version number
            (version_guid, None)
        } else {
            let client_version = match deployment::get_info() {
                Err(Error { kind: Kind::InvalidChannel(status), .. }) => {
                    let status = status.map_or(String::new(), |s| s.to_string());
                    logger::write_line(LOG_IDENT, format!("Resetting channel from {} because {status}", deployment::channel()));

                    deployment::set_channel(deployment::DEFAULT_CHANNEL);
                    deployment::get_info()?
                }
                other => other?,
            };

            self.update_channel_registry()?;

            (client_version.version_guid, version::parse_safe(&client_version.version))
        };

        if work.latest_version_guid.as_ref() != Some(&version_guid) {
            let url = deployment::get_location(&format!("/{version_guid}-rbxPkgManifest.txt"));

            *self.latest_version_directory.lock().unwrap() = paths::versions().join(&version_guid);
            work.latest_version_guid = Some(version_guid);
            work.latest_version = version;
            work.manifest = manifest::parse(&http::get_string(&url)?)?;
        }

        // this can happen if version is set through arguments
        if self.launch_mode() == LaunchMode::Unknown {
            if work.manifest.is_empty() {
                logger::write_line(LOG_IDENT, "Could not identify launch mode as package manifest is empty");
                return Ok(());
            }

            logger::write_line(LOG_IDENT, "Identifying launch mode from package manifest");

            let is_player = work.manifest.iter().any(|p| p.name == "RobloxApp.zip");
            logger::write_line(LOG_IDENT, format!("isPlayer: {is_player}"));

            *self.launch_mode.lock().unwrap() = if is_player { LaunchMode::Player } else { LaunchMode::Studio };

            self.set_up_app_data(); // we need to set it up again

            // lets set the registry now
            self.update_channel_registry()?;
        }

        Ok(())
    }

    fn safe_get_latest_version_info(&self, work: &mut Work) {
        if !self.no_connection()
            && let Err(e) = self.get_latest_version_info(work)
        {
            self.handle_connection_error(&e);
        }
    }

    fn is_eligible_for_background_update(&self, work: &Work) -> bool {
        // at least 5GB of free space
        const MINIMUM_FREE_SPACE: i64 = 5_000_000_000;

        let result = (|| {
            if launch().background_updater.active {
                return Err("Is the background updater process".to_owned());
            }
            if !SETTINGS.with(|s| s.background_updates_enabled) {
                return Err("Background updates disabled".to_owned());
            }
            if self.must_upgrade() {
                return Err("Must upgrade is true".to_owned());
            }

            let space = filesystem::free_disk_space(&paths::base());
            if space < MINIMUM_FREE_SPACE {
                return Err(format!("User has {space} free space, at least {MINIMUM_FREE_SPACE} is required"));
            }

            let latest = work.latest_version.as_ref().ok_or("Latest version is undefined")?;
            let current = self.app_data().installed_version().ok_or("Current version is undefined")?;

            // only background update if we're one major update behind or on the same major update
            match latest.minor - current.minor {
                0 | 1 => Ok(()),
                // always normally upgrade for downgrades
                difference if difference < 0 => Err("Downgrade".to_owned()),
                difference => Err(format!("Major version diff is {difference}")),
            }
        })();

        let message = match &result {
            Ok(()) => "Eligible".to_owned(),
            Err(reason) => format!("Not eligible: {reason}"),
        };
        logger::write_line("Bootstrapper::IsEligibleForBackgroundUpdate", message);
        result.is_ok()
    }

    fn start_roblox(&self) -> Result<()> {
        const LOG_IDENT: &str = "Bootstrapper::StartRoblox";

        self.set_status(&tr(S::Bootstrapper_Status_Starting));

        let app_data = self.app_data();
        let executable = app_data.executable_path();
        let directory = app_data.directory();
        let arguments = &launch().roblox_launch_args;

        if self.launch_mode() == LaunchMode::StudioAuth {
            process::spawn(&executable, arguments, Some(&directory))?;
            return Ok(());
        }

        let log_directory = paths::local_app_data().join("Roblox").join("logs");
        fs::create_dir_all(&log_directory)?;
        let existing_logs = log_files(&log_directory);

        let elevate = self.launch_mode() == LaunchMode::Player && self.should_run_as_admin();
        let started = if elevate {
            process::start(Start {
                file: &executable.to_string_lossy(),
                arguments,
                working_directory: Some(&directory),
                elevate: true,
                ..Default::default()
            })
            .and_then(|p| p.ok_or_else(|| Error::new(Kind::InvalidOperation, "Roblox did not start")))
        } else {
            process::spawn(&executable, arguments, Some(&directory))
        };

        // v2.2.0 - byfron will trip if we keep a process handle open for over a minute, so only the id is kept
        let pid = match started {
            Ok(process) => process.id,
            // ERROR_CANCELLED, if a UAC prompt is cancelled
            Err(e) if e.kind == Kind::Win32 && e.hresult & 0xFFFF == 1223 => return Ok(()),
            Err(e) => {
                // attempt a reinstall on next launch
                filesystem::delete_file(&executable)?;
                return Err(e);
            }
        };
        self.app_pid.store(pid, Ordering::SeqCst);

        logger::write_line(LOG_IDENT, format!("Started Roblox (PID {pid}), waiting for log file"));

        let Some(log_file) = wait_for_new_log(&log_directory, &existing_logs, Duration::from_secs(15)) else {
            logger::write_line(LOG_IDENT, "Unable to identify log file");
            frontend::show_player_error_dialog();
            return Ok(());
        };

        logger::write_line(LOG_IDENT, format!("Got log file as {}", log_file.display()));

        self.release_mutex();

        if self.is_studio_launch() {
            return Ok(());
        }

        let mut autoclose_pids = Vec::new();

        // launch custom integrations now
        for integration in SETTINGS.with(|s| s.custom_integrations.clone()) {
            logger::write_line(
                LOG_IDENT,
                format!(
                    "Launching custom integration '{}' ({} {} - autoclose is {})",
                    integration.name, integration.location, integration.launch_args, integration.auto_close
                ),
            );

            let result = process::start(Start {
                file: &integration.location,
                arguments: &integration.launch_args.replace("\r\n", " "),
                working_directory: Path::new(&integration.location).parent().filter(|p| !p.as_os_str().is_empty()),
                ..Default::default()
            });

            match result {
                Ok(Some(process)) if integration.auto_close => autoclose_pids.push(process.id),
                Ok(_) => {}
                Err(e) => {
                    logger::write_line(LOG_IDENT, format!("Failed to launch integration '{}'!", integration.name));
                    logger::write_line(LOG_IDENT, &e.message);
                }
            }
        }

        let test_mode = launch().test_mode.active;

        if SETTINGS.with(|s| s.enable_activity_tracking) || test_mode || !autoclose_pids.is_empty() {
            let lock = InterProcessLock::with_timeout("Watcher", Duration::from_secs(5));

            let data = WatcherData {
                process_id: pid,
                log_file: Some(log_file.to_string_lossy().into_owned()),
                autoclose_pids: Some(autoclose_pids),
            };

            let mut arguments = format!("-watcher \"{}\"", BASE64_STANDARD.encode(serde_json::to_string(&data)?));

            if test_mode {
                arguments += " -testmode";
            }

            if lock.is_acquired() {
                process::spawn(&paths::process(), &arguments, None)?;
            }
        }

        // allow for window to show, since the log is created pretty far beforehand
        thread::sleep(Duration::from_secs(1));
        Ok(())
    }

    fn should_run_as_admin(&self) -> bool {
        let executable = self.app_data().executable_path();

        [Root::CurrentUser, Root::LocalMachine].into_iter().any(|root| {
            Key::open(root, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\AppCompatFlags\\Layers")
                .and_then(|k| k.get_string(&executable.to_string_lossy()))
                .is_some_and(|flags| util::contains_ignore_case(&flags, "RUNASADMIN"))
        })
    }

    pub fn cancel(&self) {
        const LOG_IDENT: &str = "Bootstrapper::Cancel";

        if self.is_cancelled() {
            return;
        }

        logger::write_line(LOG_IDENT, "Cancelling launch...");

        self.cancel.set();

        if let Some(dialog) = self.dialog() {
            dialog.set_cancel_enabled(false);
        }

        let pid = self.app_pid.load(Ordering::SeqCst);

        if self.is_installing.load(Ordering::SeqCst) {
            // clean up install
            let directory = self.latest_version_directory();
            if directory.is_dir()
                && let Err(e) = fs::remove_dir_all(directory)
            {
                logger::write_line(LOG_IDENT, "Could not fully clean up installation!");
                logger::write_exception(LOG_IDENT, &e.into());
            }
        } else if pid != 0 {
            let _ = process::kill(pid);
        }

        if let Some(dialog) = self.dialog() {
            dialog.close();
        }

        soft_terminate(ErrorCode::Cancelled);
    }

    /// Updates the app itself. True if the new version has been started.
    fn check_for_updates(&self) -> bool {
        const LOG_IDENT: &str = "Bootstrapper::CheckForUpdates";

        // don't update if there's another instance running (likely running in the background)
        // i don't like this, but there isn't much better way of doing it /shrug
        if process::by_name(PROJECT_NAME).len() > 1 {
            logger::write_line(LOG_IDENT, "More than one CarbonStrap instance running, aborting update check");
            return false;
        }

        logger::write_line(LOG_IDENT, "Checking for updates...");

        let Some(release) = app::get_latest_release() else { return false };

        let comparison = match version::compare(VERSION, &release.tag_name) {
            Ok(comparison) => comparison,
            Err(e) => {
                logger::write_exception(LOG_IDENT, &e);
                return false;
            }
        };

        // check if we aren't using a deployed build, so we can update to one if a new version comes out
        if comparison.is_gt() || (comparison.is_eq() && app::build::is_production()) {
            logger::write_line(LOG_IDENT, "No updates found");
            return false;
        }

        if let Some(dialog) = self.dialog() {
            dialog.set_cancel_enabled(false);
        }

        self.set_status(&tr(S::Bootstrapper_Status_UpgradingBloxstrap));

        let result = (|| {
            let asset = app_file(release.assets.as_deref().unwrap_or_default()).ok_or_else(|| Error::other("The release does not have the app"))?;
            let location = paths::temp_updates().join(util::file_name(Path::new(&asset.name)));

            fs::create_dir_all(paths::temp_updates())?;

            logger::write_line(LOG_IDENT, format!("Downloading {}...", release.tag_name));

            if !location.is_file() {
                http::download(&asset.browser_download_url, &location)?;
            }

            logger::write_line(LOG_IDENT, format!("Starting {}...", release.tag_name));

            let launch = launch();
            let mut arguments = vec!["-upgrade".to_owned()];
            arguments.extend(launch.args.iter().cloned());

            let mode_argument = match self.launch_mode() {
                LaunchMode::Player => Some("-player"),
                LaunchMode::Studio => Some("-studio"),
                _ => None,
            };
            if let Some(argument) = mode_argument.filter(|a| !arguments.iter().any(|b| a == b)) {
                arguments.push(argument.to_owned());
            }

            SETTINGS.save();

            // held until this process has ended, which is what the new version waits for
            std::mem::forget(InterProcessLock::new("AutoUpdater"));

            std::process::Command::new(&location).args(&arguments).spawn()?;
            Ok::<(), Error>(())
        })();

        if let Err(e) = result {
            logger::write_line(LOG_IDENT, "An exception occurred when running the auto-updater");
            logger::write_exception(LOG_IDENT, &e);

            frontend::show_message_box(&fmt!(S::Bootstrapper_AutoUpdateFailed, release.tag_name), Image::Information, Buttons::Ok);

            util::shell_execute_logged(urls::DOWNLOAD);
            return false;
        }

        true
    }

    fn migrate_compatibility_flags(&self) -> Result<()> {
        const LOG_IDENT: &str = "Bootstrapper::MigrateCompatibilityFlags";

        let old = self.app_data().executable_path().to_string_lossy().into_owned();
        let new = self.latest_version_directory().join(self.app_data().executable_name()).to_string_lossy().into_owned();

        // move old compatibility flags for the old location
        let key = Key::create(Root::CurrentUser, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\AppCompatFlags\\Layers")?;

        if let Some(flags) = key.get_string(&old).filter(|_| old != new) {
            logger::write_line(LOG_IDENT, format!("Migrating app compatibility flags from {old} to {new}..."));
            key.set_string_safe(&new, &flags)?;
            key.delete_value_safe(&old)?;
        }

        Ok(())
    }

    fn kill_roblox_instances(&self) {
        const LOG_IDENT: &str = "Bootstrapper::KillRobloxInstances";

        let mut processes = process::by_name(self.app_data().process_name());
        processes.extend(process::by_name("RobloxCrashHandler")); // roblox studio doesnt depend on crash handler being open, so this should be fine

        for process in processes {
            if let Err(e) = process::kill(process.id) {
                logger::write_line(LOG_IDENT, format!("Failed to close process {}", process.id));
                logger::write_exception(LOG_IDENT, &e);
            }
        }
    }

    /// Asks Studio to close until it has, so that work can still be saved
    fn gracefully_close_roblox_instances(&self) {
        loop {
            let processes = process::by_name(self.app_data().process_name());
            if processes.is_empty() {
                return;
            }

            for process in processes {
                process::close_main_window(process.id);
            }

            if self.cancel.wait_timeout(Duration::from_secs(1)) {
                return;
            }
        }
    }

    fn upgrade_roblox(&self, work: &mut Work) -> Result<()> {
        const LOG_IDENT: &str = "Bootstrapper::UpgradeRoblox";

        let app_data = self.app_data();
        let version_directory = self.latest_version_directory();

        fs::create_dir_all(paths::base())?;
        fs::create_dir_all(paths::downloads())?;
        fs::create_dir_all(paths::versions())?;

        self.is_installing.store(true, Ordering::SeqCst);

        if !launch().background_updater.active {
            self.set_status(&tr(S::Bootstrapper_Status_ShuttingDown));

            if self.is_studio_launch() {
                self.gracefully_close_roblox_instances();
            } else {
                self.kill_roblox_instances();
            }

            if self.is_cancelled() {
                return Ok(());
            }

            // get a fully clean install
            if version_directory.is_dir()
                && let Err(e) = fs::remove_dir_all(&version_directory)
            {
                logger::write_line(LOG_IDENT, "Failed to delete the latest version directory");
                logger::write_exception(LOG_IDENT, &e.into());
            }
        }

        let is_first_install = app_data.state().with(|s| s.version_guid.is_empty());
        self.set_status(&tr(if is_first_install { S::Bootstrapper_Status_Installing } else { S::Bootstrapper_Status_Upgrading }));

        fs::create_dir_all(&version_directory)?;

        let cached_packages: HashSet<String> =
            fs::read_dir(paths::downloads())?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();

        // package manifest states packed size and uncompressed size in exact bytes
        // packed size only matters if we don't already have the package cached on disk
        let size_required: i64 = work
            .manifest
            .iter()
            .map(|p| p.size as i64 + if cached_packages.contains(&p.signature) { 0 } else { p.packed_size as i64 })
            .sum();

        if filesystem::free_disk_space(&paths::base()) < size_required {
            frontend::show_message_box(&tr(S::Bootstrapper_NotEnoughSpace), Image::Error, Buttons::Ok);
            terminate(ErrorCode::InstallFailure);
        }

        if let Some(dialog) = self.dialog() {
            // compute total bytes to download
            work.total_packed_size = work.manifest.iter().map(|p| p.packed_size as i64).sum();

            dialog.set_progress_style(ProgressStyle::Continuous);
            dialog.set_taskbar_state(TaskbarState::Normal);
        }

        self.download_and_extract(work)?;

        if self.is_cancelled() {
            return Ok(());
        }

        logger::write_line(LOG_IDENT, "Writing AppSettings.xml...");
        fs::write(version_directory.join("AppSettings.xml"), APP_SETTINGS)?;

        if self.is_cancelled() {
            return Ok(());
        }

        if STATE.with(|s| s.prompt_web_view2_install) && !self.install_webview2(work)? {
            return Ok(());
        }

        // finishing and cleanup

        self.migrate_compatibility_flags()?;

        let hashes: IndexMap<String, String> = work.manifest.iter().map(|p| (p.name.clone(), p.signature.clone())).collect();
        let distribution_size = work.manifest.iter().map(|p| p.size as i64 + p.packed_size as i64).sum::<i64>() / 1024;

        app_data.state().update(|s| {
            s.version_guid = work.latest_version_guid.clone().unwrap_or_default();
            s.package_hashes = hashes;
        });

        cleanup_versions_folder();

        if !SETTINGS.with(|s| s.debug_disable_version_package_cleanup) {
            let used: HashSet<String> = [&*PLAYER_STATE, &*STUDIO_STATE]
                .into_iter()
                .flat_map(|state| state.with(|s| s.package_hashes.values().cloned().collect::<Vec<_>>()))
                .collect();

            for hash in cached_packages.difference(&used) {
                logger::write_line(LOG_IDENT, format!("Deleting unused package {hash}"));

                if let Err(e) = fs::remove_file(paths::downloads().join(hash)) {
                    logger::write_line(LOG_IDENT, format!("Failed to delete {hash}!"));
                    logger::write_exception(LOG_IDENT, &e.into());
                }
            }
        }

        logger::write_line(LOG_IDENT, "Registering approximate program size...");

        app_data.state().update(|s| s.size = distribution_size as i32);

        let total_size = PLAYER_STATE.with(|s| s.size) + STUDIO_STATE.with(|s| s.size);
        Key::create(Root::CurrentUser, UNINSTALL_KEY)?.set_dword_safe("EstimatedSize", total_size as u32)?;

        logger::write_line(LOG_IDENT, format!("Registered as {total_size} KB"));

        STATE.update(|s| s.force_reinstall = false);

        STATE.save();
        app_data.state().save();

        self.is_installing.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Downloads the packages one by one, while those that are complete are extracted in parallel
    fn download_and_extract(&self, work: &mut Work) -> Result<()> {
        let packages = work.manifest.clone();
        let workers = thread::available_parallelism().map_or(4, |n| n.get()).min(packages.len().max(1));

        let (sender, receiver) = mpsc::channel::<&Package>();
        let receiver = Mutex::new(receiver);
        let failure: Mutex<Option<Error>> = Mutex::new(None);

        let download_result: Result<()> = thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let next = receiver.lock().unwrap().recv();
                        let Ok(package) = next else { return };
                        if self.is_cancelled() {
                            continue;
                        }
                        if let Err(e) = self.extract_package(package, None) {
                            failure.lock().unwrap().get_or_insert(e);
                        }
                    }
                });
            }

            // the workers end once this is dropped
            let sender = sender;

            for package in &packages {
                if self.is_cancelled() {
                    return Ok(());
                }

                self.download_package(package, work)?;

                // we'll extract the runtime installer later if we need to
                if package.name != WEBVIEW2_INSTALLER_PACKAGE {
                    let _ = sender.send(package);
                }
            }

            if !self.is_cancelled()
                && let Some(dialog) = self.dialog()
            {
                dialog.set_progress_style(ProgressStyle::Marquee);
                dialog.set_taskbar_state(TaskbarState::Indeterminate);
                self.set_status(&tr(S::Bootstrapper_Status_Configuring));
            }

            Ok(())
        });

        download_result?;
        failure.into_inner().unwrap().map_or(Ok(()), Err)
    }

    /// Offers to install the WebView2 runtime if it is missing. False if the package for it is missing too.
    fn install_webview2(&self, work: &Work) -> Result<bool> {
        const LOG_IDENT: &str = "Bootstrapper::UpgradeRoblox";
        const CLIENT: &str = "Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

        let is_installed = Key::open(Root::LocalMachine, &format!("SOFTWARE\\WOW6432Node\\{CLIENT}")).is_some()
            || Key::open(Root::CurrentUser, &format!("Software\\{CLIENT}")).is_some();
        if is_installed {
            return Ok(true);
        }

        let answer = frontend::show_message_box_or(&tr(S::Bootstrapper_WebView2NotFound), Image::Warning, Buttons::YesNo, Answer::Yes);

        if answer != Answer::Yes {
            STATE.update(|s| s.prompt_web_view2_install = false);
            return Ok(true);
        }

        logger::write_line(LOG_IDENT, "Installing WebView2 runtime...");

        let package = work.manifest.iter().find(|p| p.name == WEBVIEW2_INSTALLER_PACKAGE);
        let directory = self.app_data().package_directory(WEBVIEW2_INSTALLER_PACKAGE);
        let (Some(package), Some(directory)) = (package, directory) else {
            logger::write_line(LOG_IDENT, "Aborted runtime install because package does not exist, has WebView2 been added in this Roblox version yet?");
            return Ok(false);
        };

        let base_directory = self.latest_version_directory().join(directory.trim_end_matches('\\'));

        self.extract_package(package, None)?;

        self.set_status(&tr(S::Bootstrapper_Status_InstallingWebView2));

        process::spawn(&base_directory.join("MicrosoftEdgeWebview2Setup.exe"), "/silent /install", Some(&base_directory))?.wait();

        logger::write_line(LOG_IDENT, "Finished installing runtime");

        fs::remove_dir_all(base_directory)?;
        Ok(true)
    }

    fn start_background_updater(&self) -> Result<()> {
        const LOG_IDENT: &str = "Bootstrapper::StartBackgroundUpdater";

        if mutex_exists(&self.background_updater_mutex_name()) {
            logger::write_line(LOG_IDENT, "Background updater already running");
            return Ok(());
        }

        logger::write_line(LOG_IDENT, "Starting background updater");

        process::spawn(&paths::process(), &format!("-backgroundupdater {}", self.launch_mode()), None)?;
        Ok(())
    }

    fn apply_modifications(&self, work: &mut Work) -> Result<bool> {
        const LOG_IDENT: &str = "Bootstrapper::ApplyModifications";

        let app_data = self.app_data();
        let version_directory = self.latest_version_directory();
        let modifications = paths::modifications();
        let mut success = true;

        self.set_status(&tr(S::Bootstrapper_Status_ApplyingModifications));

        // handle file mods
        logger::write_line(LOG_IDENT, "Checking file mods...");

        // manifest has been moved to State.json
        filesystem::delete_file(&paths::base().join("ModManifest.txt"))?;

        fs::create_dir_all(&modifications)?;

        // check custom font mod
        // instead of replacing the fonts themselves, we'll just alter the font family manifests

        let mod_font_families = modifications.join("content\\fonts\\families");

        if paths::custom_font().is_file() {
            logger::write_line(LOG_IDENT, "Begin font check");
            apply_custom_font(&version_directory.join("content\\fonts\\families"), &mod_font_families)?;
            logger::write_line(LOG_IDENT, "End font check");
        } else if mod_font_families.is_dir() {
            fs::remove_dir_all(&mod_font_families)?;
        }

        let mut mod_files: Vec<String> = Vec::new();

        for file in filesystem::files_recursive(&modifications)? {
            if self.is_cancelled() {
                return Ok(true);
            }

            // get relative directory path
            let Ok(relative) = file.strip_prefix(&modifications) else { continue };
            let relative = relative.to_string_lossy().into_owned();

            // v1.7.0 - README has been moved to the preferences menu now
            if relative == "README.txt" {
                fs::remove_file(file)?;
                continue;
            }

            let lowercase = relative.to_lowercase();

            if lowercase == "clientsettings\\clientappsettings.json" && !SETTINGS.with(|s| s.use_fast_flag_manager) {
                continue;
            }

            if lowercase.ends_with(".lock") || (lowercase.ends_with(".mesh") && self.launch_mode() == LaunchMode::Player) {
                continue;
            }

            mod_files.push(relative.clone());

            let target = version_directory.join(&relative);

            if target.is_file() && hash::from_file(&file)? == hash::from_file(&target)? {
                logger::write_line(LOG_IDENT, format!("{relative} already exists in the version folder, and is a match"));
                continue;
            }

            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }

            filesystem::assert_read_only(&target);
            match fs::copy(&file, &target) {
                Ok(_) => {
                    filesystem::assert_read_only(&target);
                    logger::write_line(LOG_IDENT, format!("{relative} has been copied to the version folder"));
                }
                Err(e) => {
                    logger::write_line(LOG_IDENT, format!("Failed to apply modification ({relative})"));
                    logger::write_exception(LOG_IDENT, &e.into());
                    success = false;
                }
            }
        }

        // the manifest is primarily here to keep track of what files have been
        // deleted from the modifications folder, so that we know when to restore the original files from the downloaded packages
        // now check for files that have been deleted from the mod folder according to the manifest

        let mut restore: IndexMap<&str, Vec<String>> = IndexMap::new();

        for location in app_data.state().with(|s| s.mod_manifest.clone()) {
            if mod_files.contains(&location) {
                continue;
            }

            let package = app_data.package_directories().find(|(_, directory)| !directory.is_empty() && location.starts_with(directory));

            // package doesn't exist, likely mistakenly placed file
            let Some((package, directory)) = package else {
                logger::write_line(LOG_IDENT, format!("{location} was removed as a mod but does not belong to a package"));

                let file = version_directory.join(&location);
                if file.is_file() {
                    fs::remove_file(file)?;
                }
                continue;
            };

            logger::write_line(LOG_IDENT, format!("{location} was removed as a mod, restoring from {package}"));
            restore.entry(package).or_default().push(location[directory.len()..].to_owned());
        }

        for (name, files) in restore {
            if let Some(package) = work.manifest.iter().find(|p| p.name == name).cloned() {
                if self.is_cancelled() {
                    return Ok(true);
                }

                self.download_package(&package, work)?;
                self.extract_package(&package, Some(&files))?;
            }
        }

        // make sure we're not overwriting a new update
        // if we're the background update process, always overwrite
        if launch().background_updater.active || !app_data.state().has_file_on_disk_changed() {
            app_data.state().update(|s| s.mod_manifest = mod_files);
            app_data.state().save();
        } else {
            logger::write_line(LOG_IDENT, format!("{:?}State disk mismatch, not saving ModManifest", app_data));
        }

        logger::write_line(LOG_IDENT, "Finished checking file mods");

        if !success {
            logger::write_line(LOG_IDENT, "Failed to apply all modifications");
        }

        Ok(success)
    }

    fn download_package(&self, package: &Package, work: &mut Work) -> Result<()> {
        const MAX_TRIES: u32 = 5;

        let log_ident = &format!("Bootstrapper::DownloadPackage.{}", package.name);

        if self.is_cancelled() {
            return Ok(());
        }

        fs::create_dir_all(paths::downloads())?;

        let download_path = package.download_path();
        let mut url = deployment::get_location(&format!("/{}-{}", work.latest_version_guid.as_deref().unwrap_or_default(), package.name));
        let roblox_copy = paths::local_app_data().join("Roblox").join("Downloads").join(&package.signature);

        if download_path.is_file() {
            let hash = hash::from_file(&download_path)?;

            if hash == package.signature {
                logger::write_line(log_ident, "Package is already downloaded, skipping...");
                work.total_downloaded_bytes += package.packed_size as i64;
                self.update_progress_bar(work);
                return Ok(());
            }

            logger::write_line(log_ident, format!("Package is corrupted ({hash} != {})! Deleting and re-downloading...", package.signature));
            fs::remove_file(&download_path)?;
        } else if roblox_copy.is_file() {
            // let's cheat! if the stock bootstrapper already previously downloaded the file,
            // then we can just copy the one from there

            logger::write_line(log_ident, format!("Found existing copy at '{}'! Copying to Downloads folder...", roblox_copy.display()));
            fs::copy(roblox_copy, &download_path)?;

            work.total_downloaded_bytes += package.packed_size as i64;
            self.update_progress_bar(work);
            return Ok(());
        }

        logger::write_line(log_ident, "Downloading...");

        for i in 1..=MAX_TRIES {
            if self.is_cancelled() {
                return Ok(());
            }

            let mut bytes_read = 0;

            let error = match self.try_download(&url, package, &mut bytes_read, work) {
                Ok(true) => {
                    logger::write_line(log_ident, format!("Finished downloading! ({bytes_read} bytes total)"));
                    return Ok(());
                }
                // cancelled
                Ok(false) => return Ok(()),
                Err(e) => e,
            };

            logger::write_line(log_ident, format!("An exception occurred after downloading {bytes_read} bytes. ({i}/{MAX_TRIES})"));
            logger::write_exception(log_ident, &error);

            if error.kind == Kind::ChecksumFailed {
                app::send_stat("packageDownloadState", "httpFail");

                const HELP: &str = "https://corestrap.app/wiki/help/corestrap-cannot-download-roblox/";
                frontend::show_connectivity_dialog(
                    &tr(S::Dialog_Connectivity_UnableToDownload),
                    &fmt!(S::Dialog_Connectivity_UnableToDownloadReason, format!("[{HELP}]({HELP})")),
                    Image::Error,
                    &error,
                );

                terminate(ErrorCode::Cancelled);
            }

            if i == MAX_TRIES {
                return Err(error);
            }

            filesystem::delete_file(&download_path)?;

            work.total_downloaded_bytes -= bytes_read;
            self.update_progress_bar(work);

            // attempt download over HTTP
            // this isn't actually that unsafe - signatures were fetched earlier over HTTPS
            // so we've already established that our signatures are legit, and that there's very likely no MITM anyway
            if error.kind == Kind::Io && url.starts_with("https://") {
                logger::write_line(log_ident, "Retrying download over HTTP...");
                url = url.replacen("https://", "http://", 1);
            }
        }

        Ok(())
    }

    /// False if it was cancelled
    fn try_download(&self, url: &str, package: &Package, bytes_read: &mut i64, work: &mut Work) -> Result<bool> {
        const FILE_SHARE_DELETE: u32 = 4;

        let mut response = http::get_streaming(url)?;
        let mut file = OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_DELETE).open(package.download_path())?;
        let mut hasher = Md5::new();
        let mut buffer = [0; 4096];

        loop {
            if self.is_cancelled() {
                return Ok(false);
            }

            let count = response.read(&mut buffer)?;
            if count == 0 {
                break;
            }

            file.write_all(&buffer[..count])?;
            hasher.update(&buffer[..count]);

            *bytes_read += count as i64;
            work.total_downloaded_bytes += count as i64;
            self.update_progress_bar(work);
        }

        let hash = hash::stringify(&hasher.finalize());

        if hash != package.signature {
            return Err(Error::new(
                Kind::ChecksumFailed,
                format!("Failed to verify download of {url}\n\nExpected hash: {}\nGot hash: {hash}", package.signature),
            ));
        }

        Ok(true)
    }

    /// Extracts a package to its folder, or only some files of it
    fn extract_package(&self, package: &Package, files: Option<&[String]>) -> Result<()> {
        const LOG_IDENT: &str = "Bootstrapper::ExtractPackage";

        let Some(directory) = self.app_data().package_directory(&package.name) else {
            logger::write_line(LOG_IDENT, format!("WARNING: {} was not found in the package map!", package.name));
            return Ok(());
        };

        logger::write_line(LOG_IDENT, format!("Extracting {}...", package.name));

        let target = self.latest_version_directory().join(directory.trim_end_matches('\\'));
        let all_extracted = extract_zip(&package.download_path(), &target, files, &self.cancel)?;
        if !all_extracted {
            self.package_extraction_failed.store(true, Ordering::SeqCst);
        }

        logger::write_line(LOG_IDENT, format!("Finished extracting {}", package.name));
        Ok(())
    }
}

fn channel_from_uri(uri: &str) -> Option<String> {
    let pattern = Regex::new("(?i)channel:([a-zA-Z0-9-_]+)").unwrap();
    Some(pattern.captures(uri)?[1].to_lowercase())
}

/// False if fonts couldn't be extracted, which is tolerated (no idea whats wrong with them)
pub fn extract_zip(archive: &Path, target: &Path, only: Option<&[String]>, cancel: &Event) -> Result<bool> {
    let mut archive = zip::ZipArchive::new(File::open(archive)?)?;
    let mut all_extracted = true;

    for i in 0..archive.len() {
        if cancel.is_set() {
            break;
        }

        let mut entry = archive.by_index(i)?;
        let name = entry.name()?.replace('/', "\\");

        if name.ends_with('\\') || only.is_some_and(|files| !files.iter().any(|f| f.to_lowercase() == name.to_lowercase())) {
            continue;
        }

        // never write outside of the target
        let relative: PathBuf = name.split('\\').filter(|part| !part.is_empty() && *part != ".").collect();
        if name.contains(':') || name.split('\\').any(|part| part == "..") {
            return Err(Error::new(Kind::Zip, format!("Invalid file name in package: {name}")));
        }

        let path = target.join(relative);
        let result = (|| {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            std::io::copy(&mut entry, &mut File::create(&path)?)?;
            Ok::<(), std::io::Error>(())
        })();

        if let Err(e) = result {
            // the folder may be gone because of the cancellation
            if cancel.is_set() {
                break;
            }
            if !name.ends_with(".ttf") {
                return Err(e.into());
            }
            logger::write_line("FastZipEvents::OnFileFailure", format!("Failed to extract {name}"));
            all_extracted = false;
        }
    }

    Ok(all_extracted)
}

/// Makes modified copies of the font families of Roblox, which all use the custom font
fn apply_custom_font(families: &Path, mod_families: &Path) -> Result<()> {
    const ASSET: &str = "rbxasset://fonts/CustomFont.ttf";

    fs::create_dir_all(mod_families)?;
    // lets make sure the content/fonts/families path exists in the version directory
    fs::create_dir_all(families)?;

    for entry in fs::read_dir(families)?.flatten().filter(|e| e.path().is_file()) {
        let target = mod_families.join(entry.file_name());

        if target.is_file() {
            continue;
        }

        logger::write_line("Bootstrapper::ApplyModifications", format!("Setting font for {}", entry.file_name().to_string_lossy()));

        let bytes = fs::read(entry.path())?;
        let Some(mut family) = serde_json::from_slice::<Option<FontFamily>>(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes))? else {
            continue;
        };

        let mut should_write = false;
        for face in &mut family.faces {
            if face.asset_id.as_deref() != Some(ASSET) {
                face.asset_id = Some(ASSET.to_owned());
                should_write = true;
            }
        }

        if should_write {
            fs::write(target, crate::json::to_json(&family)?)?;
        }
    }

    Ok(())
}

fn log_files(directory: &Path) -> HashSet<PathBuf> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("log")))
        .collect()
}

/// Waits for a log file to appear that wasn't there before
fn wait_for_new_log(directory: &Path, existing: &HashSet<PathBuf>, timeout: Duration) -> Option<PathBuf> {
    let start = Instant::now();
    loop {
        let created = |path: &PathBuf| fs::metadata(path).and_then(|m| m.created()).ok();
        if let Some(path) = log_files(directory).into_iter().filter(|p| !existing.contains(p)).min_by_key(created) {
            return Some(path);
        }
        if start.elapsed() >= timeout {
            return None;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Deletes Roblox versions that aren't in use anymore
pub fn cleanup_versions_folder() {
    const LOG_IDENT: &str = "Bootstrapper::CleanupVersionsFolder";

    if launch().background_updater.active {
        logger::write_line(LOG_IDENT, "Background updater tried to cleanup, stopping!");
        return;
    }

    if !paths::versions().is_dir() {
        logger::write_line(LOG_IDENT, "Versions directory does not exist, skipping cleanup.");
        return;
    }

    let current = [PLAYER_STATE.with(|s| s.version_guid.clone()), STUDIO_STATE.with(|s| s.version_guid.clone())];

    for entry in fs::read_dir(paths::versions()).into_iter().flatten().flatten() {
        let directory = entry.path();
        if !directory.is_dir() || current.contains(&util::file_name(&directory)) {
            continue;
        }

        // check if it's still being used first
        // we dont want to accidentally delete the files of a running roblox instance
        if !try_delete_roblox_in_directory(&directory) {
            continue;
        }

        if let Err(e) = fs::remove_dir_all(&directory) {
            logger::write_line(LOG_IDENT, format!("Failed to delete {}", directory.display()));
            logger::write_exception(LOG_IDENT, &e.into());
        }
    }
}

fn try_delete_roblox_in_directory(directory: &Path) -> bool {
    ["RobloxPlayerBeta.exe", "RobloxStudioBeta.exe"]
        .iter()
        .map(|name| directory.join(name))
        .find(|p| p.is_file())
        .is_none_or(|p| fs::remove_file(p).is_ok())
}

/// The app itself among the files of a release, which can also have a setup
fn app_file(files: &[crate::api::GithubReleaseAsset]) -> Option<&crate::api::GithubReleaseAsset> {
    files.iter().find(|f| {
        let name = f.name.to_lowercase();
        name.ends_with(".exe") && !name.contains("setup")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the internet
    #[test]
    #[ignore]
    fn chosen_versions() {
        let player = deployment::get_info_for(deployment::DEFAULT_CHANNEL, AppData::Player.binary_type()).unwrap().version_guid;
        let bootstrapper = Bootstrapper::new(LaunchMode::Player);
        let choose = |name: &str| {
            SETTINGS.update(|s| s.player_version = name.to_owned());
            let mut work = Work::default();
            let result = bootstrapper.chosen_version(&mut work).unwrap();
            SETTINGS.update(|s| s.player_version.clear());
            (result, work.chosen_version_missing)
        };
        assert_eq!(choose(""), (None, false));
        assert_eq!(choose(&player), (Some(player.clone()), false));
        // the latest one is used for these
        assert_eq!(choose("version-0000000000000000"), (None, true));
        assert_eq!(choose("..\\..\\Windows"), (None, true));
        // Studio has its own setting
        SETTINGS.update(|s| s.player_version = player.clone());
        assert_eq!(Bootstrapper::new(LaunchMode::Studio).chosen_version(&mut Work::default()).unwrap(), None);
        SETTINGS.update(|s| s.player_version.clear());

        SETTINGS.update(|s| s.channel = "zcanary".to_owned());
        assert_eq!(bootstrapper.current_channel().unwrap().as_deref(), Some("zcanary"));
        SETTINGS.update(|s| s.channel.clear());
    }

    #[test]
    fn updates_do_not_use_the_setup() {
        let files = ["CarbonStrap-Setup-3.0.0.exe", "notes.txt", "CarbonStrap-v3.0.0.exe"]
            .map(|n| crate::api::GithubReleaseAsset { browser_download_url: String::new(), name: n.to_owned() });
        assert_eq!(app_file(&files).map(|f| f.name.as_str()), Some("CarbonStrap-v3.0.0.exe"));
        assert!(app_file(&files[..2]).is_none());
    }

    fn temp(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("corestrap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn make_zip(path: &Path, entries: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, content) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn channels() {
        assert_eq!(channel_from_uri("roblox-player:1+Channel:zFlag-Test_1+x").as_deref(), Some("zflag-test_1"));
        assert_eq!(channel_from_uri("roblox-player:1+channel:+x"), None);
    }

    #[test]
    fn extraction() {
        let dir = temp("zip");
        let archive = dir.join("a.zip");
        make_zip(&archive, &[("top.txt", "1"), ("sub\\inner.txt", "2"), ("other/deep/file.txt", "3")]);

        let cancel = Event::manual();
        let out = dir.join("out");
        assert!(extract_zip(&archive, &out, None, &cancel).unwrap());
        assert_eq!(fs::read_to_string(out.join("sub").join("inner.txt")).unwrap(), "2");
        assert_eq!(fs::read_to_string(out.join("other\\deep\\file.txt")).unwrap(), "3");

        let some = dir.join("some");
        extract_zip(&archive, &some, Some(&["Sub\\inner.txt".to_owned()]), &cancel).unwrap();
        assert!(some.join("sub\\inner.txt").exists() && !some.join("top.txt").exists());

        make_zip(&archive, &[("..\\evil.txt", "1")]);
        assert!(extract_zip(&archive, &out, None, &cancel).is_err());
        assert!(!dir.join("evil.txt").exists());

        // a font that can't be written is no reason to stop
        make_zip(&archive, &[("sub\\x.ttf", "1"), ("last.txt", "2")]);
        fs::create_dir_all(out.join("sub\\x.ttf")).unwrap();
        assert!(!extract_zip(&archive, &out, None, &cancel).unwrap());
        assert!(out.join("last.txt").exists());

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn custom_font() {
        let dir = temp("font");
        let (families, mods) = (dir.join("families"), dir.join("mods"));
        fs::create_dir_all(&families).unwrap();
        let json = r#"{"name":"Arial","faces":[{"name":"Regular","weight":400,"style":"normal","assetId":"rbxasset://fonts/arial.ttf"}]}"#;
        fs::write(families.join("Arial.json"), json).unwrap();
        apply_custom_font(&families, &mods).unwrap();
        let written: serde_json::Value = serde_json::from_str(&fs::read_to_string(mods.join("Arial.json")).unwrap()).unwrap();
        assert_eq!(written["faces"][0]["assetId"], "rbxasset://fonts/CustomFont.ttf");
        assert_eq!(written["faces"][0]["weight"], 400);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn new_logs() {
        let dir = temp("logs");
        fs::write(dir.join("old.log"), "").unwrap();
        let existing = log_files(&dir);
        assert_eq!(wait_for_new_log(&dir, &existing, Duration::ZERO), None);
        fs::write(dir.join("x.txt"), "").unwrap();
        fs::write(dir.join("new.log"), "").unwrap();
        assert_eq!(wait_for_new_log(&dir, &existing, Duration::ZERO), Some(dir.join("new.log")));
        fs::remove_dir_all(dir).unwrap();
    }
}
