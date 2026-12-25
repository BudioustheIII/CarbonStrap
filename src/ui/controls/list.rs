//! A list with one selected entry.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_END, VK_HOME, VK_UP};

use super::{basic::*, scroll::{bring_into_view, scroll}};
use crate::ui::{element::*, gfx::Brush, theme::Res};

type Changed = Rc<dyn Fn(Option<usize>)>;

struct State {
    rows: El,
    selected: Rc<Cell<Option<usize>>>,
    changed: RefCell<Vec<Changed>>,
}

#[derive(Clone)]
pub struct ListBox {
    pub el: El,
    state: Rc<State>,
}

impl AsEl for ListBox {
    fn el(&self) -> &El {
        &self.el
    }
}

pub fn list_box() -> ListBox {
    let state = Rc::new(State { rows: stack().margin(2), selected: Rc::default(), changed: RefCell::default() });
    let el = border(Some(Res::ControlFillColorDefault.into()), Some(Brush::Elevation), 1, (2, 2, 2, 0), 4)
        .with(|p| p.focusable = true)
        .child(scroll(&state.rows));
    let list = ListBox { el, state };
    let state = list.state.clone();
    list.el.on_event(move |el, event| {
        let list = ListBox { el: el.clone(), state: state.clone() };
        let Event::KeyDown { key, .. } = *event else { return false };
        let count = list.state.rows.children().len();
        if count == 0 {
            return false;
        }
        let at = list.selected();
        list.choose(match key {
            VK_DOWN => at.map_or(0, |i| (i + 1).min(count - 1)),
            VK_UP => at.map_or(0, |i| i.saturating_sub(1)),
            VK_HOME => 0,
            VK_END => count - 1,
            _ => return false,
        });
        true
    });
    list
}

impl ListBox {
    /// Replaces everything, without telling the handlers
    pub fn set_items(&self, items: &[String], selected: Option<usize>) {
        self.state.selected.set(selected);
        let rows = items.iter().enumerate().map(|(index, name)| {
            let state = self.state.selected.clone();
            let line = boxed((4, 6), 4, move |s| {
                let is_selected = state.get() == Some(index);
                Look {
                    background: Some(match (is_selected, s.hovered) {
                        (true, _) => Res::SystemAccentColorSecondary,
                        (_, true) => Res::SubtleFillColorSecondary,
                        _ => Res::SubtleFillColorTransparent,
                    }.into()),
                    border: None,
                    foreground: is_selected.then(|| Res::TextOnAccentFillColorPrimary.into()),
                }
            })
            .margin((0, 0, 0, 4))
            .child(text(name.clone()).trim());
            line.widget::<Boxed>().clickable.set(true);
            let list = self.clone();
            line.clicked(move || {
                list.el.focus();
                list.choose(index);
            })
        });
        self.state.rows.set_children(rows.collect::<Vec<_>>());
        self.show_selected();
    }

    fn show_selected(&self) {
        let selected = self.selected().and_then(|i| self.state.rows.children().get(i).cloned());
        if let Some(line) = selected {
            crate::ui::platform::defer(move || bring_into_view(&line));
        }
        self.el.invalidate_all();
    }

    pub fn selected(&self) -> Option<usize> {
        self.state.selected.get()
    }

    fn choose(&self, index: usize) {
        if self.state.selected.replace(Some(index)) == Some(index) {
            return;
        }
        self.show_selected();
        let handlers = self.state.changed.borrow().clone();
        for handler in handlers {
            handler(Some(index));
        }
    }

    pub fn changed(self, handler: impl Fn(Option<usize>) + 'static) -> Self {
        self.state.changed.borrow_mut().push(Rc::new(handler));
        self
    }
}
