use std::{fs, path::PathBuf, rc::Rc};

use super::{Navigation, Page, choice, description, page, setting, show_error};
use crate::{
    app::{SETTINGS, STATE},
    enums::{Choice, WebEnvironment},
    error::Result,
    fastflags::FAST_FLAGS,
    fmt,
    i18n::{keys as S, tr},
    logger, paths,
    ui::{controls::*, element::*, text::Symbol, theme::Res},
    util::{self, archive, file_dialog, time::DateTime},
};

fn export(config: bool, logs: bool) -> Result<()> {
    let name = format!("carbonstrap-export-{}.zip", DateTime::now_utc().format_compact());
    let Some(target) = file_dialog::save_file(&name, &tr(S::FileTypes_ZipArchive), "*.zip") else { return Ok(()) };

    let mut files: Vec<(PathBuf, String)> = Vec::new();
    let mut add = |file: PathBuf, folder: &str| {
        if file.is_file() {
            let name = format!("{folder}/{}", util::file_name(&file));
            files.push((file, name));
        }
    };
    if config {
        for file in [SETTINGS.file_location(), STATE.file_location(), FAST_FLAGS.file_location()] {
            add(file, "Config");
        }
    }
    if logs && paths::logs().is_dir() {
        let current = logger::file_location();
        for entry in fs::read_dir(paths::logs())?.flatten() {
            // the current one is still in use
            if !current.as_ref().is_some_and(|c| util::same_path(c, &entry.path())) {
                add(entry.path(), "Logs");
            }
        }
    }
    archive::write(&files, &target, true)?;
    archive::show_in_explorer(&target);
    Ok(())
}

pub fn create(_: &Rc<Navigation>) -> Page {
    let config = check_box(tr(S::Menu_Bloxstrap_ExportData_ExportConfig), true);
    let logs = check_box(tr(S::Menu_Bloxstrap_ExportData_ExportLogs), true);
    let button = icon_button(Symbol::COPY_SELECT20, tr(S::Common_Export)).min_width(100).margin((0, 0, 16, 0)).column(1);
    let update = {
        let (config, logs, button) = (config.clone(), logs.clone(), button.clone());
        move |_: bool| button.set_enabled(config.is_checked() || logs.is_checked())
    };
    let config = config.changed(update.clone());
    let logs = logs.changed(update);
    let (with_config, with_logs) = (config.clone(), logs.clone());
    button.on_click(move || {
        if let Err(e) = export(with_config.is_checked(), with_logs.is_checked()) {
            logger::write_exception("BloxstrapViewModel::ExportData", &e);
            show_error(&e.message);
        }
    });

    let explanation = text(tr(S::Menu_Bloxstrap_ExportData_Description)).wrap().font_size(12).foreground(Res::TextFillColorTertiary);
    let header = grid(&[STAR, AUTO], &[])
        .child(stack().child(text(tr(S::Menu_Bloxstrap_ExportData_Title)).font_size(14)).child(explanation))
        .child(button);
    let content = grid(&[STAR, STAR], &[]).child(config).child(logs.column(1));

    let environment = SETTINGS.with(|s| s.web_environment);
    let environment = choice(WebEnvironment::ALL, environment, 200, |e| SETTINGS.update(|s| s.web_environment = e));
    let analytics = fmt!(S::Menu_Bloxstrap_Analytics_Description, "https://corestrap.app/wiki/info/privacy-policy/");
    page(
        stack()
            .child(description(S::Menu_Bloxstrap_Description).margin((0, 0, 0, 8)))
            .child(option(
                tr(S::Menu_Behaviour_AutoUpdate_Title),
                Some(&tr(S::Menu_Behaviour_AutoUpdate_Description)),
                None,
                setting(|s| s.check_for_updates, |s, on| s.check_for_updates = on),
            ))
            .child(option(
                tr(S::Menu_Bloxstrap_Analytics_Title),
                Some(&analytics),
                None,
                setting(|s| s.enable_analytics, |s, on| s.enable_analytics = on),
            ))
            .child(option(
                tr(S::Menu_Bloxstrap_Newsfeed_Title),
                None,
                None,
                setting(|s| s.show_newsfeed, |s, on| s.show_newsfeed = on),
            ))
            // only for developers, so there are no translations
            .child(
                option("Web environment", Some("Site to use for metrics"), None, environment)
                    .visible(SETTINGS.with(|s| s.developer_mode)),
            )
            .child(card_expander(None, header, content, true).margin((0, 8, 0, 0))),
    )
    .into()
}
