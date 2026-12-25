//! Small windows that ask or tell something.

pub mod add_fast_flag;
pub mod add_theme;
pub mod connectivity;
pub mod exception;
pub mod language_selector;
pub mod launch_menu;
pub mod message_box;
pub mod server_history;
pub mod server_information;
pub mod uninstaller;

use std::rc::Rc;

use windows::Win32::{
    System::Diagnostics::Debug::MessageBeep,
    UI::WindowsAndMessaging::{FlashWindow, MB_ICONERROR, MB_ICONEXCLAMATION, MB_ICONINFORMATION, MB_ICONQUESTION},
};

use super::{
    controls::*,
    element::*,
    geometry::*,
    image::Picture,
    theme::Res,
    window::{Options, SizeTo, Window},
};
use crate::{assets, error::Error, frontend::Image};

pub struct Form {
    pub title: String,
    pub width: f32,
    pub icon: bool,
}

/// A window with a title bar, its content, and a row of buttons
pub fn form(form: Form, body: &El, buttons: Option<El>) -> Rc<Window> {
    let window = Window::new(Options {
        title: form.title.clone(),
        width: form.width,
        size_to: SizeTo::Height,
        icon: Picture::load(assets::APP_ICON).ok(),
        ..Default::default()
    });
    let (bar, _) = title_bar(&window, &form.title, TitleBarOptions { icon: form.icon, ..Default::default() });
    let content = grid(&[STAR], &[AUTO, STAR, AUTO]).child(bar).child(body.clone().row(1)).child_if(buttons.map(|b| b.row(2)));
    window.content.add(&content);
    window
}

/// The strip at the bottom
pub fn footer(content: impl AsEl) -> El {
    border(Some(Res::SolidBackgroundFillColorSecondary.into()), None, 0, 15, 0).child(content)
}

/// Buttons are in the same order in all languages
pub fn button_row(buttons: impl IntoIterator<Item = El>) -> El {
    let line = row().horizontal(Place::End).left_to_right();
    for (index, button) in buttons.into_iter().enumerate() {
        line.add(&button.min_width(100).margin((if index == 0 { 0 } else { 12 }, 0, 0, 0)));
    }
    line
}

/// Something for a button to do with its window
pub fn on_window(window: &Rc<Window>, action: impl Fn(&Rc<Window>) + 'static) -> impl Fn() + 'static {
    let weak = Rc::downgrade(window);
    move || {
        if let Some(window) = weak.upgrade() {
            action(&window);
        }
    }
}

fn picture(image: Image) -> Option<El> {
    let data = match image {
        Image::Error => assets::MESSAGE_BOX_ERROR,
        Image::Question => assets::MESSAGE_BOX_QUESTION,
        Image::Warning => assets::MESSAGE_BOX_WARNING,
        Image::Information => assets::MESSAGE_BOX_INFORMATION,
        Image::None => return None,
    };
    let picture = super::controls::image(Picture::load(data).ok());
    Some(picture.width(32).height(32).margin((0, 0, 15, 0)).vertical(Place::Start).el().clone())
}

/// Makes the sound that belongs to a picture, and lets the window blink
fn announce(window: &Rc<Window>, image: Image) {
    let sound = match image {
        Image::Error => Some(MB_ICONERROR),
        Image::Question => Some(MB_ICONQUESTION),
        Image::Warning => Some(MB_ICONEXCLAMATION),
        Image::Information => Some(MB_ICONINFORMATION),
        Image::None => None,
    };
    if let Some(sound) = sound {
        unsafe {
            let _ = MessageBeep(sound);
        }
    }
    let weak = Rc::downgrade(window);
    window.on_shown(move || {
        if let Some(window) = weak.upgrade() {
            unsafe {
                let _ = FlashWindow(window.hwnd(), true);
            }
        }
    });
}

/// An error and those that led to it
fn describe(error: &Error) -> String {
    let mut text = format!("{}: {}", error.type_name(), error.message);
    let mut inner = error.inner.as_deref();
    while let Some(error) = inner {
        text += &format!("\n\n[Inner Exception]\n{}: {}", error.type_name(), error.message);
        inner = error.inner.as_deref();
    }
    text
}
