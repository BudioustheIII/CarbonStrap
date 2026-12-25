//! The old styles, which are made of the controls of Windows.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, w},
};

use super::{CancelHandler, PROGRESS_MAXIMUM, State, View, icon, run_handler};
use crate::{
    app::SETTINGS,
    assets,
    i18n::{self, keys as S, tr},
    ui::{
        element::scale,
        platform,
        window::{TaskbarButton, active_window, disable_others, enable_windows},
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Legacy2008,
    Legacy2011,
    Progress,
}

/// Shows & as it is
const SS_NOPREFIX: u32 = 0x80;

/// Left, top, width and height
type Area = (i32, i32, i32, i32);

const CANCEL_IMAGE: Area = (195, 265, 130, 44);
const PROGRESS_MESSAGE: Area = (30, 200, 460, 18);

/// Everything the style without a frame paints itself
struct Colours {
    outside: COLORREF,
    inside: COLORREF,
    text: COLORREF,
    cancel_text: COLORREF,
    /// Normally, and with the mouse on it
    cancel: [Option<HBITMAP>; 2],
}

pub struct Native {
    kind: Kind,
    hwnd: Cell<HWND>,
    message: Cell<HWND>,
    bar: Cell<HWND>,
    cancel: Cell<HWND>,
    icon: Option<HICON>,
    colours: Option<Colours>,
    fonts: RefCell<Vec<HFONT>>,
    text: RefCell<String>,
    cancel_enabled: Cell<bool>,
    hovered: Cell<bool>,
    is_marquee: Cell<bool>,
    closing: Cell<bool>,
    closed: Cell<bool>,
    disabled: RefCell<Vec<isize>>,
    taskbar: TaskbarButton,
    on_cancel: CancelHandler,
}

thread_local! {
    static DIALOGS: RefCell<Vec<Rc<Native>>> = RefCell::default();
    static CLASS: Cell<bool> = const { Cell::new(false) };
}

fn pixels(value: i32) -> i32 {
    (value as f32 * scale()).round() as i32
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

fn scaled((x, y, w, h): Area) -> RECT {
    RECT { left: pixels(x), top: pixels(y), right: pixels(x + w), bottom: pixels(y + h) }
}

fn is_inside(r: &RECT, lparam: LPARAM) -> bool {
    let (x, y) = (i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16));
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// A picture on a background, as the painting functions of Windows cannot blend it
fn bitmap(data: &[u8], (_, _, w, h): Area, background: COLORREF) -> Option<HBITMAP> {
    let picture = image::load_from_memory(data).ok()?.into_rgba8();
    // the pictures have been made for a brighter window
    let excess = picture.get_pixel(0, 0)[0].saturating_sub(background.0.to_le_bytes()[0]);
    let (w, h) = (pixels(w), pixels(h));
    let picture = image::imageops::resize(&picture, w as u32, h as u32, image::imageops::FilterType::Triangle);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // from top to bottom
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    unsafe {
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let target = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (w * h) as usize);
        let [r, g, b, _] = background.0.to_le_bytes();
        for (target, p) in target.iter_mut().zip(picture.pixels()) {
            let blend = |v: u8, under: u8| ((u32::from(v.saturating_sub(excess)) * u32::from(p[3]) + u32::from(under) * (255 - u32::from(p[3]))) / 255) as u8;
            *target = [blend(p[2], b), blend(p[1], g), blend(p[0], r), 255];
        }
        Some(bitmap)
    }
}

impl Native {
    pub fn new(kind: Kind, on_cancel: CancelHandler) -> Rc<Self> {
        let colours = (kind == Kind::Progress).then(|| {
            let system = |index| COLORREF(unsafe { GetSysColor(index) });
            let dark = SETTINGS.with(|s| s.theme).is_dark();
            let (outside, inside, text, cancel_text, cancel) = if dark {
                let images = [assets::DARK_CANCEL_BUTTON, assets::DARK_CANCEL_BUTTON_HOVER];
                (rgb(38, 38, 38), rgb(10, 10, 10), system(COLOR_WINDOW), rgb(196, 197, 196), images)
            } else {
                let images = [assets::CANCEL_BUTTON, assets::CANCEL_BUTTON_HOVER];
                (system(COLOR_ACTIVEBORDER), system(COLOR_WINDOW), system(COLOR_BTNTEXT), rgb(75, 75, 75), images)
            };
            Colours { outside, inside, text, cancel_text, cancel: cancel.map(|i| bitmap(i, CANCEL_IMAGE, inside)) }
        });
        let icon_size = match kind {
            Kind::Legacy2008 => None,
            Kind::Legacy2011 => Some(32),
            Kind::Progress => Some(92),
        };
        let this = Rc::new(Self {
            kind,
            hwnd: Cell::default(),
            message: Cell::default(),
            bar: Cell::default(),
            cancel: Cell::default(),
            icon: icon_size.and_then(|s| icon().to_icon(pixels(s) as u32)),
            colours,
            fonts: RefCell::default(),
            text: RefCell::default(),
            cancel_enabled: Cell::new(false),
            hovered: Cell::default(),
            is_marquee: Cell::default(),
            closing: Cell::default(),
            closed: Cell::default(),
            disabled: RefCell::default(),
            taskbar: TaskbarButton::default(),
            on_cancel,
        });
        this.create();
        this
    }

    fn font(&self, family: PCWSTR, points: f32) -> HFONT {
        let height = -(points * 96.0 / 72.0 * scale()).round() as i32;
        let font = unsafe {
            CreateFontW(height, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, family)
        };
        self.fonts.borrow_mut().push(font);
        font
    }

    fn create(self: &Rc<Self>) {
        let class = w!("CarbonStrapNativeDialog");
        unsafe {
            if !CLASS.replace(true) {
                let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                    dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                    dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
                });
                RegisterClassExW(&WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(window_proc),
                    hInstance: platform::instance(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
                    lpszClassName: class,
                    ..Default::default()
                });
            }

            let client = match self.kind {
                Kind::Legacy2008 => (311, 122),
                Kind::Legacy2011 => (362, 131),
                Kind::Progress => (520, 320),
            };
            let style =
                if self.kind == Kind::Progress { WS_POPUP } else { WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU } | WS_CLIPCHILDREN;
            let mirrored = if i18n::right_to_left() { WS_EX_LAYOUTRTL } else { WINDOW_EX_STYLE(0) };
            let ex = WS_EX_APPWINDOW | WS_EX_CONTROLPARENT | mirrored;
            let mut frame = RECT { right: pixels(client.0), bottom: pixels(client.1), ..Default::default() };
            let _ = AdjustWindowRectEx(&mut frame, style, false, ex);
            let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);

            let title = HSTRING::from(SETTINGS.with(|s| s.bootstrapper_title.clone()));
            let hwnd = CreateWindowExW(ex, class, &title, style, 0, 0, w, h, active_window(), None, Some(platform::instance()), None)
                .expect("the window could not be created");
            self.hwnd.set(hwnd);
            DIALOGS.with_borrow_mut(|d| d.push(self.clone()));

            for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
                if let Some(handle) = icon().to_icon(GetSystemMetrics(metric).max(16) as u32) {
                    SendMessageW(hwnd, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(handle.0 as isize)));
                }
            }
            self.create_controls(mirrored);
        }
    }

    unsafe fn create_controls(&self, mirrored: WINDOW_EX_STYLE) {
        let child = |class: PCWSTR, text: &str, style: u32, area: Area| unsafe {
            let (r, style) = (scaled(area), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style));
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let text = HSTRING::from(text);
            CreateWindowExW(mirrored, class, &text, style, r.left, r.top, w, h, Some(self.hwnd.get()), None, Some(platform::instance()), None)
                .unwrap_or_default()
        };
        let set_font = |control: HWND, font: HFONT| unsafe {
            SendMessageW(control, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        };

        let (message, bar, cancel) = match self.kind {
            Kind::Legacy2008 => ((12, 16, 287, 17), (15, 47, 281, 20), (221, 83, 75, 23)),
            Kind::Legacy2011 => ((55, 23, 287, 17), (58, 51, 287, 26), (271, 83, 75, 23)),
            Kind::Progress => (PROGRESS_MESSAGE, (30, 242, 460, 20), CANCEL_IMAGE),
        };
        self.bar.set(child(w!("msctls_progress32"), "", 0, bar));
        unsafe {
            SendMessageW(self.bar.get(), PBM_SETRANGE32, Some(WPARAM(0)), Some(LPARAM(PROGRESS_MAXIMUM as isize)));
        }
        self.set_marquee(true);

        let (font, button_font) = match self.kind {
            Kind::Legacy2008 => (self.font(w!("Tahoma"), 8.25), self.font(w!("Tahoma"), 8.25)),
            Kind::Legacy2011 => (self.font(w!("Segoe UI"), 9.75), self.font(w!("Segoe UI"), 9.0)),
            Kind::Progress => {
                self.font(w!("Tahoma"), 11.25);
                self.font(w!("Tahoma"), 12.0);
                return;
            }
        };
        self.message.set(child(w!("STATIC"), "", SS_NOPREFIX, message));
        self.cancel.set(child(w!("BUTTON"), &tr(S::Common_Cancel), WS_TABSTOP.0 | BS_PUSHBUTTON as u32, cancel));
        set_font(self.message.get(), font);
        set_font(self.cancel.get(), button_font);
    }

    fn set_marquee(&self, on: bool) {
        if self.is_marquee.replace(on) == on {
            return;
        }
        // milliseconds for each step
        let speed = if self.kind == Kind::Progress { 20 } else { 33 };
        unsafe {
            let bar = self.bar.get();
            let style = GetWindowLongPtrW(bar, GWL_STYLE) as u32;
            let style = if on { style | PBS_MARQUEE } else { style & !PBS_MARQUEE };
            SetWindowLongPtrW(bar, GWL_STYLE, style as isize);
            SendMessageW(bar, PBM_SETMARQUEE, Some(WPARAM(on.into())), Some(LPARAM(speed)));
        }
    }

    fn invalidate(&self, area: Area) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd.get()), Some(&scaled(area)), false);
        }
    }

    unsafe fn paint(&self, dc: HDC) {
        unsafe {
            let draw_icon = |(x, y, w, h): Area| {
                if let Some(icon) = self.icon {
                    let _ = DrawIconEx(dc, pixels(x), pixels(y), icon, pixels(w), pixels(h), 0, None, DI_NORMAL);
                }
            };
            let Some(colours) = &self.colours else {
                draw_icon((19, 16, 32, 32));
                return;
            };

            let fill = |area: Area, colour: COLORREF| {
                let brush = CreateSolidBrush(colour);
                FillRect(dc, &scaled(area), brush);
                let _ = DeleteObject(brush.into());
            };
            fill((0, 0, 520, 320), colours.outside);
            fill((1, 1, 518, 318), colours.inside);
            draw_icon((213, 67, 92, 92));

            let write = |text: &str, area: Area, font: HFONT, colour: COLORREF, format: DRAW_TEXT_FORMAT| {
                let mut text: Vec<u16> = text.encode_utf16().collect();
                let before = SelectObject(dc, font.into());
                SetTextColor(dc, colour);
                SetBkMode(dc, TRANSPARENT);
                let mirrored = if i18n::right_to_left() { DT_RTLREADING } else { DT_LEFT };
                DrawTextW(dc, &mut text, &mut scaled(area), DT_CENTER | DT_NOPREFIX | format | mirrored);
                SelectObject(dc, before);
            };
            let fonts = self.fonts.borrow();
            write(&self.text.borrow(), PROGRESS_MESSAGE, fonts[0], colours.text, DT_WORDBREAK);

            if !self.cancel_enabled.get() {
                return;
            }
            if let Some(image) = colours.cancel[usize::from(self.hovered.get())] {
                let (memory, r) = (CreateCompatibleDC(Some(dc)), scaled(CANCEL_IMAGE));
                let before = SelectObject(memory, image.into());
                let _ = BitBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(memory), 0, 0, SRCCOPY);
                SelectObject(memory, before);
                let _ = DeleteDC(memory);
            }
            write(&tr(S::Common_Cancel), CANCEL_IMAGE, fonts[1], colours.cancel_text, DT_VCENTER | DT_SINGLELINE);
        }
    }

    fn set_hovered(&self, on: bool) {
        if self.hovered.replace(on) != on {
            self.invalidate(CANCEL_IMAGE);
        }
    }

    fn handle(self: &Rc<Self>, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let on_cancel_image = || self.colours.is_some() && self.cancel_enabled.get() && is_inside(&scaled(CANCEL_IMAGE), lparam);
        match message {
            WM_PAINT => unsafe {
                let mut info = PAINTSTRUCT::default();
                let dc = BeginPaint(self.hwnd.get(), &mut info);
                self.paint(dc);
                let _ = EndPaint(self.hwnd.get(), &info);
            },
            // everything is painted anyway
            WM_ERASEBKGND if self.colours.is_some() => return Some(LRESULT(1)),
            WM_MOUSEMOVE => {
                self.set_hovered(on_cancel_image());
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd.get(),
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
            }
            WM_MOUSELEAVE => self.set_hovered(false),
            WM_LBUTTONUP if on_cancel_image() => self.close_by_user(),
            WM_COMMAND if lparam.0 != 0 && lparam.0 == self.cancel.get().0 as isize && (wparam.0 >> 16) as u32 == BN_CLICKED => {
                self.close_by_user();
            }
            WM_CLOSE => self.close_by_user(),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn close_by_user(self: &Rc<Self>) {
        if self.closed.get() {
            return;
        }
        if !self.closing.get() {
            run_handler(&self.on_cancel);
        }
        self.destroy();
    }

    fn destroy(&self) {
        if self.closed.replace(true) {
            return;
        }
        // otherwise another program would come to the front
        enable_windows(self.disabled.take());
        unsafe {
            let _ = DestroyWindow(self.hwnd.get());
            for font in self.fonts.take() {
                let _ = DeleteObject(font.into());
            }
            for image in self.colours.iter().flat_map(|c| c.cancel).flatten() {
                let _ = DeleteObject(image.into());
            }
        }
        DIALOGS.with_borrow_mut(|d| d.retain(|x| !std::ptr::eq(&**x, self)));
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let dialog = DIALOGS.with_borrow(|d| d.iter().find(|d| d.hwnd.get() == hwnd).cloned());
    dialog
        .and_then(|d| platform::guard(|| d.handle(message, wparam, lparam)).flatten())
        .unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, message, wparam, lparam) })
}

