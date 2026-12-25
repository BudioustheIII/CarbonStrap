//! Turns the attributes of a theme into values, with the rules and messages of WPF.

use std::fmt::Display;

use crate::{
    error::{Error, Kind, Result},
    i18n,
    ui::{
        controls::{Track, TrackSize},
        geometry::*,
        gfx::{Brush, Cap, Join, Spread, Stretch, Tile},
        element::{Place, Visibility},
        text::{Align, Trim, Wrap},
        theme::{self, Color, Res, argb},
        window::Corner,
    },
};

/// An error in the language of the user, and in English for the log
pub fn error(name: &str, args: &[&dyn Display]) -> Error {
    let name = format!("CustomTheme.Errors.{name}");
    let mut error = Error::new(Kind::CustomTheme, i18n::format(&i18n::tr_name(&name), args));
    error.english = Some(i18n::format(&i18n::tr_name_english(&name), args));
    error
}

fn invalid(value: &str, kind: &str) -> Error {
    Error::new(Kind::Format, format!("{value} is not a valid value for {kind}."))
}

/// A value that can be written as an attribute
pub trait Value: Sized {
    fn read(text: &str) -> Result<Self>;
}

pub fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    match text {
        "NaN" => return Some(f64::NAN),
        "Infinity" | "∞" => return Some(f64::INFINITY),
        "-Infinity" | "-∞" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    // Rust knows more names for these
    let plain = text.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E'));
    plain.then(|| text.parse().ok()).flatten()
}

impl Value for f64 {
    fn read(text: &str) -> Result<Self> {
        number(text).ok_or_else(|| invalid(text, "Double"))
    }
}

impl Value for i32 {
    fn read(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        let lower = trimmed.to_lowercase();
        let hex = ["#", "0x", "&h"].iter().find_map(|p| lower.strip_prefix(p));
        match hex {
            Some(hex) => u32::from_str_radix(hex, 16).ok().map(|v| v as i32),
            None => trimmed.parse().ok(),
        }
        .ok_or_else(|| invalid(text, "Int32"))
    }
}

impl Value for bool {
    fn read(text: &str) -> Result<Self> {
        match text.trim().to_lowercase().as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(invalid(text, "Boolean")),
        }
    }
}

macro_rules! names {
    ($($target:ty, $name:literal: $($text:literal => $value:expr),+;)+) => {$(
        impl Value for $target {
            fn read(text: &str) -> Result<Self> {
                let known: &[(&str, $target)] = &[$(($text, $value)),+];
                let wanted = text.trim();
                known
                    .iter()
                    .enumerate()
                    // the position of a name is allowed as well
                    .find(|(i, k)| k.0.eq_ignore_ascii_case(wanted) || wanted.parse() == Ok(*i))
                    .map(|(_, k)| k.1)
                    .ok_or_else(|| invalid(text, $name))
            }
        }
    )+};
}

// some share a type here that are different ones in WPF

#[derive(Clone, Copy)]
pub struct Horizontal(pub Place);
#[derive(Clone, Copy)]
pub struct Vertical(pub Place);
#[derive(Clone, Copy)]
pub struct AlignX(pub f32);
#[derive(Clone, Copy)]
pub struct AlignY(pub f32);
/// Whether an image may grow and shrink
#[derive(Clone, Copy)]
pub struct Directions(pub bool, pub bool);
/// Whether positions are parts of the painted area
#[derive(Clone, Copy)]
pub struct Relative(pub bool);
#[derive(Clone, Copy)]
pub struct LinearLight(pub bool);
/// Whether lines have exactly the height that is given
#[derive(Clone, Copy)]
pub struct ExactHeight(pub bool);
#[derive(Clone, Copy)]
pub struct IsHorizontal(pub bool);
/// Only checked, Direct2D has nothing similar
#[derive(Clone, Copy)]
pub struct Ignored;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LocalTheme {
    Default,
    Light,
    Dark,
}
/// As above, for the kernel of the blur effect
#[derive(Clone, Copy)]
pub struct Kernel;

