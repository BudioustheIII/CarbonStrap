use std::rc::Rc;

use super::{Navigation, Page, description, page, setting};
use crate::{
    app::{self, STATE},
    i18n::{keys as S, tr},
    ui::{controls::*, element::*},
};

pub fn create(_: &Rc<Navigation>) -> Page {
    let is_missing = !app::is_player_installed() && !app::is_studio_installed();
    let reinstall = switch(is_missing || STATE.with(|s| s.force_reinstall)).changed(|on| STATE.update(|s| s.force_reinstall = on));
    page(
        stack()
            .child(description(S::Menu_Behaviour_Description).margin((0, 0, 0, 8)))
            .child(option(
                tr(S::Menu_Behaviour_ConfirmLaunches_Title),
                Some(&tr(S::Menu_Behaviour_ConfirmLaunches_Description)),
                None,
                setting(|s| s.confirm_launches, |s, on| s.confirm_launches = on),
            ))
            .child(option(
                tr(S::Menu_Behaviour_BackgroundUpdates_Title),
                Some(&tr(S::Menu_Behaviour_BackgroundUpdates_Description)),
                None,
                setting(|s| s.background_updates_enabled, |s, on| s.background_updates_enabled = on),
            ))
            .child(
                option(
                    tr(S::Menu_Behaviour_ForceRobloxReinstall_Title),
                    Some(&tr(S::Menu_Behaviour_ForceRobloxReinstall_Description)),
                    None,
                    reinstall,
                )
                .enabled(!is_missing),
            ),
    )
    .into()
}
