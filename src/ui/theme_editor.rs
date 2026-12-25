//! The editor for themes made by the user.

use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    path::Path,
    rc::Rc,
    sync::LazyLock,
    time::Duration,
};

use regex::Regex;
use serde::Deserialize;

use super::{
    bootstrapper::{self, custom::values::Value},
    controls::*,
    element::*,
    text::Symbol,
    theme::Color,
    window::{Options, Window},
};
use crate::{
    app::SETTINGS,
    assets,
    error::{Error, Result},
    fmt,
    frontend::{self, Answer, Buttons, Image},
    i18n::{keys as S, tr},
    logger, paths,
    ui::image::Picture,
    util::process,
};

// what can be written in a theme

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SchemaFile {
    elements: BTreeMap<String, SchemaElement>,
    types: BTreeMap<String, SchemaType>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SchemaElement {
    super_class: Option<String>,
    #[serde(default)]
    is_creatable: bool,
    #[serde(default)]
    attributes: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SchemaType {
    #[serde(default)]
    can_have_element: bool,
    #[serde(default)]
    values: Vec<String>,
}

static SCHEMA: LazyLock<SchemaFile> =
    LazyLock::new(|| serde_json::from_str(assets::CUSTOM_BOOTSTRAPPER_SCHEMA).expect("the schema of themes is wrong"));

impl SchemaFile {
    /// Names and types, together with those of the elements it is based on
    fn attributes(&self, element: &str) -> BTreeMap<&str, &str> {
        let mut found = BTreeMap::new();
        let mut next = self.elements.get(element);
        while let Some(element) = next {
            found.extend(element.attributes.iter().map(|(name, kind)| (name.as_str(), kind.as_str())));
            next = element.super_class.as_ref().and_then(|s| self.elements.get(s));
        }
        found
    }

    /// Attributes that can be written as an element
    fn properties(&self, element: &str) -> Vec<&str> {
        let can_have_element = |kind: &str| self.types.get(kind).is_some_and(|t| t.can_have_element);
        self.attributes(element).into_iter().filter(|a| can_have_element(a.1)).map(|a| a.0).collect()
    }
}

// colours

struct Colours {
    comment: Color,
    /// CDATA sections, document types and declarations
    special: Color,
    tag: Color,
    name: Color,
    value: Color,
    entity: Color,
    broken_entity: Color,
}

impl Colours {
    fn load(dark: bool) -> Self {
        let file = if dark { assets::EDITOR_THEME_DARK } else { assets::EDITOR_THEME_LIGHT };
        let document = roxmltree::Document::parse(file.trim_start_matches('\u{feff}')).expect("the colours are wrong");
        let colour = |name: &str| {
            let node = document.descendants().find(|n| n.tag_name().name() == "Color" && n.attribute("name") == Some(name));
            node.and_then(|n| n.attribute("foreground")).and_then(|c| Color::read(c).ok()).expect("a colour is missing")
        };
        Self {
            comment: colour("Comment"),
            special: colour("CData"),
            tag: colour("XmlTag"),
            name: colour("AttributeName"),
            value: colour("AttributeValue"),
            entity: colour("Entity"),
            broken_entity: colour("BrokenEntity"),
        }
    }
}

/// Finds the parts of the code that have their own colour. Later ones are painted over earlier ones.
fn marks(units: &[u16], colours: &Colours) -> Vec<Mark> {
    static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^&[\w#]+;").unwrap());
    static BROKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^&[\w#]*").unwrap());
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([\w\-.]+)\s*=").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:https?://|ftp://|www\.)[\w._/\-~%@()+:?&=#!]*[\w/]").unwrap()
    });

    let text = String::from_utf16_lossy(units);
    // positions in the text are bytes
    let mut positions = vec![0; text.len() + 1];
    let mut unit = 0;
    for (at, c) in text.char_indices() {
        positions[at..at + c.len_utf8()].fill(unit);
        unit += c.len_utf16();
    }
    positions[text.len()] = unit;

    let mut found = Vec::new();
    let mut mark = |start: usize, end: usize, colour: Color| {
        if start < end {
            found.push(Mark { range: positions[start]..positions[end], colour: Some(colour) });
        }
    };
    let entity = |at: usize| match ENTITY.find(&text[at..]) {
        Some(m) => (at + m.end(), colours.entity),
        None => (at + BROKEN.find(&text[at..]).map_or(1, |m| m.end()), colours.broken_entity),
    };
    let end_of = |at: usize, end: &str| text[at..].find(end).map_or(text.len(), |i| at + i + end.len());
    let step = |at: usize| at + text[at..].chars().next().map_or(1, char::len_utf8);

    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with("<!--") {
            let end = end_of(at + 4, "-->");
            mark(at, end, colours.comment);
            at = end;
        } else if let Some((start, end)) =
            [("<![CDATA[", "]]>"), ("<!DOCTYPE", ">"), ("<?", "?>")].into_iter().find(|s| rest.starts_with(s.0))
        {
            let end = end_of(at + start.len(), end);
            mark(at, end, colours.special);
            at = end;
        } else if rest.starts_with('<') {
            let start = at;
            let mut parts = Vec::new();
            at += 1;
            while at < text.len() {
                let rest = &text[at..];
                let first = rest.chars().next().unwrap_or_default();
                if first == '>' {
                    at += 1;
                    break;
                } else if first == '"' || first == '\'' {
                    let start = at;
                    let mut entities = Vec::new();
                    at += 1;
                    while at < text.len() {
                        let next = text[at..].chars().next().unwrap_or_default();
                        if next == first {
                            at += 1;
                            break;
                        } else if next == '<' {
                            // the quote at the end is missing
                            break;
                        } else if next == '&' {
                            let (end, colour) = entity(at);
                            entities.push((at, end, colour));
                            at = end;
                        } else {
                            at = step(at);
                        }
                    }
                    parts.push((start, at, colours.value));
                    parts.extend(entities);
                } else if first == '=' {
                    parts.push((at, at + 1, colours.value));
                    at += 1;
                } else if let Some(name) = NAME.captures(rest) {
                    parts.push((at, at + name[1].len(), colours.name));
                    at += name[1].len();
                } else if first.is_alphanumeric() || "_-.".contains(first) {
                    // a word that is no attribute
                    at += rest.find(|c: char| !(c.is_alphanumeric() || "_-.".contains(c))).unwrap_or(rest.len());
                } else {
                    at = step(at);
                }
            }
            mark(start, at, colours.tag);
            parts.into_iter().for_each(|(start, end, colour)| mark(start, end, colour));
        } else if rest.starts_with('&') {
            let (end, colour) = entity(at);
            mark(at, end, colour);
            at = end;
        } else {
            at = step(at);
        }
    }
    for link in LINK.find_iter(&text) {
        found.push(Mark { range: positions[link.start()]..positions[link.end()], colour: None });
    }
    found
}

