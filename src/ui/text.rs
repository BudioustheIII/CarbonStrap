//! Fonts and the layout of text.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{HSTRING, Interface, PCWSTR, w},
};

use super::geometry::{Point, Rect, Size, point, rect, size};
use crate::assets;

/// Where a font comes from
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FontSource {
    System,
    BuiltIn,
    File(PathBuf),
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Font {
    pub family: Rc<str>,
    pub source: FontSource,
}

impl Font {
    pub fn system(family: &str) -> Self {
        Self { family: family.into(), source: FontSource::System }
    }

    pub fn built_in(family: &str) -> Self {
        Self { family: family.into(), source: FontSource::BuiltIn }
    }

    /// A family name, or the location of a font file or folder followed by `#` and the name
    pub fn parse(text: &str) -> Self {
        // only the first of several alternatives, missing characters are replaced anyway
        if let Some((location, family)) = text.split_once('#') {
            let location = location.trim();
            let location = location.strip_prefix("file:///").unwrap_or(location);
            if !location.is_empty() {
                return Self { family: family.trim().into(), source: FontSource::File(PathBuf::from(location.replace('/', "\\"))) };
            }
            return Self::system(family.trim());
        }

        let first = text.split(',').next().unwrap_or(text).trim();
        Self::system(first)
    }
}

pub const NORMAL: u16 = 400;
pub const MEDIUM: u16 = 500;
pub const BOLD: u16 = 700;

#[derive(Clone, PartialEq, Debug)]
pub struct TextStyle {
    pub font: Font,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Wrap {
    #[default]
    None,
    Word,
    /// Words that are too long run over the edge
    WholeWords,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Trim {
    #[default]
    None,
    Character,
    Word,
}

struct Fonts {
    factory: IDWriteFactory5,
    built_in: OnceCell<Option<IDWriteFontCollection>>,
    files: RefCell<HashMap<PathBuf, Option<IDWriteFontCollection>>>,
    formats: RefCell<HashMap<(Font, u32, u16, bool), IDWriteTextFormat>>,
    metrics: RefCell<HashMap<(Font, u16), (f32, f32)>>,
}

thread_local! {
    static FONTS: OnceCell<Fonts> = const { OnceCell::new() };
    static DEFAULT: RefCell<Option<Font>> = const { RefCell::new(None) };
    static LAYOUTS: Cell<u64> = const { Cell::new(0) };
}

fn with_fonts<R>(action: impl FnOnce(&Fonts) -> R) -> R {
    FONTS.with(|f| {
        action(f.get_or_init(|| Fonts {
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).expect("DirectWrite is not available") },
            built_in: OnceCell::new(),
            files: RefCell::default(),
            formats: RefCell::default(),
            metrics: RefCell::default(),
        }))
    })
}

/// The font that is used if nothing else is chosen
pub fn default_font() -> Font {
    DEFAULT.with_borrow_mut(|d| {
        d.get_or_insert_with(|| {
            // Segoe UI has no Thai letters
            if crate::i18n::culture().starts_with("th") { Font::built_in("Noto Sans Thai") } else { Font::system("Segoe UI") }
        })
        .clone()
    })
}

/// To be called when the language has changed
pub fn reset_default_font() {
    DEFAULT.set(None);
}

impl Fonts {
    fn built_in(&self) -> Option<IDWriteFontCollection> {
        self.built_in
            .get_or_init(|| unsafe {
                let loader = self.factory.CreateInMemoryFontFileLoader().ok()?;
                self.factory.RegisterFontFileLoader(&loader).ok()?;
                let builder = self.factory.CreateFontSetBuilder().ok()?;
                for data in [
                    assets::FONT_SYMBOLS_REGULAR,
                    assets::FONT_SYMBOLS_FILLED,
                    assets::FONT_NOTO_SANS_THAI,
                    assets::FONT_RUBIK,
                ] {
                    let file = loader
                        .CreateInMemoryFontFileReference(&self.factory, data.as_ptr().cast(), data.len() as u32, None)
                        .ok()?;
                    builder.AddFontFile(&file).ok()?;
                }
                let collection = self.factory.CreateFontCollectionFromFontSet(&builder.CreateFontSet().ok()?).ok()?;
                collection.cast().ok()
            })
            .clone()
    }

    fn from_file(&self, path: &Path) -> Option<IDWriteFontCollection> {
        self.files
            .borrow_mut()
            .entry(path.to_owned())
            .or_insert_with(|| unsafe {
                let files: Vec<PathBuf> = if path.is_dir() {
                    std::fs::read_dir(path)
                        .ok()?
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| {
                            p.extension().is_some_and(|e| {
                                ["ttf", "otf", "ttc", "otc"].iter().any(|x| e.eq_ignore_ascii_case(x))
                            })
                        })
                        .collect()
                } else {
                    vec![path.to_owned()]
                };

                let builder = self.factory.CreateFontSetBuilder().ok()?;
                for file in files {
                    let file = self.factory.CreateFontFileReference(&HSTRING::from(file.as_path()), None).ok()?;
                    let _ = builder.AddFontFile(&file);
                }
                let collection = self.factory.CreateFontCollectionFromFontSet(&builder.CreateFontSet().ok()?).ok()?;
                collection.cast().ok()
            })
            .clone()
    }

    fn collection(&self, font: &Font) -> Option<IDWriteFontCollection> {
        match &font.source {
            FontSource::System => None,
            FontSource::BuiltIn => self.built_in(),
            FontSource::File(path) => self.from_file(path),
        }
    }

    fn format(&self, style: &TextStyle) -> IDWriteTextFormat {
        let key = (style.font.clone(), style.size.to_bits(), style.weight, style.italic);
        self.formats
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| unsafe {
                self.factory
                    .CreateTextFormat(
                        &HSTRING::from(&*style.font.family),
                        self.collection(&style.font).as_ref(),
                        DWRITE_FONT_WEIGHT(i32::from(style.weight)),
                        if style.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL },
                        DWRITE_FONT_STRETCH_NORMAL,
                        style.size.max(0.01),
                        w!(""),
                    )
                    .expect("the text format could not be created")
            })
            .clone()
    }

    /// Height above and below the baseline for a font size of one
    fn line_metrics(&self, font: &Font, weight: u16) -> (f32, f32) {
        *self.metrics.borrow_mut().entry((font.clone(), weight)).or_insert_with(|| unsafe {
            let collection = self.collection(font).or_else(|| {
                let mut system = None;
                self.factory.GetSystemFontCollection(false, &mut system, false).ok()?;
                system.and_then(|s| s.cast().ok())
            });
            let find = |family: &str| -> Option<(f32, f32)> {
                let collection = collection.as_ref()?;
                let (mut index, mut exists) = (0, false.into());
                collection.FindFamilyName(&HSTRING::from(family), &mut index, &mut exists).ok()?;
                if !exists.as_bool() {
                    return None;
                }
                let face = collection
                    .GetFontFamily(index)
                    .ok()?
                    .GetFirstMatchingFont(DWRITE_FONT_WEIGHT(i32::from(weight)), DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)
                    .ok()?;
                let mut metrics = DWRITE_FONT_METRICS::default();
                face.GetMetrics(&mut metrics);
                let unit = f32::from(metrics.designUnitsPerEm);
                let gap = f32::from(metrics.lineGap.max(0)) / unit;
                Some((f32::from(metrics.ascent) / unit + gap / 2.0, f32::from(metrics.descent) / unit + gap / 2.0))
            };
            // Segoe UI
            find(&font.family).unwrap_or((1.079, 0.251))
        })
    }
}

