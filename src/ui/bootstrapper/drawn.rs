//! What the styles that are drawn by the app have in common.

use std::{cell::Cell, rc::Rc};

use super::{CancelHandler, PROGRESS_MAXIMUM, State, View, icon, run_handler};
use crate::{
    app::SETTINGS,
    ui::{
        controls::Progress,
        window::{Options, Window},
    },
};

pub struct Drawn {
    pub window: Rc<Window>,
    closing: Rc<Cell<bool>>,
    on_cancel: CancelHandler,
    update: Box<dyn Fn(&State)>,
}

impl Drawn {
    pub fn new(options: Options, on_cancel: CancelHandler) -> Self {
        let title = SETTINGS.with(|s| s.bootstrapper_title.clone());
        let options = Options { title: if options.title.is_empty() { title } else { options.title }, icon: Some(icon()), ..options };
        let window = Window::new(options);
        let closing = Rc::new(Cell::new(false));
        let (flag, handler) = (closing.clone(), on_cancel.clone());
        window.on_closing(move || {
            if !flag.get() {
                run_handler(&handler);
            }
            true
        });
        Self { window, closing, on_cancel, update: Box::new(|_| {}) }
    }

    /// What the button for cancelling does
    pub fn cancel(&self) -> impl Fn() + 'static {
        let (window, closing, handler) = (Rc::downgrade(&self.window), self.closing.clone(), self.on_cancel.clone());
        move || {
            run_handler(&handler);
            closing.set(true);
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    }

    pub fn on_update(mut self, update: impl Fn(&State) + 'static) -> Self {
        self.update = Box::new(update);
        self
    }
}

pub fn show_progress(bar: &Progress, state: &State) {
    bar.set_indeterminate(state.is_marquee());
    bar.set(state.value as f32, PROGRESS_MAXIMUM as f32);
}

impl View for Drawn {
    fn update(&self, state: &State) {
        (self.update)(state);
        self.window.set_progress(state.taskbar_progress());
    }

    fn close(&self) {
        self.closing.set(true);
        self.window.close();
    }

    fn show(&self) {
        if !self.window.is_closed() {
            self.window.show_dialog();
        }
    }
}
