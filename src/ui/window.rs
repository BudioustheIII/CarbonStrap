//! Windows, and how input reaches the elements in them.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct2D::{
                Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT},
                D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
                D2D1_DEVICE_CONTEXT_OPTIONS_NONE, ID2D1DeviceContext,
            },
            DirectComposition::{IDCompositionTarget, IDCompositionVisual},
            Dwm::*,
            Dxgi::{
                Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC},
                *,
            },
            Gdi::{InvalidateRect, MONITOR_DEFAULTTONEAREST, GetMonitorInfoW, MONITORINFO, MonitorFromPoint, MonitorFromWindow, ScreenToClient, ClientToScreen, ValidateRect},
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            LibraryLoader::{GetProcAddress, GetModuleHandleW},
        },
        UI::{
            Controls::{MARGINS, WM_MOUSELEAVE},
            Input::{
                Ime::{CFS_POINT, COMPOSITIONFORM, ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow},
                KeyboardAndMouse::*,
            },
            Shell::{ITaskbarList3, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPFLAG, TaskbarList},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, Result, s, w},
};

use super::{
    element::{Build, Button, Cursor, El, Element, Event, Modifiers, Panel, Visibility, Widget, scale},
    geometry::*,
    gfx::{Brush, Canvas, Device},
    image::Image,
    platform::{self, guard, instance},
    theme::{self, Palette, Res, argb},
};
use crate::i18n;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SizeTo {
    #[default]
    Fixed,
    Width,
    Height,
    Content,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Backdrop {
    #[default]
    None,
    Blur,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Start {
    #[default]
    Center,
    /// Left and top of the window
    At(f32, f32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Corner {
    Default,
    Square,
    Round,
    RoundSmall,
}

#[derive(Clone)]
pub struct Options {
    pub title: String,
    pub width: f32,
    pub height: f32,
    pub min: Size,
    pub max: Size,
    pub size_to: SizeTo,
    pub resizable: bool,
    pub backdrop: Backdrop,
    /// None is transparent
    pub background: Option<Brush>,
    pub start: Start,
    pub in_taskbar: bool,
    pub topmost: bool,
    pub corner: Corner,
    pub icon: Option<Image>,
    /// Colours that differ from those of the app
    pub palette: Option<Rc<Palette>>,
    pub border: Option<(Thickness, Brush)>,
    /// Keep Windows from drawing a frame and a shadow
    pub bare: bool,
    pub default_border: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            title: String::new(),
            width: 0.0,
            height: 0.0,
            min: Size::default(),
            max: INFINITE,
            size_to: SizeTo::Fixed,
            resizable: false,
            backdrop: Backdrop::None,
            background: Some(Brush::Res(Res::ApplicationBackgroundColor)),
            start: Start::Center,
            in_taskbar: true,
            topmost: false,
            corner: Corner::Round,
            icon: None,
            palette: None,
            border: None,
            bare: false,
            default_border: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TaskbarProgress {
    None,
    Indeterminate,
    Normal(f64),
    Error,
}

struct Surface {
    device: Rc<Device>,
    context: ID2D1DeviceContext,
    swap_chain: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    size: (u32, u32),
}

/// What happens to a click next to a popup
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dismiss {
    /// It only closes the popup
    Consume,
    PassOn,
}

type KeyHandler = Rc<dyn Fn(&Event) -> bool>;

pub struct Window {
    hwnd: Cell<HWND>,
    pub root: El,
    /// What the user of the window puts in it
    pub content: El,
    options: RefCell<Options>,
    surface: RefCell<Option<Surface>>,
    is_popup: bool,
    owner: RefCell<Weak<Window>>,
    popups: RefCell<Vec<(Rc<Window>, Dismiss)>>,
    /// Windows that cannot be used while this one is open
    disabled: RefCell<Vec<isize>>,
    modal: Cell<bool>,
    closed: Cell<bool>,
    frame_requested: Cell<bool>,

    hovered: RefCell<Vec<El>>,
    captured: RefCell<Option<El>>,
    focused: RefCell<Option<El>>,
    focus_visible: Cell<bool>,
    last_mouse: Cell<Point>,
    clicks: Cell<(u32, i32, i32, u32)>,
    high_surrogate: Cell<u16>,
    tooltip: RefCell<Option<(El, Rc<Window>)>>,
    /// The button that offers ways to arrange windows when the mouse is over it
    snap_button: RefCell<Weak<Element>>,
    default_button: RefCell<Weak<Element>>,
    cancel_button: RefCell<Weak<Element>>,

    on_closing: RefCell<Vec<Rc<dyn Fn() -> bool>>>,
    on_closed: RefCell<Vec<Box<dyn FnOnce()>>>,
    on_shown: RefCell<Vec<Box<dyn FnOnce()>>>,
    on_key: RefCell<Option<KeyHandler>>,
    on_state: RefCell<Vec<Rc<dyn Fn()>>>,
    taskbar: TaskbarButton,
    progress: Cell<Option<TaskbarProgress>>,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Rc<Window>>> = const { RefCell::new(Vec::new()) };
    static CREATING: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
    static CLASS: Cell<bool> = const { Cell::new(false) };
}

const FRAME_TIMER: usize = 1;
const TOOLTIP_TIMER: usize = 2;
const TOOLTIP_DELAY: u32 = 1000;
const WM_TASKBAR_READY: PCWSTR = w!("TaskbarButtonCreated");

fn windows_build() -> u32 {
    crate::app::os_version().2
}

/// Holds the background and border of a window
struct Frame;

impl Widget for Frame {
    fn measure(&self, el: &El, available: Size) -> Size {
        let inset = self.inset(el);
        super::element::measure_children(el, available.shrink(inset)).grow(inset)
    }

    fn arrange(&self, el: &El, size: Size) -> Size {
        let area = size.at(0.0, 0.0).shrink(self.inset(el));
        for child in el.children().iter() {
            child.measure(area.size());
            child.arrange(area);
        }
        size
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        let Some(window) = el.window() else {
            return;
        };
        let options = window.options.borrow();
        if let Some(background) = &options.background
            && !window.has_backdrop()
        {
            canvas.fill_brush(el.bounds(), Corners::default(), background);
        }
    }

    fn render_over(&self, el: &El, canvas: &mut Canvas) {
        let Some(window) = el.window() else {
            return;
        };
        if let Some((thickness, brush)) = window.border(canvas.palette.dark) {
            canvas.border_brush(el.bounds(), thickness, Corners::default(), &brush);
        }
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }
}

impl Frame {
    fn inset(&self, el: &El) -> Thickness {
        let Some(window) = el.window() else {
            return Thickness::default();
        };
        let border = window.border(true).map_or(Thickness::default(), |b| b.0);
        if window.is_maximized() { border + window.frame_overlap() } else { border }
    }
}

impl Window {
    pub fn new(options: Options) -> Rc<Self> {
        Self::create(options, false)
    }

    fn create(options: Options, is_popup: bool) -> Rc<Self> {
        let content = Element::new(Panel);
        let root = Element::new(Frame).child(&content);
        root.props.borrow_mut().rtl = Some(i18n::right_to_left());

        let window = Rc::new(Self {
            hwnd: Cell::new(HWND::default()),
            root,
            content,
            options: RefCell::new(options),
            surface: RefCell::new(None),
            is_popup,
            owner: RefCell::default(),
            popups: RefCell::default(),
            disabled: RefCell::default(),
            modal: Cell::new(false),
            closed: Cell::new(false),
            frame_requested: Cell::new(false),
            hovered: RefCell::default(),
            captured: RefCell::default(),
            focused: RefCell::default(),
            focus_visible: Cell::new(false),
            last_mouse: Cell::new(point(-1.0, -1.0)),
            clicks: Cell::default(),
            high_surrogate: Cell::new(0),
            tooltip: RefCell::default(),
            snap_button: RefCell::default(),
            default_button: RefCell::default(),
            cancel_button: RefCell::default(),
            on_closing: RefCell::default(),
            on_closed: RefCell::default(),
            on_shown: RefCell::default(),
            on_key: RefCell::default(),
            on_state: RefCell::default(),
            taskbar: TaskbarButton::default(),
            progress: Cell::default(),
        });
        window.root.set_window(&window);
        window
    }

    // settings

    pub fn hwnd(&self) -> HWND {
        self.hwnd.get()
    }

    pub fn change(self: &Rc<Self>, change: impl FnOnce(&mut Options)) {
        change(&mut self.options.borrow_mut());
        if self.is_open() {
            unsafe {
                let _ = SetWindowTextW(self.hwnd(), &HSTRING::from(&self.options.borrow().title));
            }
        }
        self.root.invalidate_layout();
    }

    pub fn on_closing(&self, handler: impl Fn() -> bool + 'static) {
        self.on_closing.borrow_mut().push(Rc::new(handler));
    }

    pub fn on_closed(&self, handler: impl FnOnce() + 'static) {
        self.on_closed.borrow_mut().push(Box::new(handler));
    }

    /// Runs once the window has appeared
    pub fn on_shown(&self, handler: impl FnOnce() + 'static) {
        self.on_shown.borrow_mut().push(Box::new(handler));
    }

    /// Sees keys before the element that has the focus
    pub fn on_key(&self, handler: impl Fn(&Event) -> bool + 'static) {
        *self.on_key.borrow_mut() = Some(Rc::new(handler));
    }

    /// Runs when the window is maximised or restored
    pub fn on_state(&self, handler: impl Fn() + 'static) {
        self.on_state.borrow_mut().push(Rc::new(handler));
    }

    pub fn set_snap_button(&self, el: &El) {
        *self.snap_button.borrow_mut() = Rc::downgrade(el);
    }

    /// Enter clicks this
    pub fn set_default(&self, el: &El) {
        *self.default_button.borrow_mut() = Rc::downgrade(el);
    }

    /// Escape clicks this
    pub fn set_cancel(&self, el: &El) {
        *self.cancel_button.borrow_mut() = Rc::downgrade(el);
    }

    pub fn palette(&self) -> Rc<Palette> {
        if let Some(palette) = &self.options.borrow().palette {
            return palette.clone();
        }
        // popups look like the window they belong to
        self.owner.borrow().upgrade().map_or_else(theme::current, |o| o.palette())
    }

    fn has_backdrop(&self) -> bool {
        match self.options.borrow().backdrop {
            Backdrop::None => false,
            Backdrop::Blur => true,
        }
    }

    fn border(&self, dark: bool) -> Option<(Thickness, Brush)> {
        let options = self.options.borrow();
        if let Some(border) = &options.border {
            return Some(border.clone());
        }
        if self.is_popup || options.bare {
            return None;
        }
        if cfg!(feature = "qa") {
            return Some((Thickness::all(4.0), Brush::Solid(argb(0xFFFF_0000))));
        }
        // Windows 11 draws one itself
        (options.default_border && windows_build() < 22000)
            .then(|| (Thickness::all(1.0), Brush::Solid(argb(if dark { 0xFF3A_3A3A } else { 0xFFC8_C8C8 }))))
    }

    /// Maximised windows are larger than the screen by this much
    fn frame_overlap(&self) -> Thickness {
        let options = self.options.borrow();
        if options.bare {
            return Thickness::default();
        }
        unsafe {
            let padding = GetSystemMetrics(SM_CXPADDEDBORDER);
            Thickness::from((
                (GetSystemMetrics(SM_CXFRAME) + padding) as f32 / scale(),
                (GetSystemMetrics(SM_CYFRAME) + padding) as f32 / scale(),
            ))
        }
    }

    pub fn is_open(&self) -> bool {
        !self.hwnd().is_invalid() && !self.closed.get()
    }

    pub fn is_closed(&self) -> bool {
        self.closed.get()
    }

    pub fn is_maximized(&self) -> bool {
        self.is_open() && unsafe { IsZoomed(self.hwnd()).as_bool() }
    }

    // showing

    fn styles(&self) -> (WINDOW_STYLE, WINDOW_EX_STYLE) {
        let options = self.options.borrow();
        let mut ex = WS_EX_NOREDIRECTIONBITMAP;
        if self.is_popup {
            ex |= WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            if !self.modal.get() {
                ex |= WS_EX_NOACTIVATE;
            }
            return (WS_POPUP, ex);
        }

        if options.topmost {
            ex |= WS_EX_TOPMOST;
        }
        ex |= if options.in_taskbar { WS_EX_APPWINDOW } else { WS_EX_TOOLWINDOW };
        let mut style = if options.bare { WS_POPUP } else { WS_OVERLAPPED | WS_CAPTION };
        // without a system menu Windows does not add its own buttons, but minimising has to work
        style |= WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        if options.bare {
            style |= WS_SYSMENU;
        }
        if options.resizable {
            style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
        }
        (style, ex)
    }

    fn create_handle(self: &Rc<Self>, parent: Option<HWND>) {
        let class = w!("CarbonStrapWindow");
        unsafe {
            if !CLASS.replace(true) {
                RegisterClassExW(&WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hIcon: LoadIconW(Some(instance()), PCWSTR(1 as *const u16)).unwrap_or_default(),
                    lpszClassName: class,
                    ..Default::default()
                });
            }

            let (style, ex) = self.styles();
            let title = HSTRING::from(&self.options.borrow().title);
            CREATING.set(Some(self.clone()));
            WINDOWS.with_borrow_mut(|w| w.push(self.clone()));
            let hwnd = CreateWindowExW(ex, class, &title, style, 0, 0, 100, 100, parent, None, Some(instance()), None);
            CREATING.set(None);
            let hwnd = hwnd.expect("the window could not be created");
            self.hwnd.set(hwnd);

            if !self.is_popup {
                self.apply_icon();
                self.apply_frame();
            }
        }
    }

    fn apply_icon(&self) {
        let options = self.options.borrow();
        let Some(icon) = &options.icon else {
            return;
        };
        unsafe {
            for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
                if let Some(handle) = icon.to_icon(GetSystemMetrics(metric).max(16) as u32) {
                    SendMessageW(self.hwnd(), WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(handle.0 as isize)));
                }
            }
        }
    }

    pub fn set_icon(&self, icon: Image) {
        self.options.borrow_mut().icon = Some(icon);
        if self.is_open() {
            self.apply_icon();
        }
    }

    unsafe fn attribute<T>(&self, attribute: i32, value: &T) {
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd(),
                DWMWINDOWATTRIBUTE(attribute),
                std::ptr::from_ref(value).cast(),
                size_of::<T>() as u32,
            );
        }
    }

    /// Corners, colours and the effect behind the window
    fn apply_frame(&self) {
        let options = self.options.borrow();
        let dark: i32 = self.palette().dark.into();
        unsafe {
            self.attribute(DWMWA_USE_IMMERSIVE_DARK_MODE.0, &dark);
            if !options.bare {
                let whole = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
                let slight = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 1, cyBottomHeight: 0 };
                // the effects only show where the frame reaches
                let _ = DwmExtendFrameIntoClientArea(self.hwnd(), if self.has_backdrop() { &whole } else { &slight });
            }

            let corner: i32 = match options.corner {
                Corner::Default => 0,
                Corner::Square => 1,
                Corner::Round => 2,
                Corner::RoundSmall => 3,
            };
            self.attribute(DWMWA_WINDOW_CORNER_PREFERENCE.0, &corner);

            match options.backdrop {
                Backdrop::None => {}
                Backdrop::Blur => self.apply_blur(),
            }
        }
    }

    /// The see-through effect of Windows 10, for which there is no documented function
    unsafe fn apply_blur(&self) {
        #[repr(C)]
        struct AccentPolicy {
            state: i32,
            flags: i32,
            gradient_color: u32,
            animation: i32,
        }

        #[repr(C)]
        struct Data {
            attribute: i32,
            data: *mut AccentPolicy,
            size: usize,
        }

        type Set = unsafe extern "system" fn(HWND, *mut Data) -> i32;
        unsafe {
            let Some(function) =
                GetModuleHandleW(w!("user32.dll")).ok().and_then(|m| GetProcAddress(m, s!("SetWindowCompositionAttribute")))
            else {
                return;
            };
            let set: Set = std::mem::transmute(function);
            let mut policy = AccentPolicy { state: 3, flags: 0, gradient_color: 0, animation: 0 };
            set(self.hwnd(), &mut Data { attribute: 19, data: &mut policy, size: size_of::<AccentPolicy>() });
        }
    }

    /// To be called when the theme has changed
    pub fn refresh_theme() {
        for window in open_windows() {
            if !window.is_popup {
                window.apply_frame();
            }
            window.root.invalidate();
        }
    }

    /// The size the window should have, in pixels
    fn wanted_size(&self) -> (i32, i32) {
        let (mut wanted, size_to, min, max) = {
            let o = self.options.borrow();
            (size(o.width, o.height), o.size_to, o.min, o.max)
        };
        if size_to != SizeTo::Fixed {
            let auto = |fixed: f32, auto: bool, max: f32| if auto { max } else { fixed };
            let available = size(
                auto(wanted.w, matches!(size_to, SizeTo::Width | SizeTo::Content), max.w),
                auto(wanted.h, matches!(size_to, SizeTo::Height | SizeTo::Content), max.h),
            );
            let content = self.root.measure(available);
            if matches!(size_to, SizeTo::Width | SizeTo::Content) {
                wanted.w = content.w;
            }
            if matches!(size_to, SizeTo::Height | SizeTo::Content) {
                wanted.h = content.h;
            }
        }
        let wanted = wanted.min(max).max(min);
        let pixels = |v: f32| ((v * scale()).round() as i32).max(1);
        (pixels(wanted.w), pixels(wanted.h))
    }

    fn work_area(&self, hwnd: Option<HWND>) -> RECT {
        unsafe {
            let monitor = match hwnd {
                Some(hwnd) => MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                None => {
                    let mut cursor = POINT::default();
                    let _ = GetCursorPos(&mut cursor);
                    MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
                }
            };
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            info.rcWork
        }
    }

    fn open(self: &Rc<Self>) {
        let parent = if self.modal.get() { active_window() } else { None };
        self.create_handle(parent);

        let (w, h) = self.wanted_size();
        let start = self.options.borrow().start;
        let (x, y) = match start {
            Start::At(x, y) => ((x * scale()) as i32, (y * scale()) as i32),
            Start::Center => {
                let area = self.work_area(parent);
                (area.left + (area.right - area.left - w) / 2, area.top + (area.bottom - area.top - h) / 2)
            }
        };

        unsafe {
            let _ = SetWindowPos(self.hwnd(), None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            if self.modal.get() {
                *self.disabled.borrow_mut() = disable_others(self.hwnd());
            }
            self.render();
            let _ = ShowWindow(self.hwnd(), SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd());
        }
        if let Some(progress) = self.progress.get() {
            self.set_progress(progress);
        }

        let this = self.clone();
        platform::defer(move || {
            for handler in this.on_shown.take() {
                handler();
            }
        });
    }

    pub fn show(self: &Rc<Self>) {
        self.open();
    }

    /// Shows the window and waits until it is closed. Others cannot be used meanwhile.
    pub fn show_dialog(self: &Rc<Self>) {
        self.modal.set(true);
        self.open();
        platform::run_loop(|| self.closed.get());
    }

    /// Asks the window to close, which it can refuse
    pub fn close(self: &Rc<Self>) {
        if !self.is_open() {
            return;
        }
        let handlers = self.on_closing.borrow().clone();
        for handler in handlers {
            if !handler() {
                return;
            }
        }
        self.destroy();
    }

    /// Closes the window without asking
    pub fn destroy(self: &Rc<Self>) {
        if !self.is_open() {
            return;
        }
        self.close_popups();
        self.hide_tooltip();
        self.closed.set(true);
        // otherwise another program would come to the front
        enable_windows(self.disabled.take());
        unsafe {
            let _ = DestroyWindow(self.hwnd());
        }
        self.surface.take();
        WINDOWS.with_borrow_mut(|w| w.retain(|x| !Rc::ptr_eq(x, self)));

        for handler in self.on_closed.take() {
            handler();
        }
        // handlers of this window may still be running
        let this = self.clone();
        platform::defer(move || {
            this.root.dispose();
            this.on_closing.take();
            this.on_key.take();
            this.on_state.take();
            this.hovered.take();
            this.captured.take();
            this.focused.take();
        });
    }

    pub fn minimize(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd(), SW_MINIMIZE);
        }
    }

    pub fn toggle_maximized(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd(), if self.is_maximized() { SW_RESTORE } else { SW_MAXIMIZE });
        }
    }

    pub fn activate(&self) {
        unsafe {
            if IsIconic(self.hwnd()).as_bool() {
                let _ = ShowWindow(self.hwnd(), SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd());
        }
    }

    /// Lets the user move the window while the mouse button is held
    pub fn start_move(&self) {
        unsafe {
            let _ = ReleaseCapture();
            SendMessageW(self.hwnd(), WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
        }
    }

    /// Position and size when not maximised
    pub fn placement(&self) -> Rect {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd(), &mut r);
            if IsZoomed(self.hwnd()).as_bool() || IsIconic(self.hwnd()).as_bool() {
                let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                if GetWindowPlacement(self.hwnd(), &mut placement).is_ok() {
                    r = placement.rcNormalPosition;
                }
            }
        }
        let s = scale();
        rect(r.left as f32 / s, r.top as f32 / s, (r.right - r.left) as f32 / s, (r.bottom - r.top) as f32 / s)
    }

    pub fn set_progress(&self, progress: TaskbarProgress) {
        self.progress.set(Some(progress));
        if !self.is_open() {
            return;
        }
        self.taskbar.set(self.hwnd(), progress);
    }

    // drawing

    pub fn request_frame(&self) {
        if self.is_open() && !self.frame_requested.replace(true) {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd()), None, false);
            }
        }
    }

    fn client_size(&self) -> (u32, u32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd(), &mut r);
        }
        (r.right.max(0) as u32, r.bottom.max(0) as u32)
    }

    fn fit_to_content(&self) {
        if self.options.borrow().size_to == SizeTo::Fixed || !self.root.needs_layout() || self.is_maximized() {
            return;
        }
        let (w, h) = self.wanted_size();
        let now = self.client_size();
        if (w as u32, h as u32) != now {
            unsafe {
                let _ = SetWindowPos(self.hwnd(), None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }

    fn render(self: &Rc<Self>) {
        self.frame_requested.set(false);
        self.fit_to_content();
        // changing the size has drawn it already, unless something changed again
        let pixels = self.client_size();
        if pixels.0 == 0 || pixels.1 == 0 || !self.is_open() {
            return;
        }

        self.root.update_layout(size(pixels.0 as f32 / scale(), pixels.1 as f32 / scale()));
        self.update_hover();

        for attempt in 0..3 {
            match self.try_render(pixels) {
                Ok(next) => {
                    self.schedule(next);
                    return;
                }
                Err(e) => {
                    // the graphics driver was updated or crashed, so everything has to be created again
                    if let Some(surface) = self.surface.take() {
                        surface.device.forget();
                    }
                    if attempt == 2 {
                        crate::logger::write_line("Window::Render", format!("Could not draw: {e}"));
                    }
                }
            }
        }
    }

    fn schedule(&self, next: Option<Duration>) {
        match next {
            Some(delay) if delay.is_zero() => self.request_frame(),
            Some(delay) => unsafe {
                SetTimer(Some(self.hwnd()), FRAME_TIMER, delay.as_millis().max(1) as u32, None);
            },
            None => {}
        }
    }

    fn try_render(&self, pixels: (u32, u32)) -> Result<Option<Duration>> {
        let mut surface = self.surface.borrow_mut();
        if surface.is_none() {
            *surface = Some(Surface::new(self.hwnd(), pixels)?);
        }
        let surface = surface.as_mut().unwrap();
        surface.resize(pixels)?;

        unsafe {
            let buffer: IDXGISurface = surface.swap_chain.GetBuffer(0)?;
            let properties = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bitmap = surface.context.CreateBitmapFromDxgiSurface(&buffer, Some(&properties))?;
            surface.context.SetTarget(&bitmap);
            surface.context.BeginDraw();
            surface.context.Clear(Some(&D2D1_COLOR_F::default()));

            let mut canvas = Canvas::new(
                surface.context.clone(),
                surface.device.id,
                self.palette(),
                scale(),
                size(pixels.0 as f32, pixels.1 as f32),
                false,
            );
            self.root.draw(&mut canvas);
            let next = canvas.next_frame();

            let result = surface.context.EndDraw(None, None);
            surface.context.SetTarget(None);
            result?;
            surface.swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;
            Ok(next)
        }
    }

    // the mouse

    fn chain(el: Option<El>) -> Vec<El> {
        el.map(|e| e.ancestors().collect()).unwrap_or_default()
    }

    /// The element that gets the mouse. Things that are disabled do not.
    fn element_at(&self, at: Point) -> Option<El> {
        let hit = self.root.hit_test(at)?;
        let mut target = hit.clone();
        for el in hit.ancestors() {
            if !el.props.borrow().enabled {
                target = el.parent()?;
            }
        }
        Some(target)
    }

    fn update_hover(self: &Rc<Self>) {
        let at = self.last_mouse.get();
        let target = if at.x < 0.0 && at.y < 0.0 { None } else { self.element_at(at) };
        let captured = self.captured.borrow().clone();
        // while a button is held, only the element that was clicked reacts
        let target = match (&captured, target) {
            (Some(captured), Some(t)) if !t.is_within(captured) => None,
            (_, t) => t,
        };

        let new = Self::chain(target);
        let old = self.hovered.replace(new.clone());
        let contains = |list: &[El], el: &El| list.iter().any(|e| Rc::ptr_eq(e, el));
        let mut changed = false;
        for el in old.iter().filter(|e| !contains(&new, e)) {
            el.set_hovered(false);
            el.dispatch(&Event::MouseLeave);
            changed = true;
        }
        for el in new.iter().rev().filter(|e| !contains(&old, e)) {
            el.set_hovered(true);
            el.dispatch(&Event::MouseEnter);
            changed = true;
        }
        if changed {
            self.request_frame();
            self.plan_tooltip();
        }
    }

    /// Offers an event to an element and everything around it
    fn bubble(self: &Rc<Self>, start: Option<El>, event: impl Fn(&El) -> Event) -> bool {
        let Some(start) = start else {
            return false;
        };
        for el in start.ancestors() {
            if !el.props.borrow().enabled {
                continue;
            }
            if el.dispatch(&event(&el)) {
                return true;
            }
        }
        false
    }

    pub fn capture(&self, el: &El) {
        *self.captured.borrow_mut() = Some(el.clone());
        unsafe { SetCapture(self.hwnd()) };
    }

    pub fn release_capture(self: &Rc<Self>) {
        if self.captured.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.update_hover();
        }
    }

    pub fn has_capture(&self, el: &El) -> bool {
        self.captured.borrow().as_ref().is_some_and(|c| Rc::ptr_eq(c, el))
    }

    fn mouse_target(&self, at: Point) -> Option<El> {
        self.captured.borrow().clone().or_else(|| self.element_at(at))
    }

    fn mouse_down(self: &Rc<Self>, at: Point, button: Button, clicks: u32) {
        self.hide_tooltip();
        if self.dismiss_popups() {
            return;
        }
        let target = self.element_at(at);

        // clicking next to something takes the focus from it, unless it is clicked for the window
        let focusable = target.as_ref().and_then(|t| t.ancestors().find(|e| e.props.borrow().focusable));
        if let Some(el) = &focusable {
            self.focus(Some(el), false);
        }

        let modifiers = modifiers();
        let handled =
            self.bubble(target.clone(), |el| Event::MouseDown { at: el.from_root(at), button, clicks, modifiers });

        if !handled && button == Button::Left && target.is_some_and(|t| t.ancestors().any(|e| e.props.borrow().caption)) {
            self.start_move();
        }
    }

    fn mouse_up(self: &Rc<Self>, at: Point, button: Button) {
        let target = self.mouse_target(at);
        self.bubble(target, |el| Event::MouseUp { at: el.from_root(at), button });
        self.update_hover();
    }

    fn mouse_move(self: &Rc<Self>, at: Point) {
        if self.last_mouse.replace(at) == at {
            return;
        }
        self.update_hover();
        let target = self.mouse_target(at);
        self.bubble(target, |el| Event::MouseMove(el.from_root(at)));
    }

    fn mouse_leave(self: &Rc<Self>) {
        self.last_mouse.set(point(-1.0, -1.0));
        self.update_hover();
        self.hide_tooltip();
    }

    fn cursor(&self) -> PCWSTR {
        let at = self.last_mouse.get();
        let chain = Self::chain(self.mouse_target(at));
        match chain.iter().find_map(|e| e.cursor_at(e.from_root(at))) {
            Some(Cursor::Hand) => IDC_HAND,
            Some(Cursor::Text) => IDC_IBEAM,
            _ => IDC_ARROW,
        }
    }

    // the keyboard

    pub fn focused(&self) -> Option<El> {
        self.focused.borrow().clone()
    }

    /// Whether the element with the focus is marked
    pub fn shows_focus(&self) -> bool {
        self.focus_visible.get()
    }

    pub fn focus(self: &Rc<Self>, el: Option<&El>, visible: bool) {
        self.focus_visible.set(visible);
        let old = self.focused.borrow().clone();
        if let (Some(old), Some(new)) = (&old, el)
            && Rc::ptr_eq(old, new)
        {
            self.request_frame();
            return;
        }

        *self.focused.borrow_mut() = el.cloned();
        if let Some(old) = old {
            old.set_focused(false);
            old.dispatch(&Event::FocusOut);
        }
        // the old element might have moved it again
        let still = self.focused.borrow().as_ref().zip(el).is_some_and(|(a, b)| Rc::ptr_eq(a, b));
        if let Some(new) = el
            && still
        {
            new.set_focused(true);
            new.dispatch(&Event::FocusIn);
        }
        self.request_frame();
    }

    /// To be called when an element is taken out of the window
    pub fn forget_element(self: &Rc<Self>, removed: &El) {
        let inside = |el: &El| el.ancestors().any(|e| Rc::ptr_eq(&e, removed));
        if self.focused().is_some_and(|f| inside(&f)) {
            if let Some(old) = self.focused.take() {
                old.set_focused(false);
                old.dispatch(&Event::FocusOut);
            }
        }
        let captured = self.captured.borrow().clone();
        if captured.is_some_and(|c| inside(&c)) {
            self.release_capture();
        }
        self.hovered.borrow_mut().retain(|e| {
            let gone = inside(e);
            if gone {
                e.set_hovered(false);
            }
            !gone
        });
    }

    fn tab_stops(&self) -> Vec<El> {
        fn collect(el: &El, out: &mut Vec<El>) {
            {
                let props = el.props.borrow();
                if props.visibility != Visibility::Visible || !props.enabled {
                    return;
                }
                if props.focusable {
                    out.push(el.clone());
                }
            }
            for child in el.children().iter() {
                collect(child, out);
            }
        }
        let mut stops = Vec::new();
        collect(&self.root, &mut stops);
        stops
    }

    fn move_focus(self: &Rc<Self>, backwards: bool) {
        let stops = self.tab_stops();
        if stops.is_empty() {
            return;
        }
        let current = self.focused().and_then(|f| stops.iter().position(|s| Rc::ptr_eq(s, &f)));
        let next = match (current, backwards) {
            (Some(i), false) => (i + 1) % stops.len(),
            (Some(i), true) => (i + stops.len() - 1) % stops.len(),
            (None, false) => 0,
            (None, true) => stops.len() - 1,
        };
        self.focus(Some(&stops[next]), true);
        super::controls::scroll::bring_into_view(&stops[next]);
    }

    fn key(self: &Rc<Self>, event: Event) -> bool {
        self.hide_tooltip();
        // what has been opened last gets the keys
        let popup = self.popups.borrow().last().map(|p| p.0.clone());
        if let Some(popup) = popup {
            let handler = popup.on_key.borrow().clone();
            if handler.is_some_and(|h| h(&event)) {
                return true;
            }
        }
        let handler = self.on_key.borrow().clone();
        if handler.is_some_and(|h| h(&event)) {
            return true;
        }

        let start = self.focused().filter(|f| f.is_enabled()).unwrap_or_else(|| self.root.clone());
        if self.bubble(Some(start), |_| event) {
            return true;
        }

        let Event::KeyDown { key, modifiers } = event else {
            return false;
        };
        let click = |button: &RefCell<Weak<Element>>| {
            let button = button.borrow().upgrade().filter(|b| b.is_enabled() && b.is_visible());
            button.is_some_and(|b| {
                b.click();
                true
            })
        };
        match key {
            VK_TAB if !modifiers.ctrl && !modifiers.alt => {
                self.move_focus(modifiers.shift);
                true
            }
            VK_RETURN => click(&self.default_button),
            VK_ESCAPE => click(&self.cancel_button),
            _ => false,
        }
    }

    /// Tells input methods where text appears
    pub fn set_text_position(&self, at: Point) {
        unsafe {
            let context = ImmGetContext(self.hwnd());
            if context.is_invalid() {
                return;
            }
            let form = COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: POINT { x: (at.x * scale()) as i32, y: (at.y * scale()) as i32 },
                ..Default::default()
            };
            let _ = ImmSetCompositionWindow(context, &form);
            let _ = ImmReleaseContext(self.hwnd(), context);
        }
    }

    // popups

    /// Opens a small window that belongs to this one. The position is relative to this window.
    pub fn open_popup(self: &Rc<Self>, content: &El, place: Placement, dismiss: Dismiss) -> Rc<Window> {
        let options =
            Options { size_to: SizeTo::Content, background: None, in_taskbar: false, bare: true, ..Default::default() };
        let popup = Self::create(options, true);
        *popup.owner.borrow_mut() = Rc::downgrade(self);
        popup.root.props.borrow_mut().rtl = Some(self.root.is_rtl());
        popup.content.add(content);
        popup.create_handle(Some(self.hwnd()));
        popup.place(place);
        self.popups.borrow_mut().push((popup.clone(), dismiss));
        popup.render();
        unsafe {
            let _ = ShowWindow(popup.hwnd(), SW_SHOWNOACTIVATE);
        }
        popup
    }

    /// Opens a small window at a position on the screen that closes when anything else is used
    pub fn open_menu_window(content: &El, at: (i32, i32)) -> Rc<Window> {
        let options = Options {
            size_to: SizeTo::Content,
            background: None,
            in_taskbar: false,
            bare: true,
            ..Default::default()
        };
        let popup = Self::create(options, true);
        popup.modal.set(true);
        popup.content.add(content);
        popup.create_handle(None);
        popup.modal.set(false);
        popup.place(Placement::Screen(at.0, at.1));
        popup.render();
        unsafe {
            let _ = ShowWindow(popup.hwnd(), SW_SHOW);
            let _ = SetForegroundWindow(popup.hwnd());
        }
        popup
    }

    fn place(self: &Rc<Self>, place: Placement) {
        let (w, h) = self.wanted_size();
        let owner = self.owner.borrow().upgrade();
        let to_screen = |r: Rect| -> RECT {
            let Some(owner) = &owner else {
                return RECT::default();
            };
            let mut a = POINT { x: (r.x * scale()) as i32, y: (r.y * scale()) as i32 };
            let mut b = POINT { x: (r.right() * scale()) as i32, y: (r.bottom() * scale()) as i32 };
            unsafe {
                let _ = ClientToScreen(owner.hwnd(), &mut a);
                let _ = ClientToScreen(owner.hwnd(), &mut b);
            }
            RECT { left: a.x, top: a.y, right: b.x, bottom: b.y }
        };

        let anchor = match place {
            Placement::Below(r) => to_screen(r),
            Placement::Screen(x, y) => RECT { left: x, top: y, right: x, bottom: y },
        };
        let area = unsafe {
            let monitor =
                MonitorFromPoint(POINT { x: anchor.left, y: anchor.bottom }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            info.rcMonitor
        };

        let rtl = self.root.is_rtl();
        let mut x = if rtl { anchor.right - w } else { anchor.left };
        let mut y = anchor.bottom;
        if y + h > area.bottom {
            // above it if there is more space
            y = if anchor.top - h >= area.top { anchor.top - h } else { area.bottom - h };
        }
        x = x.min(area.right - w).max(area.left);
        y = y.max(area.top);
        unsafe {
            let _ = SetWindowPos(self.hwnd(), None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    pub fn move_popup(self: &Rc<Self>, place: Placement) {
        self.place(place);
    }

    pub fn close_popup(&self, popup: &Rc<Window>) {
        let found = {
            let mut popups = self.popups.borrow_mut();
            let index = popups.iter().position(|p| Rc::ptr_eq(&p.0, popup));
            index.map(|i| popups.split_off(i))
        };
        for (popup, _) in found.into_iter().flatten().rev() {
            popup.destroy();
        }
    }

    pub fn close_popups(&self) {
        for (popup, _) in self.popups.take().into_iter().rev() {
            popup.destroy();
        }
    }

    pub fn has_popups(&self) -> bool {
        !self.popups.borrow().is_empty()
    }

    /// Returns whether the click only closed something
    fn dismiss_popups(&self) -> bool {
        let consume = self.popups.borrow().iter().any(|p| p.1 == Dismiss::Consume);
        self.close_popups();
        consume
    }

    fn plan_tooltip(&self) {
        self.hide_tooltip();
        let wanted = self.hovered.borrow().iter().any(|e| e.props.borrow().tooltip.is_some());
        unsafe {
            if wanted {
                SetTimer(Some(self.hwnd()), TOOLTIP_TIMER, TOOLTIP_DELAY, None);
            } else {
                let _ = KillTimer(Some(self.hwnd()), TOOLTIP_TIMER);
            }
        }
    }

    fn show_tooltip(self: &Rc<Self>) {
        let el = self.hovered.borrow().iter().find(|e| e.props.borrow().tooltip.is_some()).cloned();
        let Some(el) = el else {
            return;
        };
        let text = el.props.borrow().tooltip.clone().unwrap_or_default();
        let content = super::controls::tooltip(&text);

        let mut cursor = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut cursor);
        }
        let options =
            Options { size_to: SizeTo::Content, background: None, in_taskbar: false, bare: true, ..Default::default() };
        let popup = Self::create(options, true);
        *popup.owner.borrow_mut() = Rc::downgrade(self);
        popup.root.props.borrow_mut().hit_testable = false;
        popup.content.add(&content);
        popup.create_handle(Some(self.hwnd()));
        // below the arrow
        popup.place(Placement::Screen(cursor.x, cursor.y + (20.0 * scale()) as i32));
        popup.render();
        unsafe {
            let _ = ShowWindow(popup.hwnd(), SW_SHOWNOACTIVATE);
        }
        *self.tooltip.borrow_mut() = Some((el, popup));
    }

    fn hide_tooltip(&self) {
        let tooltip = self.tooltip.take();
        if let Some((_, popup)) = tooltip {
            popup.destroy();
        }
    }

    // messages

    fn from_client(&self, lparam: LPARAM) -> Point {
        point((lparam.0 & 0xFFFF) as i16 as f32 / scale(), ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale())
    }

    fn from_screen(&self, lparam: LPARAM) -> Point {
        let mut p = POINT { x: i32::from((lparam.0 & 0xFFFF) as i16), y: i32::from(((lparam.0 >> 16) & 0xFFFF) as i16) };
        unsafe {
            let _ = ScreenToClient(self.hwnd(), &mut p);
        }
        point(p.x as f32 / scale(), p.y as f32 / scale())
    }

    fn hit_part(&self, lparam: LPARAM) -> u32 {
        let at = self.from_screen(lparam);
        let (w, h) = self.client_size();
        let (w, h) = (w as f32 / scale(), h as f32 / scale());

        if self.options.borrow().resizable && !self.is_maximized() {
            const EDGE: f32 = 4.0;
            let (left, right) = (at.x < EDGE, at.x >= w - EDGE);
            let (top, bottom) = (at.y < EDGE, at.y >= h - EDGE);
            // corners are easier to hit than their size suggests
            let near = |a: f32, b: f32| a < 3.0 * EDGE || a >= b - 3.0 * EDGE;
            let part = match (left, right, top, bottom) {
                (true, _, _, _) if near(at.y, h) => if at.y < h / 2.0 { HTTOPLEFT } else { HTBOTTOMLEFT },
                (_, true, _, _) if near(at.y, h) => if at.y < h / 2.0 { HTTOPRIGHT } else { HTBOTTOMRIGHT },
                (_, _, true, _) if near(at.x, w) => if at.x < w / 2.0 { HTTOPLEFT } else { HTTOPRIGHT },
                (_, _, _, true) if near(at.x, w) => if at.x < w / 2.0 { HTBOTTOMLEFT } else { HTBOTTOMRIGHT },
                (true, ..) => HTLEFT,
                (_, true, ..) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => 0,
            };
            if part != 0 {
                return part;
            }
        }

        let hit = self.element_at(at);
        let snap = self.snap_button.borrow().upgrade();
        if let (Some(hit), Some(snap)) = (&hit, &snap)
            && hit.is_within(snap)
            && windows_build() >= 22000
        {
            return HTMAXBUTTON;
        }
        HTCLIENT
    }

    fn handle(self: &Rc<Self>, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        let hwnd = self.hwnd();
        match message {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                // everything belongs to the window, there is no frame around it
                DONE
            }
            WM_NCHITTEST => Some(LRESULT(self.hit_part(lparam) as isize)),
            WM_NCACTIVATE => {
                // Windows would draw a title bar
                Some(unsafe { DefWindowProcW(hwnd, message, wparam, LPARAM(-1)) })
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                unsafe {
                    let _ = ValidateRect(Some(hwnd), None);
                }
                self.render();
                DONE
            }
            WM_SIZE => {
                if wparam.0 as u32 != SIZE_MINIMIZED {
                    self.root.invalidate_layout();
                    let handlers = self.on_state.borrow().clone();
                    for handler in handlers {
                        handler();
                    }
                    if unsafe { IsWindowVisible(hwnd).as_bool() } {
                        self.render();
                    }
                }
                DONE
            }
            WM_GETMINMAXINFO => {
                let options = self.options.borrow();
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let pixels = |v: f32| (v * scale()).round() as i32;
                info.ptMinTrackSize = POINT { x: pixels(options.min.w), y: pixels(options.min.h) };
                if options.max.w.is_finite() {
                    info.ptMaxTrackSize.x = pixels(options.max.w);
                }
                if options.max.h.is_finite() {
                    info.ptMaxTrackSize.y = pixels(options.max.h);
                }
                DONE
            }
            WM_TIMER => {
                match wparam.0 {
                    FRAME_TIMER => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), FRAME_TIMER);
                        }
                        self.request_frame();
                    }
                    TOOLTIP_TIMER => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TOOLTIP_TIMER);
                        }
                        self.show_tooltip();
                    }
                    _ => {}
                }
                DONE
            }
            WM_MOUSEMOVE => {
                unsafe {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                self.mouse_move(self.from_client(lparam));
                DONE
            }
            WM_MOUSELEAVE => {
                self.mouse_leave();
                DONE
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => {
                let button = match message {
                    WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Button::Left,
                    WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => Button::Right,
                    _ => Button::Middle,
                };
                let clicks = self.count_click(message, lparam);
                let at = self.from_client(lparam);
                self.last_mouse.set(at);
                self.update_hover();
                self.mouse_down(at, button, clicks);
                DONE
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                let button = match message {
                    WM_LBUTTONUP => Button::Left,
                    WM_RBUTTONUP => Button::Right,
                    _ => Button::Middle,
                };
                self.mouse_up(self.from_client(lparam), button);
                DONE
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let delta = f32::from((wparam.0 >> 16) as i16) / WHEEL_DELTA as f32;
                let at = self.from_screen(lparam);
                let horizontal = message == WM_MOUSEHWHEEL;
                let modifiers = modifiers();
                // popups do not get the focus, so their wheel messages arrive here
                let popup = self.popups.borrow().iter().rev().map(|p| p.0.clone()).find(|p| {
                    let at = p.from_screen(lparam);
                    p.root.hit_test(at).is_some()
                });
                let (window, at) = match popup {
                    Some(popup) => {
                        let at = popup.from_screen(lparam);
                        (popup, at)
                    }
                    None => (self.clone(), at),
                };
                let target = window.mouse_target(at);
                window.bubble(target, |el| Event::Wheel { at: el.from_root(at), delta, horizontal, modifiers });
                DONE
            }
            WM_CAPTURECHANGED => {
                if HWND(lparam.0 as *mut _) != hwnd {
                    let captured = self.captured.take();
                    if let Some(el) = captured {
                        el.dispatch(&Event::CaptureLost);
                        self.request_frame();
                    }
                }
                DONE
            }
            WM_NCMOUSEMOVE => {
                // over the maximise button, which Windows considers part of the frame
                self.last_mouse.set(self.from_screen(lparam));
                self.update_hover();
                unsafe {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                None
            }
            WM_NCMOUSELEAVE => {
                self.mouse_leave();
                None
            }
            WM_NCLBUTTONDOWN => {
                self.close_popups();
                (wparam.0 as u32 == HTMAXBUTTON).then_some(LRESULT(0))
            }
            WM_NCLBUTTONUP if wparam.0 as u32 == HTMAXBUTTON => {
                let button = self.snap_button.borrow().upgrade();
                if let Some(button) = button {
                    button.click();
                }
                DONE
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 != HTCLIENT {
                    return None;
                }
                unsafe {
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let _ = ScreenToClient(hwnd, &mut p);
                    self.last_mouse.set(point(p.x as f32 / scale(), p.y as f32 / scale()));
                    SetCursor(LoadCursorW(None, self.cursor()).ok());
                }
                Some(LRESULT(1))
            }
            WM_MOUSEACTIVATE if self.is_popup && self.owner.borrow().strong_count() > 0 => {
                Some(LRESULT(MA_NOACTIVATE as isize))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let event = Event::KeyDown { key: VIRTUAL_KEY(wparam.0 as u16), modifiers: modifiers() };
                // Alt+F4 and such still have to work
                if self.key(event) { DONE } else { None }
            }
            WM_KEYUP | WM_SYSKEYUP => {
                let event = Event::KeyUp { key: VIRTUAL_KEY(wparam.0 as u16), modifiers: modifiers() };
                if self.key(event) { DONE } else { None }
            }
            WM_CHAR => {
                if let Some(character) = self.assemble(wparam.0 as u16) {
                    self.key(Event::Char(character));
                }
                DONE
            }
            WM_ACTIVATE => {
                if wparam.0 & 0xFFFF == WA_INACTIVE as usize {
                    self.hide_tooltip();
                    // a popup of this window does not count as another window
                    let other = HWND(lparam.0 as *mut _);
                    if !self.popups.borrow().iter().any(|p| p.0.hwnd() == other) {
                        self.close_popups();
                    }
                    if self.is_popup && self.owner.borrow().strong_count() == 0 {
                        let this = self.clone();
                        platform::defer(move || this.destroy());
                    }
                }
                None
            }
            WM_CLOSE => {
                self.close();
                DONE
            }
            WM_QUERYENDSESSION => Some(LRESULT(1)),
            _ => {
                if message == unsafe { RegisterWindowMessageW(WM_TASKBAR_READY) }
                    && let Some(progress) = self.progress.get()
                {
                    self.set_progress(progress);
                }
                None
            }
        }
    }

    /// Windows only tells single and double clicks apart
    fn count_click(&self, message: u32, lparam: LPARAM) -> u32 {
        let kind = if matches!(message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) { 0x1_0000 } else { 0 };
        let (x, y) = (i32::from((lparam.0 & 0xFFFF) as i16), i32::from((lparam.0 >> 16) as i16));
        let (last, last_x, last_y, time) = self.clicks.get();
        let (now, limit) = unsafe { (GetMessageTime() as u32, GetDoubleClickTime()) };
        let near = (x - last_x).abs() <= 4 && (y - last_y).abs() <= 4;
        let clicks = if last & 0x1_0000 == kind && near && now.wrapping_sub(time) <= limit { (last & 0xFFFF) + 1 } else { 1 };
        self.clicks.set((clicks | kind, x, y, now));
        clicks
    }

    /// Characters outside of the basic plane arrive in two parts
    fn assemble(&self, unit: u16) -> Option<char> {
        if (0xD800..0xDC00).contains(&unit) {
            self.high_surrogate.set(unit);
            return None;
        }
        let high = self.high_surrogate.replace(0);
        let units = if high != 0 { vec![high, unit] } else { vec![unit] };
        char::decode_utf16(units).next()?.ok()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Placement {
    /// Under an area of the owner
    Below(Rect),
    /// At a position on the screen in pixels
    Screen(i32, i32),
}

/// The button of a window in the taskbar
#[derive(Default)]
pub struct TaskbarButton {
    taskbar: RefCell<Option<ITaskbarList3>>,
    progress: Cell<Option<TaskbarProgress>>,
}

impl TaskbarButton {
    pub fn set(&self, hwnd: HWND, progress: TaskbarProgress) {
        self.progress.set(Some(progress));
        if self.taskbar.borrow().is_none() {
            let taskbar = unsafe { CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) };
            *self.taskbar.borrow_mut() = taskbar.ok().filter(|t| unsafe { t.HrInit() }.is_ok());
        }
        if let Some(taskbar) = &*self.taskbar.borrow() {
            show_progress(taskbar, hwnd, progress);
        }
    }

    /// Shows it again, once the window has a button
    pub fn refresh(&self, hwnd: HWND) {
        if let Some(progress) = self.progress.get() {
            self.set(hwnd, progress);
        }
    }
}

/// Keeps the other windows of the app from being used, and returns them
pub fn disable_others(except: HWND) -> Vec<isize> {
    let mut disabled = Vec::new();
    for window in top_level_windows() {
        unsafe {
            if window != except && IsWindowVisible(window).as_bool() && IsWindowEnabled(window).as_bool() {
                let _ = EnableWindow(window, false);
                disabled.push(window.0 as isize);
            }
        }
    }
    disabled
}

pub fn enable_windows(windows: Vec<isize>) {
    for window in windows {
        unsafe {
            let _ = EnableWindow(HWND(window as *mut _), true);
        }
    }
}

pub fn show_progress(taskbar: &ITaskbarList3, hwnd: HWND, progress: TaskbarProgress) {
    let state: TBPFLAG = match progress {
        TaskbarProgress::None => TBPF_NOPROGRESS,
        TaskbarProgress::Indeterminate => TBPF_INDETERMINATE,
        TaskbarProgress::Normal(_) => TBPF_NORMAL,
        TaskbarProgress::Error => TBPF_ERROR,
    };
    unsafe {
        let _ = taskbar.SetProgressState(hwnd, state);
        match progress {
            TaskbarProgress::Normal(value) => {
                let _ = taskbar.SetProgressValue(hwnd, (value.clamp(0.0, 1.0) * 10000.0) as u64, 10000);
            }
            TaskbarProgress::Error => {
                let _ = taskbar.SetProgressValue(hwnd, 1, 1);
            }
            _ => {}
        }
    }
}

impl Surface {
    fn new(hwnd: HWND, size: (u32, u32)) -> Result<Self> {
        let device = Device::get(uses_software())?;
        unsafe {
            let factory: IDXGIFactory2 = device.dxgi.GetAdapter()?.GetParent()?;
            let description = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0,
                Height: size.1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap_chain = factory.CreateSwapChainForComposition(&device.d3d, &description, None)?;
            let context = device.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            let composition = device.composition.as_ref().ok_or_else(windows::core::Error::empty)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap_chain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;
            Ok(Self { device, context, swap_chain, _target: target, _visual: visual, size })
        }
    }

    fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        if self.size != size {
            unsafe {
                self.context.SetTarget(None);
                self.swap_chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            }
            self.size = size;
        }
        Ok(())
    }
}

