//! The style that is a task dialog of Windows.

use std::{
    cell::{Cell, RefCell},
};

use windows::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::{BOOL, HRESULT, HSTRING, PCWSTR, s, w},
};

use super::{CancelHandler, PROGRESS_MAXIMUM, State, View, icon, run_handler};
use crate::{
    app::SETTINGS,
    i18n, logger,
    ui::{
        element::scale,
        platform,
        window::{TaskbarButton, active_window},
    },
};

type TaskDialogIndirect =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

#[derive(Default)]
pub struct Vista {
    hwnd: Cell<HWND>,
    state: RefCell<State>,
    is_marquee: Cell<Option<bool>>,
    closing: Cell<bool>,
    taskbar: TaskbarButton,
    on_cancel: CancelHandler,
}

impl Vista {
    pub fn new(on_cancel: CancelHandler) -> Self {
        Self { on_cancel, ..Default::default() }
    }

    fn send(&self, message: TASKDIALOG_MESSAGES, wparam: usize, lparam: isize) {
        unsafe {
            SendMessageW(self.hwnd.get(), message.0 as u32, Some(WPARAM(wparam)), Some(LPARAM(lparam)));
        }
    }

    fn enable_cancel(&self, on: bool) {
        self.send(TDM_ENABLE_BUTTON, IDCANCEL.0 as usize, on.into());
    }

    fn apply(&self) {
        if self.hwnd.get().is_invalid() {
            return;
        }
        let state = self.state.borrow().clone();
        let message = HSTRING::from(state.message());
        self.send(TDM_SET_ELEMENT_TEXT, TDE_MAIN_INSTRUCTION.0 as usize, message.as_ptr() as isize);

        let marquee = state.is_marquee();
        if self.is_marquee.replace(Some(marquee)) != Some(marquee) {
            self.send(TDM_SET_MARQUEE_PROGRESS_BAR, marquee.into(), 0);
            if marquee {
                self.send(TDM_SET_PROGRESS_BAR_MARQUEE, 1, 0);
            } else {
                self.send(TDM_SET_PROGRESS_BAR_RANGE, 0, (PROGRESS_MAXIMUM as isize) << 16);
            }
        }
        if !marquee {
            self.send(TDM_SET_PROGRESS_BAR_POS, state.value.clamp(0, PROGRESS_MAXIMUM) as usize, 0);
        }
        self.enable_cancel(state.cancel_enabled);
        self.taskbar.set(self.hwnd.get(), state.taskbar_progress());
    }
}

unsafe extern "system" fn callback(hwnd: HWND, event: TASKDIALOG_NOTIFICATIONS, _: WPARAM, _: LPARAM, data: isize) -> HRESULT {
    // the dialog is only shown while it is borrowed
    let this = unsafe { &*(data as *const Vista) };
    platform::guard(|| match event {
        TDN_CREATED => {
            this.hwnd.set(hwnd);
            this.apply();
            if this.closing.get() {
                this.close();
            }
        }
        TDN_BUTTON_CLICKED if !this.closing.replace(true) => run_handler(&this.on_cancel),
        TDN_DESTROYED => this.hwnd.set(HWND::default()),
        _ => {}
    });
    S_OK
}

impl View for Vista {
    fn update(&self, state: &State) {
        *self.state.borrow_mut() = state.clone();
        self.apply();
    }

    fn close(&self) {
        self.closing.set(true);
        if !self.hwnd.get().is_invalid() {
            self.enable_cancel(true);
            self.send(TDM_CLICK_BUTTON, IDCANCEL.0 as usize, 0);
        }
    }

    fn show(&self) {
        const LOG_IDENT: &str = "VistaDialog::Show";

        if self.closing.get() {
            return;
        }
        // the older version of the library, which programs without a manifest get, does not have it
        let function = unsafe { LoadLibraryW(w!("comctl32.dll")).ok().and_then(|m| GetProcAddress(m, s!("TaskDialogIndirect"))) };
        let Some(function) = function else {
            logger::write_line(LOG_IDENT, "Task dialogs are not available");
            return;
        };
        let show: TaskDialogIndirect = unsafe { std::mem::transmute(function) };

        let title = HSTRING::from(SETTINGS.with(|s| s.bootstrapper_title.clone()));
        let message = HSTRING::from(self.state.borrow().message());
        let picture = icon().to_icon((32.0 * scale()).round() as u32);
        let mut flags = TDF_SHOW_MARQUEE_PROGRESS_BAR;
        if picture.is_some() {
            flags |= TDF_USE_HICON_MAIN;
        }
        if i18n::right_to_left() {
            flags |= TDF_RTL_LAYOUT;
        }
        let config = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            hwndParent: active_window().unwrap_or_default(),
            dwFlags: flags,
            dwCommonButtons: TDCBF_CANCEL_BUTTON,
            pszWindowTitle: PCWSTR(title.as_ptr()),
            Anonymous1: TASKDIALOGCONFIG_0 { hMainIcon: picture.unwrap_or_default() },
            pszMainInstruction: PCWSTR(message.as_ptr()),
            pfCallback: Some(callback),
            lpCallbackData: std::ptr::from_ref(self) as isize,
            ..Default::default()
        };
        self.is_marquee.set(None);
        let result = unsafe { show(&config, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
        if let Err(e) = result.ok() {
            logger::write_exception(LOG_IDENT, &e.into());
        }
        self.hwnd.set(HWND::default());
    }
}
