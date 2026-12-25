use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::LazyLock,
};

use indexmap::IndexMap;
use regex::Regex;

use super::{Navigation, Page, description, show_error};
use crate::{
    fastflags::{FAST_FLAGS, Flags, PRESET_FLAGS, value_text},
    fmt,
    frontend::{self, Answer, Buttons, Image},
    i18n::{self, Key, keys as S, tr},
    logger,
    ui::{
        controls::*,
        dialogs::add_fast_flag::{self, NewFlags},
        element::*,
        text::{BOLD, Symbol},
        theme::Res,
    },
    util,
};

/// What is wrong with a flag
fn find_problem(name: &str, value: &str) -> Option<Key> {
    const PREFIXES: [&str; 9] = ["FFlag", "DFFlag", "SFFlag", "FInt", "DFInt", "FString", "DFString", "FLog", "DFLog"];

    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
    if name.ends_with("_PlaceFilter") || name.ends_with("_DataCenterFilter") {
        return (!is_valid_filter(name, value)).then_some(S::Menu_FastFlagEditor_InvalidPlaceFilter);
    }
    if starts(&["FInt", "DFInt"]) && value.trim().parse::<i32>().is_err() {
        return Some(S::Menu_FastFlagEditor_InvalidNumberValue);
    }
    if starts(&["FFlag", "DFFlag"]) && !value.eq_ignore_ascii_case("true") && !value.eq_ignore_ascii_case("false") {
        return Some(S::Menu_FastFlagEditor_InvalidBoolValue);
    }
    if !starts(&PREFIXES) {
        return Some(S::Menu_FastFlagEditor_InvalidPrefix);
    }
    (!name.chars().all(|c| c.is_alphanumeric() || c == '_')).then_some(S::Menu_FastFlagEditor_InvalidCharacter)
}

/// The whole value has to match, otherwise a filter that is only half right would be accepted
fn is_valid_filter(name: &str, value: &str) -> bool {
    static BOOL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:true|false)(;\d+)+$").unwrap());
    static INT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)?(;\d+)+$").unwrap());
    static STRING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[^;]*(;\d+)+$").unwrap());

    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
    if starts(&["FFlag", "DFFlag"]) {
        BOOL.is_match(value)
    } else if starts(&["FInt", "DFInt"]) {
        INT.is_match(value)
    } else {
        starts(&["FString", "DFString", "FLog", "DFLog"]) && STRING.is_match(value)
    }
}

fn is_valid(name: &str, value: &str) -> bool {
    let problem = find_problem(name, value);
    if let Some(problem) = problem {
        show_error(&i18n::format(&tr(problem), &[&name]));
    }
    problem.is_none()
}

/// Adds the braces if they are missing, and removes what follows them
fn complete_json(text: &str) -> String {
    let mut json = text.trim().to_owned();
    if !json.starts_with('{') {
        json.insert(0, '{');
    }
    if !json.ends_with('}') {
        match json.rfind('}') {
            Some(last) => json.truncate(last + 1),
            None => json.push('}'),
        }
    }
    json
}

/// Removes comments and commas before a closing bracket, which are not part of JSON
fn strict_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    // where the last comma is, if nothing has followed it yet
    let mut comma = None;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                comma = None;
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            ',' => {
                comma = Some(out.len());
                out.push(c);
            }
            '}' | ']' => {
                if let Some(at) = comma.take() {
                    out.remove(at);
                }
                out.push(c);
            }
            _ => {
                if !c.is_whitespace() {
                    comma = None;
                }
                out.push(c);
            }
        }
    }
    out
}

fn parse_flags(text: &str) -> serde_json::Result<IndexMap<String, serde_json::Value>> {
    // a comment at the end would hide the brace that is added
    serde_json::from_str(&strict_json(&complete_json(&strict_json(text))))
}

struct Editor {
    table: DataGrid,
    search: TextBox,
    presets: ToggleButton,
    filter: RefCell<String>,
    shows_presets: Cell<bool>,
}

impl Editor {
    fn reload(&self) {
        let selected = self.table.selected().into_iter().next();
        let filter = self.filter.borrow().to_lowercase();
        let mut rows: Vec<Row> = FAST_FLAGS
            .all()
            .into_iter()
            .filter(|(name, _)| self.shows_presets.get() || !PRESET_FLAGS.contains(&name.as_str()))
            .filter(|(name, _)| name.to_lowercase().contains(&filter))
            .map(|(name, value)| [name, value])
            .collect();
        rows.sort_by(|a, b| i18n::compare(&a[0], &b[0]));
        self.table.set_rows(rows);
        if let Some(selected) = selected {
            self.table.select(&selected[0]);
        }
    }

