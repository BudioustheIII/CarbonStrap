//! Pictures of windows, to look at them after a test: CARBONSTRAP_SHOTS names the folder.

use std::rc::Rc;

use super::{
    geometry::Size,
    theme::{Palette, argb},
    window::{Window, draw_to_file},
};

pub fn draw(name: &str, window: &Rc<Window>, area: Size) {
    // finds mistakes in the layout even if nobody looks at it
    window.root.update_layout(area);
    if let Some(folder) = std::env::var_os("CARBONSTRAP_SHOTS") {
        let palette = Palette::new(std::env::var_os("CARBONSTRAP_LIGHT").is_none(), argb(0xFF00_78D4));
        draw_to_file(&window.root, area, Rc::new(palette), &std::path::Path::new(&folder).join(format!("{name}.png")));
    }
}
