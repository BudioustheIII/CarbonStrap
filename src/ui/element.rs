//! The tree of elements that windows consist of, and how they are arranged.

use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

pub use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY as Key;

use super::{
    geometry::*,
    gfx::{Brush, Canvas, Effect},
    text::{Font, NORMAL, TextStyle, default_font},
    window::Window,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Visibility {
    #[default]
    Visible,
    /// Invisible, but still takes up space
    Hidden,
    Collapsed,
}

/// Position of an element in the space for it
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Place {
    #[default]
    Stretch,
    /// Left or top
    Start,
    Center,
    /// Right or bottom
    End,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cursor {
    Arrow,
    Hand,
    Text,
}

#[derive(Clone)]
pub struct Props {
    pub margin: Thickness,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub min: Size,
    pub max: Size,
    pub horizontal: Place,
    pub vertical: Place,
    pub visibility: Visibility,
    pub opacity: f32,
    pub opacity_mask: Option<Brush>,
    pub row: usize,
    pub column: usize,
    pub row_span: usize,
    pub column_span: usize,
    pub z: i32,
    pub render_transform: Option<Matrix>,
    pub transform_origin: Point,
    pub layout_transform: Option<Matrix>,
    pub effect: Option<Effect>,
    pub foreground: Option<Brush>,
    pub font: Option<Font>,
    pub font_size: Option<f32>,
    pub font_weight: Option<u16>,
    pub italic: Option<bool>,
    pub tooltip: Option<String>,
    pub cursor: Option<Cursor>,
    pub enabled: bool,
    pub focusable: bool,
    /// Whether the mouse can reach it and what is in it
    pub hit_testable: bool,
    /// The window can be moved with it
    pub caption: bool,
    pub rtl: Option<bool>,
}

impl Default for Props {
    fn default() -> Self {
        Self {
            margin: Thickness::default(),
            width: None,
            height: None,
            min: Size::default(),
            max: INFINITE,
            horizontal: Place::Stretch,
            vertical: Place::Stretch,
            visibility: Visibility::Visible,
            opacity: 1.0,
            opacity_mask: None,
            row: 0,
            column: 0,
            row_span: 1,
            column_span: 1,
            z: 0,
            render_transform: None,
            transform_origin: Point::default(),
            layout_transform: None,
            effect: None,
            foreground: None,
            font: None,
            font_size: None,
            font_weight: None,
            italic: None,
            tooltip: None,
            cursor: None,
            enabled: true,
            focusable: false,
            hit_testable: true,
            caption: false,
            rtl: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Something the user does. Positions are relative to the element that gets the event.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    MouseEnter,
    MouseLeave,
    MouseMove(Point),
    MouseDown { at: Point, button: Button, clicks: u32, modifiers: Modifiers },
    MouseUp { at: Point, button: Button },
    /// The mouse no longer belongs to the element
    CaptureLost,
    /// Notches, positive is up
    Wheel { at: Point, delta: f32, horizontal: bool, modifiers: Modifiers },
    KeyDown { key: Key, modifiers: Modifiers },
    KeyUp { key: Key, modifiers: Modifiers },
    Char(char),
    FocusIn,
    FocusOut,
}

/// What an element looks and behaves like. Changing things only needs a shared reference,
/// because handlers can reach the element they are called by.
pub trait Widget: Any {
    /// The size that is needed, given the space there is
    fn measure(&self, el: &El, available: Size) -> Size {
        measure_children(el, available)
    }

    /// Puts the children in their places. Returns the size that is used. Children have to be measured
    /// again with what they get here, because they may have been asked about other sizes in between.
    fn arrange(&self, el: &El, size: Size) -> Size {
        for child in el.children().iter() {
            child.measure(size);
            child.arrange(size.at(0.0, 0.0));
        }
        size
    }

    /// Draws what is below the children
    fn render(&self, _el: &El, _canvas: &mut Canvas) {}

    /// Draws what is above the children
    fn render_over(&self, _el: &El, _canvas: &mut Canvas) {}

    /// Returns whether the event has been dealt with
    fn event(&self, _el: &El, _event: &Event) -> bool {
        false
    }

    /// The area the children are limited to
    fn clip(&self, _el: &El) -> Option<Rect> {
        None
    }

    /// Whether a point belongs to the element itself, not just to what is in it
    fn hit(&self, _el: &El, _at: Point) -> bool {
        false
    }

    fn cursor(&self, _el: &El, _at: Point) -> Option<Cursor> {
        None
    }

    /// Whether the usual frame shows that it has the focus
    fn focus_frame(&self) -> bool {
        true
    }
}

/// The size of the largest child
pub fn measure_children(el: &El, available: Size) -> Size {
    el.children().iter().fold(Size::default(), |s, c| s.max(c.measure(available)))
}

/// Just holds its children, one above the other
pub struct Panel;

impl Widget for Panel {}

const UNKNOWN: (Size, Size, Size) = (size(-1.0, -1.0), size(0.0, 0.0), size(0.0, 0.0));

#[derive(Clone, Copy)]
struct Layout {
    valid: bool,
    /// What it needed for some other sizes, because grids ask several times: available, needed, content
    known: [(Size, Size, Size); 4],
    next_known: usize,
    /// The space needed including the margin
    desired: Size,
    /// The size needed by the content
    natural: Size,
    slot: Rect,
    arranged: bool,
    /// Position in the parent, after a layout transform
    offset: Point,
    size: Size,
    clip: Option<Rect>,
    transform: Option<Matrix>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            valid: false,
            known: [UNKNOWN; 4],
            next_known: 0,
            desired: Size::default(),
            natural: Size::default(),
            slot: Rect::default(),
            arranged: false,
            offset: Point::default(),
            size: Size::default(),
            clip: None,
            transform: None,
        }
    }
}

type EventHandler = Rc<dyn Fn(&El, &Event) -> bool>;
type Motion = Rc<dyn Fn(&Canvas, Size) -> (Matrix, f32)>;

pub struct Element {
    pub props: RefCell<Props>,
    widget: Box<dyn Widget>,
    children: RefCell<Rc<Vec<El>>>,
    parent: RefCell<Weak<Element>>,
    window: RefCell<Weak<Window>>,
    layout: Cell<Layout>,
    hovered: Cell<bool>,
    pressed: Cell<bool>,
    focused: Cell<bool>,
    click_handlers: RefCell<Vec<Rc<dyn Fn()>>>,
    event_handlers: RefCell<Vec<EventHandler>>,
    motion: RefCell<Option<Motion>>,
}

pub type El = Rc<Element>;

thread_local! {
    static SCALE: Cell<f32> = const { Cell::new(0.0) };
}

/// Pixels per unit
pub fn scale() -> f32 {
    SCALE.with(|s| {
        if s.get() == 0.0 {
            #[cfg(not(test))]
            s.set(unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() as f32 / 96.0 });
            // pictures of windows should not depend on the display
            #[cfg(test)]
            s.set(std::env::var("CARBONSTRAP_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0));
        }
        s.get()
    })
}

/// Edges on whole pixels are sharp
pub fn snap(v: f32) -> f32 {
    let scale = scale();
    if v.is_finite() { (v * scale).round() / scale } else { v }
}

pub fn snap_up(v: f32) -> f32 {
    let scale = scale();
    // small errors must not add a whole pixel
    if v.is_finite() { (v * scale - 0.01).ceil() / scale } else { v }
}

impl Element {
    pub fn new(widget: impl Widget) -> El {
        Rc::new(Self {
            props: RefCell::default(),
            widget: Box::new(widget),
            children: RefCell::default(),
            parent: RefCell::default(),
            window: RefCell::default(),
            layout: Cell::default(),
            hovered: Cell::new(false),
            pressed: Cell::new(false),
            focused: Cell::new(false),
            click_handlers: RefCell::default(),
            event_handlers: RefCell::default(),
            motion: RefCell::default(),
        })
    }

    /// The widget, which has to be of the given type
    pub fn widget<T: Widget>(&self) -> &T {
        self.try_widget().expect("the element is something else")
    }

    pub fn try_widget<T: Widget>(&self) -> Option<&T> {
        (&*self.widget as &dyn Any).downcast_ref()
    }

    // the tree

    pub fn children(&self) -> Rc<Vec<El>> {
        self.children.borrow().clone()
    }

    pub fn parent(&self) -> Option<El> {
        self.parent.borrow().upgrade()
    }

    pub fn add(self: &Rc<Self>, child: &El) {
        self.insert(usize::MAX, child);
    }

    pub fn insert(self: &Rc<Self>, index: usize, child: &El) {
        if let Some(parent) = child.parent() {
            parent.remove(child);
        }
        *child.parent.borrow_mut() = Rc::downgrade(self);
        {
            let mut children = self.children.borrow_mut();
            let children = Rc::make_mut(&mut children);
            children.insert(index.min(children.len()), child.clone());
        }
        // inherited fonts may be different here
        child.invalidate_all();
        self.invalidate_layout();
    }

    pub fn remove(self: &Rc<Self>, child: &El) {
        let removed = {
            let mut children = self.children.borrow_mut();
            let index = children.iter().position(|c| Rc::ptr_eq(c, child));
            index.map(|i| Rc::make_mut(&mut children).remove(i))
        };
        if let Some(removed) = removed {
            if let Some(window) = self.window() {
                window.forget_element(&removed);
            }
            *removed.parent.borrow_mut() = Weak::new();
            self.invalidate_layout();
        }
    }

    pub fn clear(self: &Rc<Self>) {
        for child in self.children().iter() {
            self.remove(child);
        }
    }

    pub fn set_children(self: &Rc<Self>, children: impl IntoIterator<Item = El>) {
        self.clear();
        for child in children {
            self.add(&child);
        }
    }

    pub fn root(self: &Rc<Self>) -> El {
        let mut current = self.clone();
        while let Some(parent) = current.parent() {
            current = parent;
        }
        current
    }

    pub fn window(self: &Rc<Self>) -> Option<Rc<Window>> {
        self.root().window.borrow().upgrade()
    }

    pub fn set_window(&self, window: &Rc<Window>) {
        *self.window.borrow_mut() = Rc::downgrade(window);
    }

    pub fn is_within(self: &Rc<Self>, ancestor: &El) -> bool {
        self.ancestors().any(|e| Rc::ptr_eq(&e, ancestor))
    }

    /// The element and everything around it
    pub fn ancestors(self: &Rc<Self>) -> impl Iterator<Item = El> + use<> {
        std::iter::successors(Some(self.clone()), |e| e.parent())
    }

    /// Breaks the references between elements and what their handlers use
    pub fn dispose(&self) {
        self.click_handlers.take();
        self.event_handlers.take();
        self.motion.take();
        for child in self.children().iter() {
            child.dispose();
        }
    }

    // changes

    /// To be called when something might need another size
    pub fn invalidate_layout(self: &Rc<Self>) {
        for el in self.ancestors() {
            let mut layout = el.layout.get();
            layout.valid = false;
            layout.arranged = false;
            el.layout.set(layout);
        }
        self.invalidate();
    }

    /// The same for everything inside as well
    pub fn invalidate_all(self: &Rc<Self>) {
        fn down(el: &Element) {
            let mut layout = el.layout.get();
            layout.valid = false;
            layout.arranged = false;
            el.layout.set(layout);
            for child in el.children().iter() {
                down(child);
            }
        }
        down(self);
        self.invalidate_layout();
    }

    /// To be called when something has to be drawn again
    pub fn invalidate(self: &Rc<Self>) {
        if let Some(window) = self.window() {
            window.request_frame();
        }
    }

    pub fn set(self: &Rc<Self>, change: impl FnOnce(&mut Props)) {
        change(&mut self.props.borrow_mut());
        self.invalidate_layout();
    }

    pub fn set_visible(self: &Rc<Self>, visible: bool) {
        self.set_visibility(if visible { Visibility::Visible } else { Visibility::Collapsed });
    }

    pub fn set_visibility(self: &Rc<Self>, visibility: Visibility) {
        if self.props.borrow().visibility != visibility {
            self.set(|p| p.visibility = visibility);
        }
    }

    pub fn set_enabled(self: &Rc<Self>, enabled: bool) {
        if self.props.borrow().enabled != enabled {
            self.props.borrow_mut().enabled = enabled;
            self.invalidate();
        }
    }

    pub fn set_motion(self: &Rc<Self>, motion: impl Fn(&Canvas, Size) -> (Matrix, f32) + 'static) {
        *self.motion.borrow_mut() = Some(Rc::new(motion));
        self.invalidate();
    }

    pub fn clear_motion(&self) {
        self.motion.take();
    }

    // state

    /// Whether it and everything around it are enabled
    pub fn is_enabled(self: &Rc<Self>) -> bool {
        self.ancestors().all(|e| e.props.borrow().enabled)
    }

    pub fn is_visible(self: &Rc<Self>) -> bool {
        self.ancestors().all(|e| e.props.borrow().visibility == Visibility::Visible)
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered.get()
    }

    pub(super) fn set_hovered(&self, hovered: bool) {
        self.hovered.set(hovered);
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed.get()
    }

    pub fn set_pressed(self: &Rc<Self>, pressed: bool) {
        if self.pressed.replace(pressed) != pressed {
            self.invalidate();
        }
    }

    pub fn is_focused(&self) -> bool {
        self.focused.get()
    }

    pub(super) fn set_focused(&self, focused: bool) {
        self.focused.set(focused);
    }

    pub fn focus(self: &Rc<Self>) {
        if let Some(window) = self.window() {
            window.focus(Some(self), false);
        }
    }

    pub fn is_rtl(self: &Rc<Self>) -> bool {
        self.ancestors().find_map(|e| e.props.borrow().rtl).unwrap_or(false)
    }

    /// The font for text in it
    pub fn text_style(self: &Rc<Self>) -> TextStyle {
        let (mut font, mut size, mut weight, mut italic) = (None, None, None, None);
        for el in self.ancestors() {
            let props = el.props.borrow();
            font = font.or_else(|| props.font.clone());
            size = size.or(props.font_size);
            weight = weight.or(props.font_weight);
            italic = italic.or(props.italic);
        }
        TextStyle {
            font: font.unwrap_or_else(default_font),
            size: size.unwrap_or(14.0),
            weight: weight.unwrap_or(NORMAL),
            italic: italic.unwrap_or(false),
        }
    }

    // events

    pub fn on_click(&self, handler: impl Fn() + 'static) {
        self.click_handlers.borrow_mut().push(Rc::new(handler));
    }

    pub fn on_event(&self, handler: impl Fn(&El, &Event) -> bool + 'static) {
        self.event_handlers.borrow_mut().push(Rc::new(handler));
    }

    pub fn click(self: &Rc<Self>) {
        // handlers can change anything, including this list
        let handlers = self.click_handlers.borrow().clone();
        for handler in handlers {
            handler();
        }
    }

    pub fn has_click_handler(&self) -> bool {
        !self.click_handlers.borrow().is_empty()
    }

    /// Returns whether the event has been dealt with
    pub fn dispatch(self: &Rc<Self>, event: &Event) -> bool {
        let handlers = self.event_handlers.borrow().clone();
        handlers.iter().any(|h| h(self, event)) || self.widget.event(self, event)
    }

    pub fn cursor_at(self: &Rc<Self>, at: Point) -> Option<Cursor> {
        self.widget.cursor(self, at).or(self.props.borrow().cursor)
    }

    // layout

    pub fn desired(&self) -> Size {
        self.layout.get().desired
    }

    pub fn size(&self) -> Size {
        self.layout.get().size
    }

    pub fn bounds(&self) -> Rect {
        self.size().at(0.0, 0.0)
    }

    /// Finds out how much space it needs
    pub fn measure(self: &Rc<Self>, available: Size) -> Size {
        let mut layout = self.layout.get();
        if !layout.valid {
            layout.known = [UNKNOWN; 4];
        } else if let Some(known) = layout.known.iter().find(|k| k.0 == available) {
            (layout.desired, layout.natural) = (known.1, known.2);
            self.layout.set(layout);
            return layout.desired;
        }

        let (margin, min, max, transform) = {
            let p = self.props.borrow();
            if p.visibility == Visibility::Collapsed {
                layout.valid = true;
                layout.desired = Size::default();
                self.layout.set(layout);
                return Size::default();
            }
            let (min, max) = limits(&p);
            (p.margin, min, max, p.layout_transform)
        };

        let mut space = available.shrink(margin);
        if let Some(m) = &transform {
            space = untransformed(m, space);
        }
        let space = space.min(max).max(min);

        let natural = self.widget.measure(self, space);
        let natural = natural.max(min);
        let natural = size(snap(natural.w), snap(natural.h));

        let mut desired = natural.min(max);
        if let Some(m) = &transform {
            desired = transform_bounds(m, desired.at(0.0, 0.0)).size();
        }
        let desired = desired.grow(margin).min(available);

        // measuring may have looked at this again
        let known = if layout.valid { layout.known } else { [UNKNOWN; 4] };
        layout = self.layout.get();
        layout.known = known;
        layout.valid = true;
        layout.natural = natural;
        layout.desired = size(snap(desired.w), snap(desired.h));
        layout.known[layout.next_known % 4] = (available, layout.desired, natural);
        layout.next_known = (layout.next_known + 1) % 4;
        self.layout.set(layout);
        layout.desired
    }

    /// Gives it its place in the parent
    pub fn arrange(self: &Rc<Self>, slot: Rect) {
        let mut layout = self.layout.get();
        if layout.arranged && layout.slot == slot {
            return;
        }

        let (margin, min, max, transform, mut horizontal, mut vertical, visibility) = {
            let p = self.props.borrow();
            let (min, max) = limits(&p);
            (p.margin, min, max, p.layout_transform, p.horizontal, p.vertical, p.visibility)
        };
        if visibility == Visibility::Collapsed {
            return;
        }
        if !layout.valid {
            self.measure(slot.size());
            layout = self.layout.get();
        }

        let area = slot.shrink(margin);
        let mut space = area.size();
        if let Some(m) = &transform {
            space = untransformed(m, space);
        }

        let natural = layout.natural;
        let mut clipped = false;
        let mut given = space;
        if given.w < natural.w - 0.01 {
            given.w = natural.w;
            clipped = true;
        }
        if given.h < natural.h - 0.01 {
            given.h = natural.h;
            clipped = true;
        }
        if horizontal != Place::Stretch {
            given.w = natural.w;
        }
        if vertical != Place::Stretch {
            given.h = natural.h;
        }
        let limit = natural.max(max);
        given = given.min(limit).max(min);

        let used = self.widget.arrange(self, given);
        let used = size(snap(used.w), snap(used.h));

        let visible = used.min(max);
        clipped |= used.w > visible.w + 0.01 || used.h > visible.h + 0.01;
        let (outer, matrix) = match &transform {
            Some(m) => {
                let bounds = transform_bounds(m, visible.at(0.0, 0.0));
                (bounds.size(), Some(*m * Matrix::translation(-bounds.x, -bounds.y)))
            }
            None => (visible, None),
        };

        // things that are too large start at the beginning
        if horizontal == Place::Stretch && outer.w > area.w + 0.01 {
            horizontal = Place::Start;
        }
        if vertical == Place::Stretch && outer.h > area.h + 0.01 {
            vertical = Place::Start;
        }
        let at = |place: Place, start: f32, space: f32, used: f32| match place {
            Place::Start => start,
            Place::Center | Place::Stretch => start + (space - used) / 2.0,
            Place::End => start + space - used,
        };
        let offset = point(snap(at(horizontal, area.x, area.w, outer.w)), snap(at(vertical, area.y, area.h, outer.h)));

        layout = self.layout.get();
        layout.slot = slot;
        layout.arranged = true;
        layout.offset = offset;
        layout.size = used;
        layout.transform = matrix;
        layout.clip = (clipped && transform.is_none())
            .then(|| rect(area.x - offset.x, area.y - offset.y, area.w, area.h).intersect(visible.at(0.0, 0.0)));
        self.layout.set(layout);
    }

    /// Lays out everything for a certain size
    pub fn update_layout(self: &Rc<Self>, area: Size) {
        // arranging can change sizes, for example when a scroll bar appears
        for _ in 0..4 {
            self.measure(area);
            self.arrange(area.at(0.0, 0.0));
            if self.layout.get().valid && self.layout.get().arranged {
                break;
            }
        }
    }

    pub fn needs_layout(&self) -> bool {
        let layout = self.layout.get();
        !layout.valid || !layout.arranged
    }

    fn flipped(self: &Rc<Self>) -> bool {
        self.props.borrow().rtl.is_some_and(|own| own != self.parent().is_some_and(|p| p.is_rtl()))
    }

    /// Converts positions in it to positions in the parent
    fn matrix(self: &Rc<Self>) -> Matrix {
        let layout = self.layout.get();
        let props = self.props.borrow();
        let mut matrix = if self.flipped() { mirror(layout.size.w) } else { Matrix::identity() };
        if let Some(transform) = &props.render_transform {
            let origin = point(props.transform_origin.x * layout.size.w, props.transform_origin.y * layout.size.h);
            matrix = matrix * Matrix::translation(-origin.x, -origin.y) * *transform * Matrix::translation(origin.x, origin.y);
        }
        if let Some(transform) = layout.transform {
            matrix = matrix * transform;
        }
        matrix * Matrix::translation(layout.offset.x, layout.offset.y)
    }

    pub fn matrix_to_root(self: &Rc<Self>) -> Matrix {
        self.ancestors().fold(Matrix::identity(), |m, e| m * e.matrix())
    }

    /// A position in the window as a position in this
    pub fn from_root(self: &Rc<Self>, p: Point) -> Point {
        invert(&self.matrix_to_root()).map_or(point(-1e6, -1e6), |m| transform(&m, p))
    }

    /// The area it covers in the window
    pub fn root_bounds(self: &Rc<Self>) -> Rect {
        transform_bounds(&self.matrix_to_root(), self.bounds())
    }

    /// The innermost element at a position in the parent
    pub fn hit_test(self: &Rc<Self>, p: Point) -> Option<El> {
        {
            let props = self.props.borrow();
            if props.visibility != Visibility::Visible || !props.hit_testable {
                return None;
            }
        }
        let p = transform(&invert(&self.matrix())?, p);
        if self.layout.get().clip.is_some_and(|c| !c.contains(p)) {
            return None;
        }

        if self.widget.clip(self).is_none_or(|c| c.contains(p)) {
            for child in self.in_drawing_order().iter().rev() {
                if let Some(hit) = child.hit_test(p) {
                    return Some(hit);
                }
            }
        }
        (self.bounds().contains(p) && self.widget.hit(self, p)).then(|| self.clone())
    }

    fn in_drawing_order(&self) -> Rc<Vec<El>> {
        let children = self.children();
        if children.iter().all(|c| c.props.borrow().z == 0) {
            return children;
        }
        let mut sorted = (*children).clone();
        sorted.sort_by_key(|c| c.props.borrow().z);
        Rc::new(sorted)
    }

    // drawing

    pub fn draw(self: &Rc<Self>, canvas: &mut Canvas) {
        let layout = self.layout.get();
        let (opacity, mask, effect) = {
            let p = self.props.borrow();
            if p.visibility != Visibility::Visible || p.opacity <= 0.0 {
                return;
            }
            (p.opacity, p.opacity_mask.clone(), p.effect)
        };

        let saved = canvas.save();
        let mut matrix = self.matrix();
        let mut opacity = opacity;
        let motion = self.motion.borrow().clone();
        if let Some(motion) = motion {
            let (transform, fade) = motion(canvas, layout.size);
            matrix = transform * matrix;
            opacity *= fade;
        }
        canvas.apply(&matrix);
        if self.flipped() {
            canvas.mirrored = !canvas.mirrored;
        }

        // shadows and such may reach over the edge
        if opacity > 0.0 && canvas.is_visible(self.bounds().inflate(40.0)) {
            match effect {
                Some(effect) => canvas.with_effect(effect, |c| self.draw_layers(c, opacity, mask, &layout)),
                None => self.draw_layers(canvas, opacity, mask, &layout),
            }
        }
        canvas.restore(saved);
    }

    fn draw_layers(self: &Rc<Self>, canvas: &mut Canvas, opacity: f32, mask: Option<Brush>, layout: &Layout) {
        let layer = opacity < 1.0 || mask.is_some();
        if layer {
            canvas.push_layer(opacity, mask.as_ref().map(|m| (m, self.bounds())), None);
        }
        if let Some(clip) = layout.clip {
            canvas.push_clip(clip);
        }

        if let Some(foreground) = &self.props.borrow().foreground {
            canvas.foreground = foreground.clone();
        }
        self.widget.render(self, canvas);
        let clip = self.widget.clip(self);
        if let Some(clip) = clip {
            canvas.push_clip(clip);
        }
        for child in self.in_drawing_order().iter() {
            child.draw(canvas);
        }
        if clip.is_some() {
            canvas.pop_clip();
        }
        self.widget.render_over(self, canvas);

        if self.focused.get() && self.widget.focus_frame() && self.window().is_some_and(|w| w.shows_focus()) {
            canvas.border(self.bounds(), 1.0, 4.0, super::theme::Res::KeyboardFocusBorderColor);
        }

        if layout.clip.is_some() {
            canvas.pop_clip();
        }
        if layer {
            canvas.pop_layer();
        }
    }
}

fn limits(p: &Props) -> (Size, Size) {
    let limit = |fixed: Option<f32>, min: f32, max: f32| {
        let max_size = fixed.unwrap_or(f32::INFINITY).min(max).max(min);
        let min_size = fixed.unwrap_or(0.0).min(max).max(min);
        (min_size, max_size)
    };
    let (min_w, max_w) = limit(p.width, p.min.w, p.max.w);
    let (min_h, max_h) = limit(p.height, p.min.h, p.max.h);
    (size(min_w, min_h), size(max_w, max_h))
}

/// The space that is left for something that is transformed afterwards
fn untransformed(m: &Matrix, space: Size) -> Size {
    let divide = |a: f32, b: f32| if b.abs() < 1e-6 { f32::INFINITY } else { a / b.abs() };
    if m.M12.abs() < 1e-6 && m.M21.abs() < 1e-6 {
        size(divide(space.w, m.M11), divide(space.h, m.M22))
    } else if m.M11.abs() < 1e-6 && m.M22.abs() < 1e-6 {
        size(divide(space.h, m.M12), divide(space.w, m.M21))
    } else {
        space
    }
}

/// Things that contain an element, so that it can be described the same way
pub trait AsEl {
    fn el(&self) -> &El;
}

impl AsEl for El {
    fn el(&self) -> &El {
        self
    }
}

impl<T: AsEl> AsEl for &T {
    fn el(&self) -> &El {
        (*self).el()
    }
}

/// Describes an element where it is created
pub trait Build: AsEl + Sized {
    fn with(self, change: impl FnOnce(&mut Props)) -> Self {
        change(&mut self.el().props.borrow_mut());
        self
    }

    fn margin(self, margin: impl Into<Thickness>) -> Self {
        self.with(|p| p.margin = margin.into())
    }

    fn width(self, width: impl Num) -> Self {
        self.with(|p| p.width = Some(width.f()))
    }

    fn height(self, height: impl Num) -> Self {
        self.with(|p| p.height = Some(height.f()))
    }

    fn min_width(self, width: impl Num) -> Self {
        self.with(|p| p.min.w = width.f())
    }

    fn min_height(self, height: impl Num) -> Self {
        self.with(|p| p.min.h = height.f())
    }

    fn max_width(self, width: impl Num) -> Self {
        self.with(|p| p.max.w = width.f())
    }

    fn max_height(self, height: impl Num) -> Self {
        self.with(|p| p.max.h = height.f())
    }

    fn horizontal(self, place: Place) -> Self {
        self.with(|p| p.horizontal = place)
    }

    fn vertical(self, place: Place) -> Self {
        self.with(|p| p.vertical = place)
    }

    fn centered(self) -> Self {
        self.with(|p| (p.horizontal, p.vertical) = (Place::Center, Place::Center))
    }

    fn row(self, row: usize) -> Self {
        self.with(|p| p.row = row)
    }

    fn column(self, column: usize) -> Self {
        self.with(|p| p.column = column)
    }

    fn row_span(self, span: usize) -> Self {
        self.with(|p| p.row_span = span)
    }

    fn column_span(self, span: usize) -> Self {
        self.with(|p| p.column_span = span)
    }

    fn above(self, z: i32) -> Self {
        self.with(|p| p.z = z)
    }

    fn opacity(self, opacity: f32) -> Self {
        self.with(|p| p.opacity = opacity)
    }

    fn visible(self, visible: bool) -> Self {
        self.with(|p| p.visibility = if visible { Visibility::Visible } else { Visibility::Collapsed })
    }

    fn enabled(self, enabled: bool) -> Self {
        self.with(|p| p.enabled = enabled)
    }

    fn foreground(self, brush: impl Into<Brush>) -> Self {
        self.with(|p| p.foreground = Some(brush.into()))
    }

    fn font_size(self, size: impl Num) -> Self {
        self.with(|p| p.font_size = Some(size.f()))
    }

    fn weight(self, weight: u16) -> Self {
        self.with(|p| p.font_weight = Some(weight))
    }

    fn font(self, font: Font) -> Self {
        self.with(|p| p.font = Some(font))
    }

    fn tooltip(self, text: impl Into<String>) -> Self {
        self.with(|p| p.tooltip = Some(text.into()))
    }

    fn left_to_right(self) -> Self {
        self.with(|p| p.rtl = Some(false))
    }

    fn child(self, child: impl AsEl) -> Self {
        self.el().add(child.el());
        self
    }

    fn child_if(self, child: Option<impl AsEl>) -> Self {
        if let Some(child) = child {
            self.el().add(child.el());
        }
        self
    }

    fn clicked(self, handler: impl Fn() + 'static) -> Self {
        self.el().on_click(handler);
        self
    }
}

impl<T: AsEl + Sized> Build for T {}

#[cfg(test)]
mod tests {
    /// Everything is blurry on scaled displays if this gets lost
    #[test]
    fn app_scales_itself() {
        let manifest = roxmltree::Document::parse(include_str!("../../assets/app.manifest")).unwrap();
        let aware = manifest.descendants().find(|n| n.tag_name().name() == "dpiAware");
        assert_eq!(aware.and_then(|n| n.text()), Some("true"));
    }
}
