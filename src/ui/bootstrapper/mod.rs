//! The windows that show how launching Roblox is going, in several styles.

mod byfron;
pub mod custom;
mod drawn;
mod fluent;
mod native;
mod timeline;
mod vista;

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use super::{
    image::{Image, Picture},
    platform,
    window::TaskbarProgress,
};
use crate::{
    app::SETTINGS,
    assets,
    enums::{BootstrapperIcon, BootstrapperStyle},
    error::Error,
    logger,
};

/// Progress is given in parts of this
pub const PROGRESS_MAXIMUM: i32 = 10000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProgressStyle {
    Continuous,
    Marquee,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskbarState {
    Normal,
    Indeterminate,
    Error,
}

/// Everything a dialog shows
#[derive(Clone, Debug)]
pub struct State {
    /// All messages so far, the last one is the current one
    pub messages: Vec<String>,
    pub style: ProgressStyle,
    pub value: i32,
    /// Between 0 and 1
    pub fraction: f64,
    pub taskbar: TaskbarState,
    pub cancel_enabled: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            messages: Vec::new(),
            style: ProgressStyle::Marquee,
            value: 0,
            fraction: 0.0,
            taskbar: TaskbarState::Indeterminate,
            cancel_enabled: false,
        }
    }
}

impl State {
    pub fn message(&self) -> &str {
        self.messages.last().map_or("Please wait...", String::as_str)
    }

    pub fn is_marquee(&self) -> bool {
        self.style == ProgressStyle::Marquee
    }

    pub fn taskbar_progress(&self) -> TaskbarProgress {
        match self.taskbar {
            TaskbarState::Normal => TaskbarProgress::Normal(self.fraction),
            TaskbarState::Indeterminate => TaskbarProgress::Indeterminate,
            TaskbarState::Error => TaskbarProgress::Error,
        }
    }
}

/// One of the styles. All of this happens in the thread of the interface.
trait View {
    fn update(&self, state: &State);
    /// Closes it without cancelling the launch
    fn close(&self);
    /// Shows it and waits until it is closed
    fn show(&self);
}

/// What happens when the user closes the dialog or presses its button
type CancelHandler = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

thread_local! {
    static VIEWS: RefCell<HashMap<u64, Rc<dyn View>>> = RefCell::default();
}

/// Lets other threads change a dialog
pub struct DialogHandle {
    id: u64,
    state: Mutex<State>,
    update_planned: AtomicBool,
}

impl DialogHandle {
    fn new() -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Arc::new(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            state: Mutex::default(),
            update_planned: AtomicBool::new(false),
        })
    }

    fn change(self: &Arc<Self>, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
        // several changes in a row are shown at once
        if !self.update_planned.swap(true, Ordering::SeqCst) {
            let this = self.clone();
            platform::post(move || {
                this.update_planned.store(false, Ordering::SeqCst);
                this.apply();
            });
        }
    }

    fn apply(&self) {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let view = VIEWS.with_borrow(|v| v.get(&self.id).cloned());
        if let Some(view) = view {
            view.update(&state);
        }
    }

    pub fn set_message(self: &Arc<Self>, message: &str) {
        self.change(|s| s.messages.push(message.to_owned()));
    }

    pub fn set_progress(self: &Arc<Self>, value: i32, fraction: f64) {
        self.change(|s| (s.value, s.fraction) = (value, fraction));
    }

    pub fn set_progress_style(self: &Arc<Self>, style: ProgressStyle) {
        self.change(|s| s.style = style);
    }

    pub fn set_taskbar_state(self: &Arc<Self>, state: TaskbarState) {
        self.change(|s| s.taskbar = state);
    }

    pub fn set_cancel_enabled(self: &Arc<Self>, enabled: bool) {
        self.change(|s| s.cancel_enabled = enabled);
    }

    pub fn show_error_in_taskbar(self: &Arc<Self>) {
        self.change(|s| s.taskbar = TaskbarState::Error);
    }

    pub fn close(self: &Arc<Self>) {
        let id = self.id;
        platform::post(move || {
            let view = VIEWS.with_borrow_mut(|v| v.remove(&id));
            if let Some(view) = view {
                view.close();
            }
        });
    }
}

