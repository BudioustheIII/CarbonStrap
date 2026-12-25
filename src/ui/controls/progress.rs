//! How far something has got.

use std::cell::{Cell, RefCell};

use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Brush, Canvas, Pen},
    theme::Res,
};

pub struct ProgressWidget {
    ring: bool,
    value: Cell<f32>,
    maximum: Cell<f32>,
    indeterminate: Cell<bool>,
    start: Cell<Option<std::time::Instant>>,
    pub background: RefCell<Option<Brush>>,
    pub border: RefCell<Option<Brush>>,
    pub thickness: Cell<Thickness>,
    pub corners: Cell<Corners>,
    pub indicator_corners: Cell<Corners>,
}

#[derive(Clone)]
pub struct Progress(pub El);

impl AsEl for Progress {
    fn el(&self) -> &El {
        &self.0
    }
}

fn create(ring: bool) -> Progress {
    let el = Element::new(ProgressWidget {
        ring,
        value: Cell::new(0.0),
        maximum: Cell::new(100.0),
        indeterminate: Cell::new(false),
        start: Cell::default(),
        background: RefCell::default(),
        border: RefCell::default(),
        thickness: Cell::new(Thickness::all(1.0)),
        corners: Cell::new(Corners::all(4.0)),
        indicator_corners: Cell::new(Corners::all(4.0)),
    });
    Progress(el)
}

pub fn progress_bar() -> Progress {
    create(false).height(12)
}

pub fn progress_ring() -> Progress {
    create(true).width(60).height(60)
}

impl Progress {
    fn widget(&self) -> &ProgressWidget {
        self.0.widget()
    }

    pub fn set(&self, value: f32, maximum: f32) {
        let widget = self.widget();
        widget.value.set(value);
        widget.maximum.set(maximum);
        self.0.invalidate();
    }

    pub fn set_indeterminate(&self, on: bool) {
        if self.widget().indeterminate.replace(on) != on {
            self.widget().start.set(None);
            self.0.invalidate();
        }
    }
}

impl ProgressWidget {
    /// Seconds since the animation has started
    fn elapsed(&self, canvas: &Canvas) -> f32 {
        let start = self.start.get().unwrap_or(canvas.now);
        self.start.set(Some(start));
        canvas.animate();
        if canvas.settled { 0.7 } else { (canvas.now - start).as_secs_f32() }
    }

    fn draw_bar(&self, el: &El, canvas: &mut Canvas) {
        let foreground = el.props.borrow().foreground.clone().unwrap_or(Res::SystemAccentColorSecondary.into());
        let background = self.background.borrow().clone().unwrap_or(Res::ControlFillColorDefault.into());
        let border = self.border.borrow().clone().unwrap_or(Res::ControlStrokeColorDefault.into());
        let bounds = el.bounds();
        canvas.fill_brush(bounds, self.corners.get(), &background);
        canvas.border_brush(bounds, self.thickness.get(), self.corners.get(), &border);

        let track = bounds.shrink(self.thickness.get()).shrink(Thickness::all(1.0));
        if self.indeterminate.get() {
            // a block that runs from one side to the other
            let progress = (self.elapsed(canvas) / 2.0).fract();
            let block = 200.0f32.min(track.w);
            let x = track.x - block + (track.w + block) * progress;
            canvas.push_layer(1.0, None, Some((track, self.indicator_corners.get())));
            canvas.fill_brush(rect(x, track.y, block, track.h), self.indicator_corners.get(), &foreground);
            canvas.pop_layer();
        } else {
            let part = (self.value.get() / self.maximum.get().max(f32::EPSILON)).clamp(0.0, 1.0);
            if part > 0.0 {
                canvas.fill_brush(rect(track.x, track.y, track.w * part, track.h), self.indicator_corners.get(), &foreground);
            }
        }
    }

    fn draw_ring(&self, el: &El, canvas: &mut Canvas) {
        let foreground = el.props.borrow().foreground.clone().unwrap_or(Res::SystemAccentColorSecondary.into());
        let cover = self.border.borrow().clone().unwrap_or(Res::ControlStrokeColorDefault.into());
        let bounds = el.bounds();
        let width = bounds.h / 8.0;
        let circle = bounds.inflate(-width / 2.0);
        canvas.stroke_ellipse(bounds, width, cover);

        let (turn, angle) = if self.indeterminate.get() {
            let time = self.elapsed(canvas);
            let wave = (time / 5.0).fract();
            // there and back
            let wave = if wave < 0.5 { wave * 2.0 } else { 2.0 - wave * 2.0 };
            (360.0 * (time / 2.0).fract(), 100.0 + 220.0 * wave)
        } else {
            (0.0, (360.0 / self.maximum.get().max(f32::EPSILON) * self.value.get()).clamp(0.0, 359.0))
        };
        if angle > 0.0 {
            canvas.arc(circle, turn, angle, &Pen::round(width), foreground);
        }
    }
}

impl Widget for ProgressWidget {
    fn render(&self, el: &El, canvas: &mut Canvas) {
        if self.ring { self.draw_ring(el, canvas) } else { self.draw_bar(el, canvas) }
    }
}
