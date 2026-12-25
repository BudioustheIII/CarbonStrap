//! The style that looks like the launcher Roblox itself uses.

use windows_numerics::Matrix3x2;

use super::{
    CancelHandler, State,
    drawn::{Drawn, show_progress},
};
use crate::{
    app::SETTINGS,
    app_data::AppData,
    assets,
    ui::{
        controls::*,
        element::*,
        geometry::*,
        gfx::Brush,
        image::Picture,
        text::{Align, Font},
        theme::{Color, argb},
        window::{Corner, Options},
    },
    util::version,
};

/// Outlines of the cross and of the name
const PATHS: &str = include_str!("../../../assets/BootstrapperStyles/ByfronDialog/Paths.txt");

const LIGHT: u16 = 300;

fn roblox_version() -> String {
    version::product_version(&AppData::Player.executable_path()).unwrap_or_default().replace(", ", ".")
}

pub fn byfron(on_cancel: CancelHandler) -> Drawn {
    let dark = SETTINGS.with(|s| s.theme).is_dark();
    let colour = |in_dark, in_light| Brush::Solid(argb(if dark { in_dark } else { in_light }));
    // the light one matches the Roblox website as closely as possible
    let background = colour(0xFF00_0000, 0xFFF2_F4F5);
    let foreground = colour(0xFFEF_EFEF, 0xFF39_3B3D);
    let icon_colour = colour(0xFFFF_FFFF, 0xFF39_3B3D);
    let bar_background = colour(0xFF56_5656, 0xFFBD_BEBE);

    let options = Options {
        width: 600.0,
        height: 400.0,
        background: None,
        bare: true,
        corner: Corner::Square,
        ..Default::default()
    };
    let dialog = Drawn::new(options, on_cancel);

    let mut paths = PATHS.lines();
    let (cross, name) = (paths.next().unwrap_or_default(), paths.next().unwrap_or_default());
    let logo = if dark { assets::BYFRON_LOGO_DARK } else { assets::BYFRON_LOGO_LIGHT };
    let logo = image(Picture::load(logo).ok())
        .width(114)
        .height(108)
        .margin((17, 13, 0, 0))
        .horizontal(Place::Start)
        .vertical(Place::Start);
    let cancel = clickable(vector_path(cross, Some(icon_colour.clone())).margin(1), |_| Look {
        background: Some(Color::TRANSPARENT.into()),
        ..Default::default()
    })
    .width(20)
    .height(20)
    .margin(15)
    .horizontal(Place::End)
    .vertical(Place::Start)
    .visible(false)
    .clicked(dialog.cancel());
    let font = Font::built_in("Rubik Light");
    let version = text(roblox_version())
        .font(font.clone())
        .font_size(10)
        .margin(15)
        .horizontal(Place::End)
        .vertical(Place::Start)
        .el()
        .clone();

    let message = text("").align(Align::Center);
    message.el().set(|p| p.layout_transform = Some(Matrix3x2::scale(1.0, 0.9)));
    let bar = progress_bar().width(480).height(12).foreground(foreground.clone());
    let look = bar.el().widget::<ProgressWidget>();
    *look.background.borrow_mut() = Some(bar_background);
    *look.border.borrow_mut() = Some(Color::TRANSPARENT.into());
    look.thickness.set(Thickness::default());

    let bottom = stack()
        .vertical(Place::End)
        .margin((0, 0, 0, 29))
        .child((&message).font(font).font_size(17).weight(LIGHT).margin((0, 0, 0, 23)))
        .child((&bar).horizontal(Place::Center));
    let line = if dark { 0 } else { 1 };
    dialog.window.content.add(
        &border(Some(background), Some(Brush::Solid(argb(0x3339_3B3D))), line, 0, 10).foreground(foreground).child(
            panel()
                .child(logo)
                .child(&cancel)
                .child(&version)
                .child(vector_path(name, Some(icon_colour)).width(300).height(56).centered().left_to_right())
                .child(bottom),
        ),
    );

    dialog.on_update(move |state: &State| {
        let text = state.message();
        message.set(text.strip_suffix("...").unwrap_or(text));
        show_progress(&bar, state);
        cancel.set_visible(state.cancel_enabled);
        version.set_visible(!state.cancel_enabled);
    })
}
