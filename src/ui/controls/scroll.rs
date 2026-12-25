//! Content that is larger than the space for it.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Animated, Canvas},
    text::{LayoutOptions, Symbol, TextLayout},
    theme::Res,
};

const BAR: f32 = 14.0;
const BUTTON: f32 = 14.0;
/// Distance per notch of the wheel
const STEP: f32 = 48.0;

#[derive(Default)]
struct Bar {
    hovered: Cell<bool>,
    drag: Cell<Option<(f32, f32)>>,
    fade: Animated,
}

pub struct Scroll {
    horizontal: bool,
    /// The bar gets its own space instead of covering the content
    beside: bool,
    offset: Cell<Point>,
    extent: Cell<Size>,
    viewport: Cell<Size>,
    vertical_bar: Bar,
    horizontal_bar: Bar,
    changed: RefCell<Vec<Rc<dyn Fn()>>>,
}

/// Scrolls vertically, with the bar above the content
pub fn scroll(content: impl AsEl) -> El {
    create(content, false, false)
}

/// Scrolls vertically, with the bar next to the content
pub fn scroll_beside(content: impl AsEl) -> El {
    create(content, false, true)
}

/// Scrolls in both directions, with the bars next to the content
pub fn scroll_both(content: impl AsEl) -> El {
    create(content, true, true)
}

fn create(content: impl AsEl, horizontal: bool, beside: bool) -> El {
    Element::new(Scroll {
        horizontal,
        beside,
        offset: Cell::default(),
        extent: Cell::default(),
        viewport: Cell::default(),
        vertical_bar: Bar::default(),
        horizontal_bar: Bar::default(),
        changed: RefCell::default(),
    })
    .child(content)
}

impl Scroll {
    pub fn offset(&self) -> Point {
        self.offset.get()
    }

    pub fn viewport(&self) -> Size {
        self.viewport.get()
    }

    pub fn on_change(&self, handler: impl Fn() + 'static) {
        self.changed.borrow_mut().push(Rc::new(handler));
    }

    fn limit(&self) -> Point {
        let (e, v) = (self.extent.get(), self.viewport.get());
        point((e.w - v.w).max(0.0), (e.h - v.h).max(0.0))
    }

    pub fn scroll_to(&self, el: &El, to: Point) {
        let limit = self.limit();
        let to = point(snap(to.x.clamp(0.0, limit.x)), snap(to.y.clamp(0.0, limit.y)));
        if self.offset.replace(to) != to {
            el.invalidate_layout();
            let handlers = self.changed.borrow().clone();
            for handler in handlers {
                handler();
            }
        }
    }

    /// Scrolls as little as possible to make an area of the content visible
    pub fn show_area(&self, el: &El, area: Rect) {
        let (mut to, view) = (self.offset.get(), self.viewport.get());
        if area.y < to.y || area.h > view.h {
            to.y = area.y;
        } else if area.bottom() > to.y + view.h {
            to.y = area.bottom() - view.h;
        }
        if self.horizontal {
            if area.x < to.x || area.w > view.w {
                to.x = area.x;
            } else if area.right() > to.x + view.w {
                to.x = area.right() - view.w;
            }
        }
        self.scroll_to(el, to);
    }

    /// Bar and thumb, if there is anything to scroll
    fn bar(&self, el: &El, vertical: bool) -> Option<(Rect, Rect)> {
        let (size, limit, offset) = (el.size(), self.limit(), self.offset.get());
        let (length, extent, limit, offset) = if vertical {
            (size.h, self.extent.get().h, limit.y, offset.y)
        } else {
            (size.w, self.extent.get().w, limit.x, offset.x)
        };
        if limit <= 0.5 || (!vertical && !self.horizontal) {
            return None;
        }

        let track = (length - 2.0 * BUTTON).max(0.0);
        let thumb = (track * ((extent - limit) / extent)).max(20.0).min(track);
        let at = BUTTON + (track - thumb) * (offset / limit);
        Some(if vertical {
            (rect(size.w - BAR, 0.0, BAR, length), rect(size.w - BAR, at, BAR, thumb))
        } else {
            (rect(0.0, size.h - BAR, length, BAR), rect(at, size.h - BAR, thumb, BAR))
        })
    }

