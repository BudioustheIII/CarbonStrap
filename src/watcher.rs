//! Runs beside Roblox: activity tracking, rich presence, the tray icon and closing integrations.

use std::{sync::Arc, thread, time::Duration};

use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};

use crate::{
    activity::{ActivityEvent, ActivityWatcher},
    app::{SETTINGS, launch},
    discord::DiscordRichPresence,
    error::{Error, Kind, Result},
    logger, paths, ui,
    util::{
        process::{self, Process},
        sync::InterProcessLock,
    },
};

/// Passed on the command line, as JSON in Base64
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct WatcherData {
    pub process_id: u32,
    pub log_file: Option<String>,
    pub autoclose_pids: Option<Vec<u32>>,
}

pub struct Watcher {
    data: Option<WatcherData>,
    pub activity_watcher: Option<Arc<ActivityWatcher>>,
    pub rich_presence: Option<Arc<DiscordRichPresence>>,
}

fn parse_data(argument: &str) -> Result<WatcherData> {
    let bytes = BASE64_STANDARD.decode(argument).map_err(|e| Error::new(Kind::Format, e.to_string()))?;
    serde_json::from_slice::<Option<WatcherData>>(&bytes)?.ok_or_else(|| Error::other("Watcher data is invalid"))
}

impl Watcher {
    /// The lock belongs to the calling thread, which has to keep it
    pub fn new() -> Result<(Arc<Self>, InterProcessLock)> {
        const LOG_IDENT: &str = "Watcher";

        let lock = InterProcessLock::new("Watcher");

        if !lock.is_acquired() {
            logger::write_line(LOG_IDENT, "Watcher instance already exists");
            return Ok((Arc::new(Self { data: None, activity_watcher: None, rich_presence: None }), lock));
        }

        let launch = launch();
        let data = parse_data(launch.watcher.value().ok_or_else(|| Error::other("Watcher data not specified"))?)?;
        let settings = SETTINGS.get();

        let mut activity_watcher = None;
        let mut rich_presence = None;

        if settings.enable_activity_tracking {
            let watcher = Arc::new(ActivityWatcher::new(data.log_file.clone()));

            if settings.use_disable_app_patch {
                let pid = data.process_id;
                watcher.subscribe(move |event| {
                    if matches!(event, ActivityEvent::AppClose) {
                        logger::write_line(LOG_IDENT, "Received desktop app exit, closing Roblox");
                        process::close_main_window(pid);
                    }
                });
            }

            if settings.use_discord_rich_presence {
                rich_presence = Some(DiscordRichPresence::new(watcher.clone()));
            }

            activity_watcher = Some(watcher);
        }

        let watcher = Arc::new(Self { data: Some(data), activity_watcher, rich_presence });
        ui::tray::create(watcher.clone());
        Ok((watcher, lock))
    }

    pub fn kill_roblox_process(&self) {
        if let Some(data) = &self.data {
            close_process(data.process_id, true);
        }
    }

    pub fn run(&self) -> Result<()> {
        let Some(data) = &self.data else { return Ok(()) };

        if let Some(watcher) = &self.activity_watcher {
            watcher.start();
        }

        while process::exists(data.process_id) {
            thread::sleep(Duration::from_secs(1));
        }

        for pid in data.autoclose_pids.iter().flatten() {
            close_process(*pid, false);
        }

        if launch().test_mode.active {
            process::spawn(&paths::process(), "-settings -testmode", None)?;
        }

        Ok(())
    }

    pub fn dispose(&self) {
        logger::write_line("Watcher::Dispose", "Disposing Watcher");

        if let Some(watcher) = &self.activity_watcher {
            watcher.dispose();
        }

        ui::tray::dispose();

        if let Some(presence) = &self.rich_presence {
            presence.dispose();
        }
    }
}

fn close_process(pid: u32, force: bool) {
    const LOG_IDENT: &str = "Watcher::CloseProcess";

    let result = (|| {
        let process = Process::open(pid)?;
        let name = process::list().into_iter().find(|p| p.id == pid).map(|p| p.name).unwrap_or_default();

        logger::write_line(LOG_IDENT, format!("Killing process '{name}' (pid={pid}, force={force})"));

        if process.has_exited() {
            logger::write_line(LOG_IDENT, format!("PID {pid} has already exited"));
        } else if force {
            process::kill(pid)?;
        } else {
            process::close_main_window(pid);
        }
        Ok::<(), Error>(())
    })();

    if let Err(e) = result {
        logger::write_line(LOG_IDENT, format!("PID {pid} could not be closed"));
        logger::write_exception(LOG_IDENT, &e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_format() {
        let data = WatcherData { process_id: 5, log_file: Some("C:\\a.log".into()), autoclose_pids: Some(vec![1, 2]) };
        let json = serde_json::to_string(&data).unwrap();
        assert_eq!(json, r#"{"ProcessId":5,"LogFile":"C:\\a.log","AutoclosePids":[1,2]}"#);
        assert_eq!(parse_data(&BASE64_STANDARD.encode(json)).unwrap().autoclose_pids, Some(vec![1, 2]));
        assert!(parse_data("!").is_err() && parse_data(&BASE64_STANDARD.encode("null")).is_err());
    }
}
