//! The styles that look like Windows 11.

use super::{
    CancelHandler, State,
    drawn::{Drawn, show_progress},
    icon,
};
use crate::{
    app::SETTINGS,
    i18n::{keys as S, tr},
    ui::{
        controls::*,
        element::*,
        gfx::Brush,
        text::Align,
        theme::{Res, argb},
        window::{Backdrop, Options},
    },
};

pub fn fluent(aero: bool, on_cancel: CancelHandler) -> Drawn {
    let mut options = Options { width: 500.0, height: 280.0, ..Default::default() };
    if aero {
        let dark = SETTINGS.with(|s| s.theme).is_dark();
        options.backdrop = Backdrop::Blur;
        options.background = Some(Brush::Solid(argb(if dark { 0x800A_0A0A } else { 0x80E1_E1E1 })));
    }
    let dialog = Drawn::new(options, on_cancel);

    let message = text("").wrap().align(Align::Center);
    let bar = progress_bar();
    let cancel = button(tr(S::Common_Cancel)).width(120).horizontal(Place::Center).row(3).clicked(dialog.cancel());
    let picture = image(Some(icon())).width(80).height(80).margin((0, 30, 0, 0)).horizontal(Place::Center).vertical(Place::Start);
    let content = grid(&[STAR], &[STAR, AUTO, AUTO, AUTO])
        .margin((32, 16))
        .child(picture)
        .child((&message).font_size(18).horizontal(Place::Center).margin((0, 0, 0, 8)).row(1))
        .child((&bar).margin((0, 0, 0, 16)).row(2))
        .child(&cancel);
    let (handle, _) = title_bar(&dialog.window, "", TitleBarOptions { close: false, ..Default::default() });
    dialog.window.content.add(&panel().child(handle.vertical(Place::Start).height(32)).child(content));

    dialog.on_update(move |state: &State| {
        message.set(state.message());
        show_progress(&bar, state);
        cancel.set_enabled(state.cancel_enabled);
    })
}

pub fn classic(on_cancel: CancelHandler) -> Drawn {
    let dialog = Drawn::new(Options { width: 420.0, height: 190.0, ..Default::default() }, on_cancel);

    let title = SETTINGS.with(|s| s.bootstrapper_title.clone());
    let (handle, _) = title_bar(&dialog.window, &title, TitleBarOptions { close: false, ..Default::default() });
    let message = text("").wrap();
    let bar = progress_bar();
    let cancel = button(tr(S::Common_Cancel)).width(120).horizontal(Place::End).clicked(dialog.cancel());
    let texts = stack()
        .column(1)
        .child((&message).font_size(20).margin((16, 8, 0, 0)))
        .child((&bar).margin((16, 16, 0, 16)));
    let middle = grid(&[AUTO, STAR], &[])
        .margin((16, 0))
        .vertical(Place::Center)
        .row(1)
        .child(image(Some(icon())).width(48).height(48).margin((0, 12, 0, 0)).vertical(Place::Start))
        .child(texts);
    let footer = border(Some(Brush::ResOpacity(Res::SolidBackgroundFillColorSecondary, 0.4)), None, 0, 15, 0).row(2).child(&cancel);
    dialog.window.content.add(&grid(&[STAR], &[AUTO, STAR, AUTO]).child(handle).child(middle).child(footer));

    dialog.on_update(move |state: &State| {
        message.set(state.message());
        show_progress(&bar, state);
        cancel.set_enabled(state.cancel_enabled);
    })
}