/// Height of a line in this style
pub fn line_height(style: &TextStyle) -> f32 {
    let (above, below) = with_fonts(|f| f.line_metrics(&style.font, style.weight));
    (above + below) * style.size
}

/// Distance of the baseline from the top of a line
pub fn baseline(style: &TextStyle) -> f32 {
    with_fonts(|f| f.line_metrics(&style.font, style.weight)).0 * style.size
}

/// Part of a text that looks different, in UTF-16 units
#[derive(Clone, Debug, Default)]
pub struct Span {
    pub start: u32,
    pub length: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(Clone, Copy)]
pub struct LayoutOptions {
    pub align: Align,
    pub wrap: Wrap,
    pub trim: Trim,
    pub right_to_left: bool,
    /// A fixed distance between lines
    pub line_height: Option<f32>,
    pub underline: bool,
    pub strikethrough: bool,
    /// Drawn by the label, DirectWrite cannot do it
    pub overline: bool,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            align: Align::Left,
            wrap: Wrap::None,
            trim: Trim::None,
            right_to_left: false,
            line_height: None,
            underline: false,
            strikethrough: false,
            overline: false,
        }
    }
}

/// Text that has been arranged into lines
#[derive(Clone)]
pub struct TextLayout {
    pub layout: IDWriteTextLayout,
    pub size: Size,
    width: f32,
    rtl: bool,
    /// Distinguishes layouts, for caches
    pub id: u64,
}