// what is at the caret

fn is(unit: Option<&u16>, wanted: char) -> bool {
    unit.is_some_and(|u| u32::from(*u) == u32::from(wanted))
}

fn string(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

/// The name of the tag that the caret is in, unless it is in a value
fn tag_at(units: &[u16], caret: usize) -> Option<String> {
    let start = units[..caret].iter().rposition(|u| is(Some(u), '<'))? + 1;
    let inside = &units[start..caret];
    if is(inside.first(), '!') || is(inside.first(), '?') || is(inside.first(), '/') {
        return None;
    }
    let mut quote = None;
    for unit in inside {
        match quote {
            Some(open) if *unit == open => quote = None,
            Some(_) => {}
            None if is(Some(unit), '"') || is(Some(unit), '\'') => quote = Some(*unit),
            None if is(Some(unit), '>') => return None,
            None => {}
        }
    }
    if quote.is_some() {
        return None;
    }
    let ends = |u: &u16| char::from_u32(u32::from(*u)).is_some_and(|c| c.is_whitespace() || c == '/');
    let name = &inside[..inside.iter().position(ends).unwrap_or(inside.len())];
    (!name.is_empty()).then(|| string(name))
}

/// The element whose property is being written, with the caret after `<Name.`
fn property_owner(units: &[u16], caret: usize) -> Option<String> {
    let before = &units[..caret.checked_sub(1)?];
    let name = &before[before.iter().rposition(|u| is(Some(u), '<'))? + 1..];
    let is_name = name.iter().all(|u| char::from_u32(u32::from(*u)).is_some_and(|c| c.is_alphanumeric() || c == '_'));
    (is_name && !name.is_empty()).then(|| string(name))
}

/// The element that a closing tag at this position belongs to
fn open_element(units: &[u16]) -> Option<String> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<!--.*?(?:-->|$)|<!\[CDATA\[.*?(?:\]\]>|$)|<[?!][^>]*>|<(/?)([^\s<>/"'=]+)(?:"[^"<]*"|'[^'<]*'|[^<>"'])*?(/?)>"#)
            .unwrap()
    });
    let text = string(units);
    let mut open: Vec<&str> = Vec::new();
    for tag in TAG.captures_iter(&text) {
        let Some(name) = tag.get(2).map(|n| n.as_str()) else { continue };
        if !tag[1].is_empty() {
            // elements inside that have not been closed end here as well
            if let Some(index) = open.iter().rposition(|o| *o == name) {
                open.truncate(index);
            }
        } else if tag[3].is_empty() {
            open.push(name);
        }
    }
    open.last().map(|n| (*n).to_owned())
}

