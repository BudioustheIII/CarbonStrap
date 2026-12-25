//! Colours of the light and dark themes and of the accent chosen in Windows.

use std::{cell::RefCell, rc::Rc};

use windows::Win32::{Graphics::Dwm::DwmGetColorizationColor, System::LibraryLoader::{GetProcAddress, LoadLibraryW}};

use crate::app;

include!(concat!(env!("OUT_DIR"), "/colours.rs"));

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = argb(0x00FF_FFFF);
    pub const WHITE: Color = argb(0xFFFF_FFFF);
    pub const BLACK: Color = argb(0xFF00_0000);
}

pub const fn argb(v: u32) -> Color {
    Color { a: (v >> 24) as u8, r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 }
}

pub struct Palette {
    pub dark: bool,
    colours: [Color; RES_COUNT],
}

impl Palette {
    /// The colours of a theme before they are adjusted to the accent
    fn plain(dark: bool) -> Self {
        let table = if dark { &DARK } else { &LIGHT };
        Self { dark, colours: std::array::from_fn(|i| argb(table[i])) }
    }

    pub fn new(dark: bool, accent: Color) -> Self {
        let mut palette = Self::plain(dark);
        palette.set_accents(dark, accent);

        let on_accent = if to_hsv(palette.get(Res::SystemAccentColorSecondary)).2 > 80.0 {
            [0xFF00_0000, 0x8000_0000, 0x7700_0000, 0x0000_0000, 0x5D00_0000]
        } else {
            [0xFFFF_FFFF, 0x80FF_FFFF, 0x87FF_FFFF, 0xFFFF_FFFF, 0x5DFF_FFFF]
        };
        let names = [
            Res::TextOnAccentFillColorPrimary,
            Res::TextOnAccentFillColorSecondary,
            Res::TextOnAccentFillColorDisabled,
            Res::TextOnAccentFillColorSelectedText,
            Res::AccentTextFillColorDisabled,
        ];
        for (name, colour) in names.into_iter().zip(on_accent) {
            palette.colours[name as usize] = argb(colour);
        }

        palette
    }

    /// A theme just for one window. Accents still follow the theme of the app then.
    pub fn local(dark: bool) -> Self {
        let mut palette = Self::plain(dark);
        let app = current();
        for name in [
            Res::SystemAccentColor,
            Res::SystemAccentColorPrimary,
            Res::SystemAccentColorSecondary,
            Res::SystemAccentColorTertiary,
        ] {
            palette.colours[name as usize] = app.get(name);
        }
        palette
    }

    fn set_accents(&mut self, dark: bool, accent: Color) {
        let shades = if dark {
            [adjust(accent, 15.0, -12.0), adjust(accent, 30.0, -24.0), adjust(accent, 45.0, -36.0)]
        } else {
            [adjust(accent, -5.0, 0.0), adjust(accent, -10.0, 0.0), adjust(accent, -15.0, 0.0)]
        };
        self.colours[Res::SystemAccentColor as usize] = accent;
        self.colours[Res::SystemAccentColorPrimary as usize] = shades[0];
        self.colours[Res::SystemAccentColorSecondary as usize] = shades[1];
        self.colours[Res::SystemAccentColorTertiary as usize] = shades[2];
    }

    pub fn get(&self, name: Res) -> Color {
        self.colours[name as usize]
    }
}

pub fn resource(name: &str) -> Option<Res> {
    // the enum has the same order as the names
    let index = RES_NAMES.iter().position(|n| *n == name)?;
    (index < RES_COUNT).then(|| unsafe { std::mem::transmute::<u16, Res>(index as u16) })
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Palette>>> = const { RefCell::new(None) };
}

pub fn current() -> Rc<Palette> {
    CURRENT.with_borrow_mut(|c| {
        c.get_or_insert_with(|| Rc::new(Palette::new(app::SETTINGS.with(|s| s.theme).is_dark(), system_accent()))).clone()
    })
}

/// Applies the theme from the settings to everything
pub fn apply() {
    set(app::SETTINGS.with(|s| s.theme).is_dark(), system_accent());
}

pub fn set(dark: bool, accent: Color) {
    CURRENT.set(Some(Rc::new(Palette::new(dark, accent))));
}

#[repr(C)]
#[derive(Default)]
struct ColorizationParameters {
    color: u32,
    after_glow: u32,
    intensity: u32,
    after_glow_balance: u32,
    blur_balance: u32,
    glass_reflection_intensity: u32,
    opaque_blend: u32,
}

