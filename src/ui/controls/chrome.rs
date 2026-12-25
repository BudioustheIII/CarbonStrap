//! The top of windows, and messages that slide in.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

use super::{basic::*, button::*};
use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Animated, Brush, Effect},
    image::Picture,
    platform,
    text::{MEDIUM, Symbol},
    theme::{Color, Res, argb},
    window::Window,
};

const CLOSE: &str = "M36,41.1,6.15,71a3.44,3.44,0,0,1-2.53,1A3.55,3.55,0,0,1,0,68.38a3.44,3.44,0,0,1,1.05-2.53L30.9,36,1.05,6.15A3.49,3.49,0,0,1,0,3.59,3.51,3.51,0,0,1,.28,2.18,3.42,3.42,0,0,1,1.05,1,3.82,3.82,0,0,1,2.21.28,3.58,3.58,0,0,1,3.62,0,3.44,3.44,0,0,1,6.15,1.05L36,30.9,65.85,1.05a3.49,3.49,0,0,1,2.56-1A3.39,3.39,0,0,1,69.8.28,3.8,3.8,0,0,1,71,1.05a3.8,3.8,0,0,1,.77,1.15A3.39,3.39,0,0,1,72,3.59a3.49,3.49,0,0,1-1,2.56L41.1,36,71,65.85a3.44,3.44,0,0,1,1,2.53,3.58,3.58,0,0,1-.28,1.41A3.82,3.82,0,0,1,71,71a3.42,3.42,0,0,1-1.14.77,3.66,3.66,0,0,1-4-.77Z";
const MINIMIZE: &str = "M3.59,7.21A3.56,3.56,0,0,1,2.2,6.93a3.66,3.66,0,0,1-1.15-.78A3.88,3.88,0,0,1,.28,5,3.42,3.42,0,0,1,0,3.62,3.45,3.45,0,0,1,.28,2.23a4.12,4.12,0,0,1,.77-1.16A3.52,3.52,0,0,1,2.2.28,3.39,3.39,0,0,1,3.59,0H68.41A3.39,3.39,0,0,1,69.8.28,3.52,3.52,0,0,1,71,1.07a4.12,4.12,0,0,1,.77,1.16A3.45,3.45,0,0,1,72,3.62,3.42,3.42,0,0,1,71.72,5,3.88,3.88,0,0,1,71,6.15a3.66,3.66,0,0,1-1.15.78,3.56,3.56,0,0,1-1.39.28Z";
const MAXIMIZE: &str = "M10.62,72a9.92,9.92,0,0,1-4-.86A11.15,11.15,0,0,1,.86,65.43,9.92,9.92,0,0,1,0,61.38V10.62a9.92,9.92,0,0,1,.86-4A11.15,11.15,0,0,1,6.57.86a9.92,9.92,0,0,1,4-.86H61.38a9.92,9.92,0,0,1,4.05.86,11.15,11.15,0,0,1,5.71,5.71,9.92,9.92,0,0,1,.86,4V61.38a9.92,9.92,0,0,1-.86,4.05,11.15,11.15,0,0,1-5.71,5.71,9.92,9.92,0,0,1-4.05.86Zm50.59-7.21a3.45,3.45,0,0,0,1.39-.28,3.62,3.62,0,0,0,1.91-1.91,3.45,3.45,0,0,0,.28-1.39V10.79a3.45,3.45,0,0,0-.28-1.39A3.62,3.62,0,0,0,62.6,7.49a3.45,3.45,0,0,0-1.39-.28H10.79a3.45,3.45,0,0,0-1.39.28A3.62,3.62,0,0,0,7.49,9.4a3.45,3.45,0,0,0-.28,1.39V61.21a3.45,3.45,0,0,0,.28,1.39A3.62,3.62,0,0,0,9.4,64.51a3.45,3.45,0,0,0,1.39.28Z";

pub struct TitleBarOptions {
    pub icon: bool,
    pub minimize: bool,
    pub maximize: bool,
    pub close: bool,
    pub padding: f32,
}

impl Default for TitleBarOptions {
    fn default() -> Self {
        Self { icon: false, minimize: false, maximize: false, close: true, padding: 8.0 }
    }
}

fn caption_button(data: &str, height: f32, is_close: bool, action: impl Fn() + 'static) -> El {
    // the outlines are 72 units wide
    let glyph = vector_path(data, None).width(10).height(height).centered();
    let el = clickable(glyph, move |s| Look {
        background: Some(match (s.hovered, is_close) {
            (true, true) => Res::PaletteRedColor.into(),
            (true, false) => Brush::ResOpacity(Res::TextFillColorPrimary, 0.09),
            _ => Color::TRANSPARENT.into(),
        }),
        border: None,
        foreground: Some(if s.hovered && is_close { Color::WHITE.into() } else { Res::TextFillColorPrimary.into() }),
    });
    el.width(44).height(30).clicked(action)
}

