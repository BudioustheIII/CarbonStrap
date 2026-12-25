//! Opens whatever was asked for: the installer, the menu, the settings, Roblox or one of the background tasks.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, mpsc},
    thread,
};

use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

use crate::{
    app::{self, ErrorCode, SETTINGS, launch, terminate},
    bootstrapper::Bootstrapper,
    enums::{LaunchMode, NextAction},
    error::{Error, Kind, Result},
    frontend::{self, Answer, Buttons, Image},
    i18n::{keys as S, tr},
    installer::Installer,
    logger, paths, ui,
    util::{
        self, process,
        sync::{Event, InterProcessLock, mutex_exists},
    },
    watcher::Watcher,
};

pub fn process_next_action(action: NextAction, is_unfinished_install: bool) -> Result<()> {
    const LOG_IDENT: &str = "LaunchHandler::ProcessNextAction";

    match action {
        NextAction::LaunchSettings => {
            logger::write_line(LOG_IDENT, "Opening settings");
            launch_settings();
            Ok(())
        }
        NextAction::LaunchRoblox => {
            logger::write_line(LOG_IDENT, "Opening Roblox");
            launch_roblox(LaunchMode::Player)
        }
        NextAction::LaunchRobloxStudio => {
            logger::write_line(LOG_IDENT, "Opening Roblox Studio");
            launch_roblox(LaunchMode::Studio)
        }
        NextAction::Terminate => {
            logger::write_line(LOG_IDENT, "Closing");
            terminate(if is_unfinished_install { ErrorCode::InstallUserExit } else { ErrorCode::Success })
        }
    }
}

pub fn process_launch_args() -> Result<()> {
    const LOG_IDENT: &str = "LaunchHandler::ProcessLaunchArgs";

    let launch = launch();

    // this order is specific

    if launch.uninstall.active {
        logger::write_line(LOG_IDENT, "Opening uninstaller");
        launch_uninstaller()
    } else if launch.menu.active {
        logger::write_line(LOG_IDENT, "Opening settings");
        launch_settings();
        Ok(())
    } else if launch.watcher.active {
        logger::write_line(LOG_IDENT, "Opening watcher");
        launch_watcher()
    } else if launch.background_updater.active {
        logger::write_line(LOG_IDENT, "Opening background updater");
        launch_background_updater()
    } else if launch.roblox_launch_mode != LaunchMode::None {
        logger::write_line(LOG_IDENT, format!("Opening bootstrapper ({})", launch.roblox_launch_mode));
        launch_roblox(launch.roblox_launch_mode)
    } else if !launch.quiet.active {
        logger::write_line(LOG_IDENT, "Opening menu");
        ui::loading::step(&tr(S::Startup_Stage_Menu));
        ui::loading::finish();
        let action = ui::dialogs::launch_menu::show();
        process_next_action(action, false)
    } else {
        logger::write_line(LOG_IDENT, "Closing - quiet flag active");
        terminate(ErrorCode::Success)
    }
}

pub fn launch_installer() -> Result<()> {
    let interlock = InterProcessLock::new("Installer");

    if !interlock.is_acquired() {
        frontend::show_message_box(&tr(S::Dialog_AlreadyRunning_Installer), Image::Error, Buttons::Ok);
        terminate(ErrorCode::Success);
    }

    if launch().uninstall.active {
        frontend::show_message_box(&tr(S::Bootstrapper_FirstRunUninstall), Image::Error, Buttons::Ok);
        terminate(ErrorCode::InvalidFunction);
    }

    if app::quiet() {
        let launch = launch();
        let defaults = Installer::default();
        let mut installer = Installer {
            install_location: launch.location.value().map_or(defaults.install_location, str::to_owned),
            create_desktop_shortcuts: !launch.no_desktop_shortcut.active,
            create_start_menu_shortcuts: !launch.no_start_menu_shortcut.active,
            enable_analytics: !launch.no_analytics.active,
            is_implicit_install: false,
            install_location_error: String::new(),
        };

        if !installer.check_install_location() {
            terminate(ErrorCode::InstallFailure);
        }

        installer.do_install()?;
        drop(interlock);

        return process_launch_args();
    }

    if cfg!(feature = "qa") {
        frontend::show_message_box(
            "You are about to install a QA build of CarbonStrap. The red window border indicates that this is a QA build.\n\nQA builds are handled completely separately of your standard installation, like a virtual environment.",
            Image::Information,
            Buttons::Ok,
        );
    }

    ui::loading::finish();
    ui::dialogs::language_selector::show();

    let result = ui::installer::show();
    drop(interlock);

    process_next_action(result.close_action, !result.finished)
}

