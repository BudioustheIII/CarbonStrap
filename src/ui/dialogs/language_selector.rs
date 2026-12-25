use super::*;
use crate::{
    app::SETTINGS,
    i18n::{self, keys as S, tr},
    ui::text::{self as fonts},
};

pub(super) fn build() -> Rc<Window> {
    let languages = i18n::languages();
    let current = i18n::name_from_identifier(&SETTINGS.with(|s| s.locale.clone()));
    let choice = combo_box(languages.clone(), languages.iter().position(|l| *l == current));
    let body = stack()
        .margin(12)
        .child(text(tr(S::Dialog_LanguageSelector_Header)).wrap().font_size(20).weight(600))
        .child(text(tr(S::Dialog_LanguageSelector_Subtext)).wrap().margin((0, 0, 0, 12)))
        .child(&choice);
    let ok = button(tr(S::Common_OK));
    let window = form(
        Form { title: tr(S::Installer_Title), width: 380.0, icon: true },
        &body,
        Some(footer(button_row([ok.clone()])).margin((0, 10, 0, 0))),
    );
    window.set_default(&ok);
    ok.on_click(on_window(&window, move |w| {
        if let Some(name) = choice.selected().and_then(|i| languages.get(i)) {
            let identifier = i18n::identifier_from_name(name);
            i18n::set_locale(identifier);
            fonts::reset_default_font();
            SETTINGS.update(|s| s.locale = identifier.to_owned());
        }
        w.close();
    }));
    window
}

pub fn show() {
    build().show_dialog();
}