/// A dialog, as seen by the thread of the interface
pub struct Dialog {
    handle: Arc<DialogHandle>,
    view: Rc<dyn View>,
    on_cancel: CancelHandler,
}

impl Dialog {
    pub fn handle(&self) -> Arc<DialogHandle> {
        self.handle.clone()
    }

    pub fn set_cancel_handler(&self, handler: impl Fn() + 'static) {
        *self.on_cancel.borrow_mut() = Some(Rc::new(handler));
    }

    /// Waits until it is closed
    pub fn show(&self) {
        self.handle.apply();
        self.view.show();
        VIEWS.with_borrow_mut(|v| v.remove(&self.handle.id));
    }
}

pub fn create(style: BootstrapperStyle) -> Dialog {
    let on_cancel = CancelHandler::default();
    let cancel = on_cancel.clone();
    let view: Rc<dyn View> = match style {
        BootstrapperStyle::VistaDialog => Rc::new(vista::Vista::new(cancel)),
        BootstrapperStyle::LegacyDialog2008 => Rc::new(native::Native::new(native::Kind::Legacy2008, cancel)),
        BootstrapperStyle::LegacyDialog2011 => Rc::new(native::Native::new(native::Kind::Legacy2011, cancel)),
        BootstrapperStyle::ProgressDialog => Rc::new(native::Native::new(native::Kind::Progress, cancel)),
        BootstrapperStyle::ClassicFluentDialog => Rc::new(fluent::classic(cancel)),
        BootstrapperStyle::ByfronDialog => Rc::new(byfron::byfron(cancel)),
        BootstrapperStyle::FluentDialog => Rc::new(fluent::fluent(false, cancel)),
        BootstrapperStyle::FluentAeroDialog => Rc::new(fluent::fluent(true, cancel)),
        BootstrapperStyle::CustomDialog => match custom::chosen(cancel.clone()) {
            Some(dialog) => Rc::new(dialog),
            None => Rc::new(fluent::fluent(false, cancel)),
        },
        BootstrapperStyle::TimelineDialog => Rc::new(timeline::Timeline::new(cancel)),
    };
    dialog(view, on_cancel)
}

/// A theme that is not saved yet
pub fn create_custom(theme: &str, xml: &str) -> crate::error::Result<Dialog> {
    let on_cancel = CancelHandler::default();
    let view = custom::create(theme, xml, on_cancel.clone())?;
    Ok(dialog(Rc::new(view), on_cancel))
}

fn dialog(view: Rc<dyn View>, on_cancel: CancelHandler) -> Dialog {
    let handle = DialogHandle::new();
    VIEWS.with_borrow_mut(|v| v.insert(handle.id, view.clone()));
    Dialog { handle, view, on_cancel }
}

fn run_handler(handler: &CancelHandler) {
    let handler = handler.borrow().clone();
    if let Some(handler) = handler {
        handler();
    }
}

/// The icon chosen in the settings
pub fn icon() -> Image {
    let (icon, custom) = SETTINGS.with(|s| (s.bootstrapper_icon, s.bootstrapper_icon_custom_location.clone()));
    load_icon(icon, &custom)
}