    fn draw_bar(&self, el: &El, canvas: &Canvas, vertical: bool) {
        let Some((bar, thumb)) = self.bar(el, vertical) else {
            return;
        };
        let state = if vertical { &self.vertical_bar } else { &self.horizontal_bar };
        let active = state.hovered.get() || state.drag.get().is_some();
        let fade = state.fade.get(canvas, f32::from(u8::from(active)), Duration::from_millis(160));

        if fade > 0.0 {
            canvas.push_layer(fade, None, None);
            canvas.fill(bar, 6.0, Res::ControlFillColorDefault);
            for (first, vertical_glyph, horizontal_glyph) in
                [(true, Symbol::CHEVRON_UP24, Symbol::CHEVRON_LEFT24), (false, Symbol::CHEVRON_DOWN24, Symbol::CHEVRON_RIGHT24)]
            {
                let glyph = if vertical { vertical_glyph } else { horizontal_glyph };
                let area = match (vertical, first) {
                    (true, true) => rect(bar.x, bar.y, BAR, BUTTON),
                    (true, false) => rect(bar.x, bar.bottom() - BUTTON, BAR, BUTTON),
                    (false, true) => rect(bar.x, bar.y, BUTTON, BAR),
                    (false, false) => rect(bar.right() - BUTTON, bar.y, BUTTON, BAR),
                };
                draw_symbol(canvas, glyph, 8.0, area, Res::ControlStrongFillColorDefault);
            }
            canvas.pop_layer();
        }

        let width = 6.0 + 4.0 * fade;
        let inset = (BAR - width) / 2.0;
        let area = if vertical {
            rect(thumb.x + inset, thumb.y, width, thumb.h)
        } else {
            rect(thumb.x, thumb.y + inset, thumb.w, width)
        };
        canvas.fill(area, 4.0, Res::ControlStrongFillColorDefault);
    }

    fn page(&self, el: &El, vertical: bool, sign: f32) {
        let (offset, view) = (self.offset.get(), self.viewport.get());
        self.scroll_to(
            el,
            if vertical { point(offset.x, offset.y + sign * view.h) } else { point(offset.x + sign * view.w, offset.y) },
        );
    }

    fn press(&self, el: &El, at: Point) -> bool {
        for vertical in [true, false] {
            let Some((bar, thumb)) = self.bar(el, vertical) else {
                continue;
            };
            if !bar.contains(at) {
                continue;
            }
            let state = if vertical { &self.vertical_bar } else { &self.horizontal_bar };
            let offset = self.offset.get();
            let (p, start, end, length) = if vertical {
                (at.y, thumb.y, thumb.bottom(), bar.h)
            } else {
                (at.x, thumb.x, thumb.right(), bar.w)
            };
            let by = |d: f32| if vertical { point(offset.x, offset.y + d) } else { point(offset.x + d, offset.y) };
            if thumb.contains(at) {
                state.drag.set(Some((p, if vertical { offset.y } else { offset.x })));
                if let Some(window) = el.window() {
                    window.capture(el);
                }
            } else if p < BUTTON {
                self.scroll_to(el, by(-16.0));
            } else if p > length - BUTTON {
                self.scroll_to(el, by(16.0));
            } else if p < start {
                self.page(el, vertical, -1.0);
            } else if p > end {
                self.page(el, vertical, 1.0);
            }
            return true;
        }
        false
    }

    fn drag(&self, el: &El, at: Point) -> bool {
        for vertical in [true, false] {
            let state = if vertical { &self.vertical_bar } else { &self.horizontal_bar };
            let (Some((from, offset)), Some((bar, thumb))) = (state.drag.get(), self.bar(el, vertical)) else {
                continue;
            };
            let now = self.offset.get();
            if vertical {
                let space = (bar.h - 2.0 * BUTTON - thumb.h).max(1.0);
                self.scroll_to(el, point(now.x, offset + (at.y - from) / space * self.limit().y));
            } else {
                let space = (bar.w - 2.0 * BUTTON - thumb.w).max(1.0);
                self.scroll_to(el, point(offset + (at.x - from) / space * self.limit().x, now.y));
            }
            return true;
        }
        false
    }

    fn hover(&self, el: &El, at: Option<Point>) {
        for vertical in [true, false] {
            let state = if vertical { &self.vertical_bar } else { &self.horizontal_bar };
            let inside = at.is_some_and(|p| self.bar(el, vertical).is_some_and(|b| b.0.contains(p)));
            if state.hovered.replace(inside) != inside {
                el.invalidate();
            }
        }
    }
}

/// Draws a pictogram in the middle of an area
pub fn draw_symbol(canvas: &Canvas, symbol: Symbol, size: f32, area: Rect, brush: impl Into<crate::ui::gfx::Brush>) {
    let layout =
        TextLayout::new(symbol.character.encode_utf8(&mut [0; 4]), &symbol.style(size), f32::INFINITY, LayoutOptions::default(), &[]);
    let c = area.center();
    let at = rect(c.x - layout.size.w / 2.0, c.y - layout.size.h / 2.0, layout.size.w, layout.size.h);
    canvas.text(&layout, at, &brush.into());
}