names! {
    Visibility, "Visibility":
        "Visible" => Visibility::Visible, "Hidden" => Visibility::Hidden, "Collapsed" => Visibility::Collapsed;
    Horizontal, "HorizontalAlignment":
        "Left" => Horizontal(Place::Start), "Center" => Horizontal(Place::Center), "Right" => Horizontal(Place::End),
        "Stretch" => Horizontal(Place::Stretch);
    Vertical, "VerticalAlignment":
        "Top" => Vertical(Place::Start), "Center" => Vertical(Place::Center), "Bottom" => Vertical(Place::End),
        "Stretch" => Vertical(Place::Stretch);
    AlignX, "AlignmentX": "Left" => AlignX(0.0), "Center" => AlignX(0.5), "Right" => AlignX(1.0);
    AlignY, "AlignmentY": "Top" => AlignY(0.0), "Center" => AlignY(0.5), "Bottom" => AlignY(1.0);
    Stretch, "Stretch":
        "None" => Stretch::None, "Fill" => Stretch::Fill, "Uniform" => Stretch::Uniform, "UniformToFill" => Stretch::UniformToFill;
    Directions, "StretchDirection":
        "UpOnly" => Directions(true, false), "DownOnly" => Directions(false, true), "Both" => Directions(true, true);
    Tile, "TileMode":
        "None" => Tile::None, "FlipX" => Tile::FlipX, "FlipY" => Tile::FlipY, "FlipXY" => Tile::FlipXY, "Tile" => Tile::Tile;
    Relative, "BrushMappingMode": "Absolute" => Relative(false), "RelativeToBoundingBox" => Relative(true);
    LinearLight, "ColorInterpolationMode":
        "ScRgbLinearInterpolation" => LinearLight(true), "SRgbLinearInterpolation" => LinearLight(false);
    Spread, "GradientSpreadMethod": "Pad" => Spread::Pad, "Reflect" => Spread::Reflect, "Repeat" => Spread::Repeat;
    Cap, "PenLineCap":
        "Flat" => Cap::Flat, "Square" => Cap::Square, "Round" => Cap::Round, "Triangle" => Cap::Triangle;
    Join, "PenLineJoin": "Miter" => Join::Miter, "Bevel" => Join::Bevel, "Round" => Join::Round;
    Kernel, "KernelType": "Gaussian" => Kernel, "Box" => Kernel;
    Ignored, "RenderingBias": "Performance" => Ignored, "Quality" => Ignored;
    ExactHeight, "LineStackingStrategy": "BlockLineHeight" => ExactHeight(true), "MaxHeight" => ExactHeight(false);
    Align, "TextAlignment":
        "Left" => Align::Left, "Right" => Align::Right, "Center" => Align::Center, "Justify" => Align::Justify;
    Trim, "TextTrimming": "None" => Trim::None, "CharacterEllipsis" => Trim::Character, "WordEllipsis" => Trim::Word;
    Wrap, "TextWrapping": "WrapWithOverflow" => Wrap::WholeWords, "NoWrap" => Wrap::None, "Wrap" => Wrap::Word;
    IsHorizontal, "Orientation": "Horizontal" => IsHorizontal(true), "Vertical" => IsHorizontal(false);
    Corner, "WindowCornerPreference":
        "Default" => Corner::Default, "DoNotRound" => Corner::Square, "Round" => Corner::Round, "RoundSmall" => Corner::RoundSmall;
    LocalTheme, "Theme": "Default" => LocalTheme::Default, "Light" => LocalTheme::Light, "Dark" => LocalTheme::Dark;
}

/// Parts separated by a comma or by spaces
fn parts(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for part in text.split(',') {
        let before = found.len();
        found.extend(part.split_whitespace());
        if found.len() == before {
            // nothing between two commas, which is no number either
            found.push("");
        }
    }
    found
}

