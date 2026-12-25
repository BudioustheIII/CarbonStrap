//! Translated strings and the current language.

use std::{
    fmt::Display,
    io::Read,
    sync::{LazyLock, OnceLock, RwLock},
};

use windows::{Win32::Globalization::GetUserPreferredUILanguages, core::PWSTR};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Key(pub usize);

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

type Table = Vec<Option<String>>;

static TABLES: LazyLock<Vec<OnceLock<Table>>> = LazyLock::new(|| LANGUAGES.iter().map(|_| OnceLock::new()).collect());

/// Unpacks a language the first time it is needed
fn table(index: usize) -> &'static Table {
    TABLES[index].get_or_init(|| {
        let mut raw = Vec::new();
        flate2::read::DeflateDecoder::new(LANGUAGES[index].1).read_to_end(&mut raw).expect("damaged translations");

        let mut position = 0;
        (0..KEY_NAMES.len())
            .map(|_| {
                position += 1;
                (raw[position - 1] == 1).then(|| {
                    let length = u32::from_le_bytes(raw[position..position + 4].try_into().unwrap()) as usize;
                    position += 4 + length;
                    String::from_utf8(raw[position - length..position].to_vec()).expect("damaged translations")
                })
            })
            .collect()
    })
}

struct Current {
    /// Culture name, such as `en-US`
    name: String,
    right_to_left: bool,
}

static CURRENT: RwLock<Current> = RwLock::new(Current { name: String::new(), right_to_left: false });

/// The more general culture, ending with an empty name
fn parent(name: &str) -> &str {
    match name {
        "zh-CN" | "zh-SG" => "zh-Hans",
        "zh-TW" | "zh-HK" | "zh-MO" => "zh-Hant",
        "zh-Hans" | "zh-Hant" => "zh",
        _ => name.rfind('-').map_or("", |i| &name[..i]),
    }
}

fn lookup(key: Key, culture: &str) -> Option<&'static str> {
    let mut culture = culture;
    loop {
        if let Some(i) = LANGUAGES.iter().position(|(name, _)| name.eq_ignore_ascii_case(culture))
            && let Some(text) = &table(i)[key.0]
        {
            return Some(text);
        }
        if culture.is_empty() {
            return None;
        }
        culture = parent(culture);
    }
}

pub fn tr(key: Key) -> String {
    lookup(key, &CURRENT.read().unwrap().name).unwrap_or_default().to_owned()
}

/// Looks up a key that is only known at runtime. Unknown keys are returned as they are.
pub fn tr_name(name: &str) -> String {
    KEY_NAMES.iter().position(|n| *n == name).map_or_else(|| name.to_owned(), |i| tr(Key(i)))
}

pub fn tr_name_english(name: &str) -> String {
    KEY_NAMES.iter().position(|n| *n == name).and_then(|i| lookup(Key(i), "")).unwrap_or(name).to_owned()
}

/// Fills in `{0}`, `{1}` and so on
pub fn format(template: &str, args: &[&dyn Display]) -> String {
    let mut result = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(i) = rest.find(['{', '}']) {
        result.push_str(&rest[..i]);
        let brace = &rest[i..i + 1];
        rest = &rest[i + 1..];

        if rest.starts_with(brace) {
            result.push_str(brace);
            rest = &rest[1..];
            continue;
        }

        let placeholder = rest.find('}').and_then(|end| Some((end, args.get(rest[..end].trim().parse::<usize>().ok()?)?)));
        match placeholder {
            Some((end, value)) if brace == "{" => {
                result.push_str(&value.to_string());
                rest = &rest[end + 1..];
            }
            _ => result.push_str(brace),
        }
    }

    result.push_str(rest);
    result
}

#[macro_export]
macro_rules! fmt {
    ($key:expr, $($arg:expr),+ $(,)?) => {
        $crate::i18n::format(&$crate::i18n::tr($key), &[$(&$arg as &dyn std::fmt::Display),+])
    };
}

const RTL_LOCALES: [&str; 3] = ["ar", "he", "fa"];

