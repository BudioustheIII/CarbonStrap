use std::{cell::Cell, rc::Rc};

use super::*;
use crate::{
    app::PROJECT_NAME,
    fmt,
    i18n::{keys as S, tr},
    paths,
};

pub(super) fn build(result: &Rc<Cell<(bool, bool)>>) -> Rc<Window> {
    let explanation = text(tr(S::Uninstaller_KeepData_Description)).wrap();
    let keep = check_box(tr(S::Uninstaller_KeepData_Label), true);
    let (state, shown) = (result.clone(), explanation.el().clone());
    let keep = keep.changed(move |on| {
        state.set((state.get().0, on));
        shown.set_visible(on);
    });
    let body = stack()
        .margin(12)
        .child(text(tr(S::Uninstaller_Title)).wrap().font_size(20).weight(600))
        .child(markdown(&fmt!(S::Uninstaller_Text, "", paths::base().display())).wrap().margin((0, 0, 0, 16)))
        .child(&keep)
        .child(&explanation);
    let (confirm, cancel) = (button(tr(S::Uninstaller_Uninstall)), button(tr(S::Common_Cancel)));
    let window = form(
        Form { title: PROJECT_NAME.to_owned(), width: 480.0, icon: true },
        &body,
        Some(footer(button_row([confirm.clone(), cancel.clone()])).margin((0, 10, 0, 0))),
    );
    window.set_cancel(&cancel);
    cancel.on_click(on_window(&window, |w| w.close()));
    let state = result.clone();
    confirm.on_click(on_window(&window, move |w| {
        state.set((true, state.get().1));
        w.close();
    }));
    window
}

/// Whether to go on, and whether to keep the data
pub fn show() -> (bool, bool) {
    let result = Rc::new(Cell::new((false, true)));
    build(&result).show_dialog();
    result.get()
}