/// A length, which can have a unit
fn length(text: &str) -> Result<f32> {
    let text = text.trim();
    let lower = text.to_lowercase();
    if lower == "auto" {
        return Ok(f32::NAN);
    }
    let units = [("px", 1.0), ("in", 96.0), ("cm", 96.0 / 2.54), ("pt", 96.0 / 72.0)];
    let (value, factor) = units.iter().find_map(|(u, f)| lower.strip_suffix(u).map(|v| (v, *f))).unwrap_or((&lower, 1.0));
    let value = if value.is_empty() && !lower.is_empty() { Some(0.0) } else { number(value) };
    value
        .map(|v| (v * factor) as f32)
        .ok_or_else(|| Error::new(Kind::Format, format!("The input string '{text}' was not in a correct format.")))
}

fn numbers(text: &str) -> Result<Vec<f32>> {
    parts(text).into_iter().map(|p| f64::read(p).map(|v| v as f32)).collect()
}

fn wrong_count(text: &str, kind: &str) -> Error {
    Error::new(Kind::Format, format!("'{text}' value is not a valid {kind}."))
}

impl Value for Thickness {
    fn read(text: &str) -> Result<Self> {
        // a missing value counts as nothing
        let values = parts(text).into_iter().map(|p| length(p).map(|v| if v.is_nan() { 0.0 } else { v }));
        match values.collect::<Result<Vec<_>>>()?[..] {
            [all] => Ok(all.into()),
            [h, v] => Ok((h, v).into()),
            [l, t, r, b] => Ok((l, t, r, b).into()),
            _ => Err(wrong_count(text, "Thickness")),
        }
    }
}

impl Value for Corners {
    fn read(text: &str) -> Result<Self> {
        match numbers(text)?[..] {
            [all] => Ok(all.into()),
            [tl, tr, br, bl] => Ok((tl, tr, br, bl).into()),
            _ => Err(wrong_count(text, "CornerRadius")),
        }
    }
}

impl Value for Point {
    fn read(text: &str) -> Result<Self> {
        match numbers(text)?[..] {
            [x, y] => Ok(point(x, y)),
            _ => Err(wrong_count(text, "Point")),
        }
    }
}

impl Value for Rect {
    fn read(text: &str) -> Result<Self> {
        if text.trim() == "Empty" {
            return Ok(Rect::default());
        }
        match numbers(text)?[..] {
            [_, _, w, h] if w < 0.0 || h < 0.0 => {
                Err(Error::new(Kind::Other, "Width and Height must be non-negative."))
            }
            [x, y, w, h] => Ok(rect(x, y, w, h)),
            _ => Err(wrong_count(text, "Rect")),
        }
    }
}

/// The size of a row or column
impl Value for Track {
    fn read(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        if let Some(share) = trimmed.strip_suffix('*') {
            let share = share.trim();
            return Ok(Track::Star(if share.is_empty() { 1.0 } else { f64::read(share)? as f32 }));
        }
        let length = length(trimmed)?;
        Ok(if length.is_nan() { Track::Auto } else { Track::Px(length) })
    }
}

/// Adds limits to the size of a row or column
pub fn limited(track: Track, min: f64, max: f64) -> Track {
    if min <= 0.0 && max == f64::INFINITY {
        return track;
    }
    let size = match track {
        Track::Auto => TrackSize::Auto,
        Track::Px(v) => TrackSize::Px(v),
        Track::Star(v) => TrackSize::Star(v),
        other => return other,
    };
    Track::Between(size, min as f32, max as f32)
}

/// How often an animation is shown
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Repeat {
    Forever,
    Times(f32),
    Seconds(f32),
}