fn uses_software() -> bool {
    crate::app::launch().no_gpu.active || crate::app::SETTINGS.with(|s| s.software_render)
}

pub fn modifiers() -> Modifiers {
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) < 0 };
    Modifiers { ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU) }
}

pub fn open_windows() -> Vec<Rc<Window>> {
    WINDOWS.with_borrow(Clone::clone)
}

/// The windows of the interface, including those that are not drawn by it
fn top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> windows::core::BOOL {
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(hwnd) };
        true.into()
    }
    let mut list: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumThreadWindows(
            windows::Win32::System::Threading::GetCurrentThreadId(),
            Some(collect),
            LPARAM(&raw mut list as isize),
        );
    }
    list
}

pub fn active_window() -> Option<HWND> {
    let active = unsafe { GetActiveWindow() };
    if active.is_invalid() {
        // the program may be in the background
        return open_windows().iter().rev().find(|w| !w.is_popup && w.is_open()).map(|w| w.hwnd());
    }
    Some(active)
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let window = WINDOWS.with_borrow(|w| w.iter().find(|w| w.hwnd() == hwnd).cloned()).or_else(|| {
        // messages that arrive while the window is being created
        CREATING.with_borrow(|c| c.clone()).filter(|c| c.hwnd().is_invalid()).inspect(|c| c.hwnd.set(hwnd))
    });
    window
        .and_then(|w| guard(|| w.handle(message, wparam, lparam)).flatten())
        .unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, message, wparam, lparam) })
}

