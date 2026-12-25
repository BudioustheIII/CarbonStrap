pub mod archive;
pub mod file_dialog;
pub mod filesystem;
pub mod hash;
pub mod path_validator;
pub mod process;
pub mod protocols;
pub mod registry;
pub mod shortcut;
pub mod sync;
pub mod thumbnails;
pub mod time;
pub mod version;

use std::path::Path;

use windows::{
    Win32::{
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, PCWSTR},
};

use crate::error::{Error, Kind, Result};

pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Paths are the same if they only differ in case
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

pub fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|t| t.eq_ignore_ascii_case(prefix))
}

pub fn contains_ignore_case(text: &str, pattern: &str) -> bool {
    text.to_lowercase().contains(&pattern.to_lowercase())
}

pub fn replace_ignore_case(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return text.to_owned();
    }

    let pattern: Vec<char> = from.chars().flat_map(char::to_lowercase).collect();
    let mut result = String::with_capacity(text.len());
    let mut rest = text;

    'outer: while let Some(first) = rest.chars().next() {
        let mut wanted = pattern.iter();
        let mut length = 0;
        let mut chars = rest.chars();
        while wanted.len() > 0 {
            let Some(c) = chars.next() else {
                result.push_str(rest);
                break 'outer;
            };
            if !c.to_lowercase().all(|l| wanted.next() == Some(&l)) {
                result.push(first);
                rest = &rest[first.len_utf8()..];
                continue 'outer;
            }
            length += c.len_utf8();
        }
        result.push_str(to);
        rest = &rest[length..];
    }

    result
}

fn shell_open(file: &str, arguments: Option<&str>) -> Result<(), i32> {
    unsafe {
        let arguments = arguments.map(HSTRING::from);
        let result = ShellExecuteW(
            None,
            PCWSTR::null(),
            &HSTRING::from(file),
            arguments.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        let code = result.0 as isize;
        if code > 32 { Ok(()) } else { Err(code as i32) }
    }
}

/// Opens a website, file or folder with whatever handles it
pub fn shell_execute(target: &str) -> Result<()> {
    const SE_ERR_NOASSOC: i32 = 31;

    match shell_open(target, None) {
        Ok(()) => Ok(()),
        // nothing is registered for this, so let the user choose
        Err(SE_ERR_NOASSOC) => {
            shell_open("rundll32.exe", Some(&format!("shell32,OpenAs_RunDLL {target}"))).map_err(|_| Error::last_os_error())
        }
        Err(_) => {
            let mut error = Error::last_os_error();
            error.kind = Kind::Win32;
            Err(error)
        }
    }
}

/// Opens something in response to a click, where a failure is only worth a log entry
pub fn shell_execute_logged(target: &str) {
    if let Err(e) = shell_execute(target) {
        crate::logger::write_exception("Utilities::ShellExecute", &e);
    }
}

pub fn set_clipboard_text(text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();

    unsafe {
        // another program may have the clipboard open for a moment
        let mut attempt = 0;
        while let Err(e) = OpenClipboard(None) {
            attempt += 1;
            if attempt == 10 {
                return Err(e.into());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        let result = (|| -> windows::core::Result<()> {
            EmptyClipboard()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
            let target = GlobalLock(memory) as *mut u16;
            std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(windows::Win32::Foundation::HANDLE(memory.0)))?;
            Ok(())
        })();

        let _ = CloseClipboard();
        result.map_err(Error::from)
    }
}

/// The text in the clipboard, if there is any
pub fn clipboard_text() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|data| {
            let memory = windows::Win32::Foundation::HGLOBAL(data.0);
            let units = GlobalLock(memory) as *const u16;
            if units.is_null() {
                return None;
            }
            // it should end with a zero, but other programs write it
            let longest = GlobalSize(memory) / 2;
            let length = (0..longest).find(|i| *units.add(*i) == 0).unwrap_or(longest);
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(units, length));
            let _ = GlobalUnlock(memory);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

/// `application/x-www-form-urlencoded`, spaces become `+`
pub fn url_encode(text: &str) -> String {
    let mut result = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'*' | b'(' | b')' => result.push(byte as char),
            b' ' => result.push('+'),
            _ => result.push_str(&format!("%{byte:02x}")),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_ignores_case() {
        assert_eq!(replace_ignore_case(r"c:\users\BOB\x C:\Users\bob", r"C:\Users\Bob", "%U%"), r"%U%\x %U%");
        assert_eq!(replace_ignore_case("aaab", "aab", "-"), "a-");
        assert_eq!(replace_ignore_case("abc", "", "-"), "abc");
        assert_eq!(replace_ignore_case("Ünï", "ü", "u"), "unï");
        assert_eq!(replace_ignore_case("short", "shorter", ""), "short");
    }

    #[test]
    fn urls() {
        assert_eq!(url_encode("a b/ü"), "a+b%2f%c3%bc");
    }
}
