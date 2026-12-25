//! Lists that open next to something.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_RETURN, VK_SPACE, VK_TAB, VK_UP};

use super::{basic::*, popup_frame};
use crate::ui::{
    element::*,
    geometry::*,
    gfx::Brush,
    text::Symbol,
    theme::Res,
    window::{Dismiss, Placement, Window},
};

pub struct MenuItem {
    pub label: El,
    pub icon: Option<Symbol>,
    pub gesture: &'static str,
    pub checked: Option<bool>,
    pub enabled: bool,
    pub visible: bool,
    pub action: Rc<dyn Fn()>,
}

pub enum Entry {
    Item(MenuItem),
    Separator,
}

impl MenuItem {
    pub fn new(label: impl Into<String>, action: impl Fn() + 'static) -> Self {
        Self {
            label: text(label).el().clone(),
            icon: None,
            gesture: "",
            checked: None,
            enabled: true,
            visible: true,
            action: Rc::new(action),
        }
    }

    pub fn icon(self, icon: Symbol) -> Self {
        Self { icon: Some(icon), ..self }
    }

    pub fn gesture(self, gesture: &'static str) -> Self {
        Self { gesture, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    pub fn visible(self, visible: bool) -> Self {
        Self { visible, ..self }
    }

    pub fn checked(self, checked: bool) -> Self {
        Self { checked: Some(checked), ..self }
    }
}

/// The row that the mouse or the arrow keys are at
#[derive(Default)]
pub struct Highlight {
    index: Cell<Option<usize>>,
    rows: RefCell<Vec<Weak<Element>>>,
}

impl Highlight {
    pub fn get(&self) -> Option<usize> {
        self.index.get()
    }

    pub fn set(&self, index: Option<usize>, scroll: bool) {
        self.index.set(index);
        let row = index.and_then(|i| self.rows.borrow().get(i).and_then(Weak::upgrade));
        let any = row.clone().or_else(|| self.rows.borrow().first().and_then(Weak::upgrade));
        if let Some(any) = any {
            any.invalidate();
        }
        if let (Some(row), true) = (row, scroll) {
            super::scroll::bring_into_view(&row);
        }
    }

    pub fn add_row(self: &Rc<Self>, row: &El) {
        let index = self.rows.borrow().len();
        self.rows.borrow_mut().push(Rc::downgrade(row));
        let this = self.clone();
        row.on_event(move |_, event| {
            if let Event::MouseMove(_) = event
                && this.index.get() != Some(index)
            {
                this.set(Some(index), false);
            }
            false
        });
    }

    /// Moves to the next row that can be used
    pub fn step(&self, forward: bool) {
        let count = self.rows.borrow().len();
        let mut at = self.index.get();
        for _ in 0..count {
            at = Some(match (at, forward) {
                (None, true) => 0,
                (None, false) => count - 1,
                (Some(i), true) => (i + 1) % count,
                (Some(i), false) => (i + count - 1) % count,
            });
            let usable = at.and_then(|i| self.rows.borrow()[i].upgrade()).is_some_and(|r| r.is_enabled() && r.is_visible());
            if usable {
                self.set(at, true);
                return;
            }
        }
    }

    pub fn current(&self) -> Option<El> {
        self.index.get().and_then(|i| self.rows.borrow().get(i).and_then(Weak::upgrade))
    }

    /// Handles the keys of an open list. Returns whether the key was used.
    pub fn key(&self, event: &Event, close: &dyn Fn()) -> bool {
        let Event::KeyDown { key, .. } = *event else {
            return false;
        };
        match key {
            VK_DOWN => self.step(true),
            VK_UP => self.step(false),
            VK_HOME => {
                self.index.set(None);
                self.step(true);
            }
            VK_END => {
                self.index.set(None);
                self.step(false);
            }
            VK_RETURN | VK_SPACE => {
                if let Some(row) = self.current().filter(|r| r.is_enabled()) {
                    row.click();
                }
            }
            VK_ESCAPE | VK_TAB => close(),
            _ => return false,
        }
        true
    }
}

/// The rows of a menu. `close` is called before the action of an item.
pub fn menu(entries: Vec<Entry>, close: Rc<dyn Fn()>) -> (El, Rc<Highlight>) {
    let highlight = Rc::new(Highlight::default());
    let list = stack();
    for entry in entries {
        let item = match entry {
            Entry::Separator => {
                list.add(&separator().margin((0, 1)));
                continue;
            }
            Entry::Item(item) => item,
        };

        let content = grid(&[AUTO, AUTO, STAR, AUTO], &[]).margin((8, 6));
        if let Some(checked) = item.checked {
            let mark = checked.then(|| symbol(Symbol::MENU_CHECKMARK, 16).centered());
            let square = border(Some(Res::ControlFillColorDefault.into()), Some(Brush::Elevation), 1, 0, 4)
                .width(20)
                .height(20)
                .margin((0, 0, 6, 0))
                .vertical(Place::Center)
                .child_if(mark);
            content.add(&square);
        }
        if let Some(icon) = item.icon {
            content.add(&symbol(icon, 16).margin((0, 0, 6, 0)).vertical(Place::Center).column(1).0);
        }
        content.add(&item.label.vertical(Place::Center).column(2));
        if !item.gesture.is_empty() {
            let gesture = text(item.gesture).font_size(11).foreground(Res::TextFillColorDisabled);
            content.add(&gesture.margin((25, 0, 0, 0)).vertical(Place::End).column(3).0);
        }

        let state = highlight.clone();
        let index = highlight.rows.borrow().len();
        let row = boxed(0, 4, move |s| Look {
            background: Some(
                if s.enabled && state.get() == Some(index) { Res::SubtleFillColorSecondary } else { Res::SubtleFillColorTransparent }
                    .into(),
            ),
            border: None,
            foreground: (!s.enabled).then(|| Res::TextFillColorDisabled.into()),
        })
        .margin((4, 1))
        .enabled(item.enabled)
        .visible(item.visible)
        .child(content);
        let widget = row.widget::<Boxed>();
        widget.thickness.set(Thickness::default());
        widget.clickable.set(true);
        highlight.add_row(&row);
        let (close, action) = (close.clone(), item.action);
        row.on_click(move || {
            close();
            let action = action.clone();
            // after the menu is gone
            crate::ui::platform::defer(move || action());
        });
        list.add(&row);
    }
    (popup_frame(list.min_width(138), (0, 3)), highlight)
}

/// Opens a menu at a position in an element
pub fn open_context_menu(el: &El, at: Point, entries: Vec<Entry>) {
    let Some(window) = el.window() else {
        return;
    };
    let popup: Rc<RefCell<Weak<Window>>> = Rc::default();
    let (owner, target) = (Rc::downgrade(&window), popup.clone());
    let close: Rc<dyn Fn()> = Rc::new(move || {
        let popup = target.borrow().upgrade();
        if let (Some(owner), Some(popup)) = (owner.upgrade(), popup) {
            owner.close_popup(&popup);
        }
    });
    let (content, highlight) = menu(entries, close.clone());

    let matrix = el.matrix_to_root();
    let at = transform(&matrix, at);
    let opened = window.open_popup(&content, Placement::Below(rect(at.x, at.y, 0.0, 0.0)), Dismiss::Consume);
    *popup.borrow_mut() = Rc::downgrade(&opened);
    opened.on_key(move |event| highlight.key(event, &*close));
}
