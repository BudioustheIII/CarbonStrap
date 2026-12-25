use std::{cell::RefCell, fs, io, path::{Path, PathBuf}, rc::Rc};

use super::*;
use crate::{
    assets,
    enums::{Choice, CustomThemeTemplate},
    error::Result,
    fmt, frontend,
    i18n::{Key, keys as S, tr},
    logger, paths,
    ui::text::{Align, Symbol},
    util::{
        file_dialog,
        path_validator::{Validation, is_file_name_valid},
    },
};

pub struct NewTheme {
    pub name: String,
    pub open_editor: bool,
}

fn theme_file(name: &str) -> PathBuf {
    paths::custom_themes().join(name).join("Theme.xml")
}

/// A number that differs each time, but does not have to be a good one
fn random(limit: u32) -> u32 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    1 + (nanos / 100) % (limit - 1)
}

fn default_name() -> String {
    let count = fs::read_dir(paths::custom_themes()).map_or(0, |d| d.flatten().filter(|e| e.path().is_dir()).count());
    let name = fmt!(S::CustomTheme_DefaultName, count + 1);
    if theme_file(&name).is_file() { fmt!(S::CustomTheme_DefaultName, format!("{}-{}", count + 1, random(100_000))) } else { name }
}

fn unique_name(name: &str) -> String {
    if !theme_file(name).is_file() {
        return name.to_owned();
    }
    (1..=100)
        .map(|i| format!("{name}_{i}"))
        .find(|n| !theme_file(n).is_file())
        .unwrap_or_else(|| format!("{name}_{}", 100 + random(999_900)))
}

/// What is wrong with a name for a theme
pub fn check_name(name: &str) -> Option<Key> {
    if name.is_empty() {
        return Some(S::CustomTheme_Add_Errors_NameEmpty);
    }
    match is_file_name_valid(name) {
        Validation::Ok => theme_file(name).is_file().then_some(S::CustomTheme_Add_Errors_NameTaken),
        Validation::IllegalCharacter => Some(S::CustomTheme_Add_Errors_NameIllegalCharacters),
        Validation::ReservedFileName => Some(S::CustomTheme_Add_Errors_NameReserved),
    }
}

/// An empty folder for a theme
fn prepare_folder(name: &str) -> Result<PathBuf> {
    let folder = paths::custom_themes().join(name);
    if folder.is_dir() {
        fs::remove_dir_all(&folder)?;
    }
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

fn create(name: &str, template: CustomThemeTemplate) -> Result<()> {
    let content = match template {
        CustomThemeTemplate::Blank => assets::CUSTOM_BOOTSTRAPPER_TEMPLATE_BLANK
            .replace("{0}", &tr(S::CustomTheme_Templates_Blank_UIElements))
            .replace("{1}", &fmt!(S::CustomTheme_Templates_Blank_MoreExamples, EXAMPLES)),
        CustomThemeTemplate::Simple => {
            assets::CUSTOM_BOOTSTRAPPER_TEMPLATE_SIMPLE.replace("{0}", &fmt!(S::CustomTheme_Templates_Simple_MoreExamples, EXAMPLES))
        }
    };
    Ok(fs::write(prepare_folder(name)?.join("Theme.xml"), content)?)
}

const EXAMPLES: &str = "https://github.com/selvoxel/custom-bootstrapper-examples";

fn check_archive(file: &Path) -> Result<Option<Key>> {
    let name = crate::util::file_name(file);
    if !name.ends_with(".zip") || name.starts_with('.') {
        return Ok(Some(S::CustomTheme_Add_Errors_FileNotZip));
    }
    match zip::ZipArchive::new(fs::File::open(file)?) {
        Ok(archive) => Ok((!archive.file_names().flatten().any(|n| n == "Theme.xml")).then_some(S::CustomTheme_Add_Errors_ZipMissingThemeFile)),
        Err(e) => {
            logger::write_exception("AddCustomThemeDialog::ValidateImport", &e.into());
            Ok(Some(S::CustomTheme_Add_Errors_ZipInvalidData))
        }
    }
}

fn import(file: &Path) -> Result<String> {
    let name = unique_name(&file.file_stem().unwrap_or_default().to_string_lossy());
    let folder = prepare_folder(&name)?;
    let mut archive = zip::ZipArchive::new(fs::File::open(file)?)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        // names that lead out of the folder are not accepted
        let Some(path) = entry.enclosed_name() else {
            return Err(Error::other("The archive contains an invalid path"));
        };
        let target = folder.join(path);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            io::copy(&mut entry, &mut fs::File::create(&target)?)?;
        }
    }
    Ok(name)
}

