//! Containers, text and pictures.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use windows::{Win32::Graphics::{Direct2D::ID2D1Geometry, DirectWrite::DWRITE_TEXT_RANGE}, core::Interface};

use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Brush, Canvas, Pen, Stretch, stretched},
    image::Image,
    text::{self, Align, Font, LayoutOptions, Span, Symbol, TextLayout, TextStyle, Trim, Wrap, utf16_len},
    theme::Res,
};

/// Height or width of a part of a grid
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Track {
    Auto,
    Star(f32),
    Px(f32),
    /// With limits
    Between(TrackSize, f32, f32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TrackSize {
    Auto,
    Star(f32),
    Px(f32),
}

pub const AUTO: Track = Track::Auto;
pub const STAR: Track = Track::Star(1.0);

impl Track {
    fn parts(self) -> (TrackSize, f32, f32) {
        match self {
            Track::Auto => (TrackSize::Auto, 0.0, f32::INFINITY),
            Track::Star(s) => (TrackSize::Star(s), 0.0, f32::INFINITY),
            Track::Px(v) => (TrackSize::Px(v), 0.0, f32::INFINITY),
            Track::Between(size, min, max) => (size, min, max.max(min)),
        }
    }
}

pub struct Grid {
    columns: RefCell<Vec<Track>>,
    rows: RefCell<Vec<Track>>,
}

pub fn grid(columns: &[Track], rows: &[Track]) -> El {
    Element::new(Grid { columns: RefCell::new(columns.to_vec()), rows: RefCell::new(rows.to_vec()) })
}

/// Cells of a child in one direction
fn cells(start: usize, span: usize, count: usize) -> std::ops::Range<usize> {
    let start = start.min(count - 1);
    start..(start + span.max(1)).min(count)
}

fn needs(tracks: &[Track], range: std::ops::Range<usize>, what: fn(TrackSize) -> bool) -> bool {
    tracks[range].iter().any(|t| what(t.parts().0))
}

fn is_star(t: TrackSize) -> bool {
    matches!(t, TrackSize::Star(_))
}

fn is_auto(t: TrackSize) -> bool {
    t == TrackSize::Auto
}

/// Finds the sizes of rows or columns. `wants` are the cells and sizes of the children.
fn solve(tracks: &[Track], available: f32, wants: &[(std::ops::Range<usize>, f32)]) -> Vec<f32> {
    let mut sizes: Vec<f32> = tracks
        .iter()
        .map(|t| match t.parts() {
            (TrackSize::Px(v), min, max) => v.min(max).max(min),
            (_, min, _) => min,
        })
        .collect();

    // small children first, so that those over several cells only add what is missing
    let mut order: Vec<_> = wants.iter().collect();
    order.sort_by_key(|(range, _)| range.len());
    let unlimited = available.is_infinite();
    let grows = |i: usize| is_auto(tracks[i].parts().0) || (unlimited && is_star(tracks[i].parts().0));
    for (range, want) in order {
        if !unlimited && needs(tracks, range.clone(), is_star) {
            continue;
        }
        let missing = want - range.clone().map(|i| sizes[i]).sum::<f32>();
        let growing: Vec<usize> = range.clone().filter(|i| grows(*i)).collect();
        if missing > 0.0 && !growing.is_empty() {
            for i in &growing {
                sizes[*i] = (sizes[*i] + missing / growing.len() as f32).min(tracks[*i].parts().2);
            }
        }
    }

    let stars: Vec<(usize, f32)> = tracks
        .iter()
        .enumerate()
        .filter_map(|(i, t)| match t.parts().0 {
            TrackSize::Star(s) => Some((i, s.max(0.0))),
            _ => None,
        })
        .collect();
    if stars.is_empty() {
        return sizes;
    }

    if unlimited {
        // keep the proportions
        let unit = stars.iter().filter(|s| s.1 > 0.0).map(|(i, s)| sizes[*i] / s).fold(0.0, f32::max);
        for (i, s) in stars {
            let (_, min, max) = tracks[i].parts();
            sizes[i] = (unit * s).min(max).max(min);
        }
        return sizes;
    }

    let used: f32 = (0..tracks.len()).filter(|i| !is_star(tracks[*i].parts().0)).map(|i| sizes[i]).sum();
    let mut left = (available - used).max(0.0);
    let mut open = stars;
    // those that hit a limit leave more or less for the others
    loop {
        let total: f32 = open.iter().map(|s| s.1).sum();
        let unit = if total > 0.0 { left / total } else { 0.0 };
        let limited = open.iter().position(|(i, s)| {
            let (_, min, max) = tracks[*i].parts();
            unit * s < min || unit * s > max
        });
        match limited {
            Some(at) => {
                let (i, s) = open.remove(at);
                let (_, min, max) = tracks[i].parts();
                sizes[i] = (unit * s).min(max).max(min);
                left = (left - sizes[i]).max(0.0);
            }
            None => {
                for (i, s) in open {
                    sizes[i] = unit * s;
                }
                return sizes;
            }
        }
    }
}

impl Grid {
    pub fn set_columns(&self, el: &El, columns: Vec<Track>) {
        *self.columns.borrow_mut() = columns;
        el.invalidate_layout();
    }

    fn sizes(&self, el: &El, available: Size) -> (Vec<f32>, Vec<f32>) {
        let or_star = |t: &Vec<Track>| if t.is_empty() { vec![STAR] } else { t.clone() };
        let (columns, rows) = (or_star(&self.columns.borrow()), or_star(&self.rows.borrow()));
        let children = el.children();
        let place = |c: &El| {
            let p = c.props.borrow();
            (cells(p.column, p.column_span, columns.len()), cells(p.row, p.row_span, rows.len()))
        };

        let widths = {
            let fixed = solve(&columns, f32::INFINITY, &[]);
            let wants: Vec<_> = children
                .iter()
                .map(|c| {
                    let range = place(c).0;
                    let auto = needs(&columns, range.clone(), is_auto);
                    let star = needs(&columns, range.clone(), is_star);
                    let want = if star && available.w.is_finite() {
                        0.0
                    } else if auto || star {
                        c.measure(size(f32::INFINITY, available.h)).w
                    } else {
                        range.clone().map(|i| fixed[i]).sum()
                    };
                    (range, want)
                })
                .collect();
            solve(&columns, available.w, &wants)
        };

        let heights = {
            let fixed = solve(&rows, f32::INFINITY, &[]);
            let wants: Vec<_> = children
                .iter()
                .map(|c| {
                    let (across, range) = place(c);
                    let auto = needs(&rows, range.clone(), is_auto);
                    let star = needs(&rows, range.clone(), is_star);
                    let want = if star && available.h.is_finite() {
                        0.0
                    } else if auto || star {
                        c.measure(size(across.map(|i| widths[i]).sum(), f32::INFINITY)).h
                    } else {
                        range.clone().map(|i| fixed[i]).sum()
                    };
                    (range, want)
                })
                .collect();
            solve(&rows, available.h, &wants)
        };
        (widths, heights)
    }

    /// The space for a child
    fn slot(&self, c: &El, widths: &[f32], heights: &[f32]) -> Rect {
        let p = c.props.borrow();
        let across = cells(p.column, p.column_span, widths.len());
        let down = cells(p.row, p.row_span, heights.len());
        rect(
            widths[..across.start].iter().sum(),
            heights[..down.start].iter().sum(),
            widths[across].iter().sum(),
            heights[down].iter().sum(),
        )
    }
}

impl Widget for Grid {
    fn measure(&self, el: &El, available: Size) -> Size {
        let (widths, heights) = self.sizes(el, available);
        // stars only need as much space as there is in them
        let mut needed = (vec![0.0f32; widths.len()], vec![0.0f32; heights.len()]);
        let kinds = |tracks: &Vec<Track>, i: usize| tracks.get(i).is_none_or(|t| is_star(t.parts().0));
        let (columns, rows) = (self.columns.borrow(), self.rows.borrow());
        for (i, w) in widths.iter().enumerate() {
            needed.0[i] = if kinds(&columns, i) { columns.get(i).map_or(0.0, |t| t.parts().1) } else { *w };
        }
        for (i, h) in heights.iter().enumerate() {
            needed.1[i] = if kinds(&rows, i) { rows.get(i).map_or(0.0, |t| t.parts().1) } else { *h };
        }
        for child in el.children().iter() {
            let slot = self.slot(child, &widths, &heights);
            let desired = child.measure(slot.size());
            let p = child.props.borrow();
            let across = cells(p.column, p.column_span, widths.len());
            let down = cells(p.row, p.row_span, heights.len());
            for (needed, range, want, star) in [
                (&mut needed.0, across.clone(), desired.w, across.clone().rev().find(|i| kinds(&columns, *i))),
                (&mut needed.1, down.clone(), desired.h, down.clone().rev().find(|i| kinds(&rows, *i))),
            ] {
                let missing = want - range.map(|i| needed[i]).sum::<f32>();
                if let Some(star) = star
                    && missing > 0.0
                {
                    needed[star] += missing;
                }
            }
        }
        size(needed.0.iter().sum(), needed.1.iter().sum())
    }

    fn arrange(&self, el: &El, area: Size) -> Size {
        let (widths, heights) = self.sizes(el, area);
        for child in el.children().iter() {
            let slot = self.slot(child, &widths, &heights);
            child.measure(slot.size());
            child.arrange(slot);
        }
        area
    }
}

/// Children one after the other
pub struct Stack {
    horizontal: bool,
}

pub fn stack() -> El {
    Element::new(Stack { horizontal: false })
}

pub fn row() -> El {
    Element::new(Stack { horizontal: true })
}

impl Widget for Stack {
    fn measure(&self, el: &El, available: Size) -> Size {
        let mut used = Size::default();
        for child in el.children().iter() {
            if self.horizontal {
                let d = child.measure(size(f32::INFINITY, available.h));
                used = size(used.w + d.w, used.h.max(d.h));
            } else {
                let d = child.measure(size(available.w, f32::INFINITY));
                used = size(used.w.max(d.w), used.h + d.h);
            }
        }
        used
    }

    fn arrange(&self, el: &El, area: Size) -> Size {
        let mut at = 0.0;
        for child in el.children().iter() {
            if self.horizontal {
                let d = child.measure(size(f32::INFINITY, area.h));
                child.arrange(rect(at, 0.0, d.w, area.h));
                at += d.w;
            } else {
                let d = child.measure(size(area.w, f32::INFINITY));
                child.arrange(rect(0.0, at, area.w, d.h));
                at += d.h;
            }
        }
        area
    }
}

/// Children next to each other, in as many lines as needed
pub struct WrapPanel;

pub fn wrap_panel() -> El {
    Element::new(WrapPanel)
}

impl WrapPanel {
    fn lay(&self, el: &El, width: f32, arrange: bool) -> Size {
        let children = el.children();
        let sizes: Vec<Size> = children.iter().map(|c| c.measure(size(width, f32::INFINITY))).collect();
        let (mut x, mut y, mut line, mut widest) = (0.0f32, 0.0, 0.0f32, 0.0f32);
        let mut start = 0;
        for i in 0..=children.len() {
            let done = i == children.len();
            if done || (x + sizes[i].w > width + 0.01 && x > 0.0) {
                if arrange {
                    let mut at = 0.0;
                    for j in start..i {
                        children[j].arrange(rect(at, y, sizes[j].w, line));
                        at += sizes[j].w;
                    }
                }
                widest = widest.max(x);
                y += line;
                (x, line, start) = (0.0, 0.0, i);
            }
            if !done {
                x += sizes[i].w;
                line = line.max(sizes[i].h);
            }
        }
        size(widest, y)
    }
}

impl Widget for WrapPanel {
    fn measure(&self, el: &El, available: Size) -> Size {
        self.lay(el, available.w, false)
    }

    fn arrange(&self, el: &El, area: Size) -> Size {
        self.lay(el, area.w, true);
        area
    }
}

pub fn panel() -> El {
    Element::new(Panel)
}

// borders

#[derive(Clone, Copy, Debug)]
pub struct State {
    pub hovered: bool,
    pub pressed: bool,
    pub enabled: bool,
    pub checked: bool,
}

/// How a box looks in a certain state
#[derive(Clone, Default)]
pub struct Look {
    pub background: Option<Brush>,
    pub border: Option<Brush>,
    /// Colour of the text in it
    pub foreground: Option<Brush>,
}

type LookFn = Rc<dyn Fn(State) -> Look>;

/// An area with a background and a border, which can be clicked if something listens to that
pub struct Boxed {
    pub padding: Cell<Thickness>,
    pub thickness: Cell<Thickness>,
    pub corners: Cell<Corners>,
    look: RefCell<LookFn>,
    pub checked: Cell<bool>,
    pub clickable: Cell<bool>,
}

pub fn boxed(padding: impl Into<Thickness>, corners: impl Into<Corners>, look: impl Fn(State) -> Look + 'static) -> El {
    Element::new(Boxed {
        padding: Cell::new(padding.into()),
        thickness: Cell::new(Thickness::all(1.0)),
        corners: Cell::new(corners.into()),
        look: RefCell::new(Rc::new(look)),
        checked: Cell::new(false),
        clickable: Cell::new(false),
    })
}

/// A box that always looks the same
pub fn border(
    background: Option<Brush>,
    line: Option<Brush>,
    thickness: impl Into<Thickness>,
    padding: impl Into<Thickness>,
    corners: impl Into<Corners>,
) -> El {
    let el = boxed(padding, corners, move |_| Look {
        background: background.clone(),
        border: line.clone(),
        foreground: None,
    });
    el.widget::<Boxed>().thickness.set(thickness.into());
    el
}

impl Boxed {
    pub fn set_look(&self, el: &El, look: impl Fn(State) -> Look + 'static) {
        *self.look.borrow_mut() = Rc::new(look);
        el.invalidate();
    }

    fn inset(&self) -> Thickness {
        self.padding.get() + self.thickness.get()
    }

    fn state(&self, el: &El) -> State {
        let enabled = el.is_enabled();
        State {
            hovered: enabled && el.is_hovered(),
            pressed: enabled && el.is_pressed(),
            enabled,
            checked: self.checked.get(),
        }
    }
}

/// Lets the mouse and the keyboard click an element
pub fn click_events(el: &El, event: &Event) -> bool {
    match *event {
        Event::MouseDown { button: Button::Left, .. } => {
            el.set_pressed(true);
            if let Some(window) = el.window() {
                window.capture(el);
            }
            true
        }
        Event::MouseUp { at, button: Button::Left } => {
            let clicked = el.is_pressed() && el.bounds().contains(at);
            el.set_pressed(false);
            if let Some(window) = el.window() {
                window.release_capture();
            }
            if clicked {
                el.click();
            }
            true
        }
        Event::CaptureLost => {
            el.set_pressed(false);
            true
        }
        Event::KeyDown { key: Key(0x0D), modifiers } if !modifiers.ctrl && !modifiers.alt => {
            el.click();
            true
        }
        Event::KeyDown { key: Key(0x20), modifiers } if !modifiers.ctrl && !modifiers.alt => {
            el.set_pressed(true);
            true
        }
        Event::KeyUp { key: Key(0x20), .. } => {
            if el.is_pressed() {
                el.set_pressed(false);
                el.click();
            }
            true
        }
        Event::FocusOut => {
            el.set_pressed(false);
            false
        }
        _ => false,
    }
}

impl Widget for Boxed {
    fn measure(&self, el: &El, available: Size) -> Size {
        measure_children(el, available.shrink(self.inset())).grow(self.inset())
    }

    fn arrange(&self, el: &El, size: Size) -> Size {
        let area = size.at(0.0, 0.0).shrink(self.inset());
        for child in el.children().iter() {
            child.measure(area.size());
            child.arrange(area);
        }
        size
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        let look = self.look.borrow().clone()(self.state(el));
        let bounds = el.bounds();
        if let Some(background) = &look.background {
            canvas.fill_brush(bounds, self.corners.get(), background);
        }
        if let Some(border) = &look.border {
            canvas.border_brush(bounds, self.thickness.get(), self.corners.get(), border);
        }
        if let Some(foreground) = look.foreground {
            canvas.foreground = foreground;
        }
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        self.clickable.get() && click_events(el, event)
    }

    fn hit(&self, el: &El, _: Point) -> bool {
        self.clickable.get() || self.look.borrow().clone()(self.state(el)).background.is_some()
    }
}

// text

/// Part of a text with its own look
#[derive(Clone, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub background: Option<Brush>,
    pub color: Option<Brush>,
    pub link: Option<Rc<str>>,
}

pub struct TextWidget {
    runs: RefCell<Vec<Run>>,
    options: Cell<LayoutOptions>,
    pub padding: Cell<Thickness>,
    background: RefCell<Option<Brush>>,
    /// Links look like links and not like the text around them
    link_color: Cell<bool>,
    layouts: RefCell<Vec<(u32, TextLayout)>>,
    style: RefCell<Option<(TextStyle, bool)>>,
    hovered_link: Cell<Option<usize>>,
}

/// Text that cannot be changed by the user
#[derive(Clone)]
pub struct Label(pub El);

impl AsEl for Label {
    fn el(&self) -> &El {
        &self.0
    }
}

pub fn text(text: impl Into<String>) -> Label {
    Label::from_runs(vec![Run { text: text.into(), ..Default::default() }])
}

pub fn symbol(symbol: Symbol, size: impl Num) -> Label {
    let label = text(symbol.character.to_string());
    let style = symbol.style(size.f());
    label.0.props.borrow_mut().font = Some(style.font);
    label.0.props.borrow_mut().font_size = Some(style.size);
    label.0.props.borrow_mut().font_weight = Some(style.weight);
    label.0.props.borrow_mut().italic = Some(false);
    label
}

impl Label {
    pub fn from_runs(runs: Vec<Run>) -> Self {
        Self(Element::new(TextWidget {
            runs: RefCell::new(runs),
            options: Cell::default(),
            padding: Cell::default(),
            background: RefCell::default(),
            link_color: Cell::new(true),
            layouts: RefCell::default(),
            style: RefCell::default(),
            hovered_link: Cell::default(),
        }))
    }

    fn widget(&self) -> &TextWidget {
        self.0.widget()
    }

    pub fn change(self, change: impl FnOnce(&mut LayoutOptions)) -> Self {
        let mut options = self.widget().options.get();
        change(&mut options);
        self.widget().options.set(options);
        self.widget().layouts.borrow_mut().clear();
        self
    }

    pub fn wrap(self) -> Self {
        self.change(|o| o.wrap = Wrap::Word)
    }

    pub fn align(self, align: Align) -> Self {
        self.change(|o| o.align = align)
    }

    pub fn trim(self) -> Self {
        self.change(|o| o.trim = Trim::Character)
    }

    pub fn padding(self, padding: impl Into<Thickness>) -> Self {
        self.widget().padding.set(padding.into());
        self
    }

    pub fn background(self, brush: impl Into<Brush>) -> Self {
        *self.widget().background.borrow_mut() = Some(brush.into());
        self
    }

    pub fn plain_links(self) -> Self {
        self.widget().link_color.set(false);
        self
    }

    pub fn set(&self, text: &str) {
        let same = {
            let runs = self.widget().runs.borrow();
            runs.len() == 1 && runs[0].text == text
        };
        if !same {
            self.set_runs(vec![Run { text: text.to_owned(), ..Default::default() }]);
        }
    }

    pub fn set_runs(&self, runs: Vec<Run>) {
        *self.widget().runs.borrow_mut() = runs;
        self.widget().layouts.borrow_mut().clear();
        self.0.invalidate_layout();
    }

    pub fn content(&self) -> String {
        self.widget().runs.borrow().iter().map(|r| r.text.as_str()).collect()
    }
}

/// Text coordinates start at the left even if everything else is mirrored
fn unmirror(el: &El, area: Rect, p: Point) -> Point {
    let x = if el.is_rtl() { 2.0 * area.x + area.w - p.x } else { p.x };
    point(x - area.x, p.y - area.y)
}

impl TextWidget {
    fn layout(&self, el: &El, width: f32) -> TextLayout {
        let style = (el.text_style(), el.is_rtl());
        if self.style.borrow().as_ref() != Some(&style) {
            self.layouts.borrow_mut().clear();
            *self.style.borrow_mut() = Some(style.clone());
        }
        let key = width.to_bits();
        if let Some((_, layout)) = self.layouts.borrow().iter().find(|l| l.0 == key) {
            return layout.clone();
        }

        let runs = self.runs.borrow();
        let mut content = String::new();
        let mut spans = Vec::new();
        let mut at = 0;
        for run in runs.iter() {
            let length = utf16_len(&run.text);
            if run.bold || run.italic {
                spans.push(Span { start: at, length, bold: run.bold, italic: run.italic, underline: false });
            }
            content.push_str(&run.text);
            at += length;
        }
        let mut options = self.options.get();
        options.right_to_left = style.1;
        let layout = TextLayout::new(&content, &style.0, width, options, &spans);

        let mut layouts = self.layouts.borrow_mut();
        if layouts.len() >= 4 {
            layouts.remove(0);
        }
        layouts.push((key, layout.clone()));
        layout
    }

    fn link_at(&self, el: &El, p: Point) -> Option<usize> {
        if self.runs.borrow().iter().all(|r| r.link.is_none()) {
            return None;
        }
        let area = el.bounds().shrink(self.padding.get());
        let position = self.layout(el, area.w).character_at(unmirror(el, area, p))?;
        let mut at = 0;
        for (i, run) in self.runs.borrow().iter().enumerate() {
            at += utf16_len(&run.text);
            if position < at {
                return run.link.is_some().then_some(i);
            }
        }
        None
    }
}

impl Widget for TextWidget {
    fn measure(&self, el: &El, available: Size) -> Size {
        let padding = self.padding.get();
        let options = self.options.get();
        let width = available.shrink(padding).w;
        // where lines end only depends on the width if they can be broken
        let limited = options.wrap != Wrap::None || options.trim != Trim::None;
        let used = self.layout(el, if limited { width } else { f32::INFINITY }).size;
        size(snap_up(used.w), snap_up(used.h)).grow(padding)
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        let area = el.bounds().shrink(self.padding.get());
        if let Some(background) = &*self.background.borrow() {
            canvas.fill_brush(el.bounds(), Corners::default(), background);
        }

        let layout = self.layout(el, area.w);
        let runs = self.runs.borrow();
        let special = runs.iter().any(|r| r.link.is_some() || r.color.is_some() || r.background.is_some());
        if special {
            let mut at = 0;
            for (i, run) in runs.iter().enumerate() {
                let length = utf16_len(&run.text);
                if let Some(background) = &run.background {
                    for r in layout.range_rects(at, length) {
                        let r = rect(area.x + r.x, area.y + r.y, r.w, r.h);
                        let r = if canvas.mirrored { r.mirrored(2.0 * area.x + area.w) } else { r };
                        canvas.fill_brush(r, Corners::default(), background);
                    }
                }

                let hovered = run.link.is_some() && self.hovered_link.get() == Some(i);
                let brush = match (&run.color, &run.link) {
                    (Some(color), _) => Some(color.clone()),
                    (None, Some(_)) if self.link_color.get() => Some(Brush::Res(if hovered {
                        Res::SystemAccentColorTertiary
                    } else {
                        Res::SystemAccentColorSecondary
                    })),
                    _ => None,
                };
                let range = DWRITE_TEXT_RANGE { startPosition: at, length };
                unsafe {
                    let effect = brush.and_then(|b| canvas.text_brush(&b, area)).and_then(|b| b.cast::<windows::core::IUnknown>().ok());
                    let _ = layout.layout.SetDrawingEffect(effect.as_ref(), range);
                    let _ = layout.layout.SetUnderline(hovered || self.options.get().underline, range);
                }
                at += length;
            }
        }
        let foreground = canvas.foreground.clone();
        canvas.text(&layout, area, &foreground);
        if self.options.get().overline {
            let length = runs.iter().map(|r| utf16_len(&r.text)).sum();
            for r in layout.range_rects(0, length) {
                let r = rect(area.x + r.x, area.y + r.y, r.w, 1.0);
                let r = if canvas.mirrored { r.mirrored(2.0 * area.x + area.w) } else { r };
                canvas.fill_brush(r, Corners::default(), &foreground);
            }
        }
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        match event {
            Event::MouseMove(p) => {
                let link = self.link_at(el, *p);
                if self.hovered_link.replace(link) != link {
                    el.invalidate();
                }
                false
            }
            Event::MouseLeave => {
                if self.hovered_link.take().is_some() {
                    el.invalidate();
                }
                false
            }
            Event::MouseDown { at, button: Button::Left, .. } => self.link_at(el, *at).is_some(),
            Event::MouseUp { at, button: Button::Left } => {
                let link = self.link_at(el, *at).and_then(|i| self.runs.borrow()[i].link.clone());
                if let Some(link) = &link {
                    crate::util::shell_execute_logged(link);
                }
                link.is_some()
            }
            _ => false,
        }
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }

    fn cursor(&self, el: &El, at: Point) -> Option<Cursor> {
        self.link_at(el, at).map(|_| Cursor::Hand)
    }
}

// pictures

pub struct ImageWidget {
    image: RefCell<Option<Image>>,
    pub stretch: Cell<Stretch>,
    /// Whether it may become larger or smaller than it is
    pub directions: Cell<(bool, bool)>,
    start: Cell<Option<Instant>>,
    /// How often an animation is shown, or forever
    pub repeats: Cell<Option<f32>>,
}

#[derive(Clone)]
pub struct ImageView(pub El);

impl AsEl for ImageView {
    fn el(&self) -> &El {
        &self.0
    }
}

pub fn image(image: Option<Image>) -> ImageView {
    ImageView(Element::new(ImageWidget {
        image: RefCell::new(image),
        stretch: Cell::new(Stretch::Uniform),
        directions: Cell::new((true, true)),
        start: Cell::default(),
        repeats: Cell::default(),
    }))
}

impl ImageView {
    pub fn set(&self, image: Option<Image>) {
        *self.0.widget::<ImageWidget>().image.borrow_mut() = image;
        self.0.invalidate_layout();
    }
}

impl ImageWidget {
    fn fit(&self, available: Size) -> Size {
        let Some(image) = &*self.image.borrow() else {
            return Size::default();
        };
        let natural = image.natural_size();
        let stretch = self.stretch.get();
        if stretch == Stretch::None {
            return natural;
        }
        let (mut x, mut y) = (available.w / natural.w, available.h / natural.h);
        match (x.is_finite(), y.is_finite()) {
            (false, false) => return natural,
            (true, false) => y = if stretch == Stretch::Fill { 1.0 } else { x },
            (false, true) => x = if stretch == Stretch::Fill { 1.0 } else { y },
            (true, true) => {
                let s = stretched(natural, available, stretch);
                (x, y) = (s.w / natural.w, s.h / natural.h);
            }
        }
        let (up, down) = self.directions.get();
        let limit = |v: f32| if v > 1.0 && !up || v < 1.0 && !down { 1.0 } else { v };
        size(natural.w * limit(x), natural.h * limit(y))
    }

    fn frame(&self, image: &Image, canvas: &Canvas) -> Option<usize> {
        if !image.animated || image.frames.len() < 2 {
            return None;
        }
        let start = self.start.get().unwrap_or(canvas.now);
        self.start.set(Some(start));
        let total: f32 = image.frames.iter().map(|f| f.delay.as_secs_f32()).sum();
        let elapsed = (canvas.now - start).as_secs_f32();
        if self.repeats.get().is_some_and(|r| elapsed >= total * r) {
            return Some(image.frames.len() - 1);
        }
        let mut at = elapsed % total;
        for (i, frame) in image.frames.iter().enumerate() {
            let delay = frame.delay.as_secs_f32();
            if at < delay {
                canvas.wake_in(std::time::Duration::from_secs_f32(delay - at));
                return Some(i);
            }
            at -= delay;
        }
        canvas.animate();
        Some(image.frames.len() - 1)
    }
}

impl Widget for ImageWidget {
    fn measure(&self, _: &El, available: Size) -> Size {
        self.fit(available)
    }

    fn arrange(&self, _: &El, size: Size) -> Size {
        self.fit(size)
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        if let Some(image) = &*self.image.borrow() {
            canvas.image(image, el.bounds(), self.frame(image, canvas), 1.0);
        }
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }
}

// shapes

#[derive(Clone)]
pub enum Outline {
    Ellipse,
    Rectangle { x_radius: f32, y_radius: f32 },
    Line(Point, Point),
    /// With the size it was made for
    Path(ID2D1Geometry, Rect),
}

pub struct Shape {
    pub outline: Outline,
    pub fill: Option<Brush>,
    pub stroke: Option<Brush>,
    pub pen: Pen,
    pub stretch: Stretch,
}

pub fn shape(shape: Shape) -> El {
    Element::new(shape)
}

/// An SVG path that fills the size of the element
pub fn vector_path(data: &str, fill: Option<Brush>) -> El {
    let segments = crate::ui::controls::svg::parse(data);
    let geometry: Option<ID2D1Geometry> = crate::ui::gfx::path(&segments, true).and_then(|g| g.cast().ok());
    match geometry {
        Some(geometry) => {
            let bounds = geometry_bounds(&geometry);
            Element::new(Shape {
                outline: Outline::Path(geometry, bounds),
                fill,
                stroke: None,
                pen: Pen::new(1.0),
                stretch: Stretch::Fill,
            })
        }
        None => panel(),
    }
}

pub fn geometry_bounds(geometry: &ID2D1Geometry) -> Rect {
    unsafe {
        geometry
            .GetBounds(None)
            .map(|b| rect(b.left, b.top, b.right - b.left, b.bottom - b.top))
            .unwrap_or_default()
    }
}

impl Shape {
    fn natural(&self) -> Rect {
        match &self.outline {
            Outline::Line(a, b) => rect(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs()),
            Outline::Path(_, bounds) => *bounds,
            _ => Rect::default(),
        }
    }

    /// Scale of a line or path to fill an area
    fn scale(&self, natural: Rect, area: Size) -> (f32, f32) {
        let ratio = |a: f32, b: f32| if b > 0.0 && a.is_finite() { a / b } else { 1.0 };
        let (x, y) = (ratio(area.w, natural.w), ratio(area.h, natural.h));
        match self.stretch {
            Stretch::None => (1.0, 1.0),
            Stretch::Fill => (x, y),
            Stretch::Uniform => (x.min(y), x.min(y)),
            Stretch::UniformToFill => (x.max(y), x.max(y)),
        }
    }
}

impl Widget for Shape {
    fn measure(&self, _: &El, available: Size) -> Size {
        match &self.outline {
            Outline::Ellipse | Outline::Rectangle { .. } => Size::default(),
            _ => {
                let natural = self.natural();
                if self.stretch == Stretch::None {
                    return size(natural.right(), natural.bottom());
                }
                let width = if self.stroke.is_some() { self.pen.width } else { 0.0 };
                let (x, y) = self.scale(natural, size(available.w - width, available.h - width));
                size(natural.w * x + width, natural.h * y + width)
            }
        }
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        let area = el.bounds();
        let width = if self.stroke.is_some() { self.pen.width } else { 0.0 };
        let geometry: Option<ID2D1Geometry> = match &self.outline {
            Outline::Ellipse => {
                if let Some(fill) = &self.fill {
                    canvas.fill_ellipse(area.inflate(-width / 2.0), fill.clone());
                }
                if let Some(stroke) = &self.stroke {
                    canvas.stroke_ellipse(area, width, stroke.clone());
                }
                return;
            }
            Outline::Rectangle { x_radius, y_radius } => {
                let line = area.inflate(-width / 2.0);
                let (rx, ry) = (x_radius.min(line.w / 2.0), y_radius.min(line.h / 2.0));
                let mut segments = Vec::new();
                if rx > 0.0 && ry > 0.0 {
                    use crate::ui::gfx::Segment::*;
                    let arc = |x: f32, y: f32| Arc(size(rx, ry), 0.0, false, true, point(x, y));
                    segments.extend([
                        Move(point(line.x + rx, line.y)),
                        Line(point(line.right() - rx, line.y)),
                        arc(line.right(), line.y + ry),
                        Line(point(line.right(), line.bottom() - ry)),
                        arc(line.right() - rx, line.bottom()),
                        Line(point(line.x + rx, line.bottom())),
                        arc(line.x, line.bottom() - ry),
                        Line(point(line.x, line.y + ry)),
                        arc(line.x + rx, line.y),
                        Close,
                    ]);
                } else {
                    use crate::ui::gfx::Segment::*;
                    segments.extend([
                        Move(line.origin()),
                        Line(point(line.right(), line.y)),
                        Line(point(line.right(), line.bottom())),
                        Line(point(line.x, line.bottom())),
                        Close,
                    ]);
                }
                crate::ui::gfx::path(&segments, false).and_then(|g| g.cast().ok())
            }
            Outline::Line(a, b) => {
                let natural = self.natural();
                let place = |p: &Point| {
                    if self.stretch == Stretch::None {
                        return *p;
                    }
                    let (x, y) = self.scale(natural, size(area.w - width, area.h - width));
                    point((p.x - natural.x) * x + width / 2.0, (p.y - natural.y) * y + width / 2.0)
                };
                if let Some(stroke) = &self.stroke {
                    canvas.line(place(a), place(b), &self.pen, stroke.clone());
                }
                return;
            }
            Outline::Path(geometry, bounds) => {
                let matrix = if self.stretch == Stretch::None {
                    Matrix::identity()
                } else {
                    let (x, y) = self.scale(*bounds, size(area.w - width, area.h - width));
                    Matrix::translation(-bounds.x, -bounds.y)
                        * Matrix::scale(x, y)
                        * Matrix::translation(width / 2.0, width / 2.0)
                };
                unsafe {
                    crate::ui::gfx::factory()
                        .CreateTransformedGeometry(geometry, &matrix)
                        .ok()
                        .and_then(|g| g.cast().ok())
                }
            }
        };

        if let Some(geometry) = geometry {
            if let Some(fill) = &self.fill {
                canvas.fill_geometry(&geometry, area, fill);
            }
            if let Some(stroke) = &self.stroke {
                canvas.stroke_geometry(&geometry, area, &self.pen, stroke);
            }
        }
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        self.fill.is_some()
    }
}

/// A thin horizontal line
pub fn separator() -> El {
    border(None, Some(Res::DividerStrokeColorDefault.into()), (0, 1, 0, 0), 0, 0).height(1)
}

pub fn text_width(content: &str, size: f32, weight: u16, font: Font) -> f32 {
    text::measure(content, &TextStyle { font, size, weight, italic: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(w: f32, h: f32) -> El {
        panel().width(w).height(h)
    }

    #[test]
    fn grid_shares_space() {
        let (a, b, c) = (block(50.0, 20.0), panel(), block(30.0, 10.0));
        let grid = grid(&[AUTO, STAR, Track::Px(100.0)], &[AUTO, STAR])
            .child(a.clone().column(0))
            .child(b.clone().column(1).row(1))
            .child(c.clone().column(2).horizontal(Place::End));
        grid.update_layout(size(400.0, 200.0));
        assert_eq!(b.root_bounds(), rect(50.0, 20.0, 250.0, 180.0));
        assert_eq!(c.root_bounds(), rect(370.0, 5.0, 30.0, 10.0));
    }

    #[test]
    fn grid_without_limits_keeps_proportions() {
        let grid = grid(&[Track::Star(1.0), Track::Star(2.0)], &[])
            .child(block(50.0, 20.0))
            .child(block(60.0, 20.0).column(1));
        assert_eq!(grid.measure(INFINITE), size(110.0, 20.0));
    }

    #[test]
    fn stars_respect_limits() {
        let tracks = [Track::Star(1.0), Track::Between(TrackSize::Star(1.0), 0.0, 50.0)];
        assert_eq!(solve(&tracks, 300.0, &[]), [250.0, 50.0]);
    }

    #[test]
    fn stacks_and_margins() {
        let (a, b) = (block(10.0, 10.0).margin((1, 2, 3, 4)), block(20.0, 5.0));
        let stack = stack().child(a.clone()).child(b.clone());
        assert_eq!(stack.measure(INFINITE), size(20.0, 21.0));
        stack.update_layout(size(40.0, 50.0));
        assert_eq!(b.root_bounds(), rect(10.0, 16.0, 20.0, 5.0));
    }

    #[test]
    fn right_to_left_is_mirrored() {
        let child = block(10.0, 10.0).horizontal(Place::Start);
        let root = panel().child(child.clone());
        root.props.borrow_mut().rtl = Some(true);
        root.update_layout(size(100.0, 10.0));
        assert_eq!(child.root_bounds(), rect(90.0, 0.0, 10.0, 10.0));
        assert!(child.hit_test(point(5.0, 5.0)).is_none());
    }

    #[test]
    fn changes_reach_the_layout() {
        let label = text("short");
        let row = row().child(&label);
        let before = row.measure(INFINITE).w;
        label.set("something much longer");
        assert!(row.measure(INFINITE).w > before);
    }

    #[test]
    fn wrapping() {
        let panel = wrap_panel();
        for _ in 0..5 {
            panel.add(&block(40.0, 10.0));
        }
        assert_eq!(panel.measure(size(100.0, f32::INFINITY)), size(80.0, 30.0));
    }
}
