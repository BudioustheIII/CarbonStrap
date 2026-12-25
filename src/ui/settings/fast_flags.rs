use std::{cell::RefCell, rc::Rc};

use super::{FLAG_EDITOR_PAGE, Navigation, Page, action_text, choice, description, note, page, section, setting};
use crate::{
    app::urls,
    enums::{Choice, MsaaMode, TextureQuality},
    fastflags::{DISABLE_SCALING, FAST_FLAGS, MSAA, TEXTURE_QUALITY_LEVEL, TEXTURE_QUALITY_OVERRIDE},
    fmt,
    i18n::{keys as S, tr},
    ui::{controls::*, element::*, text::Symbol},
};

fn msaa() -> usize {
    let value = FAST_FLAGS.get(MSAA);
    MsaaMode::ALL.iter().position(|m| m.flag_value() == value.as_deref()).unwrap_or(0)
}

fn texture_quality() -> usize {
    let value = FAST_FLAGS.get(TEXTURE_QUALITY_LEVEL);
    TextureQuality::ALL.iter().position(|q| q.flag_value() == value.as_deref()).unwrap_or(0)
}

fn fixes_scaling() -> bool {
    FAST_FLAGS.get(DISABLE_SCALING).as_deref() == Some("True")
}

fn set_texture_quality(quality: TextureQuality) {
    FAST_FLAGS.set(TEXTURE_QUALITY_OVERRIDE, quality.flag_value().map(|_| "True"));
    FAST_FLAGS.set(TEXTURE_QUALITY_LEVEL, quality.flag_value());
}

pub fn create(nav: &Rc<Navigation>) -> Page {
    let notice = markdown(&fmt!(S::Menu_FastFlags_Notice, format!("{}/wiki/features/engine-settings/", urls::DOCS)));
    let warning = grid(&[AUTO, STAR], &[])
        .child(symbol(Symbol::WARNING24, 18).margin((0, 1, 6, 0)).vertical(Place::Center))
        .child(notice.wrap().plain_links().font_size(14).vertical(Place::Center).column(1));

    let levels = choice(MsaaMode::ALL, MsaaMode::ALL[msaa()], 200, |m| FAST_FLAGS.set(MSAA, m.flag_value()));
    let scaling = switch(fixes_scaling()).changed(|on| FAST_FLAGS.set(DISABLE_SCALING, on.then_some("True")));
    let textures = choice(TextureQuality::ALL, TextureQuality::ALL[texture_quality()], 200, set_texture_quality);

    // the editor and the reset change the flags as well
    let refresh: Rc<dyn Fn()> = {
        let (levels, scaling, textures) = (levels.clone(), scaling.clone(), textures.clone());
        Rc::new(move || {
            levels.set_selected(Some(msaa()));
            scaling.set_checked(fixes_scaling());
            textures.set_selected(Some(texture_quality()));
        })
    };
    let (before_reset, update) = (RefCell::new(None), refresh.clone());
    let reset = switch(false).changed(move |on| {
        if on {
            *before_reset.borrow_mut() = Some(FAST_FLAGS.all());
            FAST_FLAGS.replace_all(Default::default());
        } else if let Some(flags) = before_reset.take() {
            FAST_FLAGS.replace_all(flags);
        }
        update();
    });

    let nav = Rc::downgrade(nav);
    let editor =
        card_action(Symbol::EDIT_SETTINGS24, action_text(S::Menu_FastFlagEditor_Title, &tr(S::Menu_FastFlags_Editor_Description)), true)
            .margin((0, 8, 0, 0))
            .clicked(move || {
                if let Some(nav) = nav.upgrade() {
                    nav.select(Some(FLAG_EDITOR_PAGE));
                }
            });

    let presets_note = fmt!(
        S::Menu_FastFlags_Presets_D3DExclusiveFullscreenInfo,
        "https://corestrap.app/wiki/features/engine-settings/#exclusive-fullscreen"
    );
    let el = page(
        stack()
            .child(description(S::Menu_FastFlags_Description).margin((0, 0, 0, 16)))
            .child(badge(Appearance::Caution, 12, warning))
            .child(option(
                tr(S::Menu_FastFlags_ManagerEnabled_Title),
                Some(&tr(S::Menu_FastFlags_ManagerEnabled_Description)),
                None,
                setting(|s| s.use_fast_flag_manager, |s, on| s.use_fast_flag_manager = on),
            ))
            .child(section(S::Common_Presets))
            .child(note(&presets_note))
            .child(option(tr(S::Menu_FastFlags_Presets_MSAA_Title), None, None, levels))
            .child(option(
                tr(S::Menu_FastFlags_Presets_FixDisplayScaling_Title),
                None,
                Some("https://corestrap.app/wiki/features/engine-settings/#preserving-rendering-quality"),
                scaling,
            ))
            .child(option(tr(S::Menu_FastFlags_Presets_TextureQuality_Title), None, None, textures))
            .child(option(tr(S::Menu_FastFlags_Reset_Title), None, None, reset).margin((0, 24, 0, 0)))
            .child(editor),
    );
    Page { el, opened: Some(refresh) }
}