impl Value for Repeat {
    fn read(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        if trimmed.eq_ignore_ascii_case("forever") {
            return Ok(Self::Forever);
        }
        if let Some(count) = trimmed.strip_suffix(['x', 'X']) {
            return f64::read(count).map(|c| Self::Times(c as f32));
        }
        // [days.]hours:minutes[:seconds], or only days
        let wrong = || Error::new(Kind::Format, format!("String '{trimmed}' was not recognized as a valid TimeSpan."));
        let values: Vec<&str> = trimmed.split(':').collect();
        let read = |v: &str| number(v).filter(|v| *v >= 0.0).ok_or_else(wrong);
        let (days, hours) = match values[0].split_once('.') {
            Some((days, hours)) if values.len() > 1 => (read(days)?, read(hours)?),
            _ if values.len() == 1 => (read(values[0])?, 0.0),
            _ => (0.0, read(values[0])?),
        };
        let (minutes, seconds) = match values[1..] {
            [] => (0.0, 0.0),
            [m] => (read(m)?, 0.0),
            [m, s] => (read(m)?, read(s)?),
            _ => return Err(wrong()),
        };
        Ok(Self::Seconds((((days * 24.0 + hours) * 60.0 + minutes) * 60.0 + seconds) as f32))
    }
}

impl Value for Color {
    fn read(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        let wrong = || Error::new(Kind::Format, "Token is not valid.");
        if let Some(hex) = trimmed.strip_prefix('#') {
            if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(wrong());
            }
            let value = u32::from_str_radix(hex, 16).map_err(|_| wrong())?;
            // every digit counts twice
            let doubled = |v: u32| (0..4).fold(0, |all, i| all | (v >> (4 * i) & 0xF) * 0x11 << (8 * i));
            return match hex.len() {
                3 => Ok(argb(0xFF00_0000 | doubled(value))),
                4 => Ok(argb(doubled(value))),
                6 => Ok(argb(0xFF00_0000 | value)),
                8 => Ok(argb(value)),
                _ => Err(wrong()),
            };
        }
        if let Some(values) = trimmed.strip_prefix("sc#") {
            // light is not perceived the way it is measured
            let shade = |v: f32| {
                let v = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
                (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            };
            return match numbers(values)?[..] {
                [r, g, b] => Ok(Color { a: 255, r: shade(r), g: shade(g), b: shade(b) }),
                [a, r, g, b] => Ok(Color { a: (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8, r: shade(r), g: shade(g), b: shade(b) }),
                _ => Err(wrong()),
            };
        }
        let lower = trimmed.to_lowercase();
        if lower == "transparent" {
            return Ok(Color::TRANSPARENT);
        }
        NAMED.iter().find(|(name, _)| *name == lower).map(|(_, v)| argb(0xFF00_0000 | v)).ok_or_else(wrong)
    }
}

pub fn with_opacity(colour: Color, opacity: f64) -> Color {
    Color { a: (f64::from(colour.a) * opacity.clamp(0.0, 1.0)).round() as u8, ..colour }
}

/// A brush of the theme by the name WPF UI gives it
pub fn theme_brush(name: &str) -> Option<Brush> {
    let elevation = ["ControlElevationBorderBrush", "CircleElevationBorderBrush", "AccentControlElevationBorderBrush"];
    if elevation.contains(&name) {
        return Some(Brush::Elevation);
    }
    let brush: Res = match name {
        "ApplicationBackgroundBrush" => Res::ApplicationBackgroundColor,
        "SystemAccentBrush" => Res::SystemAccentColor,
        "AccentTextFillColorPrimaryBrush" => Res::SystemAccentColorTertiary,
        "AccentTextFillColorSecondaryBrush" => Res::SystemAccentColorTertiary,
        "AccentTextFillColorTertiaryBrush" => Res::SystemAccentColorSecondary,
        "AccentFillColorDefaultBrush" => Res::SystemAccentColorSecondary,
        "AccentFillColorSecondaryBrush" => return Some(Brush::ResOpacity(Res::SystemAccentColorSecondary, 0.9)),
        "AccentFillColorTertiaryBrush" => return Some(Brush::ResOpacity(Res::SystemAccentColorSecondary, 0.8)),
        "SystemFillColorAttentionBrush" => Res::SystemAccentColorSecondary,
        _ => {
            let base = name.strip_suffix("Brush")?;
            theme::resource(base).or_else(|| theme::resource(&format!("{base}Color")))?
        }
    };
    Some(brush.into())
}

/// The names of colours that WPF knows
const NAMED: [(&str, u32); 140] = [
    ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF), ("aquamarine", 0x7FFFD4), ("azure", 0xF0FFFF),
    ("beige", 0xF5F5DC), ("bisque", 0xFFE4C4), ("black", 0x000000), ("blanchedalmond", 0xFFEBCD), ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A), ("burlywood", 0xDEB887), ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E), ("coral", 0xFF7F50), ("cornflowerblue", 0x6495ED), ("cornsilk", 0xFFF8DC), ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF), ("darkblue", 0x00008B), ("darkcyan", 0x008B8B), ("darkgoldenrod", 0xB8860B), ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400), ("darkkhaki", 0xBDB76B), ("darkmagenta", 0x8B008B), ("darkolivegreen", 0x556B2F), ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC), ("darkred", 0x8B0000), ("darksalmon", 0xE9967A), ("darkseagreen", 0x8FBC8F), ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F), ("darkturquoise", 0x00CED1), ("darkviolet", 0x9400D3), ("deeppink", 0xFF1493), ("deepskyblue", 0x00BFFF),
    ("dimgray", 0x696969), ("dodgerblue", 0x1E90FF), ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0), ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF), ("gainsboro", 0xDCDCDC), ("ghostwhite", 0xF8F8FF), ("gold", 0xFFD700), ("goldenrod", 0xDAA520),
    ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xADFF2F), ("honeydew", 0xF0FFF0), ("hotpink", 0xFF69B4),
    ("indianred", 0xCD5C5C), ("indigo", 0x4B0082), ("ivory", 0xFFFFF0), ("khaki", 0xF0E68C), ("lavender", 0xE6E6FA),
    ("lavenderblush", 0xFFF0F5), ("lawngreen", 0x7CFC00), ("lemonchiffon", 0xFFFACD), ("lightblue", 0xADD8E6), ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF), ("lightgoldenrodyellow", 0xFAFAD2), ("lightgray", 0xD3D3D3), ("lightgreen", 0x90EE90), ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A), ("lightseagreen", 0x20B2AA), ("lightskyblue", 0x87CEFA), ("lightslategray", 0x778899), ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00), ("limegreen", 0x32CD32), ("linen", 0xFAF0E6), ("magenta", 0xFF00FF),
    ("maroon", 0x800000), ("mediumaquamarine", 0x66CDAA), ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3), ("mediumpurple", 0x9370DB),
    ("mediumseagreen", 0x3CB371), ("mediumslateblue", 0x7B68EE), ("mediumspringgreen", 0x00FA9A), ("mediumturquoise", 0x48D1CC), ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970), ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1), ("moccasin", 0xFFE4B5), ("navajowhite", 0xFFDEAD),
    ("navy", 0x000080), ("oldlace", 0xFDF5E6), ("olive", 0x808000), ("olivedrab", 0x6B8E23), ("orange", 0xFFA500),
    ("orangered", 0xFF4500), ("orchid", 0xDA70D6), ("palegoldenrod", 0xEEE8AA), ("palegreen", 0x98FB98), ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xDB7093), ("papayawhip", 0xFFEFD5), ("peachpuff", 0xFFDAB9), ("peru", 0xCD853F), ("pink", 0xFFC0CB),
    ("plum", 0xDDA0DD), ("powderblue", 0xB0E0E6), ("purple", 0x800080), ("red", 0xFF0000), ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1), ("saddlebrown", 0x8B4513), ("salmon", 0xFA8072), ("sandybrown", 0xF4A460), ("seagreen", 0x2E8B57),
    ("seashell", 0xFFF5EE), ("sienna", 0xA0522D), ("silver", 0xC0C0C0), ("skyblue", 0x87CEEB), ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090), ("snow", 0xFFFAFA), ("springgreen", 0x00FF7F), ("steelblue", 0x4682B4), ("tan", 0xD2B48C),
    ("teal", 0x008080), ("thistle", 0xD8BFD8), ("tomato", 0xFF6347), ("turquoise", 0x40E0D0), ("violet", 0xEE82EE),
    ("wheat", 0xF5DEB3), ("white", 0xFFFFFF), ("whitesmoke", 0xF5F5F5), ("yellow", 0xFFFF00), ("yellowgreen", 0x9ACD32),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        let read = |t| Color::read(t).ok();
        assert_eq!(read("#F80"), Some(argb(0xFFFF_8800)));
        assert_eq!(read("#8F80"), Some(argb(0x88FF_8800)));
        assert_eq!(read(" #123456 "), Some(argb(0xFF12_3456)));
        assert_eq!(read("#80123456"), Some(argb(0x8012_3456)));
        assert_eq!(read("CornflowerBlue"), Some(argb(0xFF64_95ED)));
        assert_eq!(read("sc#1,1,1"), Some(Color::WHITE));
        assert_eq!(read("Transparent"), Some(Color::TRANSPARENT));
        assert!(read("#12345").is_none() && read("#+12").is_none() && read("nothing").is_none() && read("").is_none());
    }

    #[test]
    fn sizes() {
        assert_eq!(Thickness::read("1, 2,3 4").unwrap(), (1, 2, 3, 4).into());
        assert_eq!(Thickness::read("1in").unwrap(), Thickness::all(96.0));
        assert!(Thickness::read("1,2,3").is_err() && Thickness::read("1,,2").is_err() && Thickness::read("").is_err());
        assert_eq!(Corners::read("1 2 3 4").unwrap(), (1, 2, 3, 4).into());
        assert!(Corners::read("1,2").is_err());
        assert!(matches!(Track::read("2*").unwrap(), Track::Star(2.0)));
        assert!(matches!(Track::read("*").unwrap(), Track::Star(1.0)));
        assert!(matches!(Track::read("auto").unwrap(), Track::Auto));
        assert!(matches!(Track::read("30px").unwrap(), Track::Px(30.0)));
        assert_eq!(f64::read("1e2").unwrap(), 100.0);
        assert!(f64::read("inf").is_err() && f64::read("Auto").is_err());
        assert_eq!(i32::read("0x10").unwrap(), 16);
    }

    #[test]
    fn names_and_repeats() {
        assert!(matches!(Wrap::read("wrap").unwrap(), Wrap::Word));
        assert!(matches!(Horizontal::read("1").unwrap(), Horizontal(Place::Center)));
        assert_eq!(Wrap::read("x").unwrap_err().message, "x is not a valid value for TextWrapping.");
        assert_eq!(Repeat::read("3x").unwrap(), Repeat::Times(3.0));
        assert_eq!(Repeat::read("0:0:5").unwrap(), Repeat::Seconds(5.0));
        assert_eq!(Repeat::read("Forever").unwrap(), Repeat::Forever);
        assert!(Repeat::read("a:b").is_err());
    }

    #[test]
    fn theme_brushes() {
        assert!(matches!(theme_brush("TextFillColorPrimaryBrush"), Some(Brush::Res(Res::TextFillColorPrimary))));
        assert!(matches!(theme_brush("PaletteRedBrush"), Some(Brush::Res(Res::PaletteRedColor))));
        assert!(theme_brush("Nothing").is_none() && theme_brush("NothingBrush").is_none());
    }
}
