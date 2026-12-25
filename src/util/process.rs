//! Finding, starting and closing processes.

use std::{path::Path};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
            Threading::{
                GetProcessId, INFINITE, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
            },
        },
        UI::{
            Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::{
                EnumWindows, GW_OWNER, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SW_HIDE, SW_SHOWNORMAL,
                WM_CLOSE,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR, w},
};

use crate::error::{Error, Kind, Result};

pub struct ProcessInfo {
    pub id: u32,
    /// Executable name without `.exe`
    pub name: String,
}

pub struct Process {
    handle: HANDLE,
    pub id: u32,
}

unsafe impl Send for Process {}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

pub fn list() -> Vec<ProcessInfo> {
    let mut processes = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return processes };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            let name = if name.to_lowercase().ends_with(".exe") { name[..name.len() - 4].to_owned() } else { name };
            processes.push(ProcessInfo { id: entry.th32ProcessID, name });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    processes
}

pub fn by_name(name: &str) -> Vec<ProcessInfo> {
    let mut processes = list();
    processes.retain(|p| p.name.eq_ignore_ascii_case(name));
    processes
}

pub fn exists(id: u32) -> bool {
    list().iter().any(|p| p.id == id)
}

impl Process {
    fn open_with(id: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Self> {
        match unsafe { OpenProcess(access, false, id) } {
            Ok(handle) => Ok(Self { handle, id }),
            Err(e) if exists(id) => Err(e.into()),
            Err(_) => Err(Error::new(Kind::Application, format!("Process with an Id of {id} is not running."))),
        }
    }

    pub fn open(id: u32) -> Result<Self> {
        Self::open_with(id, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)
    }

    pub fn has_exited(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0 }
    }

    pub fn wait(&self) {
        unsafe {
            WaitForSingleObject(self.handle, INFINITE);
        }
    }

    #[cfg(test)]
    fn wait_timeout(&self, timeout: std::time::Duration) -> bool {
        unsafe { WaitForSingleObject(self.handle, timeout.as_millis() as u32) == WAIT_OBJECT_0 }
    }

    #[cfg(test)]
    fn exit_code(&self) -> Option<u32> {
        let mut code = 0;
        unsafe { windows::Win32::System::Threading::GetExitCodeProcess(self.handle, &mut code).ok()? };
        Some(code)
    }
}

pub fn kill(id: u32) -> Result<()> {
    let process = Process::open_with(id, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)?;
    unsafe {
        if let Err(e) = TerminateProcess(process.handle, u32::MAX) {
            // it may have exited by itself in the meantime
            if !process.has_exited() {
                return Err(e.into());
            }
        }
    }
    Ok(())
}

/// The first visible window without an owner
pub fn main_window(id: u32) -> Option<HWND> {
    struct Search {
        id: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, param: LPARAM) -> BOOL {
        unsafe {
            let search = &mut *(param.0 as *mut Search);
            let mut owner_process = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut owner_process));
            let has_owner = GetWindow(hwnd, GW_OWNER).is_ok_and(|w| !w.is_invalid());
            if owner_process == search.id && !has_owner && IsWindowVisible(hwnd).as_bool() {
                search.found = Some(hwnd);
                return false.into();
            }
            true.into()
        }
    }

    let mut search = Search { id, found: None };
    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM(&mut search as *mut _ as isize));
    }
    search.found
}

pub fn window_title(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Asks a process to close, as if its main window was closed by hand
pub fn close_main_window(id: u32) -> bool {
    match main_window(id) {
        Some(hwnd) => unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok() },
        None => false,
    }
}

#[derive(Default)]
pub struct Start<'a> {
    pub file: &'a str,
    pub arguments: &'a str,
    pub working_directory: Option<&'a Path>,
    pub hidden: bool,
    /// Ask for administrator rights
    pub elevate: bool,
}

/// Starts through the shell, which can elevate and also opens documents.
///
/// Returns nothing if an already running process took over the request.
pub fn start(options: Start) -> Result<Option<Process>> {
    unsafe {
        let file = HSTRING::from(options.file);
        let arguments = HSTRING::from(options.arguments);
        let directory = options.working_directory.map(HSTRING::from);

        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
            lpVerb: if options.elevate { w!("runas") } else { PCWSTR::null() },
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(arguments.as_ptr()),
            lpDirectory: directory.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            nShow: if options.hidden { SW_HIDE.0 } else { SW_SHOWNORMAL.0 },
            ..Default::default()
        };

        if let Err(e) = ShellExecuteExW(&mut info) {
            let mut error = Error::from(e);
            error.kind = Kind::Win32;
            return Err(error);
        }

        if info.hProcess.is_invalid() {
            return Ok(None);
        }
        Ok(Some(Process { handle: info.hProcess, id: GetProcessId(info.hProcess) }))
    }
}

/// Starts an executable directly, passing the command line exactly as given
pub fn spawn(file: &Path, arguments: &str, working_directory: Option<&Path>) -> Result<Process> {
    use windows::Win32::System::Threading::{CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW};

    let mut command: Vec<u16> = format!("\"{}\" {arguments}", file.display()).encode_utf16().chain([0]).collect();
    let directory = working_directory.map(HSTRING::from);

    unsafe {
        let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut info = PROCESS_INFORMATION::default();
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT,
            None,
            directory.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            &startup,
            &mut info,
        )
        .map_err(|e| {
            let mut error = Error::from(e);
            error.kind = Kind::Win32;
            error
        })?;
        let _ = CloseHandle(info.hThread);
        Ok(Process { handle: info.hProcess, id: info.dwProcessId })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_ends_processes() {
        let me = std::process::id();
        assert!(exists(me));
        assert!(Process::open(0xFFFF_FFF0).is_err());

        let cmd = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32\\cmd.exe");
        let child = spawn(&cmd, "/c exit 7", None).unwrap();
        child.wait();
        assert_eq!(child.exit_code(), Some(7));

        let ping = cmd.with_file_name("PING.EXE");
        let child = spawn(&ping, "-n 30 127.0.0.1", None).unwrap();
        assert!(!child.has_exited());
        kill(child.id).unwrap();
        assert!(child.wait_timeout(std::time::Duration::from_secs(5)));
    }
}