fn launch_uninstaller() -> Result<()> {
    let interlock = InterProcessLock::new("Uninstaller");

    if !interlock.is_acquired() {
        frontend::show_message_box(&tr(S::Dialog_AlreadyRunning_Uninstaller), Image::Error, Buttons::Ok);
        terminate(ErrorCode::Success);
    }

    let (confirmed, keep_data) = if app::quiet() { (true, true) } else { ui::dialogs::uninstaller::show() };

    if !confirmed {
        terminate(ErrorCode::Success);
    }

    Installer::do_uninstall(keep_data)?;

    frontend::show_message_box(&tr(S::Bootstrapper_SuccessfullyUninstalled), Image::Information, Buttons::Ok);

    terminate(ErrorCode::Success)
}

fn launch_settings() {
    const LOG_IDENT: &str = "LaunchHandler::LaunchSettings";

    let interlock = InterProcessLock::new("Settings");

    if interlock.is_acquired() {
        let show_already_running_warning = process::by_name(app::PROJECT_NAME).len() > 1;

        ui::loading::step(&tr(S::Startup_Stage_SettingsWindow));
        ui::loading::finish();

        // this blocks until the window is closed, so that the lock is held that long
        ui::settings::show(show_already_running_warning);
        return;
    }

    logger::write_line(LOG_IDENT, "Found an already existing menu window");

    let title = tr(S::Menu_Title);
    let window = process::list().iter().filter_map(|p| process::main_window(p.id)).find(|w| process::window_title(*w) == title);

    if let Some(window) = window {
        unsafe {
            let _ = SetForegroundWindow(window);
        }
    }

    terminate(ErrorCode::Success);
}

/// Runs a task on its own thread and ends the app when it is done
fn run_to_termination(description: &'static str, log_ident: &'static str, task: impl FnOnce() -> Result<()> + Send + 'static, cleanup: impl FnOnce() + Send + 'static) {
    thread::spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(task)).unwrap_or_else(|payload| Err(app::panic_error(payload)));

        let mut name = description.to_owned();
        name[..1].make_ascii_uppercase();
        logger::write_line(log_ident, format!("{name} task has finished"));

        cleanup();

        if let Err(e) = result {
            logger::write_line(log_ident, format!("An exception occurred when running the {description}"));
            app::finalize_exception_handling(&e);
        }

        terminate(ErrorCode::Success);
    });
}