/// Identifiers and native names of the languages that can be chosen, besides the system default.
/// Languages that aren't translated far enough are only in QA builds.
const LOCALES: &[(&str, &str, bool)] = &[
    ("en", "English", false),
    ("en-US", "English (United States)", false),
    ("sq", "Albanian", true),
    ("ar", "العربية", false),
    ("bg", "Български", false),
    ("bn", "বাংলা", true),
    ("bs", "Bosanski", true),
    ("cs", "Čeština", false),
    ("de", "Deutsch", false),
    ("da", "Dansk", false),
    ("es-ES", "Español", false),
    ("el", "Ελληνικά", true),
    ("fa", "فارسی", false),
    ("fi", "Suomi", false),
    ("fil", "Filipino", false),
    ("fr", "Français", false),
    ("he", "עברית\u{200e}", true),
    ("hi", "Hindi (Latin)", false),
    ("hr", "Hrvatski", false),
    ("hu", "Magyar", true),
    ("is", "Íslenska", true),
    ("id", "Bahasa Indonesia", false),
    ("it", "Italiano", false),
    ("ja", "日本語", false),
    ("ko", "한국어", false),
    ("lv", "Latviešu", false),
    ("lt", "Lietuvių", false),
    ("ms", "Malay", true),
    ("nl", "Nederlands", false),
    ("et", "Eesti Keel", true),
    ("no", "Bokmål", true),
    ("pl", "Polski", false),
    ("pt-PT", "Portugese (European)", true),
    ("pt-BR", "Português (Brasil)", false),
    ("ro", "Română", false),
    ("ru", "Русский", false),
    ("sr-CS", "Serbian (Latin)", true),
    ("sv-SE", "Svenska", false),
    ("th", "ภาษาไทย", false),
    ("tr", "Türkçe", false),
    ("uk", "Українська", true),
    ("vi", "Tiếng Việt", false),
    ("zh-Hans-CN", "中文 (简体)", false),
    ("zh-Hant-HK", "中文 (香港)", false),
    ("zh-Hant-TW", "中文 (繁體)", false),
];

fn supported() -> impl Iterator<Item = (&'static str, &'static str)> {
    LOCALES.iter().filter(|l| cfg!(feature = "qa") || !l.2).map(|l| (l.0, l.1))
}

pub fn is_supported(identifier: &str) -> bool {
    identifier == "nil" || supported().any(|(id, _)| id == identifier)
}

pub fn identifier_from_name(language: &str) -> &'static str {
    supported().find(|(_, name)| *name == language).map_or("nil", |(id, _)| id)
}

pub fn name_from_identifier(identifier: &str) -> String {
    supported().find(|(id, _)| *id == identifier).map_or_else(|| tr(keys::Common_SystemDefault), |(_, name)| name.to_owned())
}

/// Names for the language list: system default, English, then the others in order
pub fn languages() -> Vec<String> {
    let mut names: Vec<String> = supported().map(|(_, name)| name.to_owned()).collect();
    names[2..].sort_by(|a, b| compare(a, b));
    names.insert(0, tr(keys::Common_SystemDefault));
    names
}

/// Compares text the way it should be ordered for the user
pub fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    use windows::{
        Win32::Globalization::{CompareStringEx, LINGUISTIC_IGNORECASE},
        core::{HSTRING, PCWSTR},
    };

    let (a, b) = (HSTRING::from(a), HSTRING::from(b));
    let result = unsafe { CompareStringEx(PCWSTR::null(), LINGUISTIC_IGNORECASE, &a, &b, None, None, None) };
    result.0.cmp(&2)
}

fn system_language() -> String {
    unsafe {
        let mut count = 0;
        let mut size = 0;
        const MUI_LANGUAGE_NAME: u32 = 8;
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size).is_err() || size == 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; size as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buffer.as_mut_ptr())), &mut size).is_err() {
            return String::new();
        }
        String::from_utf16_lossy(buffer.split(|c| *c == 0).next().unwrap_or_default())
    }
}

/// Changes the language; anything unknown means the system language
pub fn set_locale(identifier: &str) {
    let name = if identifier == "nil" || !is_supported(identifier) { system_language() } else { identifier.to_owned() };
    let right_to_left = RTL_LOCALES.iter().any(|l| name.starts_with(l));
    *CURRENT.write().unwrap() = Current { name, right_to_left };
}

pub fn culture() -> String {
    CURRENT.read().unwrap().name.clone()
}

pub fn right_to_left() -> bool {
    CURRENT.read().unwrap().right_to_left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(format("{0} of {1} {{x}} {5}", &[&1, &"two"]), "1 of two {x} {5}");
        assert_eq!(format("a } b { c", &[]), "a } b { c");
    }

    #[test]
    fn languages_load_and_fall_back() {
        for i in 0..LANGUAGES.len() {
            assert_eq!(table(i).len(), KEY_NAMES.len());
        }
        assert_eq!(lookup(keys::Common_Cancel, ""), Some("Cancel"));
        assert_eq!(lookup(keys::Common_Cancel, "xx-YY"), Some("Cancel"));
        assert_ne!(lookup(keys::Common_Cancel, "de-AT"), Some("Cancel"));
        assert_eq!(tr_name("No.Such.Key"), "No.Such.Key");
        assert_eq!(parent("zh-Hans-CN"), "zh-Hans");
    }

    #[test]
    fn every_language_is_listed() {
        for (id, _) in supported().filter(|(id, _)| !matches!(*id, "en")) {
            assert!(LANGUAGES.iter().any(|(name, _)| *name == id), "{id} has no translation file");
        }
        assert_eq!(languages()[1], "English");
        assert_eq!(identifier_from_name("Deutsch"), "de");
        assert_eq!(identifier_from_name("?"), "nil");
    }
}
