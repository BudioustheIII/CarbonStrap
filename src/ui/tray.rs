//! The icon next to the clock while Roblox is running.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NONE, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, GetCursorPos, HICON, RegisterClassW, RegisterWindowMessageW,
                SetForegroundWindow, WM_APP, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    },
    core::w,
};

use super::{
    controls::{menu::{Entry, MenuItem, menu}, *},
    dialogs::{server_history, server_information},
    element::*,
    image::Picture,
    platform,
    text::Symbol,
    theme::Res,
    window::Window,
};
use crate::{
    activity::{Activity, ActivityEvent},
    app::{PROJECT_NAME, SETTINGS, VERSION},
    enums::ServerType,
    fmt,
    frontend::{self, Answer, BalloonIcon, Buttons},
    i18n::{keys as S, tr},
    logger, util,
    watcher::Watcher,
};

const MESSAGE: u32 = WM_APP + 1;

struct Tray {
    hwnd: HWND,
    icon: Option<HICON>,
    watcher: Arc<Watcher>,
    log_open: Cell<bool>,
    /// The server the player is on
    server: RefCell<Option<Activity>>,
    presence_visible: Cell<bool>,
    alert_action: RefCell<Option<Rc<dyn Fn()>>>,
    alert_timer: Cell<Option<usize>>,
    information: RefCell<Option<Rc<Window>>>,
    history: RefCell<Option<Rc<Window>>>,
}

thread_local! {
    static TRAY: RefCell<Option<Rc<Tray>>> = const { RefCell::new(None) };
}

fn current() -> Option<Rc<Tray>> {
    TRAY.with_borrow(|t| t.clone())
}

fn copy_text(text: &str, target: &mut [u16]) {
    let mut length = 0;
    for c in text.chars() {
        if length + c.len_utf16() >= target.len() {
            break;
        }
        length += c.encode_utf16(&mut target[length..]).len();
    }
    target[length..].fill(0);
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let handled = platform::guard(|| {
        static CREATED: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
        if message == *CREATED {
            // Explorer has been restarted and knows nothing about the icon
            if let Some(tray) = current() {
                tray.add();
            }
            return true;
        }
        if message != MESSAGE {
            return false;
        }
        let Some(tray) = current() else { return true };
        match lparam.0 as u32 {
            WM_RBUTTONUP => tray.open_menu(),
            NIN_BALLOONUSERCLICK => {
                let action = tray.alert_action.borrow_mut().take();
                if let Some(action) = action {
                    action();
                }
            }
            _ => {}
        }
        true
    });
    if handled == Some(true) { LRESULT(0) } else { unsafe { DefWindowProcW(hwnd, message, wparam, lparam) } }
}

