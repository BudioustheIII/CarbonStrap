use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use windows::{
    Win32::{
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{HSTRING, Interface},
};

use crate::{
    error::Result,
    frontend,
    i18n::{keys as S, tr},
    logger,
};

/// Whether the last attempt worked, so that a failure is only reported once
static FAILED: Mutex<bool> = Mutex::new(false);

fn write(exe: &Path, arguments: &str, link: &Path) -> Result<()> {
    let _com = crate::ui::platform::ComGuard::new();
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shortcut.SetPath(&HSTRING::from(exe))?;
        shortcut.SetArguments(&HSTRING::from(arguments))?;
        shortcut.SetIconLocation(&HSTRING::from(exe), 0)?;
        shortcut.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)?;
    }
    Ok(())
}

/// Where a shortcut leads to
pub fn target(link: &Path) -> Option<PathBuf> {
    let _com = crate::ui::platform::ComGuard::new();
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shortcut.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        let mut buffer = [0u16; 1024];
        shortcut.GetPath(&mut buffer, std::ptr::null_mut(), 0).ok()?;
        let length = buffer.iter().position(|c| *c == 0)?;
        (length > 0).then(|| String::from_utf16_lossy(&buffer[..length]).into())
    }
}

pub fn create(exe: &Path, arguments: &str, link: &Path) {
    const LOG_IDENT: &str = "Shortcut::Create";

    if link.exists() {
        return;
    }

    match write(exe, arguments, link) {
        Ok(()) => *FAILED.lock().unwrap() = false,
        Err(e) => {
            logger::write_line(LOG_IDENT, format!("Failed to create a shortcut for {}!", link.display()));
            logger::write_exception(LOG_IDENT, &e);

            if std::mem::replace(&mut *FAILED.lock().unwrap(), true) {
                return;
            }

            frontend::show_message_box(&tr(S::Dialog_CannotCreateShortcuts), frontend::Image::Warning, frontend::Buttons::Ok);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn writes_a_link() {
        let link = std::env::temp_dir().join(format!("corestrap-{}.lnk", std::process::id()));
        super::write(&std::env::current_exe().unwrap(), "-player", &link).unwrap();
        let bytes = std::fs::read(&link).unwrap();
        assert_eq!(&bytes[..4], &[0x4C, 0, 0, 0]);
        assert!(crate::util::same_path(&super::target(&link).unwrap(), &std::env::current_exe().unwrap()));
        std::fs::remove_file(link).unwrap();
    }
}