fn plain<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<Completion> {
    names.into_iter().map(|n| Completion { text: n.to_owned(), around: None, after: None }).collect()
}

fn typed(editor: &CodeEditor, letter: char) {
    let (units, caret) = (editor.units(), editor.caret());
    match letter {
        '<' => editor.suggest(plain(SCHEMA.elements.iter().filter(|e| e.1.is_creatable).map(|e| e.0.as_str()))),
        ' ' => {
            let attributes = tag_at(&units, caret).map(|t| SCHEMA.attributes(&t)).unwrap_or_default();
            let suggestions = attributes.into_iter().map(|(name, kind)| Completion {
                text: name.to_owned(),
                around: Some(("=\"", "\"")),
                after: Some(Rc::new(move |editor: &CodeEditor| {
                    let values = SCHEMA.types.get(kind).map(|t| t.values.as_slice()).unwrap_or_default();
                    editor.suggest(plain(values.iter().map(String::as_str)));
                })),
            });
            editor.suggest(suggestions.collect());
        }
        '.' => {
            let owner = property_owner(&units, caret);
            editor.suggest(owner.map(|o| plain(SCHEMA.properties(&o))).unwrap_or_default());
        }
        '/' => {
            editor.close_suggestions();
            if caret >= 2 && is(units.get(caret - 2), '<') {
                if let Some(name) = open_element(&units[..caret - 2]) {
                    editor.insert(&format!("{name}>"));
                }
            } else if !is(units.get(caret), '>') && tag_at(&units, caret).is_some() {
                editor.insert(">");
            }
        }
        '>' | '!' => editor.close_suggestions(),
        _ => {}
    }
}

// the window

fn preview(name: &str, code: &str) {
    match bootstrapper::create_custom(name, code) {
        Ok(dialog) => {
            dialog.handle().set_message(&tr(S::Bootstrapper_StylePreview_TextCancel));
            dialog.handle().set_cancel_enabled(true);
            dialog.show();
        }
        Err(e) => {
            const LOG_IDENT: &str = "BootstrapperEditorWindowViewModel::Preview";
            logger::write_line(LOG_IDENT, "Failed to preview custom theme");
            logger::write_exception(LOG_IDENT, &e);
            let message = fmt!(S::CustomTheme_Editor_Errors_PreviewFailed, e.message);
            frontend::show_message_box(&message, Image::Error, Buttons::Ok);
        }
    }
}

