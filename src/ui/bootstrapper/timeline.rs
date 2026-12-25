//! The loading screen as a style for launching Roblox.

use std::{cell::Cell, rc::Rc};

use super::{CancelHandler, State, TaskbarState, View, run_handler};
use crate::ui::loading::{self, LoadingWindow};

pub struct Timeline {
    window: Rc<LoadingWindow>,
    shown: Cell<usize>,
}

impl Timeline {
    pub fn new(on_cancel: CancelHandler) -> Self {
        let window = loading::take_for_roblox();
        window.set_cancel_handler(move || run_handler(&on_cancel));
        Self { window, shown: Cell::new(0) }
    }
}

impl View for Timeline {
    fn update(&self, state: &State) {
        for message in &state.messages[self.shown.get().min(state.messages.len())..] {
            self.window.add_step(message);
        }
        self.shown.set(state.messages.len());

        self.window.set_progress((!state.is_marquee()).then_some(state.fraction as f32));
        self.window.set_cancel_enabled(state.cancel_enabled);
        if state.taskbar == TaskbarState::Error {
            self.window.set_failed();
        }
        self.window.window.set_progress(state.taskbar_progress());
    }

    fn close(&self) {
        self.window.close();
    }

    fn show(&self) {
        self.window.show();
    }
}
