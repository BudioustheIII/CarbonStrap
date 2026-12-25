//! Switching between the pages of a window.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use super::basic::*;
use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Animated, Brush, Canvas, FAST},
    text::Symbol,
    theme::Res,
};

/// One of the pages in the list
struct NavItem {
    active: Cell<bool>,
    /// Large pictures with small text below
    compact: bool,
    bar: Animated,
    hover: Animated,
}

impl Widget for NavItem {
    fn render(&self, el: &El, canvas: &mut Canvas) {
        let area = el.bounds();
        let active = self.active.get();
        let hover = self.hover.get(canvas, if active { 1.0 } else if el.is_hovered() { 0.5 } else { 0.0 }, FAST);
        canvas.fill(area, 4.0, Brush::ResOpacity(Res::ControlFillColorSecondary, hover));
        let bar = self.bar.get(canvas, f32::from(u8::from(active)), FAST);
        if bar > 0.0 {
            let height = if self.compact { 24.0 } else { 18.0 };
            canvas.fill(rect(0.0, (area.h - height) / 2.0, 3.0 * bar, height), 1.5, Brush::ResOpacity(Res::SystemAccentColorSecondary, bar));
        }
        canvas.foreground =
            if active || !self.compact { Res::TextFillColorPrimary } else { Res::TextFillColorSecondary }.into();
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        click_events(el, event)
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }
}

type Changed = Rc<dyn Fn(usize)>;

pub struct Navigation {
    pub el: El,
    items: RefCell<Vec<El>>,
    compact: bool,
    selected: Cell<Option<usize>>,
    changed: RefCell<Option<Changed>>,
}

impl Navigation {
    /// The list of the settings
    pub fn new() -> Rc<Self> {
        Self::create(false)
    }

    /// The narrow list with pictures above the names
    pub fn compact() -> Rc<Self> {
        Self::create(true)
    }

    fn create(compact: bool) -> Rc<Self> {
        let el = grid(&[STAR], &[STAR, AUTO]).child(stack()).child(stack().row(1));
        Rc::new(Self { el, items: RefCell::default(), compact, selected: Cell::new(None), changed: RefCell::default() })
    }

    pub fn on_change(&self, handler: impl Fn(usize) + 'static) {
        *self.changed.borrow_mut() = Some(Rc::new(handler));
    }

    fn build(&self, icon: Symbol, label: &str) -> El {
        let item = Element::new(NavItem {
            active: Cell::new(false),
            compact: self.compact,
            bar: Animated::starting_at(0.0),
            hover: Animated::starting_at(0.0),
        });
        let content = if self.compact {
            stack()
                .centered()
                .child(symbol(icon, 24).horizontal(Place::Center))
                .child(text(label).trim().font_size(10).margin((0, 2, 0, 0)).horizontal(Place::Center))
        } else {
            row()
                .margin((16, 8))
                .child(symbol(icon, 18).margin((0, 0, 14, 0)).vertical(Place::Center))
                .child(text(label).vertical(Place::Center))
        };
        let item = item.child(content).with(|p| p.focusable = true);
        if self.compact {
            item.width(60).height(60).margin((0, 0, 0, 12)).with(|p| p.cursor = Some(Cursor::Hand))
        } else {
            item.margin((0, 0, 0, 4))
        }
    }

    /// Pages are counted in the order they are added
    pub fn add(self: &Rc<Self>, icon: Symbol, label: &str, footer: bool) -> El {
        let item = self.build(icon, label);
        let index = self.items.borrow().len();
        self.items.borrow_mut().push(item.clone());
        let this = Rc::downgrade(self);
        item.on_click(move || {
            if let Some(this) = this.upgrade() {
                this.select(Some(index));
            }
        });
        self.el.children()[usize::from(footer)].add(&item);
        item
    }

    /// Something that is not a page
    pub fn add_action(&self, icon: Symbol, label: &str, action: impl Fn() + 'static) -> El {
        let item = self.build(icon, label);
        item.on_click(action);
        self.el.children()[1].add(&item);
        item
    }

    /// Marks an item, and goes to its page if it is another one
    pub fn select(&self, index: Option<usize>) {
        if self.selected.replace(index) == index {
            return;
        }
        for (i, item) in self.items.borrow().iter().enumerate() {
            item.widget::<NavItem>().active.set(Some(i) == index);
            item.invalidate();
        }
        let changed = self.changed.borrow().clone();
        if let (Some(changed), Some(index)) = (changed, index) {
            changed(index);
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected.get()
    }
}

/// Shows a page in a frame, sliding in from below
pub fn show_page(frame: &El, page: &El) {
    let start = Instant::now();
    let weak = Rc::downgrade(page);
    page.set_motion(move |canvas, _| {
        const TIME: Duration = Duration::from_millis(300);
        let t = canvas.now.saturating_duration_since(start).as_secs_f32() / TIME.as_secs_f32();
        if t >= 1.0 || canvas.settled {
            let weak = weak.clone();
            crate::ui::platform::defer(move || {
                if let Some(page) = weak.upgrade() {
                    page.clear_motion();
                }
            });
            return (Matrix::identity(), 1.0);
        }
        canvas.animate();
        let eased = 1.0 - (1.0 - t).powi(3);
        (Matrix::translation(0.0, 30.0 * (1.0 - eased)), eased)
    });
    frame.set_children([page.clone()]);
}