pub(super) fn build(result: &Rc<RefCell<Option<NewTheme>>>) -> Rc<Window> {
    let error_label = || text("").wrap().align(Align::Center);
    let (name_error, file_error, file_label) = (error_label(), error_label(), error_label());
    for label in [&name_error, &file_error] {
        label.el().set(|p| p.foreground = Some(Res::SystemFillColorCritical.into()));
    }
    for label in [&name_error, &file_error, &file_label] {
        label.el().set_visible(false);
    }
    let show_error = |label: &Label| {
        let label = label.clone();
        move |message: &str| {
            label.set(message);
            label.el().set_visible(!message.is_empty());
        }
    };
    let (show_name_error, show_file_error) = (show_error(&name_error), show_error(&file_error));

    let name = text_box(&default_name());
    let template = combo_box(
        CustomThemeTemplate::ALL.iter().map(|t| t.name()),
        CustomThemeTemplate::ALL.iter().position(|t| *t == CustomThemeTemplate::Simple),
    );
    let caption = |key, row: usize| text(tr(key)).min_width(100).vertical(Place::Center).row(row);
    let new = grid(&[AUTO, STAR], &[AUTO, AUTO, AUTO])
        .margin(16)
        .child(caption(S::Common_Name, 0))
        .child((&name).column(1))
        .child((&name_error).row(1).column(1))
        .child(caption(S::Common_Template, 2).margin((0, 12, 0, 0)))
        .child((&template).row(2).column(1).margin((0, 12, 0, 0)));

    let file: Rc<RefCell<Option<PathBuf>>> = Rc::default();
    let (chosen, label, hide_error) = (file.clone(), file_label.clone(), show_file_error.clone());
    let choose = icon_button(Symbol::DOCUMENT_ARROW_UP16, tr(S::Common_ImportFromFile)).margin(4).clicked(move || {
        if let Some(path) = file_dialog::open_file(&tr(S::FileTypes_ZipArchive), "*.zip") {
            label.set(&path.to_string_lossy());
            label.el().set_visible(true);
            *chosen.borrow_mut() = Some(path);
            hide_error("");
        }
    });
    let existing = stack().margin(11).child(&file_label).child(choose).child(&file_error);

    let pages = tabs(vec![(tr(S::Common_CreateNew), new), (tr(S::Common_Import), existing)]);
    let (ok, cancel) = (button(tr(S::Common_OK)), button(tr(S::Common_Cancel)));
    let window = form(
        Form { title: tr(S::CustomTheme_Add_Title), width: 480.0, icon: false },
        &panel().margin(16).child(&pages),
        Some(footer(button_row([ok.clone(), cancel.clone()])).margin((0, 10, 0, 0))),
    );
    window.set_default(&ok);
    window.set_cancel(&cancel);
    cancel.on_click(on_window(&window, |w| w.close()));

    let result = result.clone();
    ok.on_click(on_window(&window, move |w| {
        let made = if pages.selected() == 0 {
            let name = name.text();
            if let Some(problem) = check_name(&name) {
                show_name_error(&tr(problem));
                return;
            }
            let template = template.selected().map_or(CustomThemeTemplate::Simple, |i| CustomThemeTemplate::ALL[i]);
            create(&name, template).map(|()| NewTheme { name, open_editor: true })
        } else {
            let file = file.borrow().clone().unwrap_or_default();
            match check_archive(&file) {
                Ok(None) => import(&file).map(|name| NewTheme { name, open_editor: false }),
                Ok(Some(problem)) => {
                    show_file_error(&tr(problem));
                    return;
                }
                Err(e) => Err(e),
            }
        };
        match made {
            Ok(theme) => {
                *result.borrow_mut() = Some(theme);
                w.close();
            }
            Err(e) => {
                logger::write_exception("AddCustomThemeDialog", &e);
                frontend::show_message_box(&e.message, Image::Error, frontend::Buttons::Ok);
            }
        }
    }));
    window
}

pub fn show() -> Option<NewTheme> {
    let result = Rc::default();
    build(&result).show_dialog();
    result.take()
}