impl Tray {
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.hwnd, uID: 1, ..Default::default() }
    }

    fn add(&self) {
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = MESSAGE;
        data.hIcon = self.icon.unwrap_or_default();
        copy_text(PROJECT_NAME, &mut data.szTip);
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                logger::write_line("NotifyIconWrapper::NotifyIconWrapper", "Could not add the notification area icon");
            }
        }
    }

    fn alert(&self, title: &str, message: &str, icon: BalloonIcon, seconds: u32, action: Option<Rc<dyn Fn()>>) {
        const LOG_IDENT: &str = "NotifyIconWrapper::ShowAlert";
        logger::write_line(LOG_IDENT, format!("Showing alert for {seconds} seconds (clickHandler={})", action.is_some()));
        logger::write_line(LOG_IDENT, format!("{title}: {}", message.replace('\n', "\\n")));

        let mut data = self.data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = if icon == BalloonIcon::Warning { NIIF_WARNING } else { NIIF_NONE };
        copy_text(title, &mut data.szInfoTitle);
        copy_text(message, &mut data.szInfo);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }

        // only the latest alert can be clicked, and not forever
        *self.alert_action.borrow_mut() = action;
        if let Some(timer) = self.alert_timer.take() {
            platform::cancel_timer(timer);
        }
        self.alert_timer.set(Some(platform::set_timeout(Duration::from_secs(seconds.into()), || {
            if let Some(tray) = current() {
                tray.alert_timer.set(None);
                tray.alert_action.borrow_mut().take();
            }
        })));
    }

    fn entries(self: &Rc<Self>) -> Vec<Entry> {
        let server = self.server.borrow().clone();
        let tracker = self.watcher.activity_watcher.clone();
        let action = |run: fn(&Rc<Tray>)| {
            let tray = self.clone();
            move || run(&tray)
        };

        let mut about = MenuItem::new("", || {}).enabled(false);
        about.label = row()
            .child(image(Picture::load(crate::assets::APP_ICON).ok()).width(20).height(20))
            .child(text(format!("{PROJECT_NAME} v{VERSION}")).margin((6, 0, 0, 0)).vertical(Place::Center).foreground(Res::TextFillColorSecondary));

        let is_public = server.as_ref().is_some_and(|s| s.with(|d| d.server_type == ServerType::Public));
        vec![
            Entry::Item(about),
            Entry::Separator,
            Entry::Item(
                MenuItem::new(tr(S::Common_DiscordRichPresence), action(|t| {
                    let visible = !t.presence_visible.get();
                    t.presence_visible.set(visible);
                    if let Some(presence) = &t.watcher.rich_presence {
                        presence.set_visibility(visible);
                    }
                }))
                .checked(self.presence_visible.get())
                .visible(self.watcher.rich_presence.is_some()),
            ),
            Entry::Item(
                MenuItem::new(tr(S::ContextMenu_CopyDeeplinkInvite), action(|t| {
                    let link = t.server.borrow().as_ref().map(|s| s.with(|d| d.invite_deeplink(true)));
                    if let Some(Err(e)) = link.map(|l| util::set_clipboard_text(&l)) {
                        logger::write_exception("MenuContainer::InviteDeeplink", &e);
                    }
                }))
                .icon(Symbol::CLIPBOARD_LINK24)
                .visible(is_public),
            ),
            Entry::Item(
                MenuItem::new(tr(S::ContextMenu_ServerInformation_Title), action(|t| t.show_information()))
                    .icon(Symbol::INFO28)
                    .visible(server.is_some()),
            ),
            Entry::Item(
                MenuItem::new(tr(S::ContextMenu_GameHistory_Title), action(|t| t.show_history()))
                    .icon(Symbol::HISTORY24)
                    .visible(tracker.is_some() && !SETTINGS.with(|s| s.use_disable_app_patch)),
            ),
            Entry::Item(
                MenuItem::new(tr(S::ContextMenu_CloseRoblox), action(|t| {
                    let answer =
                        frontend::show_message_box(&tr(S::ContextMenu_CloseRobloxMessage), frontend::Image::Warning, Buttons::YesNo);
                    if answer == Answer::Yes {
                        t.watcher.kill_roblox_process();
                    }
                }))
                .icon(Symbol::WINDOW_HEADER_HORIZONTAL_OFF20),
            ),
            Entry::Item(
                MenuItem::new(tr(S::Common_OpenLogFile), action(|t| {
                    if let Some(tracker) = &t.watcher.activity_watcher {
                        util::shell_execute_logged(&tracker.log_location().to_string_lossy());
                    }
                }))
                .icon(Symbol::DOCUMENT_CATCH_UP20)
                .visible(self.log_open.get()),
            ),
        ]
    }

    fn open_menu(self: &Rc<Self>) {
        let mut at = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut at);
            // otherwise the menu would stay open after a click somewhere else
            let _ = SetForegroundWindow(self.hwnd);
        }
        let opened: Rc<RefCell<Option<Rc<Window>>>> = Rc::default();
        let target = opened.clone();
        let close: Rc<dyn Fn()> = Rc::new(move || {
            let window = target.borrow_mut().take();
            if let Some(window) = window {
                window.close();
            }
        });
        let (content, highlight) = menu(self.entries(), close.clone());
        let window = Window::open_menu_window(&content, (at.x, at.y));
        window.on_key(move |event| highlight.key(event, &*close));
        *opened.borrow_mut() = Some(window);
    }

    fn show_information(self: &Rc<Self>) {
        let open = self.information.borrow().clone();
        if let Some(window) = open {
            window.activate();
            return;
        }
        let Some(server) = self.server.borrow().clone() else { return };
        let window = server_information::build(&server);
        *self.information.borrow_mut() = Some(window.clone());
        let tray = self.clone();
        window.on_closed(move || _ = tray.information.borrow_mut().take());
        window.show();
        window.activate();
    }

    fn show_history(self: &Rc<Self>) {
        let open = self.history.borrow().clone();
        if let Some(window) = open {
            window.activate();
            return;
        }
        let Some(tracker) = &self.watcher.activity_watcher else { return };
        let window = server_history::build(tracker);
        *self.history.borrow_mut() = Some(window.clone());
        let tray = self.clone();
        window.on_closed(move || _ = tray.history.borrow_mut().take());
        window.show();
        window.activate();
    }

    fn joined(self: &Rc<Self>, server: Activity) {
        *self.server.borrow_mut() = Some(server.clone());
        if !SETTINGS.with(|s| s.show_server_details) {
            return;
        }
        let query = server.clone();
        platform::run_async(
            move || query.query_server_location().ok().flatten().filter(|l| !l.is_empty()),
            move |location| {
                let Some(tray) = current() else { return };
                let Some(location) = location else {
                    tray.alert(
                        &fmt!(S::Dialog_Connectivity_UnableToConnect, "ipinfo.io"),
                        &tr(S::ActivityWatcher_LocationQueryFailed),
                        BalloonIcon::None,
                        10,
                        None,
                    );
                    return;
                };
                let title = tr(match server.with(|d| d.server_type) {
                    ServerType::Public => S::ContextMenu_ServerInformation_Notification_Title_Public,
                    ServerType::Private => S::ContextMenu_ServerInformation_Notification_Title_Private,
                    ServerType::Reserved => S::ContextMenu_ServerInformation_Notification_Title_Reserved,
                });
                let action: Rc<dyn Fn()> = Rc::new(|| {
                    if let Some(tray) = current() {
                        tray.show_information();
                    }
                });
                let message = fmt!(S::ContextMenu_ServerInformation_Notification_Text, location);
                tray.alert(&title, &message, BalloonIcon::None, 10, Some(action));
            },
        );
    }

    fn left(&self) {
        self.server.borrow_mut().take();
        let window = self.information.borrow().clone();
        if let Some(window) = window {
            window.close();
        }
    }
}

