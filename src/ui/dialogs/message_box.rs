use std::{cell::Cell, rc::Rc};

use super::*;
use crate::{
    app::PROJECT_NAME,
    frontend::{Answer, Buttons},
    i18n::{keys as S, tr},
    ui::text::{NORMAL, default_font},
};

pub(super) fn build(message: &str, image: Image, buttons: Buttons, answer: &Rc<Cell<Answer>>) -> Rc<Window> {
    let choices: &[(Answer, crate::i18n::Key)] = match buttons {
        Buttons::Ok => &[(Answer::Ok, S::Common_OK)],
        Buttons::OkCancel => &[(Answer::Ok, S::Common_OK), (Answer::Cancel, S::Common_Cancel)],
        Buttons::YesNo => &[(Answer::Yes, S::Common_Yes), (Answer::No, S::Common_No)],
        Buttons::YesNoCancel => &[(Answer::Yes, S::Common_Yes), (Answer::No, S::Common_No), (Answer::Cancel, S::Common_Cancel)],
    };

    let label = markdown(message).wrap();
    let plain = label.content();
    let mut width: f32 = match choices.len() {
        3 => 356.0,
        2 => 245.0,
        _ => 180.0,
    };
    let longest = plain.lines().map(|l| text_width(l, 14.0, NORMAL, default_font())).fold(0.0, f32::max);
    width = width.max(longest.ceil() + 40.0 + if image == Image::None { 0.0 } else { 50.0 }).min(480.0);

    let body = grid(&[AUTO, STAR], &[])
        .margin(15)
        .child_if(picture(image))
        .child(label.vertical(Place::Center).foreground(Res::TextFillColorPrimary).column(1));
    let made: Vec<El> = choices.iter().map(|c| button(tr(c.1))).collect();
    let window =
        form(Form { title: PROJECT_NAME.to_owned(), width, icon: false }, &body, Some(footer(button_row(made.clone()))));
    window.change(|o| o.min = size(180.0, 160.0));
    for (button, (choice, _)) in made.iter().zip(choices) {
        let (answer, choice) = (answer.clone(), *choice);
        button.on_click(on_window(&window, move |w| {
            answer.set(choice);
            w.close();
        }));
    }
    window
}

pub fn show(message: &str, image: Image, buttons: Buttons) -> Answer {
    let answer = Rc::new(Cell::new(Answer::None));
    let window = build(message, image, buttons, &answer);
    announce(&window, image);
    window.show_dialog();
    answer.get()
}
