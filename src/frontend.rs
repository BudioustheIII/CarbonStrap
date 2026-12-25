//! Messages for the user. These can be used from any thread and wait for the answer.

use crate::{
    app,
    error::Error,
    fmt,
    i18n::keys as S,
    logger, ui,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Image {
    None,
    Information,
    Warning,
    Error,
    Question,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Buttons {
    Ok,
    OkCancel,
    YesNo,
    YesNoCancel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// The window was closed
    None,
    Ok,
    Cancel,
    Yes,
    No,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BalloonIcon {
    None,
    Warning,
}

pub fn show_message_box(message: &str, image: Image, buttons: Buttons) -> Answer {
    show_message_box_or(message, image, buttons, Answer::None)
}

/// `default` is the answer if nothing may be shown
pub fn show_message_box_or(message: &str, image: Image, buttons: Buttons, default: Answer) -> Answer {
    logger::write_line("Frontend::ShowMessageBox", message);

    if cfg!(test) || app::quiet() {
        return default;
    }

    let message = message.to_owned();
    ui::invoke(move || ui::dialogs::message_box::show(&message, image, buttons))
}

pub fn show_player_error_dialog() {
    show_message_box(
        &fmt!(S::Dialog_PlayerError_FailedLaunch, "https://corestrap.app/wiki/help/roblox-crashes-or-does-not-launch/"),
        Image::Error,
        Buttons::Ok,
    );
}

pub fn show_exception_dialog(error: &Error) {
    if cfg!(test) || app::quiet() {
        return;
    }

    let error = error.clone();
    ui::invoke(move || ui::dialogs::exception::show(&error));
}

pub fn show_connectivity_dialog(title: &str, description: &str, image: Image, error: &Error) {
    if cfg!(test) || app::quiet() {
        return;
    }

    let (title, description, error) = (title.to_owned(), description.to_owned(), error.clone());
    ui::invoke(move || ui::dialogs::connectivity::show(&title, &description, image, &error));
}

pub fn show_balloon_tip(title: &str, message: &str, icon: BalloonIcon) {
    let (title, message) = (title.to_owned(), message.to_owned());
    ui::invoke(move || ui::tray::show_balloon_tip(&title, &message, icon));
}