pub fn utf16_len(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

impl TextLayout {
    pub fn new(text: &str, style: &TextStyle, max_width: f32, options: LayoutOptions, spans: &[Span]) -> Self {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // anything finite that is wider than every screen
        let width = if max_width.is_finite() { max_width.max(0.0) } else { 100_000.0 };

        with_fonts(|fonts| unsafe {
            let format = fonts.format(style);
            let layout =
                fonts.factory.CreateTextLayout(&utf16, &format, width, 1_000_000.0).expect("the text could not be arranged");

            let _ = layout.SetWordWrapping(match options.wrap {
                Wrap::None => DWRITE_WORD_WRAPPING_NO_WRAP,
                Wrap::Word => DWRITE_WORD_WRAPPING_WRAP,
                Wrap::WholeWords => DWRITE_WORD_WRAPPING_WHOLE_WORD,
            });
            let _ = layout.SetTextAlignment(match options.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                Align::Justify => DWRITE_TEXT_ALIGNMENT_JUSTIFIED,
            });
            if options.right_to_left {
                let _ = layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT);
            }

            // replacement fonts would make lines higher otherwise
            let (above, below) = fonts.line_metrics(&style.font, style.weight);
            let natural = (above + below) * style.size;
            let height = options.line_height.unwrap_or(natural);
            let _ = layout.SetLineSpacing(
                DWRITE_LINE_SPACING_METHOD_UNIFORM,
                height,
                above * style.size + (height - natural),
            );

            if options.trim != Trim::None {
                let trimming = DWRITE_TRIMMING {
                    granularity: if options.trim == Trim::Word {
                        DWRITE_TRIMMING_GRANULARITY_WORD
                    } else {
                        DWRITE_TRIMMING_GRANULARITY_CHARACTER
                    },
                    ..Default::default()
                };
                if let Ok(sign) = fonts.factory.CreateEllipsisTrimmingSign(&format) {
                    let _ = layout.SetTrimming(&trimming, &sign);
                }
            }

            let all = DWRITE_TEXT_RANGE { startPosition: 0, length: utf16.len() as u32 };
            if options.underline {
                let _ = layout.SetUnderline(true, all);
            }
            if options.strikethrough {
                let _ = layout.SetStrikethrough(true, all);
            }
            for span in spans {
                let range = DWRITE_TEXT_RANGE { startPosition: span.start, length: span.length };
                if span.bold {
                    let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range);
                }
                if span.italic {
                    let _ = layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range);
                }
                if span.underline {
                    let _ = layout.SetUnderline(true, range);
                }
            }

            let mut metrics = DWRITE_TEXT_METRICS::default();
            let _ = layout.GetMetrics(&mut metrics);
            // the last line of a trimmed text is as wide as the space for it
            let used = if options.trim == Trim::None { metrics.widthIncludingTrailingWhitespace } else { metrics.width };
            // rounding up avoids breaks in texts that are exactly as wide as their space
            let measured = size(if options.trim == Trim::None { used } else { used.min(width) }, metrics.height);
            Self {
                layout,
                size: measured,
                width,
                rtl: options.right_to_left,
                id: LAYOUTS.with(|l| {
                    l.set(l.get() + 1);
                    l.get()
                }),
            }
        })
    }

    /// Uses another width for alignment without breaking the lines again if they still fit
    pub fn set_width(&mut self, width: f32) {
        if (width - self.width).abs() > 0.01 {
            self.width = width;
            unsafe {
                let _ = self.layout.SetMaxWidth(width.max(0.0));
            }
        }
    }

    pub fn set_tab_width(&self, width: f32) {
        unsafe {
            let _ = self.layout.SetIncrementalTabStop(width.max(1.0));
        }
    }

    pub fn is_right_to_left(&self) -> bool {
        self.rtl
    }

    /// The position in the text at a point. The flag says whether the point is on a character.
    pub fn hit(&self, p: Point) -> (u32, bool) {
        let (mut trailing, mut inside) = (false.into(), false.into());
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = self.layout.HitTestPoint(p.x, p.y, &mut trailing, &mut inside, &mut metrics);
        }
        (metrics.textPosition + if trailing.as_bool() { metrics.length } else { 0 }, inside.as_bool())
    }

    /// The character under a point
    pub fn character_at(&self, p: Point) -> Option<u32> {
        let (mut trailing, mut inside) = (false.into(), false.into());
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            self.layout.HitTestPoint(p.x, p.y, &mut trailing, &mut inside, &mut metrics).ok()?;
        }
        inside.as_bool().then_some(metrics.textPosition)
    }

    /// Where the caret is drawn in front of a character: its top, and the height of the line
    pub fn caret(&self, position: u32) -> (Point, f32) {
        let (mut x, mut y) = (0.0, 0.0);
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = self.layout.HitTestTextPosition(position, false, &mut x, &mut y, &mut metrics);
        }
        (point(x, y), metrics.height)
    }

    /// The areas that a part of the text covers
    pub fn range_rects(&self, start: u32, length: u32) -> Vec<Rect> {
        if length == 0 {
            return Vec::new();
        }
        unsafe {
            let mut count = 0;
            let _ = self.layout.HitTestTextRange(start, length, 0.0, 0.0, None, &mut count);
            let mut metrics = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
            if self.layout.HitTestTextRange(start, length, 0.0, 0.0, Some(&mut metrics), &mut count).is_err() {
                return Vec::new();
            }
            metrics.iter().map(|m| rect(m.left, m.top, m.width, m.height)).collect()
        }
    }

    /// Lengths and heights of the lines
    pub fn lines(&self) -> Vec<(u32, f32)> {
        unsafe {
            let mut count = 0;
            let _ = self.layout.GetLineMetrics(None, &mut count);
            let mut metrics = vec![DWRITE_LINE_METRICS::default(); count as usize];
            let _ = self.layout.GetLineMetrics(Some(&mut metrics), &mut count);
            metrics.iter().map(|m| (m.length, m.height)).collect()
        }
    }
}

