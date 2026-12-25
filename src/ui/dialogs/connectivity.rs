use super::{exception::error_text, *};
use crate::i18n::{keys as S, tr};

pub(super) fn build(title: &str, description: &str, image: Image, error: &Error) -> Rc<Window> {
    let texts = stack()
        .column(1)
        .child(text(title).wrap().font_size(18))
        .child(markdown(description).wrap().margin((0, 16, 0, 0)))
        .child(text(tr(S::Dialog_Connectivity_MoreInfo)).wrap().margin((0, 16, 0, 0)))
        .child(error_text(error).max_height(320).margin((0, 8, 0, 0)));
    let body = grid(&[AUTO, STAR], &[]).margin(16).child_if(picture(image)).child(texts);
    let close = button(tr(S::Common_Close));
    let window = form(
        Form { title: tr(S::Dialog_Connectivity_Title), width: 480.0, icon: false },
        &body,
        Some(footer(button_row([close.clone()]))),
    );
    close.on_click(on_window(&window, |w| w.close()));
    window
}

pub fn show(title: &str, description: &str, image: Image, error: &Error) {
    let window = build(title, description, image, error);
    announce(&window, image);
    window.show_dialog();
}