    fn matches_filter(&self, name: &str) -> bool {
        name.to_lowercase().contains(&self.filter.borrow().to_lowercase())
    }

    fn clear_search(&self) {
        self.search.set_text("");
        self.filter.borrow_mut().clear();
        self.reload();
    }

    fn add(&self) {
        // asks again until it is right or the user gives up
        while let Some(new) = add_fast_flag::show() {
            let done = match new {
                NewFlags::Single(name, value) => self.add_single(&name, &value),
                NewFlags::Json(json) => self.import(&json),
            };
            if done {
                break;
            }
        }
    }

    fn add_single(&self, name: &str, value: &str) -> bool {
        if !FAST_FLAGS.contains(name) {
            if !is_valid(name, value) {
                return false;
            }
            if !self.matches_filter(name) {
                self.clear_search();
            }
            FAST_FLAGS.set(name, Some(value));
            self.table.add_row([name.to_owned(), value.to_owned()]);
        } else {
            frontend::show_message_box(&tr(S::Menu_FastFlagEditor_AlreadyExists), Image::Information, Buttons::Ok);
            if PRESET_FLAGS.contains(&name) {
                self.presets.set_checked(true);
                self.shows_presets.set(true);
            }
            if self.matches_filter(name) { self.reload() } else { self.clear_search() }
        }
        self.table.select(name);
        true
    }

    fn import(&self, text: &str) -> bool {
        let flags = match parse_flags(text) {
            Ok(flags) => flags,
            Err(e) => {
                show_error(&fmt!(S::Menu_FastFlagEditor_InvalidJSON, e));
                return false;
            }
        };

        if flags.len() > 16
            && frontend::show_message_box(&tr(S::Menu_FastFlagEditor_LargeConfig), Image::Warning, Buttons::YesNo) != Answer::Yes
        {
            return true;
        }

        let conflicting: Vec<String> = FAST_FLAGS.all().into_keys().filter(|name| flags.contains_key(name)).collect();
        let mut overwrites = false;
        if !conflicting.is_empty() {
            let names = conflicting.iter().take(25).map(String::as_str).collect::<Vec<_>>().join(", ");
            let mut message = fmt!(S::Menu_FastFlagEditor_ConflictingImport, conflicting.len(), names);
            if conflicting.len() > 25 {
                message += "...";
            }
            overwrites = frontend::show_message_box(&message, Image::Question, Buttons::YesNo) == Answer::Yes;
        }

        for (name, value) in &flags {
            if !overwrites && FAST_FLAGS.contains(name) {
                continue;
            }
            if let Some(value) = value_text(value)
                && is_valid(name, &value)
            {
                FAST_FLAGS.set(name, Some(&value));
            }
        }
        self.clear_search();
        true
    }

    /// A cell has been changed. False if that is not possible.
    fn edited(&self, row: &Row, column: usize, new: &str) -> bool {
        if column == 1 {
            let valid = is_valid(&row[0], new);
            if valid {
                FAST_FLAGS.set(&row[0], Some(new));
            }
            return valid;
        }
        if FAST_FLAGS.contains(new) {
            frontend::show_message_box(&tr(S::Menu_FastFlagEditor_AlreadyExists), Image::Information, Buttons::Ok);
            return false;
        }
        if !is_valid(new, &row[1]) {
            return false;
        }
        FAST_FLAGS.set(&row[0], None);
        FAST_FLAGS.set(new, Some(&row[1]));
        if !self.matches_filter(new) {
            self.clear_search();
        }
        true
    }
}

fn copy_json() {
    let mut flags = FAST_FLAGS.all();
    let has_presets = flags.keys().any(|name| PRESET_FLAGS.contains(&name.as_str()));
    if has_presets
        && frontend::show_message_box(&tr(S::Menu_FastFlagEditor_ExportJson_IncludePresets), Image::Question, Buttons::YesNo)
            != Answer::Yes
    {
        flags.retain(|name, _| !PRESET_FLAGS.contains(&name.as_str()));
    }
    let json = crate::json::to_json(&Flags(flags)).unwrap_or_default();
    if let Err(e) = util::set_clipboard_text(&json) {
        logger::write_exception("FastFlagEditorPage::ExportJSON", &e);
        show_error(&e.message);
        return;
    }
    frontend::show_message_box(&tr(S::Menu_FastFlagEditor_JsonCopiedToClipboard), Image::Information, Buttons::Ok);
}