/// Draws elements without a window, to look at them in tests
#[cfg(test)]
pub fn draw_to_file(root: &El, area: Size, palette: Rc<Palette>, path: &std::path::Path) {
    use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_MAP_OPTIONS_READ, Common::D2D_SIZE_U};

    root.update_layout(area);
    let device = Device::get(true).unwrap();
    let (w, h) = ((area.w * scale()).ceil() as u32, (area.h * scale()).ceil() as u32);
    unsafe {
        let context = device.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).unwrap();
        let mut properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            ..Default::default()
        };
        let extent = D2D_SIZE_U { width: w, height: h };
        let target = context.CreateBitmap(extent, None, 0, &properties).unwrap();
        context.SetTarget(&target);
        context.BeginDraw();
        context.Clear(Some(&D2D1_COLOR_F::default()));
        let mut canvas = Canvas::new(context.clone(), device.id, palette, scale(), size(w as f32, h as f32), true);
        root.draw(&mut canvas);
        context.EndDraw(None, None).unwrap();

        properties.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
        let copy = context.CreateBitmap(extent, None, 0, &properties).unwrap();
        copy.CopyFromBitmap(None, &target, None).unwrap();
        let map = copy.Map(D2D1_MAP_OPTIONS_READ).unwrap();
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let row = std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), (w * 4) as usize);
            for p in row.chunks_exact(4) {
                pixels.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        copy.Unmap().unwrap();
                ::image::save_buffer(path, &pixels, w, h, ::image::ColorType::Rgba8).unwrap();
    }
}

/// Saves what a window shows on the screen
#[cfg(test)]
pub fn capture(window: &Window, path: &std::path::Path) {
    capture_handle(window.hwnd(), window.client_size(), path);
}

#[cfg(test)]
pub fn capture_handle(hwnd: HWND, (w, h): (u32, u32), path: &std::path::Path) {
    use windows::Win32::Graphics::Gdi::*;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn PrintWindow(hwnd: HWND, dc: HDC, flags: u32) -> i32;
    }
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w as i32, h as i32);
        let old = SelectObject(dc, bitmap.into());
        // the flag includes what DirectComposition draws
        assert!(PrintWindow(hwnd, dc, 2) != 0);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        GetDIBits(dc, bitmap, 0, h, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            p[3] = 255;
        }
        ::image::save_buffer(path, &pixels, w, h, ::image::ColorType::Rgba8).unwrap();
    }
}
