//! Pages with a row of titles above them.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use super::basic::*;
use crate::ui::{element::*, gfx::Brush, theme::Res};

#[derive(Clone)]
pub struct Tabs {
    pub el: El,
    selected: Rc<Cell<usize>>,
    changed: Rc<RefCell<Option<Box<dyn Fn()>>>>,
}

impl AsEl for Tabs {
    fn el(&self) -> &El {
        &self.el
    }
}

pub fn tabs(pages: Vec<(String, El)>) -> Tabs {
    let selected = Rc::new(Cell::new(0));
    let changed: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::default();
    let (titles, holder) = (row(), panel());
    let contents: Rc<Vec<El>> = Rc::new(pages.iter().map(|p| p.1.clone()).collect());
    for (index, (title, content)) in pages.into_iter().enumerate() {
        content.set_visible(index == 0);
        holder.add(&content);
        let current = selected.clone();
        let tab = boxed(6, (4, 4, 0, 0), move |s| {
            let is_selected = current.get() == index;
            Look {
                background: Some(match (is_selected, s.hovered) {
                    (true, _) => Res::ControlFillColorDefault,
                    (_, true) => Res::SubtleFillColorTertiary,
                    _ => Res::SubtleFillColorTransparent,
                }.into()),
                border: is_selected.then(|| Res::ControlStrokeColorDefault.into()),
                foreground: Some(if is_selected { Res::TextFillColorPrimary } else { Res::TextFillColorSecondary }.into()),
            }
        })
        .min_width(180)
        .min_height(36)
        .with(|p| p.focusable = true)
        .child(text(title).centered());
        tab.widget::<Boxed>().thickness.set((1, 1, 1, 0).into());
        tab.widget::<Boxed>().clickable.set(true);
        let (current, contents, all) = (selected.clone(), contents.clone(), Rc::downgrade(&titles));
        let changed = changed.clone();
        titles.add(&tab.clicked(move || {
            current.set(index);
            for (i, content) in contents.iter().enumerate() {
                content.set_visible(i == index);
            }
            if let Some(all) = all.upgrade() {
                all.invalidate_all();
            }
            if let Some(changed) = &*changed.borrow() {
                changed();
            }
        }));
    }
    let frame = border(Some(Res::ControlFillColorDefault.into()), Some(Brush::Res(Res::ControlStrokeColorDefault)), 1, 0, (0, 4, 4, 4))
        .child(holder);
    Tabs { el: stack().child(titles).child(frame), selected, changed }
}

impl Tabs {
    pub fn on_change(&self, handler: impl Fn() + 'static) {
        *self.changed.borrow_mut() = Some(Box::new(handler));
    }

    pub fn selected(&self) -> usize {
        self.selected.get()
    }
}