/// Width of a single line of text
pub fn measure(text: &str, style: &TextStyle) -> f32 {
    TextLayout::new(text, style, f32::INFINITY, LayoutOptions::default(), &[]).size.w
}

/// Font families installed in Windows contain the given one
pub fn is_installed(family: &str) -> bool {
    with_fonts(|f| unsafe {
        let mut collection = None;
        if f.factory.GetSystemFontCollection(false, &mut collection, false).is_err() {
            return false;
        }
        let (mut index, mut exists) = (0, false.into());
        collection.is_some_and(|c| {
            c.FindFamilyName(PCWSTR(HSTRING::from(family).as_ptr()), &mut index, &mut exists).is_ok() && exists.as_bool()
        })
    })
}

/// Pictograms of the built-in symbol fonts
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Symbol {
    pub character: char,
    pub filled: bool,
}

macro_rules! symbols {
    ($($name:ident = $code:literal),+ $(,)?) => {
        impl Symbol {
            $(pub const $name: Symbol = Symbol { character: match char::from_u32($code) { Some(c) => c, None => '?' }, filled: false };)+
        }
    };
}

symbols! {
    INFO20 = 0xF4A3, CHECKMARK_CIRCLE32 = 0xF8E8, ADD28 = 0xF10B, PLAY_SETTINGS20 = 0xE997, WRENCH_SCREWDRIVER20 = 0xEE87,
    FLAG24 = 0xF40C, PAINT_BRUSH24 = 0xF593, APPS28 = 0xF135, SETTINGS24 = 0xF6AA, QUESTION_CIRCLE48 = 0xF640,
    FOLDER24 = 0xF419, DELETE28 = 0xF34E, WARNING24 = 0xF86A, EDIT_SETTINGS24 = 0xE5C3, BOOK_QUESTION_MARK24 = 0xE187,
    WINDOW_WRENCH24 = 0xEE81, DOCUMENT_ADD16 = 0xE4DA, DELETE16 = 0xE47B, ARROW_LEFT48 = 0xF19E, DELETE48 = 0xF34F,
    ARROW_EXPORT_RTL24 = 0xE0CA, SEARCH32 = 0xEA7D, COPY_SELECT20 = 0xE424, EDIT28 = 0xE5B2, DESKTOP_EDIT24 = 0xE491,
    ARROW_CIRCLE_RIGHT48 = 0xE09F, SETTINGS28 = 0xF6AB, ARROW_RIGHT12 = 0xE0EA, ARROW_DOWNLOAD16 = 0xF14F,
    ARROW_COUNTERCLOCKWISE24 = 0xF140, CLIPBOARD_LINK24 = 0xF2D3, INFO28 = 0xF4A5, HISTORY24 = 0xF47F,
    WINDOW_HEADER_HORIZONTAL_OFF20 = 0xEE75, DOCUMENT_CATCH_UP20 = 0xE4F0, PLAY28 = 0xE991, DOCUMENT_ARROW_UP16 = 0xF401,
    ERROR_CIRCLE24 = 0xF3F2, TRANSLATE24 = 0xF834, CODE24 = 0xF2F0, BOOK_EXCLAMATION_MARK24 = 0xE171,
    APPS_ADD_IN28 = 0xE063, HEART16 = 0xF478, CHEVRON_RIGHT24 = 0xF2B1, CHEVRON_DOWN24 = 0xF2A4, CHEVRON_UP24 = 0xF2B7,
    CHEVRON_LEFT24 = 0xF2AB, DISMISS24 = 0xF36A, DISMISS48 = 0xF400, CHECKMARK48 = 0xE306, SUBTRACT16 = 0xEBCF, LINK24 = 0xF4E5,
    CLOUD_ARCHIVE24 = 0xE388,
    MENU_CHECKMARK = 0xF294,
}