/// Returns whether it worked
fn save(file: &Path, code: &str, snackbar: &Rc<Snackbar>) -> bool {
    let result = fs::write(file, code.replace('\n', "\r\n")).map_err(Error::from);
    let (icon, title, message, appearance) = match &result {
        Ok(()) => (
            Symbol::CHECKMARK_CIRCLE32,
            S::CustomTheme_Editor_Save_Success,
            tr(S::CustomTheme_Editor_Save_Success_Description),
            Appearance::Success,
        ),
        Err(e) => {
            const LOG_IDENT: &str = "BootstrapperEditorWindowViewModel::Save";
            logger::write_line(LOG_IDENT, "Failed to save custom theme");
            logger::write_exception(LOG_IDENT, e);
            (Symbol::ERROR_CIRCLE24, S::CustomTheme_Editor_Save_Error, e.message.clone(), Appearance::Danger)
        }
    };
    snackbar.show(icon, &tr(title), &message, appearance, Duration::from_secs(3));
    result.is_ok()
}

fn build(name: &str) -> Result<(Rc<Window>, CodeEditor)> {
    let folder = paths::custom_themes().join(name);
    let file = folder.join("Theme.xml");
    let content = fs::read(&file)?;
    let content = String::from_utf8_lossy(&content);

    let title = fmt!(S::CustomTheme_Editor_Title, name);
    let window = Window::new(Options {
        title: title.clone(),
        width: 1000.0,
        height: 500.0,
        resizable: true,
        icon: Picture::load(assets::APP_ICON).ok(),
        ..Default::default()
    });
    let (bar, _) = title_bar(&window, &title, TitleBarOptions { icon: true, minimize: true, maximize: true, ..Default::default() });

    let colours = Colours::load(SETTINGS.with(|s| s.theme).is_dark());
    let changed = Rc::new(Cell::new(false));
    let flag = changed.clone();
    let editor = CodeEditor::new(content.trim_start_matches('\u{feff}'), move |units| marks(units, &colours))
        .changed(move |_| flag.set(true))
        .typed(typed);

    let snackbar = Snackbar::new();
    let save_now: Rc<dyn Fn() -> bool> = {
        let (editor, changed, snackbar) = (editor.clone(), changed.clone(), snackbar.clone());
        Rc::new(move || {
            let saved = save(&file, &editor.text(), &snackbar);
            if saved {
                changed.set(false);
            }
            saved
        })
    };
    let (open, show, store) = (
        button(tr(S::CustomTheme_Editor_OpenThemeDirectory)),
        button(tr(S::CustomTheme_Editor_Preview)),
        primary_button(tr(S::CustomTheme_Editor_Save)),
    );
    open.on_click(move || {
        if let Err(e) = process::spawn(Path::new("explorer.exe"), &format!("\"{}\"", folder.display()), None) {
            logger::write_exception("BootstrapperEditorWindowViewModel::OpenThemeFolder", &e);
        }
    });
    let (code, theme) = (editor.clone(), name.to_owned());
    show.on_click(move || preview(&theme, &code.text()));
    let action = save_now.clone();
    store.on_click(move || _ = action());

    let strip = grid(&[AUTO, STAR, AUTO, AUTO], &[])
        .row(2)
        .margin(10)
        .child(open)
        .child(show.margin((0, 0, 4, 0)).column(2))
        .child(store.margin((4, 0, 0, 0)).column(3));
    window.content.add(
        &grid(&[STAR], &[AUTO, STAR, AUTO])
            .child(bar)
            .child(editor.el.clone().margin((10, 10, 10, 0)).row(1))
            .child(strip)
            .child(snackbar.el.clone().row_span(3)),
    );

    let theme = name.to_owned();
    window.on_closing(move || {
        if !changed.get() {
            return true;
        }
        let question = fmt!(S::CustomTheme_Editor_ConfirmSave, theme);
        match frontend::show_message_box(&question, Image::Information, Buttons::YesNoCancel) {
            // stays open if the changes would be lost
            Answer::Yes => save_now(),
            Answer::No => true,
            _ => false,
        }
    });
    Ok((window, editor))
}