pub fn create(watcher: Arc<Watcher>) {
    if cfg!(test) {
        return;
    }
    if let Some(tracker) = &watcher.activity_watcher {
        let source = Arc::downgrade(tracker);
        tracker.subscribe(move |event| match event {
            ActivityEvent::LogOpen => platform::post(|| {
                if let Some(tray) = current() {
                    tray.log_open.set(true);
                }
            }),
            ActivityEvent::GameJoin => {
                let Some(server) = source.upgrade().map(|s| s.data()) else { return };
                platform::post(move || {
                    if let Some(tray) = current() {
                        tray.joined(server);
                    }
                });
            }
            ActivityEvent::GameLeave => platform::post(|| {
                if let Some(tray) = current() {
                    tray.left();
                }
            }),
            _ => {}
        });
    }

    super::invoke(move || {
        logger::write_line("NotifyIconWrapper::NotifyIconWrapper", "Initializing notification area icon");
        let class = w!("CarbonStrapTray");
        let hwnd = unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: platform::instance(),
                lpszClassName: class,
                ..Default::default()
            });
            // a window for messages only would not hear about a new taskbar
            CreateWindowExW(WS_EX_TOOLWINDOW, class, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(platform::instance()), None)
        };
        let hwnd = match hwnd {
            Ok(hwnd) => hwnd,
            Err(e) => {
                logger::write_exception("NotifyIconWrapper::NotifyIconWrapper", &e.into());
                return;
            }
        };
        let tray = Rc::new(Tray {
            hwnd,
            icon: Picture::load(crate::assets::APP_ICON).ok().and_then(|p| p.to_icon((16.0 * scale()) as u32)),
            watcher,
            log_open: Cell::new(false),
            server: RefCell::default(),
            presence_visible: Cell::new(true),
            alert_action: RefCell::default(),
            alert_timer: Cell::new(None),
            information: RefCell::default(),
            history: RefCell::default(),
        });
        tray.add();
        TRAY.set(Some(tray));
    });
}

pub fn dispose() {
    if cfg!(test) {
        return;
    }
    super::invoke(|| {
        let Some(tray) = TRAY.take() else { return };
        logger::write_line("NotifyIconWrapper::Dispose", "Disposing NotifyIcon");
        let windows = [tray.information.borrow_mut().take(), tray.history.borrow_mut().take()];
        for window in windows.into_iter().flatten() {
            window.destroy();
        }
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray.data());
            let _ = DestroyWindow(tray.hwnd);
            if let Some(icon) = tray.icon {
                let _ = DestroyIcon(icon);
            }
        }
    });
}

pub fn show_balloon_tip(title: &str, message: &str, icon: BalloonIcon) {
    if let Some(tray) = current() {
        tray.alert(title, message, icon, 5, None);
        return;
    }
    // without an icon of our own there is one just for the message
    show_lone_balloon(title, message, icon);
}

fn show_lone_balloon(title: &str, message: &str, icon: BalloonIcon) {
    let hwnd = unsafe {
        CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(platform::instance()), None)
    };
    let Ok(hwnd) = hwnd else { return };
    let mut data = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 2, ..Default::default() };
    data.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
    data.hIcon = Picture::load(crate::assets::APP_ICON).ok().and_then(|p| p.to_icon((16.0 * scale()) as u32)).unwrap_or_default();
    data.dwInfoFlags = if icon == BalloonIcon::Warning { NIIF_WARNING } else { NIIF_NONE };
    copy_text(PROJECT_NAME, &mut data.szTip);
    copy_text(title, &mut data.szInfoTitle);
    copy_text(message, &mut data.szInfo);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &data);
    }
    platform::set_timeout(Duration::from_secs(10), move || unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        let _ = DestroyIcon(data.hIcon);
        let _ = DestroyWindow(hwnd);
    });
}
