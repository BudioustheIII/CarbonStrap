use std::{cell::RefCell, fs, rc::Rc};

use super::{
    Navigation, Page, choice, description, page,
    integrations::{caption, list_buttons},
    show_error,
};
use crate::{
    app::SETTINGS,
    enums::{BootstrapperIcon, BootstrapperStyle, Choice, Theme},
    error::Result,
    fmt,
    i18n::{self, keys as S, tr},
    logger, paths,
    ui::{
        bootstrapper,
        controls::*,
        dialogs::add_theme,
        element::*,
        text::Symbol,
        theme::{self, Res},
        window::Window,
    },
    util::{archive, file_dialog, filesystem},
};

fn preview() {
    let style = SETTINGS.with(|s| s.bootstrapper_style);
    let dialog = bootstrapper::create(style);
    let message = if style == BootstrapperStyle::ByfronDialog {
        S::Bootstrapper_StylePreview_ImageCancel
    } else {
        S::Bootstrapper_StylePreview_TextCancel
    };
    dialog.handle().set_message(&tr(message));
    dialog.handle().set_cancel_enabled(true);
    dialog.show();
}

/// Header of a group with something to the right
fn group_header(title: i18n::Key, description: i18n::Key, control: Option<El>) -> El {
    let texts = stack()
        .vertical(Place::Center)
        .child(text(tr(title)).font_size(14))
        .child(text(tr(description)).wrap().font_size(12).foreground(Res::TextFillColorTertiary));
    grid(&[STAR, AUTO], &[]).child(texts).child_if(control.map(|c| c.column(1)))
}

// themes made by the user

