use super::*;
use crate::{
    app::{PROJECT_NAME, VERSION, urls},
    fmt,
    i18n::{keys as S, tr},
    logger, util,
    ui::text::Font,
};

pub(super) fn error_text(error: &Error) -> El {
    read_only_text(&describe(error), 8).el.font(Font::system("Courier New"))
}

pub(super) fn build(error: &Error) -> Rc<Window> {
    let help = fmt!(S::Dialog_Exception_Info_Maintenance, urls::HELP, PROJECT_NAME);
    let texts = stack()
        .column(1)
        .child(text(tr(S::Dialog_Exception_Info_1)).wrap().font_size(18))
        .child(error_text(error).max_height(320).margin((0, 16, 0, 0)))
        .child(markdown(&help).wrap().margin((0, 16, 0, 0)));
    let body = grid(&[AUTO, STAR], &[]).margin(16).child_if(picture(Image::Error)).child(texts);

    let has_file = logger::initialized() && logger::file_location().is_some();
    let locate = button(tr(if logger::initialized() { S::Common_OpenLogFile } else { S::Dialog_Exception_CopyLogContents }));
    let locate = locate.clicked(move || match logger::file_location().filter(|_| has_file) {
        Some(file) => util::shell_execute_logged(&file.to_string_lossy()),
        None => {
            if let Err(e) = util::set_clipboard_text(&logger::as_document()) {
                logger::write_exception("ExceptionDialog::CopyLog", &e);
            }
        }
    });
    let close = button(tr(S::Common_Close));
    let version = text(fmt!(S::Dialog_Exception_Version, VERSION)).foreground(Res::TextFillColorTertiary);
    let strip = grid(&[AUTO, STAR], &[])
        .child(version.vertical(Place::Center))
        .child(button_row([locate, close.clone()]).column(1));
    let window = form(Form { title: tr(S::Dialog_Exception_Title), width: 540.0, icon: false }, &body, Some(footer(strip)));
    close.on_click(on_window(&window, |w| w.close()));
    window
}

pub fn show(error: &Error) {
    let window = build(error);
    announce(&window, Image::Error);
    window.show_dialog();
}
