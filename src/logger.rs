use std::{
    fs::{File, OpenOptions},
    io::Write,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

use crate::{
    app,
    error::{Error, Kind},
    fmt, frontend,
    i18n::keys as S,
    paths,
    util::{self, time::DateTime},
};

const FILE_SHARE_READ: u32 = 1;

struct State {
    history: Vec<String>,
    file: Option<File>,
    no_write_mode: bool,
    location: Option<PathBuf>,
}

static STATE: Mutex<State> = Mutex::new(State { history: Vec::new(), file: None, no_write_mode: false, location: None });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn initialized() -> bool {
    state().file.is_some()
}

pub fn no_write_mode() -> bool {
    state().no_write_mode
}

pub fn file_location() -> Option<PathBuf> {
    state().location.clone()
}

/// Everything logged so far, for error reports and the exception dialog
pub fn as_document() -> String {
    state().history.join("\n")
}

pub fn initialize(use_temp_dir: bool) {
    const LOG_IDENT: &str = "Logger::Initialize";

    let directory = if use_temp_dir { paths::temp_logs() } else { paths::base().join("Logs") };
    let timestamp = DateTime::now_utc().format_compact();
    let location = directory.join(format!("{}_{timestamp}.log", app::PROJECT_NAME));

    write_line(LOG_IDENT, format!("Initializing at {}", location.display()));

    if initialized() {
        write_line(LOG_IDENT, "Failed to initialize because logger is already initialized");
        return;
    }

    let already_exists = "Failed to initialize because log file already exists";

    let opened = std::fs::create_dir_all(&directory).map_err(Error::from).and_then(|()| {
        if location.exists() {
            return Err(Error::new(Kind::Io, already_exists));
        }
        Ok(OpenOptions::new().write(true).create(true).truncate(true).share_mode(FILE_SHARE_READ).open(&location)?)
    });

    let mut file = match opened {
        Ok(file) => file,
        Err(e) if e.kind == Kind::UnauthorizedAccess => {
            if no_write_mode() {
                return;
            }

            write_line(LOG_IDENT, format!("Failed to initialize because cannot write to {}", directory.display()));

            frontend::show_message_box(
                &fmt!(S::Logger_NoWriteMode, directory.display()),
                frontend::Image::Warning,
                frontend::Buttons::Ok,
            );

            state().no_write_mode = true;
            return;
        }
        Err(_) => {
            write_line(LOG_IDENT, already_exists);
            return;
        }
    };

    {
        let mut state = state();
        if !state.history.is_empty() {
            let _ = file.write_all(format!("{}\r\n", state.history.join("\r\n")).as_bytes());
        }
        state.file = Some(file);
    }

    write_line(LOG_IDENT, "Finished initializing!");
    state().location = Some(location);

    if paths::initialized() {
        clean_up_old_logs(&paths::logs());
    }
}

/// Deletes older logs if there are more than 15
fn clean_up_old_logs(directory: &Path) {
    const LOG_IDENT: &str = "Logger::Initialize";
    const MAX_LOGS: usize = 15;

    let Ok(entries) = std::fs::read_dir(directory) else { return };

    let mut logs: Vec<_> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.path()))
        .collect();

    if logs.len() <= MAX_LOGS {
        return;
    }

    logs.sort_by(|a, b| b.0.cmp(&a.0));

    for (_, path) in logs.into_iter().skip(MAX_LOGS) {
        write_line(LOG_IDENT, format!("Cleaning up old log file '{}'", util::file_name(&path)));

        if let Err(e) = std::fs::remove_file(&path) {
            write_line(LOG_IDENT, "Failed to delete log!");
            write_exception(LOG_IDENT, &e.into());
        }
    }
}

pub fn write_line(identifier: &str, message: impl AsRef<str>) {
    let line = format!("{}Z [{identifier}] {}", DateTime::now_utc().format_sortable(), message.as_ref());

    #[cfg(debug_assertions)]
    eprintln!("{line}");

    // user names have no place in a log that people share with others
    let line = util::replace_ignore_case(&line, &paths::user_profile().to_string_lossy(), "%UserProfile%");

    let mut state = state();
    if let Some(file) = &mut state.file {
        let _ = file.write_all(format!("{line}\r\n").as_bytes());
    }
    state.history.push(line);
}

pub fn write_exception(identifier: &str, error: &Error) {
    write_line(identifier, format!("(0x{:08X}) {error}", error.hresult));
}