impl Widget for Scroll {
    fn measure(&self, el: &El, available: Size) -> Size {
        let space = size(if self.horizontal { f32::INFINITY } else { available.w }, f32::INFINITY);
        measure_children(el, space).min(available)
    }

    fn arrange(&self, el: &El, area: Size) -> Size {
        let space = size(if self.horizontal { f32::INFINITY } else { area.w }, f32::INFINITY);
        let mut needed = measure_children(el, space);
        let mut view = area;
        if self.beside {
            if needed.h > area.h + 0.5 {
                view.w = (area.w - BAR).max(0.0);
            }
            if self.horizontal && needed.w > view.w + 0.5 {
                view.h = (area.h - BAR).max(0.0);
            }
            if !self.horizontal && view.w != area.w {
                needed = measure_children(el, size(view.w, f32::INFINITY));
            }
        }
        let extent = needed.max(view);
        self.extent.set(extent);
        self.viewport.set(view);

        let (offset, limit) = (self.offset.get(), self.limit());
        let offset = point(offset.x.clamp(0.0, limit.x), offset.y.clamp(0.0, limit.y));
        self.offset.set(offset);
        for child in el.children().iter() {
            child.arrange(rect(-offset.x, -offset.y, extent.w, extent.h));
        }
        area
    }

    fn clip(&self, _: &El) -> Option<Rect> {
        Some(self.viewport.get().at(0.0, 0.0))
    }

    fn render_over(&self, el: &El, canvas: &mut Canvas) {
        self.draw_bar(el, canvas, true);
        self.draw_bar(el, canvas, false);
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        match *event {
            Event::Wheel { delta, horizontal, modifiers, .. } => {
                let offset = self.offset.get();
                let sideways = self.horizontal && (horizontal || modifiers.shift);
                if sideways {
                    let sign = if horizontal { 1.0 } else { -1.0 };
                    self.scroll_to(el, point(offset.x + sign * delta * STEP, offset.y));
                } else if !horizontal {
                    self.scroll_to(el, point(offset.x, offset.y - delta * STEP));
                }
                // at its end, whatever is around it scrolls
                self.offset.get() != offset
            }
            Event::MouseDown { at, button: Button::Left, .. } => self.press(el, at),
            Event::MouseMove(at) => {
                self.hover(el, Some(at));
                self.drag(el, at)
            }
            Event::MouseUp { .. } | Event::CaptureLost => {
                let dragging = self.vertical_bar.drag.take().is_some() | self.horizontal_bar.drag.take().is_some();
                if dragging {
                    if let Some(window) = el.window() {
                        window.release_capture();
                    }
                    el.invalidate();
                }
                dragging
            }
            Event::MouseLeave => {
                self.hover(el, None);
                false
            }
            Event::KeyDown { key, modifiers } => {
                use windows::Win32::UI::Input::KeyboardAndMouse::*;
                let offset = self.offset.get();
                match key {
                    VK_UP => self.scroll_to(el, point(offset.x, offset.y - 16.0)),
                    VK_DOWN => self.scroll_to(el, point(offset.x, offset.y + 16.0)),
                    VK_PRIOR => self.page(el, true, -1.0),
                    VK_NEXT => self.page(el, true, 1.0),
                    VK_HOME if modifiers.ctrl => self.scroll_to(el, point(offset.x, 0.0)),
                    VK_END if modifiers.ctrl => self.scroll_to(el, point(offset.x, f32::MAX)),
                    _ => return false,
                }
                self.offset.get() != offset
            }
            _ => false,
        }
    }
}

/// Scrolls everything around an element so that it can be seen
pub fn bring_into_view(el: &El) {
    bring_area_into_view(el, el.bounds());
}

/// Scrolls so that a part of an element can be seen
pub fn bring_area_into_view(el: &El, area: Rect) {
    for ancestor in el.ancestors().skip(1) {
        if let Some(scroll) = ancestor.try_widget::<Scroll>()
            && let Some(from_root) = invert(&ancestor.matrix_to_root())
        {
            let area = transform_bounds(&from_root, transform_bounds(&el.matrix_to_root(), area));
            let offset = scroll.offset();
            scroll.show_area(&ancestor, rect(area.x + offset.x, area.y + offset.y, area.w, area.h));
            if let Some(window) = el.window() {
                window.root.update_layout(window.root.size());
            }
        }
    }
}