fn list_themes() -> Result<Vec<String>> {
    fs::create_dir_all(paths::custom_themes())?;
    let mut names: Vec<String> = fs::read_dir(paths::custom_themes())?
        .flatten()
        // without this file it is not a theme
        .filter(|e| e.path().join("Theme.xml").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    Ok(names)
}

fn export_theme(name: &str) -> Result<()> {
    let Some(target) = file_dialog::save_file(&format!("{name}.zip"), &tr(S::FileTypes_ZipArchive), "*.zip") else {
        return Ok(());
    };
    let folder = paths::custom_themes().join(name);
    let files: Vec<_> = filesystem::files_recursive(&folder)?
        .into_iter()
        .filter_map(|f| f.strip_prefix(&folder).map(|r| r.to_string_lossy().into_owned()).ok().map(|relative| (f, relative)))
        .collect();
    archive::write(&files, &target, false)?;
    archive::show_in_explorer(&target);
    Ok(())
}

fn custom_themes() -> El {
    const LOG_IDENT: &str = "AppearanceViewModel::CustomThemes";

    let themes = list_themes().unwrap_or_else(|e| {
        logger::write_exception(LOG_IDENT, &e);
        Vec::new()
    });
    let themes = Rc::new(RefCell::new(themes));
    let list = list_box().height(265);
    let name = text_box("");
    let new = icon_button(Symbol::ADD28, tr(S::Common_New));
    let delete = button_styled(Some(Symbol::DELETE28), tr(S::Common_Delete), Appearance::Danger);
    let rename = icon_button(Symbol::EDIT28, tr(S::Common_Rename)).horizontal(Place::Stretch).margin((0, 0, 4, 0));
    let edit = icon_button(Symbol::DESKTOP_EDIT24, tr(S::Common_Edit)).horizontal(Place::Stretch).margin((4, 0)).column(1);
    let export = icon_button(Symbol::ARROW_EXPORT_RTL24, tr(S::Common_Export)).horizontal(Place::Stretch).margin((4, 0, 0, 0)).column(2);
    let details = stack()
        .margin((4, 0, 0, 0))
        .row_span(2)
        .column(1)
        .child(caption(S::Common_Name))
        .child((&name).margin((0, 4, 0, 0)))
        .child(grid(&[STAR, STAR, STAR], &[]).margin((0, 8, 0, 0)).child(&rename).child(&edit).child(&export));
    let nothing = text(tr(S::Menu_Appearance_CustomThemes_NoneSelected)).wrap().centered().row_span(2).column(1);

    let show: Rc<dyn Fn(Option<usize>)> = {
        let (themes, name, details, nothing, delete) =
            (themes.clone(), name.clone(), details.clone(), nothing.el().clone(), delete.clone());
        Rc::new(move |index| {
            let chosen = index.and_then(|i| themes.borrow().get(i).cloned());
            let visibility = |on| if on { Visibility::Visible } else { Visibility::Hidden };
            details.set_visibility(visibility(chosen.is_some()));
            nothing.set_visibility(visibility(chosen.is_none()));
            delete.set_enabled(chosen.is_some());
            name.set_text(chosen.as_deref().unwrap_or_default());
            SETTINGS.update(|s| s.selected_custom_theme = chosen);
        })
    };
    let select = {
        let (themes, list, show) = (themes.clone(), list.clone(), show.clone());
        move |index: Option<usize>| {
            list.set_items(&themes.borrow(), index);
            show(index);
        }
    };
    let last_chosen = SETTINGS.with(|s| s.selected_custom_theme.clone());
    select(match last_chosen {
        Some(name) => themes.borrow().iter().position(|t| *t == name),
        None => (!themes.borrow().is_empty()).then_some(0),
    });
    let _ = list.clone().changed(move |index| show(index));

    let current = {
        let (themes, list) = (themes.clone(), list.clone());
        move || list.selected().and_then(|i| themes.borrow().get(i).cloned().map(|name| (i, name)))
    };
    let (all, select_new) = (themes.clone(), select.clone());
    new.on_click(move || {
        if let Some(theme) = add_theme::show() {
            all.borrow_mut().push(theme.name.clone());
            let last = all.borrow().len() - 1;
            select_new(Some(last));
            if theme.open_editor {
                crate::ui::theme_editor::show(&theme.name);
            }
        }
    });
    let (all, chosen, select_other) = (themes.clone(), current.clone(), select.clone());
    delete.on_click(move || {
        let Some((index, name)) = chosen() else { return };
        if let Err(e) = fs::remove_dir_all(paths::custom_themes().join(&name)) {
            let e = e.into();
            logger::write_exception("AppearanceViewModel::DeleteCustomTheme", &e);
            show_error(&fmt!(S::Menu_Appearance_CustomThemes_DeleteFailed, name, e.message));
            return;
        }
        all.borrow_mut().remove(index);
        let left = all.borrow().len();
        select_other(left.checked_sub(1));
    });
    let (all, chosen) = (themes, current.clone());
    rename.on_click(move || {
        let Some((index, old)) = chosen() else { return };
        let new = name.text();
        if new == old {
            return;
        }
        if let Some(problem) = add_theme::check_name(&new) {
            show_error(&tr(problem));
            return;
        }
        if let Err(e) = fs::rename(paths::custom_themes().join(&old), paths::custom_themes().join(&new)) {
            let e = e.into();
            logger::write_exception("AppearanceViewModel::RenameCustomTheme", &e);
            show_error(&fmt!(S::Menu_Appearance_CustomThemes_RenameFailed, old, e.message));
            return;
        }
        all.borrow_mut()[index] = new;
        select(Some(index));
    });
    let chosen = current.clone();
    edit.on_click(move || {
        if let Some((_, name)) = chosen() {
            crate::ui::theme_editor::show(&name);
        }
    });
    export.on_click(move || {
        if let Some((_, name)) = current()
            && let Err(e) = export_theme(&name)
        {
            logger::write_exception("AppearanceViewModel::ExportCustomTheme", &e);
            show_error(&e.message);
        }
    });

    grid(&[Track::Px(250.0), STAR], &[STAR, AUTO])
        .child((&list).margin((0, 0, 4, 0)))
        .child(list_buttons(&new, &delete))
        .child(details)
        .child(nothing)
}

/// The list of icons with their pictures, one of which depends on the location the user has entered
fn icon_list() -> El {
    let (icon, location) = SETTINGS.with(|s| (s.bootstrapper_icon, s.bootstrapper_icon_custom_location.clone()));
    let all = &BootstrapperIcon::SELECTIONS;
    combo_with_icons(
        all.iter().map(|i| (i.name(), Some(bootstrapper::load_icon(*i, &location)))),
        all.iter().position(|i| *i == icon),
    )
    .changed(|i| SETTINGS.update(|s| s.bootstrapper_icon = BootstrapperIcon::SELECTIONS[i]))
    .width(200)
    .el()
    .clone()
}

fn customisation(icons: &El) -> El {
    let (title, location) = SETTINGS.with(|s| (s.bootstrapper_title.clone(), s.bootstrapper_icon_custom_location.clone()));
    let title = text_box(&title).changed(|new| SETTINGS.update(|s| s.bootstrapper_title = new.to_owned()));
    let location = text_box(&location);

    let icons = icons.clone();
    let set_location = move |new: &str| {
        SETTINGS.update(|s| {
            if !new.is_empty() {
                s.bootstrapper_icon = BootstrapperIcon::IconCustom;
            } else if s.bootstrapper_icon == BootstrapperIcon::IconCustom {
                s.bootstrapper_icon = BootstrapperIcon::IconBloxstrap;
            }
            s.bootstrapper_icon_custom_location = new.to_owned();
        });
        icons.set_children([icon_list()]);
    };
    let set = set_location.clone();
    let location = location.changed(move |new| set(new));
    let field = location.clone();
    let browse = icon_button(Symbol::FOLDER24, tr(S::Common_Browse)).height(35).margin((4, 0, 0, 0)).column(1).clicked(move || {
        if let Some(file) = file_dialog::open_file(&tr(S::Menu_IconFiles), "*.ico") {
            let file = file.to_string_lossy();
            field.set_text(&file);
            set_location(&file);
        }
    });

    let label = |key| text(tr(key)).wrap().vertical(Place::Center).foreground(Res::TextFillColorSecondary);
    let hint = |key| text(tr(key)).wrap().font_size(12).margin((0, 4, 0, 0)).foreground(Res::TextFillColorTertiary).column(1);
    grid(&[Track::Px(180.0), STAR], &[AUTO, AUTO, AUTO, AUTO])
        .child(label(S::Menu_Appearance_CustomisationTitle_Title))
        .child(title.column(1))
        .child(hint(S::Menu_Appearance_CustomisationTitle_Description).row(1))
        .child(label(S::Menu_Appearance_CustomisationIcon_Title).margin((0, 12, 0, 0)).row(2))
        .child(
            grid(&[STAR, AUTO], &[]).margin((0, 12, 0, 0)).row(2).column(1).child(location.margin((0, 0, 4, 0))).child(browse),
        )
        .child(hint(S::Menu_Appearance_CustomisationIcon_Description).row(3))
}

pub fn create(_: &Rc<Navigation>) -> Page {
    let (theme, locale, style) = SETTINGS.with(|s| (s.theme, s.locale.clone(), s.bootstrapper_style));
    let theme = choice(Theme::ALL, theme, 200, |t| {
        SETTINGS.update(|s| s.theme = t);
        theme::apply();
        Window::refresh_theme();
    });

    let languages = i18n::languages();
    let current = i18n::name_from_identifier(&locale);
    let selected = languages.iter().position(|l| *l == current);
    let language = combo_box(languages.clone(), selected)
        .changed(move |i| SETTINGS.update(|s| s.locale = i18n::identifier_from_name(&languages[i]).to_owned()))
        .width(200);

    let loading_heading = grid(&[STAR, Track::Px(128.0)], &[])
        .margin((0, 8, 0, 0))
        .child(
            stack()
                .vertical(Place::End)
                .child(heading(tr(S::Menu_Appearance_Bootstrapper_Title)))
                .child(text(tr(S::Menu_Appearance_Bootstrapper_Description)).wrap().foreground(Res::TextFillColorSecondary)),
        )
        .child(
            button(tr(S::Menu_Appearance_Preview))
                .horizontal(Place::Stretch)
                .margin((0, 16, 0, 0))
                .column(1)
                .clicked(preview),
        );

    let holder: Rc<RefCell<Option<Expander>>> = Rc::default();
    let expander = holder.clone();
    let styles = choice(&BootstrapperStyle::SELECTIONS, style, 200, move |style| {
        SETTINGS.update(|s| s.bootstrapper_style = style);
        if let Some(expander) = &*expander.borrow() {
            expander.set_open(style == BootstrapperStyle::CustomDialog);
        }
    });
    let header = group_header(S::Menu_Appearance_Style_Title, S::Menu_Appearance_Style_Description, Some(styles.el().clone()));
    let style = fixed_card_expander(header, custom_themes(), style == BootstrapperStyle::CustomDialog);
    *holder.borrow_mut() = Some(style.clone());

    let icons = panel().child(icon_list());
    let customisation = card_expander(
        None,
        group_header(S::Menu_Appearance_Customisation_Title, S::Menu_Appearance_Customisation_Description, None),
        customisation(&icons),
        true,
    );
    page(
        stack()
            .child(description(S::Menu_Appearance_Description).margin((0, 0, 0, 8)))
            .child(option(tr(S::Menu_Appearance_Global_Theme_Title), None, None, theme))
            .child(option(
                tr(S::Menu_Appearance_Language_Title),
                Some(&tr(S::Menu_Appearance_Language_Description)),
                None,
                language,
            ))
            .child(loading_heading)
            .child(style.margin((0, 8, 0, 0)))
            .child(option(tr(S::Menu_Appearance_Icon_Title), Some(&tr(S::Menu_Appearance_Icon_Description)), None, &icons))
            .child(customisation.margin((0, 8, 0, 0))),
    )
    .into()
}
