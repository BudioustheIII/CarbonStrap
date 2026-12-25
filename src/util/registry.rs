//! Thin wrapper over the registry calls the app needs.

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, WIN32_ERROR},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS,
            REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
            RegSetValueExW,
        },
    },
    core::HSTRING,
};

use crate::{
    app::{self, ErrorCode},
    error::{Error, Kind, Result},
    frontend,
    i18n::{keys as S, tr},
    logger,
};

pub struct Key {
    handle: HKEY,
    path: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Root {
    CurrentUser,
    LocalMachine,
}

impl Root {
    fn handle(self) -> HKEY {
        match self {
            Root::CurrentUser => HKEY_CURRENT_USER,
            Root::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Root::CurrentUser => "HKEY_CURRENT_USER",
            Root::LocalMachine => "HKEY_LOCAL_MACHINE",
        }
    }
}

fn check(code: WIN32_ERROR) -> Result<()> {
    code.ok().map_err(Error::from)
}

impl Key {
    fn open_with(root: Root, path: &str, access: REG_SAM_FLAGS) -> Option<Self> {
        let mut handle = HKEY::default();
        unsafe { RegOpenKeyExW(root.handle(), &HSTRING::from(path), None, access, &mut handle).ok().ok()? };
        Some(Self { handle, path: format!("{}\\{path}", root.name()) })
    }

    pub fn open(root: Root, path: &str) -> Option<Self> {
        Self::open_with(root, path, KEY_READ)
    }

    pub fn create(root: Root, path: &str) -> Result<Self> {
        let mut handle = HKEY::default();
        unsafe {
            check(RegCreateKeyExW(
                root.handle(),
                &HSTRING::from(path),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut handle,
                None,
            ))?;
        }
        Ok(Self { handle, path: format!("{}\\{path}", root.name()) })
    }

    fn query(&self, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        let name = HSTRING::from(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        unsafe {
            RegQueryValueExW(self.handle, &name, None, Some(&mut kind), None, Some(&mut size)).ok().ok()?;
            loop {
                let mut data = vec![0u8; size as usize];
                match RegQueryValueExW(self.handle, &name, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut size)) {
                    ERROR_MORE_DATA => continue,
                    code => {
                        code.ok().ok()?;
                        data.truncate(size as usize);
                        return Some((kind, data));
                    }
                }
            }
        }
    }

    pub fn exists(&self, name: &str) -> bool {
        self.query(name).is_some()
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let (kind, data) = self.query(name)?;
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return None;
        }
        let wide: Vec<u16> = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        let end = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
        Some(String::from_utf16_lossy(&wide[..end]))
    }

    pub fn get_dword(&self, name: &str) -> Option<u32> {
        let (kind, data) = self.query(name)?;
        (kind == REG_DWORD).then(|| u32::from_le_bytes(data.try_into().unwrap_or_default()))
    }

    pub fn set_string(&self, name: &str, value: &str) -> Result<()> {
        let data: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        unsafe { check(RegSetValueExW(self.handle, &HSTRING::from(name), None, REG_SZ, Some(&data))) }
    }

    pub fn set_dword(&self, name: &str, value: u32) -> Result<()> {
        unsafe { check(RegSetValueExW(self.handle, &HSTRING::from(name), None, REG_DWORD, Some(&value.to_le_bytes()))) }
    }

    pub fn delete_value(&self, name: &str) -> Result<()> {
        unsafe { check(RegDeleteValueW(self.handle, &HSTRING::from(name))) }
    }

    /// Writes a value; without permission to do so the app cannot go on, so it says why and exits
    pub fn set_string_safe(&self, name: &str, value: &str) -> Result<()> {
        logger::write_line("RegistryKeyEx::SetValueSafe", format!("Writing '{value}' to {}\\{name}", self.path));
        exit_if_unauthorised(self.set_string(name, value))
    }

    pub fn set_dword_safe(&self, name: &str, value: u32) -> Result<()> {
        logger::write_line("RegistryKeyEx::SetValueSafe", format!("Writing '{value}' to {}\\{name}", self.path));
        exit_if_unauthorised(self.set_dword(name, value))
    }

    pub fn delete_value_safe(&self, name: &str) -> Result<()> {
        logger::write_line("RegistryKeyEx::DeleteValueSafe", format!("Deleting {}\\{name}", self.path));
        exit_if_unauthorised(self.delete_value(name))
    }
}

fn exit_if_unauthorised(result: Result<()>) -> Result<()> {
    if let Err(e) = &result
        && e.kind == Kind::UnauthorizedAccess
    {
        frontend::show_message_box(&tr(S::Dialog_RegistryWriteError), frontend::Image::Error, frontend::Buttons::Ok);
        app::terminate(ErrorCode::InstallFailure);
    }
    result
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.handle);
        }
    }
}

/// Deletes a key under HKCU together with everything in it
pub fn delete_tree(path: &str) -> Result<()> {
    unsafe { check(RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path))) }
}

pub fn delete_tree_if_exists(path: &str) -> Result<()> {
    match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path)) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => check(code),
    }
}