pub fn create(_: &Rc<Navigation>) -> Page {
    let add = icon_button(Symbol::ADD28, tr(S::Menu_FastFlagEditor_AddNew));
    let delete = button_styled(Some(Symbol::DELETE48), tr(S::Menu_FastFlagEditor_DeleteSelected), Appearance::Danger).enabled(false);
    let presets = toggle_button(tr(S::Menu_FastFlagEditor_ShowPresetFlags));
    let export = icon_button(Symbol::ARROW_EXPORT_RTL24, tr(S::Menu_FastFlagEditor_ExportJson)).clicked(copy_json);
    let search = search_box(Symbol::SEARCH32).placeholder(tr(S::Menu_FastFlagEditor_Search));
    let table = data_grid([tr(S::Common_Name), tr(S::Common_Value)]);

    let tools = wrap_panel().row(3);
    for tool in [&add, &delete, presets.el(), &export] {
        tools.add(&tool.clone().margin((0, 0, 12, 16)));
    }
    let allowlist = markdown(&fmt!(
        S::Menu_FastFlagEditor_AllowlistInformation,
        "https://devforum.roblox.com/t/allowlist-for-local-client-configuration-via-fast-flags/3966569"
    ));
    let el = grid(&[STAR], &[AUTO, AUTO, AUTO, AUTO, AUTO, STAR])
        .margin((0, 0, 14, 14))
        .child(description(S::Menu_FastFlagEditor_Description).margin((0, 0, 0, 2)))
        .child(allowlist.wrap().font_size(14).weight(BOLD).margin((0, 0, 0, 12)).foreground(Res::TextFillColorSecondary).row(1))
        .child(
            info_bar(true, 8, tr(S::Menu_FastFlagEditor_BannerTitle), tr(S::Menu_FastFlagEditor_BannerText))
                .margin((0, 0, 0, 16))
                .row(2),
        )
        .child(tools)
        .child((&search).margin((0, 0, 0, 16)).row(4))
        .child((&table).row(5));

    let editor = Rc::new(Editor {
        table: table.clone(),
        search: search.clone(),
        presets: presets.clone(),
        filter: RefCell::default(),
        shows_presets: Cell::new(false),
    });
    let this = editor.clone();
    add.on_click(move || this.add());
    let target = table.clone();
    delete.on_click(move || {
        for row in target.remove_selected() {
            FAST_FLAGS.set(&row[0], None);
        }
    });
    let (rows, button) = (Rc::downgrade(table.el()), delete.clone());
    let selection = table.clone();
    table.on_selection(move || {
        if rows.strong_count() > 0 {
            button.set_enabled(!selection.selected().is_empty());
        }
    });
    let this = editor.clone();
    let _ = presets.changed(move |on| {
        this.shows_presets.set(on);
        this.reload();
    });
    let this = editor.clone();
    let _ = search.changed(move |text| {
        *this.filter.borrow_mut() = text.to_owned();
        this.reload();
    });
    let this = editor.clone();
    table.on_edit(move |row, column, new| this.edited(row, column, new));

    Page { el, opened: Some(Rc::new(move || editor.reload())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation() {
        let problem = |name, value| find_problem(name, value).map(|k| i18n::KEY_NAMES[k.0]);
        assert_eq!(problem("FFlagA", "TRUE"), None);
        assert_eq!(problem("FFlagA", "1"), Some("Menu.FastFlagEditor.InvalidBoolValue"));
        assert_eq!(problem("DFIntA", "-5"), None);
        assert_eq!(problem("DFIntA", "x"), Some("Menu.FastFlagEditor.InvalidNumberValue"));
        assert_eq!(problem("FStringA", "anything"), None);
        assert_eq!(problem("Wrong", "1"), Some("Menu.FastFlagEditor.InvalidPrefix"));
        assert_eq!(problem("FStringA b", "1"), Some("Menu.FastFlagEditor.InvalidCharacter"));
        assert_eq!(problem("FFlagA_PlaceFilter", "True;12;34"), None);
        assert_eq!(problem("FFlagA_PlaceFilter", "True;12;x"), Some("Menu.FastFlagEditor.InvalidPlaceFilter"));
        assert_eq!(problem("FIntA_DataCenterFilter", ";12"), None);
        assert_eq!(problem("SFFlagA_PlaceFilter", "True;1"), Some("Menu.FastFlagEditor.InvalidPlaceFilter"));
    }

    #[test]
    fn forgiving_json() {
        let read = |text| parse_flags(text).map(|f| serde_json::to_string(&f).unwrap());
        assert_eq!(read(r#""FFlagA": "True", // note"#).unwrap(), r#"{"FFlagA":"True"}"#);
        assert_eq!(read("{\"A\": 1, /* x */ \"B\": \"a//,}\\\"\",\n}\n rest").unwrap(), r#"{"A":1,"B":"a//,}\""}"#);
        assert_eq!(read("").unwrap(), "{}");
        assert!(read(r#"{"A" 1}"#).is_err());
    }
}