pub fn launch_roblox(launch_mode: LaunchMode) -> Result<()> {
    const LOG_IDENT: &str = "LaunchHandler::LaunchRoblox";

    if launch_mode == LaunchMode::None {
        return Err(Error::new(Kind::InvalidOperation, "No Roblox launch mode set"));
    }

    if !paths::system().join("mfplat.dll").is_file() {
        frontend::show_message_box(&tr(S::Bootstrapper_WMFNotFound), Image::Error, Buttons::Ok);

        if !app::quiet() {
            util::shell_execute_logged(
                "https://support.microsoft.com/en-us/topic/media-feature-pack-list-for-windows-n-editions-c1c6fffa-d052-8338-7a79-a4bb980a700a",
            );
        }

        terminate(ErrorCode::FileNotFound);
    }

    if SETTINGS.with(|s| s.confirm_launches) && launch_mode != LaunchMode::Studio && mutex_exists("ROBLOX_singletonMutex") {
        // this currently doesn't work very well since it relies on checking the existence of the singleton mutex
        // which often hangs around for a few seconds after the window closes
        let answer = frontend::show_message_box(&tr(S::Bootstrapper_ConfirmLaunch), Image::Warning, Buttons::YesNo);

        if answer != Answer::Yes {
            terminate(ErrorCode::Success);
        }
    }

    // start bootstrapper and show the bootstrapper modal if we're not running silently
    logger::write_line(LOG_IDENT, "Initializing bootstrapper");
    let bootstrapper = Arc::new(Bootstrapper::new(launch_mode));
    app::set_bootstrapper(bootstrapper.clone());

    let mut dialog = None;

    if !app::quiet() {
        logger::write_line(LOG_IDENT, "Initializing bootstrapper dialog");
        let style = SETTINGS.with(|s| s.bootstrapper_style);
        let new = ui::bootstrapper::create(style);
        let target = bootstrapper.clone();
        new.set_cancel_handler(move || target.cancel());
        bootstrapper.set_dialog(new.handle());
        dialog = Some(new);
    }

    run_to_termination("bootstrapper", LOG_IDENT, move || bootstrapper.run(), || {});

    if let Some(dialog) = dialog {
        dialog.show();
    }

    logger::write_line(LOG_IDENT, "Exiting");
    Ok(())
}

fn launch_watcher() -> Result<()> {
    // main thread: strictly UI only, handles showing of the notification area icon, context menu, server details dialog
    // - server information task: queries server location, invoked if either the explorer notification is shown or the server details dialog is opened
    // - discord rpc thread: handles rpc connection with discord
    //    - discord rich presence tasks: handles querying and displaying of game information, invoked on activity watcher events
    // - watcher task: runs activity watcher + waiting for roblox to close, terminates when it has

    let (watcher, lock) = Watcher::new()?;
    // held by this thread until the process ends
    std::mem::forget(lock);

    let runner = watcher.clone();
    run_to_termination("watcher", "LaunchHandler::LaunchWatcher", move || runner.run(), move || watcher.dispose());
    Ok(())
}

fn launch_background_updater() -> Result<()> {
    const LOG_IDENT: &str = "LaunchHandler::LaunchBackgroundUpdater";

    // activate some launch flags we need
    app::update_launch(|l| {
        l.quiet.active = true;
        l.no_launch.active = true;
    });

    let data = launch().background_updater.data.clone().unwrap_or_default();
    let launch_mode =
        LaunchMode::parse(&data).ok_or_else(|| Error::new(Kind::Application, format!("Invalid launch mode arg ({data})")))?;

    if launch_mode != LaunchMode::Player && launch_mode != LaunchMode::Studio {
        return Err(Error::new(Kind::Application, format!("Unsupported launch mode {launch_mode} provided")));
    }

    logger::write_line(LOG_IDENT, "Initializing bootstrapper");
    let bootstrapper = Arc::new(Bootstrapper::background_updater(launch_mode));
    app::set_bootstrapper(bootstrapper.clone());

    let (ready, wait_ready) = mpsc::channel();
    let target = bootstrapper.clone();
    thread::spawn(move || {
        let event = Event::named(crate::bootstrapper::BACKGROUND_UPDATER_KILL_EVENT);
        logger::write_line(LOG_IDENT, "Started event waiter");
        let _ = ready.send(());

        match event {
            Ok(event) => {
                event.wait();
                logger::write_line(LOG_IDENT, "Received close event, killing it all!");
                target.cancel();
            }
            Err(e) => logger::write_exception(LOG_IDENT, &e),
        }
    });
    // others can only stop the update once the event exists
    let _ = wait_ready.recv();

    run_to_termination("bootstrapper", LOG_IDENT, move || bootstrapper.run(), || {});

    logger::write_line(LOG_IDENT, "Exiting");
    Ok(())
}
