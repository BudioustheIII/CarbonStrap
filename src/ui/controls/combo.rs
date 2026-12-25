//! A box with a list to choose from.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_END, VK_F4, VK_HOME, VK_RETURN, VK_SPACE, VK_UP};

use super::{basic::*, menu::Highlight, popup_frame, scroll::scroll};
use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Animated, Brush, FAST},
    image::Image,
    text::Symbol,
    theme::Res,
    window::{Dismiss, Placement, Window},
};

type Changed = Rc<dyn Fn(usize)>;

struct State {
    items: Vec<(String, Option<Image>)>,
    selected: Cell<Option<usize>>,
    changed: RefCell<Vec<Changed>>,
    label: Label,
    icon: ImageView,
    open: Cell<bool>,
    popup: RefCell<Weak<Window>>,
}

#[derive(Clone)]
pub struct Combo {
    pub el: El,
    state: Rc<State>,
}

impl AsEl for Combo {
    fn el(&self) -> &El {
        &self.el
    }
}

pub fn combo_box(items: impl IntoIterator<Item = String>, selected: Option<usize>) -> Combo {
    combo_with_icons(items.into_iter().map(|i| (i, None)), selected)
}

pub fn combo_with_icons(items: impl IntoIterator<Item = (String, Option<Image>)>, selected: Option<usize>) -> Combo {
    let state = Rc::new(State {
        items: items.into_iter().collect(),
        selected: Cell::new(None),
        changed: RefCell::default(),
        label: text("").trim(),
        icon: image(None),
        open: Cell::new(false),
        popup: RefCell::default(),
    });
    let has_icons = state.items.iter().any(|i| i.1.is_some());

    let arrow = symbol(Symbol::CHEVRON_DOWN24, 11).el().clone().margin((8, 0, 0, 0)).vertical(Place::Center).column(2);
    let (turn, opened) = (Animated::default(), state.clone());
    arrow.set_motion(move |canvas, size| {
        let angle = turn.get(canvas, if opened.open.get() { 180.0 } else { 0.0 }, FAST);
        let center = windows_numerics::Vector2 { X: size.w / 2.0, Y: size.h / 2.0 };
        (windows_numerics::Matrix3x2::rotation_around(angle, center), 1.0)
    });
    let content = grid(&[AUTO, STAR, AUTO], &[])
        .child((&state.icon).width(16).height(16).margin((0, 0, 8, 0)).vertical(Place::Center).visible(has_icons))
        .child((&state.label).vertical(Place::Center).column(1))
        .child(arrow);
    let el = boxed((10, 5), 4, |s| Look {
        background: Some(
            match (s.enabled, s.hovered) {
                (false, _) => Res::ControlFillColorDisabled,
                (_, true) => Res::ControlFillColorSecondary,
                _ => Res::ControlFillColorDefault,
            }
            .into(),
        ),
        border: Some(Brush::Elevation),
        foreground: Some(if s.enabled { Res::TextFillColorPrimary } else { Res::TextFillColorDisabled }.into()),
    })
    .with(|p| p.focusable = true)
    .child(content);

    let combo = Combo { el, state };
    combo.set_selected(selected);

    let state = combo.state.clone();
    combo.el.on_event(move |el, event| {
        let combo = Combo { el: el.clone(), state: state.clone() };
        match *event {
            Event::MouseDown { button: Button::Left, .. } => {
                el.focus();
                combo.open();
                true
            }
            Event::KeyDown { key, modifiers } => {
                let (count, at) = (combo.state.items.len(), combo.state.selected.get());
                let last = count.saturating_sub(1);
                let new = match key {
                    VK_F4 | VK_RETURN | VK_SPACE => {
                        combo.open();
                        return true;
                    }
                    VK_DOWN | VK_UP if modifiers.alt => {
                        combo.open();
                        return true;
                    }
                    VK_DOWN => at.map_or(0, |i| (i + 1).min(last)),
                    VK_UP => at.map_or(0, |i| i.saturating_sub(1)),
                    VK_HOME => 0,
                    VK_END => last,
                    _ => return false,
                };
                combo.choose(new);
                true
            }
            _ => false,
        }
    });
    combo
}

impl Combo {
    pub fn selected(&self) -> Option<usize> {
        self.state.selected.get()
    }

    pub fn set_selected(&self, selected: Option<usize>) {
        self.state.selected.set(selected);
        let item = selected.and_then(|i| self.state.items.get(i));
        self.state.label.set(item.map_or("", |i| &i.0));
        self.state.icon.set(item.and_then(|i| i.1.clone()));
    }

    /// Only called for choices of the user
    pub fn changed(self, handler: impl Fn(usize) + 'static) -> Self {
        self.state.changed.borrow_mut().push(Rc::new(handler));
        self
    }

    fn choose(&self, index: usize) {
        if index >= self.state.items.len() || self.selected() == Some(index) {
            return;
        }
        self.set_selected(Some(index));
        let handlers = self.state.changed.borrow().clone();
        for handler in handlers {
            handler(index);
        }
    }

    fn open(&self) {
        let Some(window) = self.el.window() else { return };
        if !self.el.is_enabled() || self.state.open.get() {
            return;
        }

        let highlight = Rc::new(Highlight::default());
        let list = stack();
        let (owner, state) = (Rc::downgrade(&window), self.state.clone());
        let close: Rc<dyn Fn()> = Rc::new(move || {
            let popup = state.popup.borrow().upgrade();
            if let (Some(owner), Some(popup)) = (owner.upgrade(), popup) {
                owner.close_popup(&popup);
            }
        });
        for (index, (name, icon)) in self.state.items.iter().enumerate() {
            let is_selected = self.selected() == Some(index);
            let mark = border(Some(Res::SystemAccentColorSecondary.into()), None, 0, 0, 2)
                .width(3)
                .height(16)
                .horizontal(Place::Start)
                .vertical(Place::Center)
                .visible(is_selected);
            let content = row()
                .margin((10, 8, 8, 8))
                .child_if(icon.clone().map(|i| image(Some(i)).width(16).height(16).margin((0, 0, 8, 0)).vertical(Place::Center)))
                .child(text(name.clone()).vertical(Place::Center));
            let state = highlight.clone();
            let line = boxed(0, 4, move |_| Look {
                background: Some(
                    if is_selected || state.get() == Some(index) { Res::ControlFillColorSecondary } else { Res::ControlFillColorTransparent }.into(),
                ),
                border: None,
                foreground: None,
            })
            .margin((3, 2, 3, 0))
            .child(content)
            .child(mark);
            line.widget::<Boxed>().thickness.set(Thickness::default());
            line.widget::<Boxed>().clickable.set(true);
            highlight.add_row(&line);
            let (combo, close) = (self.clone(), close.clone());
            line.on_click(move || {
                close();
                combo.choose(index);
            });
            list.add(&line);
        }

        let content = popup_frame(scroll(list), (0, 4, 0, 6)).min_width(self.el.size().w).max_height(400);
        let area = self.el.root_bounds();
        let popup = window.open_popup(&content, Placement::Below(rect(area.x, area.y, area.w, area.h + 1.0)), Dismiss::Consume);
        *self.state.popup.borrow_mut() = Rc::downgrade(&popup);
        self.state.open.set(true);
        self.el.invalidate();
        highlight.set(self.selected(), true);
        popup.on_key(move |event| highlight.key(event, &*close));
        let combo = self.clone();
        popup.on_closed(move || {
            combo.state.open.set(false);
            combo.el.invalidate();
        });
    }
}