fn system_accent() -> Color {
    unsafe {
        // undocumented, but this is the colour before Windows adjusts it for window frames
        type GetParameters = unsafe extern "system" fn(*mut ColorizationParameters) -> i32;
        let function = LoadLibraryW(windows::core::w!("dwmapi.dll"))
            .ok()
            .and_then(|library| GetProcAddress(library, windows::core::PCSTR(127 as *const u8)));
        if let Some(function) = function {
            let get: GetParameters = std::mem::transmute(function);
            let mut parameters = ColorizationParameters::default();
            if get(&mut parameters) >= 0 {
                return argb(parameters.color | 0xFF00_0000);
            }
        }

        let (mut colour, mut opaque) = (0, Default::default());
        match DwmGetColorizationColor(&mut colour, &mut opaque) {
            Ok(()) => argb(colour | 0xFF00_0000),
            Err(_) => Color::WHITE,
        }
    }
}

/// Hue in degrees, saturation and brightness in percent
fn to_hsv(c: Color) -> (f32, f32, f32) {
    let (r, g, b) = (f32::from(c.r), f32::from(c.g), f32::from(c.b));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max <= 0.0 {
        return (0.0, 0.0, 0.0);
    }

    let delta = (max - min) / 255.0;
    let value = max / 255.0;
    if delta <= 0.0 {
        return (0.0, 0.0, value * 100.0);
    }

    let mut hue = if max == r {
        (g - b) / 255.0 / delta
    } else if max == g {
        2.0 + (b - r) / 255.0 / delta
    } else {
        4.0 + (r - g) / 255.0 / delta
    };
    if hue < 0.0 {
        // sixths of a circle and degrees are mixed up here, but a full circle comes out the same
        hue += 360.0;
    }
    (hue * 60.0, delta / value * 100.0, value * 100.0)
}

fn from_hsv(hue: f32, saturation: f32, brightness: f32) -> (u8, u8, u8) {
    let byte = |v: f32| (v * 255.0 + 0.5) as i32 as u8;
    let brightness = brightness / 100.0;
    if saturation.abs() <= 0.01 {
        let grey = byte(brightness);
        return (grey, grey, grey);
    }

    let hue = hue / 360.0;
    let saturation = saturation / 100.0;
    let angle = (hue - hue.floor()) * 6.0;
    let f = angle - angle.floor();
    let p = byte(brightness * (1.0 - saturation));
    let q = byte(brightness * (1.0 - saturation * f));
    let t = byte(brightness * (1.0 - saturation * (1.0 - f)));
    let v = byte(brightness);

    match angle as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        5 => (v, p, q),
        _ => (0, 0, 0),
    }
}

fn adjust(c: Color, brightness: f32, saturation: f32) -> Color {
    let (h, s, v) = to_hsv(c);
    let (r, g, b) = from_hsv(h, (s + saturation).clamp(0.0, 100.0), (v + brightness).clamp(0.0, 100.0));
    Color { r, g, b, a: c.a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_have_names() {
        assert_eq!(resource("TextFillColorPrimary"), Some(Res::TextFillColorPrimary));
        assert_eq!(resource("SystemAccentColorTertiary"), Some(Res::SystemAccentColorTertiary));
        assert_eq!(resource("Nothing"), None);
    }

    #[test]
    fn accents() {
        let blue = argb(0xFF00_78D4);
        let (h, s, v) = to_hsv(blue);
        assert_eq!((h.round(), s.round(), v.round()), (206.0, 100.0, 83.0));
        assert_eq!(from_hsv(h, s, v), (0x00, 0x78, 0xD4));

        let dark = Palette::new(true, blue);
        assert_eq!(dark.get(Res::SystemAccentColor), blue);
        // brighter, so that text on it has to be black
        assert_eq!(dark.get(Res::TextOnAccentFillColorPrimary), Color::BLACK);
        let light = Palette::new(false, blue);
        assert_eq!(light.get(Res::TextOnAccentFillColorPrimary), Color::WHITE);
    }

    /// Reds have hues below zero in between
    #[test]
    fn red_accents() {
        let (h, s, v) = to_hsv(argb(0xFFE8_1123));
        let (r, g, b) = from_hsv(h, s, v);
        assert!(r.abs_diff(0xE8) <= 1 && g.abs_diff(0x11) <= 1 && b.abs_diff(0x23) <= 1, "{r} {g} {b}");
    }
}
