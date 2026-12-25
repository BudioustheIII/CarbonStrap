//! The parts that windows are made of, which look like those of Windows 11.

mod basic;
mod button;
mod cards;
pub mod chrome;
mod code_editor;
mod combo;
mod data_grid;
mod list;
pub mod nav;
mod tabs;

mod markdown;
pub mod menu;

mod progress;
pub mod scroll;
pub mod svg;

mod textbox;
mod textmodel;

pub use basic::*;
pub use button::*;
pub use cards::*;
pub use chrome::{Snackbar, TitleBarOptions, title_bar};
pub use code_editor::{CodeEditor, Completion, Mark};
pub use combo::{Combo, combo_box, combo_with_icons};
pub use data_grid::{DataGrid, Row, data_grid};
pub use list::list_box;
pub use tabs::tabs;
pub use markdown::markdown;
pub use progress::*;
pub use scroll::{draw_symbol, scroll};
pub use textbox::*;

use super::{
    element::*,
    geometry::*,
    gfx::{Brush, Effect},
    theme::{Color, Res},
};

/// The bubble with an explanation next to the mouse
pub fn tooltip(content: &str) -> El {
    let label = text(content).wrap().el().clone().font_size(12).max_width(260 - 24).margin(4);
    border(Some(Res::SystemFillColorSolidNeutralBackground.into()), None, 0, 8, 4)
        .foreground(Res::TextFillColorPrimary)
        .with(|p| {
            p.effect = Some(Effect::Shadow { radius: 12.0, offset: point(0.0, 2.0), color: Color::BLACK, opacity: 0.4 })
        })
        .margin(8)
        .child(label)
}

/// The box around menus and lists that open
pub fn popup_frame(content: impl AsEl, padding: impl Into<Thickness>) -> El {
    border(
        Some(Res::SystemFillColorSolidNeutralBackground.into()),
        Some(Brush::Res(Res::SurfaceStrokeColorFlyout)),
        1,
        padding,
        8,
    )
    .foreground(Res::TextFillColorPrimary)
    .child(content)
}