impl Symbol {
    pub const PLAY28_FILLED: Symbol = Symbol { character: '\u{E9A3}', filled: true };

    pub const fn filled(character: char) -> Symbol {
        Symbol { character, filled: true }
    }

    pub fn style(self, size: f32) -> TextStyle {
        let family = if self.filled { "FluentSystemIcons-Filled" } else { "FluentSystemIcons-Regular" };
        TextStyle { font: Font::built_in(family), size, weight: NORMAL, italic: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(font: Font) -> TextStyle {
        TextStyle { font, size: 14.0, weight: NORMAL, italic: false }
    }

    #[test]
    fn built_in_fonts_are_found() {
        with_fonts(|f| {
            let collection = f.built_in().expect("no collection");
            for family in ["FluentSystemIcons-Regular", "FluentSystemIcons-Filled", "Noto Sans Thai", "Rubik Light"] {
                let (mut index, mut exists) = (0, false.into());
                unsafe { collection.FindFamilyName(&HSTRING::from(family), &mut index, &mut exists).unwrap() };
                assert!(exists.as_bool(), "{family}");
            }
        });
    }

    #[test]
    fn measuring() {
        let style = style(Font::system("Segoe UI"));
        assert!((line_height(&style) - 18.62).abs() < 0.1, "{}", line_height(&style));
        assert!(measure("wide text", &style) > measure("text", &style));

        let options = LayoutOptions { wrap: Wrap::Word, ..Default::default() };
        let wrapped = TextLayout::new("several words that need more than one line", &style, 100.0, options, &[]);
        assert!(wrapped.size.w <= 100.0 && wrapped.lines().len() > 2);
    }

    #[test]
    fn font_locations() {
        assert_eq!(Font::parse("Comic Sans MS"), Font::system("Comic Sans MS"));
        assert_eq!(
            Font::parse("C:\\Themes\\a/font.ttf#Some Font"),
            Font { family: "Some Font".into(), source: FontSource::File("C:\\Themes\\a\\font.ttf".into()) }
        );
    }
}