impl View for Rc<Native> {
    fn update(&self, state: &State) {
        if self.closed.get() {
            return;
        }
        let message = state.message();
        if *self.text.borrow() != message {
            *self.text.borrow_mut() = message.to_owned();
            if self.colours.is_some() {
                self.invalidate(PROGRESS_MESSAGE);
            } else {
                unsafe {
                    let _ = SetWindowTextW(self.message.get(), &HSTRING::from(message));
                }
            }
        }

        self.set_marquee(state.is_marquee());
        unsafe {
            if !state.is_marquee() {
                SendMessageW(self.bar.get(), PBM_SETPOS, Some(WPARAM(state.value.max(0) as usize)), None);
            }
            self.cancel_enabled.set(state.cancel_enabled);
            if self.colours.is_some() {
                self.invalidate(CANCEL_IMAGE);
            } else {
                let _ = EnableWindow(self.cancel.get(), state.cancel_enabled);
                if self.kind == Kind::Legacy2011 {
                    let _ = ShowWindow(self.cancel.get(), if state.cancel_enabled { SW_SHOW } else { SW_HIDE });
                }
            }
        }
        self.taskbar.set(self.hwnd.get(), state.taskbar_progress());
    }

    fn close(&self) {
        self.closing.set(true);
        self.destroy();
    }