/// Opens the editor and waits until it is closed
pub fn show(name: &str) {
    match build(name) {
        Ok((window, editor)) => {
            editor.focus();
            window.show_dialog();
        }
        Err(e) => {
            logger::write_exception("BootstrapperEditorWindow", &e);
            frontend::show_message_box(&e.message, Image::Error, Buttons::Ok);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{geometry::size, platform, shots};

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// The caret is at the `|`
    fn at_caret<T>(text: &str, find: fn(&[u16], usize) -> T) -> T {
        let caret = text.find('|').unwrap();
        find(&units(&text.replacen('|', "", 1)), caret)
    }

    #[test]
    fn schema() {
        assert!(SCHEMA.elements["Grid"].is_creatable && !SCHEMA.elements["Control"].is_creatable);
        let attributes = SCHEMA.attributes("Button");
        assert_eq!((attributes["Content"], attributes["Padding"], attributes["Margin"]), ("object", "Thickness", "Thickness"));
        assert!(SCHEMA.properties("Button").contains(&"Content") && !SCHEMA.properties("Button").contains(&"Margin"));
        assert!(SCHEMA.attributes("Nothing").is_empty());
        for element in SCHEMA.elements.keys() {
            for (name, kind) in SCHEMA.attributes(element) {
                assert!(SCHEMA.types.contains_key(kind), "{element}.{name}: {kind}");
            }
        }
    }

    #[test]
    fn caret_in_tags() {
        assert_eq!(at_caret("<Grid |>", tag_at).as_deref(), Some("Grid"));
        assert_eq!(at_caret("<Grid\n  A=\"b\" |", tag_at).as_deref(), Some("Grid"));
        assert_eq!(at_caret("<Grid A=\"b |\">", tag_at), None);
        assert_eq!(at_caret("<Grid> |", tag_at), None);
        assert_eq!(at_caret("<!-- a |", tag_at), None);
        assert_eq!(at_caret("<Grid.|", property_owner).as_deref(), Some("Grid"));
        assert_eq!(at_caret("<Grid A=\"1.|\"", property_owner), None);
    }

    #[test]
    fn closing_tags() {
        let open = |t: &str| open_element(&units(t));
        assert_eq!(open("<A><B>").as_deref(), Some("B"));
        assert_eq!(open("<A><B></B>").as_deref(), Some("A"));
        assert_eq!(open("<A><B x=\"/>\" /><!-- <C> -->").as_deref(), Some("A"));
        assert_eq!(open("<A></A>"), None);
    }

    #[test]
    fn colours_of_code() {
        let colours = Colours::load(true);
        let code = "<!-- é --><A b=\"c&amp;\">&x http://a.b/c</A>";
        let all = units(code);
        let found: Vec<(String, Option<Color>)> = marks(&all, &colours).into_iter().map(|m| (string(&all[m.range]), m.colour)).collect();
        let has = |text: &str, colour: Option<Color>| assert!(found.contains(&(text.to_owned(), colour)), "{text}: {found:?}");
        has("<!-- é -->", Some(colours.comment));
        has("<A b=\"c&amp;\">", Some(colours.tag));
        has("b", Some(colours.name));
        has("\"c&amp;\"", Some(colours.value));
        has("&amp;", Some(colours.entity));
        has("&x", Some(colours.broken_entity));
        has("http://a.b/c", None);
        // half of everything has to work as well
        for end in 0..all.len() {
            marks(&all[..end], &colours);
        }
    }

    #[test]
    fn window_pages() {
        platform::initialize();
        let folder = paths::custom_themes().join("Editor test");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Theme.xml"), assets::CUSTOM_BOOTSTRAPPER_TEMPLATE_SIMPLE).unwrap();
        let (window, _editor) = build("Editor test").unwrap();
        shots::draw("theme_editor", &window, size(1000.0, 500.0));
        assert!(build("Missing").is_err());
    }
}
