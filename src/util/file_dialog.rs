//! The windows of the system for choosing files and folders.

use std::path::PathBuf;

use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog,
            IFileSaveDialog, SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, Interface, PCWSTR},
};

use crate::{logger, ui::window::active_window};

fn choose(dialog: &IFileDialog, filter: Option<(&str, &str)>, name: Option<&str>, folders: bool) -> windows::core::Result<Option<PathBuf>> {
    let filter = filter.map(|(label, pattern)| (HSTRING::from(label), HSTRING::from(pattern)));
    unsafe {
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
        if folders {
            options |= FOS_PICKFOLDERS;
        }
        dialog.SetOptions(options)?;
        if let Some((label, pattern)) = &filter {
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(label.as_ptr()), pszSpec: PCWSTR(pattern.as_ptr()) }])?;
            if let Some(extension) = pattern.to_string().strip_prefix("*.").filter(|e| *e != "*" && !e.contains(';')) {
                dialog.SetDefaultExtension(&HSTRING::from(extension))?;
            }
        }
        if let Some(name) = name {
            dialog.SetFileName(&HSTRING::from(name))?;
        }
        // cancelling is an error as well
        if dialog.Show(Some(active_window().unwrap_or(HWND::default()))).is_err() {
            return Ok(None);
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(text.ok().map(PathBuf::from))
    }
}

fn logged(result: windows::core::Result<Option<PathBuf>>) -> Option<PathBuf> {
    result.unwrap_or_else(|e| {
        logger::write_exception("FileDialog", &e.into());
        None
    })
}

fn opening() -> windows::core::Result<IFileDialog> {
    unsafe { CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?.cast() }
}

/// `pattern` is something like `*.ttf;*.otf`
pub fn open_file(label: &str, pattern: &str) -> Option<PathBuf> {
    logged(opening().and_then(|d| choose(&d, Some((label, pattern)), None, false)))
}

pub fn pick_folder() -> Option<PathBuf> {
    logged(opening().and_then(|d| choose(&d, None, None, true)))
}

pub fn save_file(name: &str, label: &str, pattern: &str) -> Option<PathBuf> {
    let dialog = unsafe { CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).and_then(|d| d.cast()) };
    logged(dialog.and_then(|d| choose(&d, Some((label, pattern)), Some(name), false)))
}