    fn show(&self) {
        if self.closed.get() {
            return;
        }
        unsafe {
            let hwnd = self.hwnd.get();
            let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let _ = GetMonitorInfoW(MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST), &mut monitor);
            let (area, mut frame) = (monitor.rcWork, RECT::default());
            let _ = GetWindowRect(hwnd, &mut frame);
            let x = area.left + (area.right - area.left - (frame.right - frame.left)) / 2;
            let y = area.top + (area.bottom - area.top - (frame.bottom - frame.top)) / 2;
            let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            *self.disabled.borrow_mut() = disable_others(hwnd);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        self.taskbar.refresh(self.hwnd.get());
        platform::run_loop(|| self.closed.get());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::bootstrapper::ProgressStyle;

    fn text_of(hwnd: HWND) -> String {
        let mut buffer = [0; 100];
        let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
        String::from_utf16_lossy(&buffer[..length as usize])
    }

    #[test]
    fn controls_follow_the_state() {
        platform::initialize();
        for kind in [Kind::Legacy2008, Kind::Legacy2011, Kind::Progress] {
            let cancelled = Rc::new(Cell::new(0));
            let count = cancelled.clone();
            let handler = CancelHandler::default();
            *handler.borrow_mut() = Some(Rc::new(move || count.set(count.get() + 1)));
            let dialog = Native::new(kind, handler);

            let state = State {
                messages: vec!["Upgrading & more".to_owned()],
                style: ProgressStyle::Continuous,
                value: 4200,
                cancel_enabled: true,
                ..Default::default()
            };
            dialog.update(&state);
            if kind != Kind::Progress {
                assert_eq!(text_of(dialog.message.get()), "Upgrading & more");
                assert!(unsafe { IsWindowEnabled(dialog.cancel.get()) }.as_bool());
            }
            assert_eq!(unsafe { SendMessageW(dialog.bar.get(), PBM_GETPOS, None, None) }.0, 4200, "{kind:?}");

            unsafe { SendMessageW(dialog.hwnd.get(), WM_CLOSE, None, None) };
            assert!(dialog.closed.get());
            assert_eq!(cancelled.get(), 1);
            dialog.close();
            assert_eq!(cancelled.get(), 1);
        }
    }
}