/// The bar the window is moved with
pub fn title_bar(window: &Rc<Window>, title: &str, options: TitleBarOptions) -> (El, Label) {
    let weak = Rc::downgrade(window);
    let on_window = move |action: fn(&Rc<Window>)| {
        let weak: Weak<Window> = weak.clone();
        move || {
            if let Some(window) = weak.upgrade() {
                action(&window);
            }
        }
    };

    let label = text(title).trim();
    let icon = options.icon.then(|| {
        image(Picture::load(crate::assets::APP_ICON).ok()).width(16).height(16).margin((0, 0, 6, 0)).vertical(Place::Center)
    });
    let name = grid(&[AUTO, STAR], &[])
        .margin(options.padding)
        .child_if(icon)
        .child((&label).font_size(12).vertical(Place::Center).column(1));

    let buttons = row().vertical(Place::Start);
    if options.minimize {
        buttons.add(&caption_button(MINIMIZE, 1.0, false, on_window(|w| w.minimize())));
    }
    if options.maximize {
        let button = caption_button(MAXIMIZE, 10.0, false, on_window(|w| w.toggle_maximized()));
        window.set_snap_button(&button);
        buttons.add(&button);
    }
    if options.close {
        buttons.add(&caption_button(CLOSE, 10.0, true, on_window(|w| w.close())));
    }

    // an empty box can be hit everywhere
    let bar = border(Some(Color::TRANSPARENT.into()), None, 0, 0, 0)
        .min_height(if options.close { 30 } else { 0 })
        .with(|p| p.caption = true)
        .child(grid(&[STAR, AUTO], &[]).child(name).child(buttons.column(1)));
    (bar, label)
}

/// A message at the bottom of a window that goes away again
pub struct Snackbar {
    pub el: El,
    shown: Rc<Cell<bool>>,
    timer: Cell<Option<usize>>,
    content: RefCell<Option<El>>,
}

impl Snackbar {
    pub fn new() -> Rc<Self> {
        let el = panel().vertical(Place::End).margin((200, 0, 200, 20)).above(10).visible(false);
        let shown = Rc::new(Cell::new(false));
        let (state, slide, weak) = (shown.clone(), Animated::starting_at(0.0), Rc::downgrade(&el));
        el.set_motion(move |canvas, _| {
            let duration = Duration::from_millis(if state.get() { 260 } else { 320 });
            let at = slide.get(canvas, f32::from(u8::from(state.get())), duration);
            if at <= 0.0 && !state.get() {
                let weak = weak.clone();
                platform::defer(move || {
                    if let Some(el) = weak.upgrade() {
                        el.set_visible(false);
                    }
                });
            }
            (windows_numerics::Matrix3x2::translation(0.0, (1.0 - at) * 200.0), at)
        });
        Rc::new(Self { el, shown, timer: Cell::new(None), content: RefCell::default() })
    }

    pub fn show(self: &Rc<Self>, icon: Symbol, title: &str, message: &str, appearance: Appearance, timeout: Duration) {
        let coloured = appearance.fill();
        let (background, foreground, secondary): (Brush, Brush, Brush) = match coloured {
            Some(fill) => (fill.into(), Color::WHITE.into(), argb(0xC5FF_FFFF).into()),
            None => (
                Res::SystemFillColorSolidNeutralBackground.into(),
                Res::TextFillColorPrimary.into(),
                Res::TextFillColorTertiary.into(),
            ),
        };
        let this = Rc::downgrade(self);
        let close = clickable(symbol(Symbol::DISMISS48, 14), |s| Look {
            background: Some(if s.hovered { argb(0x20FF_FFFF) } else { Color::TRANSPARENT }.into()),
            border: None,
            foreground: None,
        });
        close.widget::<Boxed>().padding.set(6.into());
        let close = close.margin((12, 0, 0, 0)).vertical(Place::Center).column(2).clicked(move || {
            if let Some(this) = this.upgrade() {
                this.hide();
            }
        });
        let texts = stack()
            .vertical(Place::Center)
            .column(1)
            .child(text(title).wrap().weight(MEDIUM))
            .child(text(message).wrap().font_size(12).foreground(secondary));
        let content = grid(&[AUTO, STAR, AUTO], &[])
            .child(symbol(icon, 26).margin((0, 0, 12, 0)).vertical(Place::Center))
            .child(texts)
            .child(close);
        let bar = border(Some(background), Some(Brush::Elevation), 1, 12, 6)
            .min_height(68)
            .foreground(foreground)
            .with(|p| {
                p.effect = Some(Effect::Shadow { radius: 30.0, offset: point(0.0, 2.0), color: Color::BLACK, opacity: 0.4 })
            })
            .child(content);
        self.el.set_children([bar.clone()]);
        *self.content.borrow_mut() = Some(bar);
        self.shown.set(true);
        self.el.set_visible(true);
        self.el.invalidate();

        if let Some(timer) = self.timer.take() {
            platform::cancel_timer(timer);
        }
        let this = Rc::downgrade(self);
        self.timer.set(Some(platform::set_timeout(timeout, move || {
            if let Some(this) = this.upgrade() {
                this.timer.set(None);
                this.hide();
            }
        })));
    }

    pub fn hide(&self) {
        self.shown.set(false);
        self.el.invalidate();
    }
}
