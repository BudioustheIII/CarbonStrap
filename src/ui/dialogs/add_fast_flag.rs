use std::{cell::RefCell, rc::Rc};

use super::*;
use crate::{
    i18n::{keys as S, tr},
    logger,
    ui::text::Symbol,
    util::file_dialog,
};

pub enum NewFlags {
    Single(String, String),
    Json(String),
}

pub(super) fn build(result: &Rc<RefCell<Option<NewFlags>>>) -> Rc<Window> {
    let (name, value) = (text_box(""), text_box(""));
    let caption = |key, row: usize| text(tr(key)).min_width(100).vertical(Place::Center).row(row);
    let single = grid(&[AUTO, STAR], &[AUTO, AUTO])
        .margin(16)
        .child(caption(S::Common_Name, 0))
        .child((&name).column(1).margin((0, 0, 0, 12)))
        .child(caption(S::Common_Value, 1))
        .child((&value).row(1).column(1));

    let json = multiline_text_box("")
        .placeholder("{ \"FFlagDebugDisplayFPS\": \"True\" }")
        .accepts_tab();
    let target = json.clone();
    let import = icon_button(Symbol::DOCUMENT_ARROW_UP16, tr(S::Common_ImportFromFile)).margin(4).clicked(move || {
        if let Some(file) = file_dialog::open_file(&tr(S::FileTypes_JSONFiles), "*.json") {
            match std::fs::read(&file) {
                Ok(content) => target.set_text(String::from_utf8_lossy(&content).trim_start_matches('\u{FEFF}')),
                Err(e) => {
                    let e = Error::from(e);
                    logger::write_exception("AddFastFlagDialog::Import", &e);
                    crate::frontend::show_message_box(&e.message, Image::Error, crate::frontend::Buttons::Ok);
                }
            }
        }
    });
    let many = stack().margin(11).child((&json).min_height(80).max_height(480).margin(5)).child(import);

    let pages = tabs(vec![(tr(S::Common_AddSingle), single), (tr(S::Common_ImportJson), many)]);
    let (ok, cancel) = (button(tr(S::Common_OK)), button(tr(S::Common_Cancel)));
    let window = form(
        Form { title: tr(S::Dialog_AddFastFlag_Title), width: 480.0, icon: false },
        &panel().margin(16).child(&pages),
        Some(footer(button_row([ok.clone(), cancel.clone()])).margin((0, 10, 0, 0))),
    );
    // there is nothing to add without a name or without text
    let ready = {
        let (ok, pages, name, json) = (ok.clone(), pages.clone(), name.clone(), json.clone());
        Rc::new(move || {
            let filled = if pages.selected() == 0 { !name.text().is_empty() } else { !json.text().is_empty() };
            ok.set_enabled(filled);
        })
    };
    ready();
    let check = ready.clone();
    let _ = name.clone().changed(move |_| check());
    let check = ready.clone();
    let _ = json.clone().changed(move |_| check());
    pages.on_change(move || ready());
    window.set_default(&ok);
    window.set_cancel(&cancel);
    cancel.on_click(on_window(&window, |w| w.close()));
    let result = result.clone();
    ok.on_click(on_window(&window, move |w| {
        *result.borrow_mut() = Some(if pages.selected() == 0 {
            NewFlags::Single(name.text().trim().to_owned(), value.text())
        } else {
            NewFlags::Json(json.text())
        });
        w.close();
    }));
    window
}

pub fn show() -> Option<NewFlags> {
    let result = Rc::default();
    build(&result).show_dialog();
    result.take()
}