pub fn load_icon(icon: BootstrapperIcon, custom_location: &str) -> Image {
    const LOG_IDENT: &str = "BootstrapperIconEx::GetIcon";

    let built_in = |name: &str| {
        let data = assets::ICONS.iter().find(|i| i.0 == name).map_or(assets::ICON_BLOXSTRAP, |i| i.1);
        Picture::load(data).unwrap_or_else(|e| panic!("{name} is damaged: {e}"))
    };

    let name = match icon {
        BootstrapperIcon::IconBloxstrap => "IconCarbonStrap.ico",
        BootstrapperIcon::Icon2008 => "Icon2008.ico",
        BootstrapperIcon::Icon2011 => "Icon2011.ico",
        BootstrapperIcon::IconEarly2015 => "IconEarly2015.ico",
        BootstrapperIcon::IconLate2015 => "IconLate2015.ico",
        BootstrapperIcon::Icon2017 => "Icon2017.ico",
        BootstrapperIcon::Icon2019 => "Icon2019.ico",
        BootstrapperIcon::Icon2022 => "Icon2022.ico",
        BootstrapperIcon::IconCustom => {
            if custom_location.is_empty() {
                logger::write_line(LOG_IDENT, "Warning: custom icon is not set.");
            } else {
                match Picture::load_file(custom_location.as_ref()) {
                    Ok(icon) => return icon,
                    Err(e) => {
                        logger::write_line(LOG_IDENT, "Failed to load custom icon!");
                        logger::write_exception(LOG_IDENT, &Error::from(e));
                    }
                }
            }
            "IconCarbonStrap.ico"
        }
    };
    built_in(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{geometry::size, shots};

    #[test]
    fn drawn_styles_pages() {
        platform::initialize();
        let state = State {
            messages: vec!["Upgrading Roblox...".to_owned()],
            style: ProgressStyle::Continuous,
            value: 4200,
            fraction: 0.42,
            cancel_enabled: true,
            ..Default::default()
        };
        let cancel = CancelHandler::default;
        for (name, dialog, area) in [
            ("fluent", fluent::fluent(false, cancel()), size(500.0, 280.0)),
            ("aero", fluent::fluent(true, cancel()), size(500.0, 280.0)),
            ("classic", fluent::classic(cancel()), size(420.0, 190.0)),
            ("byfron", byfron::byfron(cancel()), size(600.0, 400.0)),
        ] {
            dialog.update(&state);
            shots::draw(&format!("style_{name}"), &dialog.window, area);
        }
    }

    /// Styles that Windows draws, which can only be seen on the screen
    #[test]
    #[ignore = "opens windows on the screen"]
    fn real_windows() {
        use std::{path::Path, time::Duration};
        use windows::{
            Win32::{
                Foundation::{HWND, LPARAM, RECT},
                System::{
                    ApplicationInstallationAndServicing::{ACTCTXW, ActivateActCtx, CreateActCtxW},
                    Threading::GetCurrentThreadId,
                },
                UI::WindowsAndMessaging::{EnumThreadWindows, GetWindowRect, IsWindowVisible},
            },
            core::{BOOL, HSTRING, PCWSTR},
        };

        unsafe extern "system" fn find(hwnd: HWND, found: LPARAM) -> BOOL {
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    *(found.0 as *mut HWND) = hwnd;
                    return false.into();
                }
            }
            true.into()
        }

        // tests do not have the manifest of the app, which chooses the version of the controls
        let manifest = HSTRING::from(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.manifest"));
        unsafe {
            let context = ACTCTXW { cbSize: size_of::<ACTCTXW>() as u32, lpSource: PCWSTR(manifest.as_ptr()), ..Default::default() };
            let mut cookie = 0;
            ActivateActCtx(Some(CreateActCtxW(&context).unwrap()), &mut cookie).unwrap();
        }
        platform::initialize();
        let folder = std::env::var("CARBONSTRAP_SHOTS").expect("CARBONSTRAP_SHOTS is not set");
        for style in [
            BootstrapperStyle::VistaDialog,
            BootstrapperStyle::LegacyDialog2008,
            BootstrapperStyle::LegacyDialog2011,
            BootstrapperStyle::ProgressDialog,
            BootstrapperStyle::FluentAeroDialog,
        ] {
            let dialog = create(style);
            let handle = dialog.handle();
            handle.set_message("Upgrading Roblox...");
            handle.set_progress_style(ProgressStyle::Continuous);
            handle.set_progress(4200, 0.42);
            handle.set_cancel_enabled(true);
            let seen = Rc::new(std::cell::Cell::new(false));
            let (path, flag) = (Path::new(&folder).join(format!("real_{style:?}.png")), seen.clone());
            platform::set_timeout(Duration::from_millis(900), move || {
                let (mut hwnd, mut area) = (HWND::default(), RECT::default());
                unsafe {
                    let _ = EnumThreadWindows(GetCurrentThreadId(), Some(find), LPARAM(&raw mut hwnd as isize));
                    if GetWindowRect(hwnd, &mut area).is_ok() {
                        let size = ((area.right - area.left) as u32, (area.bottom - area.top) as u32);
                        crate::ui::window::capture_handle(hwnd, size, &path);
                        flag.set(true);
                    }
                }
                handle.close();
            });
            dialog.show();
            assert!(seen.get(), "{style:?} was not shown");
        }
    }
}
