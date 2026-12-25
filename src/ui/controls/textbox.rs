//! Fields for text.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use windows::Win32::UI::Input::KeyboardAndMouse::*;

use super::{
    basic::*,
    menu::{Entry, MenuItem, open_context_menu},
    scroll,
    textmodel::TextModel,
};
use crate::{
    ui::{
        element::*,
        geometry::*,
        gfx::{Brush, Canvas},
        text::{LayoutOptions, Symbol, TextLayout, TextStyle, Wrap, line_height},
        theme::Res,
    },
    util,
};

const BLINK: Duration = Duration::from_millis(530);

type ChangeHandler = Rc<dyn Fn(&str)>;

/// The text itself, without anything around it
pub struct TextArea {
    pub(super) model: RefCell<TextModel>,
    multiline: Cell<bool>,
    accepts_tab: Cell<bool>,
    read_only: Cell<bool>,
    placeholder: RefCell<String>,
    /// How far a single line is scrolled
    offset: Cell<f32>,
    /// Position the arrow keys try to keep when they change the line
    column: Cell<Option<f32>>,
    activity: Cell<Instant>,
    line_height: Cell<Option<f32>>,
    #[allow(clippy::type_complexity)]
    layout: RefCell<Option<((u64, u32, TextStyle, bool), TextLayout)>>,
    changed: RefCell<Vec<ChangeHandler>>,
    /// Lines are only as long as they are written, and are coloured
    pub(super) code: RefCell<Option<Rc<dyn CodeStyle>>>,
}

/// What makes a field an editor for code
pub trait CodeStyle {
    /// Sees keys before the field does
    fn key(&self, el: &El, key: Key, modifiers: Modifiers) -> bool;
    fn typed(&self, el: &El, letter: char);
    /// The caret has moved or the text has changed
    fn moved(&self, el: &El);
    /// A click with Ctrl. Returns whether it did something.
    fn follow(&self, position: usize) -> bool;
    /// Sets the colours of the parts
    fn paint(&self, area: &TextArea, layout: &TextLayout, canvas: &Canvas);
}

/// Whether the caret is visible at this moment of its blinking, and until when
pub fn blink(canvas: &Canvas, activity: Instant) -> bool {
    if canvas.settled {
        return true;
    }
    let elapsed = canvas.now.saturating_duration_since(activity).as_millis();
    let phase = elapsed / BLINK.as_millis();
    canvas.wake_in(Duration::from_millis((BLINK.as_millis() - elapsed % BLINK.as_millis()) as u64));
    phase % 2 == 0
}

impl TextArea {
    pub(super) fn layout(&self, el: &El, width: f32) -> TextLayout {
        let is_code = self.code.borrow().is_some();
        let width = if is_code { f32::INFINITY } else { width };
        let model = self.model.borrow();
        let key = (model.version, width.to_bits(), el.text_style(), el.is_rtl());
        if let Some((old, layout)) = &*self.layout.borrow()
            && *old == key
        {
            return layout.clone();
        }
        let options = LayoutOptions {
            wrap: if self.multiline.get() && !is_code { Wrap::Word } else { Wrap::None },
            right_to_left: key.3,
            line_height: self.line_height.get(),
            ..Default::default()
        };
        let mut layout =
            TextLayout::new(&model.text(), &key.2, if self.multiline.get() { width } else { f32::INFINITY }, options, &[]);
        if !self.multiline.get() {
            let needed = layout.size.w + 1.0;
            layout.set_width(needed.max(width));
        }
        if is_code {
            layout.set_tab_width(4.0 * crate::ui::text::measure("x", &key.2));
        }
        *self.layout.borrow_mut() = Some((key, layout.clone()));
        layout
    }

    /// From coordinates of the element to those of the text
    fn to_text(&self, el: &El, p: Point) -> Point {
        let x = if el.is_rtl() { el.size().w - p.x } else { p.x };
        point(x + self.offset.get(), p.y)
    }

    /// From coordinates of the text to those of the element
    pub(super) fn from_text(&self, el: &El, r: Rect) -> Rect {
        let r = rect(r.x - self.offset.get(), r.y, r.w, r.h);
        if el.is_rtl() { r.mirrored(el.size().w) } else { r }
    }

    pub(super) fn caret_rect(&self, el: &El) -> Rect {
        let layout = self.layout(el, el.size().w);
        let (at, height) = layout.caret(self.model.borrow().caret as u32);
        rect(at.x, at.y, 1.0, if height > 0.0 { height } else { line_height(&el.text_style()) })
    }

    /// To be called after the caret has moved or the text has changed
    pub(super) fn moved(&self, el: &El) {
        self.activity.set(Instant::now());
        let Some(window) = el.window() else {
            el.invalidate_layout();
            return;
        };
        window.root.update_layout(window.root.size());

        let caret = self.caret_rect(el);
        if self.multiline.get() {
            scroll::bring_area_into_view(el, self.from_text(el, caret));
        } else {
            let width = el.size().w;
            let full = self.layout(el, width).size.w + 1.0;
            let mut offset = self.offset.get();
            offset = offset.max(caret.right() - width).min(caret.x);
            self.offset.set(offset.min((full - width).max(0.0)).max(0.0));
        }
        let at = self.from_text(el, self.caret_rect(el));
        window.set_text_position(transform(&el.matrix_to_root(), at.origin()));
        el.invalidate();
        let code = self.code.borrow().clone();
        if let Some(code) = code {
            code.moved(el);
        }
    }

    pub(super) fn edited(&self, el: &El, action: impl FnOnce(&mut TextModel)) {
        if self.read_only.get() {
            return;
        }
        let before = self.model.borrow().version;
        action(&mut self.model.borrow_mut());
        self.column.set(None);
        let changed = self.model.borrow().version != before;
        if changed {
            el.invalidate_layout();
        }
        self.moved(el);
        if changed {
            let text = self.model.borrow().text();
            let handlers = self.changed.borrow().clone();
            for handler in handlers {
                handler(&text);
            }
        }
    }

    fn navigate(&self, el: &El, extend: bool, target: impl FnOnce(&TextModel) -> usize) {
        let position = target(&self.model.borrow());
        self.model.borrow_mut().move_to(position, extend);
        self.column.set(None);
        self.moved(el);
    }

    /// Moves the caret by lines
    fn move_vertically(&self, el: &El, distance: f32, extend: bool) {
        let layout = self.layout(el, el.size().w);
        let caret = self.caret_rect(el);
        let x = self.column.get().unwrap_or(caret.x);
        let y = caret.y + caret.h / 2.0 + distance;
        let position = if y < 0.0 {
            0
        } else if y > layout.size.h {
            self.model.borrow().len()
        } else {
            layout.hit(point(x, y)).0 as usize
        };
        self.model.borrow_mut().move_to(position, extend);
        self.column.set(Some(x));
        self.moved(el);
    }

    fn copy(&self) {
        let selected = self.model.borrow().selected_text();
        if !selected.is_empty()
            && let Err(e) = util::set_clipboard_text(&selected.replace('\n', "\r\n"))
        {
            crate::logger::write_exception("TextBox::Copy", &e);
        }
    }

    fn cut(&self, el: &El) {
        if self.model.borrow().has_selection() {
            self.copy();
            self.edited(el, |m| m.insert(""));
        }
    }

    fn paste(&self, el: &El) {
        if let Some(mut text) = util::clipboard_text() {
            if !self.multiline.get() {
                // only the first line fits
                text = text.lines().next().unwrap_or_default().to_owned();
            }
            self.edited(el, |m| m.insert(&text));
        }
    }

    fn context_menu(&self, el: &El, at: Point) {
        let action = |run: fn(&TextArea, &El)| {
            let el = el.clone();
            move || run(el.widget(), &el)
        };
        let (selected, editable) = (self.model.borrow().has_selection(), !self.read_only.get());
        let entries = vec![
            Entry::Item(MenuItem::new("Copy", action(|t, _| t.copy())).gesture("Ctrl+C").enabled(selected)),
            Entry::Item(MenuItem::new("Cut", action(|t, el| t.cut(el))).gesture("Ctrl+X").enabled(selected && editable)),
            Entry::Item(MenuItem::new("Paste", action(|t, el| t.paste(el))).gesture("Ctrl+V").enabled(editable)),
        ];
        open_context_menu(el, at, entries);
    }

    fn key(&self, el: &El, key: Key, m: Modifiers) -> bool {
        if m.alt {
            return false;
        }
        let page = 10.0 * line_height(&el.text_style());
        match key {
            VK_LEFT | VK_RIGHT => {
                // to the left is backwards, unless the text runs the other way
                let back = (key == VK_LEFT) != el.is_rtl();
                self.navigate(el, m.shift, |t| match (back, m.ctrl) {
                    _ if t.has_selection() && !m.shift && !m.ctrl => {
                        if back { t.selection().start } else { t.selection().end }
                    }
                    (true, true) => t.previous_word(t.caret),
                    (true, false) => t.previous(t.caret),
                    (false, true) => t.next_word(t.caret),
                    (false, false) => t.next(t.caret),
                });
            }
            VK_HOME => self.navigate(el, m.shift, |t| if m.ctrl { 0 } else { t.line_start(t.caret) }),
            VK_END => self.navigate(el, m.shift, |t| if m.ctrl { t.len() } else { t.line_end(t.caret) }),
            VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT if self.multiline.get() => {
                let distance = match key {
                    VK_UP => -self.caret_rect(el).h,
                    VK_DOWN => self.caret_rect(el).h,
                    VK_PRIOR => -page,
                    _ => page,
                };
                self.move_vertically(el, distance, m.shift);
            }
            VK_BACK => self.edited(el, |t| t.backspace(m.ctrl)),
            VK_DELETE if m.shift => self.cut(el),
            VK_DELETE => self.edited(el, |t| t.delete(m.ctrl)),
            VK_INSERT if m.shift => self.paste(el),
            VK_INSERT if m.ctrl => self.copy(),
            VK_RETURN if self.multiline.get() && !self.read_only.get() => self.edited(el, |t| t.insert("\n")),
            VK_TAB if self.accepts_tab.get() && !m.ctrl && !m.shift => self.edited(el, |t| t.type_text("\t")),
            _ if m.ctrl => match key {
                VK_A => {
                    let len = self.model.borrow().len();
                    self.model.borrow_mut().select(0..len);
                    el.invalidate();
                }
                VK_C => self.copy(),
                VK_X => self.cut(el),
                VK_V => self.paste(el),
                VK_Z if m.shift => self.edited(el, |t| _ = t.redo()),
                VK_Z => self.edited(el, |t| _ = t.undo()),
                VK_Y => self.edited(el, |t| _ = t.redo()),
                _ => return false,
            },
            _ => return false,
        }
        true
    }
}

impl Widget for TextArea {
    fn measure(&self, el: &El, available: Size) -> Size {
        let layout = self.layout(el, available.w);
        let height = layout.size.h.max(self.line_height.get().unwrap_or_else(|| line_height(&el.text_style())));
        let width = if self.multiline.get() { layout.size.w } else { layout.size.w + 1.0 };
        size(snap_up(width.min(available.w)), snap_up(height))
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        let area = el.bounds();
        let layout = self.layout(el, area.w);
        let model = self.model.borrow();
        let foreground = canvas.foreground.clone();

        if model.is_empty() && !self.placeholder.borrow().is_empty() {
            let options = LayoutOptions { trim: crate::ui::text::Trim::Character, right_to_left: el.is_rtl(), ..Default::default() };
            let layout = TextLayout::new(&self.placeholder.borrow(), &el.text_style(), area.w, options, &[]);
            let brush = if el.is_enabled() { Res::TextPlaceholderColor } else { Res::TextFillColorDisabled };
            canvas.text(&layout, area, &brush.into());
        }

        canvas.push_clip(rect(-1.0, 0.0, area.w + 2.0, area.h));
        let selection = model.selection();
        if !selection.is_empty() && (el.is_focused() || self.read_only.get()) {
            for r in layout.range_rects(selection.start as u32, selection.len() as u32) {
                // empty lines are shown as selected as well
                let r = rect(r.x, r.y, r.w.max(4.0), r.h);
                canvas.fill(self.from_text(el, r), 0.0, Brush::ResOpacity(Res::SystemAccentColorSecondary, 0.4));
            }
        }
        // the text is always drawn from the left
        let text_area = if canvas.mirrored {
            rect(self.offset.get(), 0.0, area.w, area.h)
        } else {
            rect(-self.offset.get(), 0.0, area.w, area.h)
        };
        if let Some(code) = &*self.code.borrow() {
            code.paint(self, &layout, canvas);
        }
        canvas.text(&layout, text_area, &foreground);

        if el.is_focused() && !self.read_only.get() && blink(canvas, self.activity.get()) {
            drop(model);
            canvas.fill(self.from_text(el, self.caret_rect(el)), 0.0, foreground);
        }
        canvas.pop_clip();
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        match *event {
            Event::MouseDown { at, button: Button::Left, clicks, modifiers } => {
                let position = self.layout(el, el.size().w).hit(self.to_text(el, at)).0 as usize;
                let code = self.code.borrow().clone();
                if modifiers.ctrl && code.is_some_and(|c| c.follow(position)) {
                    return true;
                }
                {
                    let mut model = self.model.borrow_mut();
                    match clicks {
                        1 => model.move_to(position, modifiers.shift),
                        2 => {
                            let word = model.word_at(position);
                            model.select(word);
                        }
                        _ => {
                            let line = model.line_start(position)..model.line_end(position);
                            model.select(line);
                        }
                    }
                }
                self.column.set(None);
                self.moved(el);
                if clicks == 1
                    && let Some(window) = el.window()
                {
                    window.capture(el);
                }
                true
            }
            Event::MouseMove(at) => {
                let dragging = el.window().is_some_and(|w| w.has_capture(el));
                if dragging {
                    let position = self.layout(el, el.size().w).hit(self.to_text(el, at)).0 as usize;
                    self.model.borrow_mut().move_to(position, true);
                    self.moved(el);
                }
                dragging
            }
            Event::MouseUp { at, button } => {
                if button == Button::Right {
                    self.context_menu(el, at);
                } else if let Some(window) = el.window()
                    && window.has_capture(el)
                {
                    window.release_capture();
                }
                true
            }
            Event::KeyDown { key, modifiers } => {
                let code = self.code.borrow().clone();
                code.is_some_and(|c| c.key(el, key, modifiers)) || self.key(el, key, modifiers)
            }
            Event::Char(c) if c >= ' ' && c != '\u{7F}' => {
                self.edited(el, |m| m.type_text(c.encode_utf8(&mut [0; 4])));
                let code = self.code.borrow().clone();
                if let Some(code) = code {
                    code.typed(el, c);
                }
                true
            }
            Event::FocusIn | Event::FocusOut => {
                if let Some(window) = el.window()
                    && matches!(event, Event::FocusIn)
                    && window.shows_focus()
                    && !self.multiline.get()
                {
                    // the keyboard has moved here
                    let len = self.model.borrow().len();
                    self.model.borrow_mut().select(0..len);
                }
                self.activity.set(Instant::now());
                el.invalidate();
                false
            }
            _ => false,
        }
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }

    fn cursor(&self, el: &El, _: Point) -> Option<Cursor> {
        el.is_enabled().then_some(Cursor::Text)
    }

    fn focus_frame(&self) -> bool {
        false
    }
}

/// The frame around the text
struct TextFrame {
    area: El,
    /// Multiple lines without a coloured line below
    plain: bool,
}

impl Widget for TextFrame {
    fn measure(&self, el: &El, available: Size) -> Size {
        let inset = Thickness::from((1, 1, 1, 0));
        measure_children(el, available.shrink(inset)).grow(inset)
    }

    fn arrange(&self, el: &El, size: Size) -> Size {
        let area = size.at(0.0, 0.0).shrink(Thickness::from((1, 1, 1, 0)));
        for child in el.children().iter() {
            child.measure(area.size());
            child.arrange(area);
        }
        size
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        let (enabled, focused) = (el.is_enabled(), self.area.is_focused());
        let bounds = el.bounds();
        let background = match (enabled, focused, el.is_hovered()) {
            (false, ..) => Res::ControlFillColorDisabled,
            (_, true, _) => Res::ControlFillColorInputActive,
            (_, _, true) => Res::ControlFillColorSecondary,
            _ => Res::ControlFillColorDefault,
        };
        canvas.fill(bounds, 4.0, background);
        let line = if enabled { Brush::Elevation } else { Res::ControlStrokeColorDefault.into() };
        canvas.border_brush(bounds, if self.plain { 1.into() } else { (1, 1, 1, 0).into() }, 4.into(), &line);
        if !self.plain || focused {
            let (width, line) = match (enabled, focused) {
                (false, _) => (1, Res::ControlStrokeColorDefault),
                (_, true) => (2, Res::SystemAccentColorSecondary),
                _ => (1, Res::ControlStrongStrokeColorDefault),
            };
            canvas.border(bounds, (0, 0, 0, width), 4.0, line);
        }
        canvas.foreground = if enabled { Res::TextFillColorPrimary } else { Res::TextFillColorDisabled }.into();
    }

    fn event(&self, _: &El, event: &Event) -> bool {
        // clicks next to the text
        if let Event::MouseDown { button: Button::Left, .. } = event {
            self.area.focus();
            return true;
        }
        false
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }
}

#[derive(Clone)]
pub struct TextBox {
    pub el: El,
    pub area: El,
}

impl AsEl for TextBox {
    fn el(&self) -> &El {
        &self.el
    }
}

pub(super) fn area(text: &str, multiline: bool) -> El {
    Element::new(TextArea {
        model: RefCell::new(TextModel::new(text)),
        multiline: Cell::new(multiline),
        accepts_tab: Cell::new(false),
        read_only: Cell::new(false),
        placeholder: RefCell::default(),
        offset: Cell::new(0.0),
        column: Cell::new(None),
        activity: Cell::new(Instant::now()),
        line_height: Cell::new(None),
        layout: RefCell::default(),
        changed: RefCell::default(),
        code: RefCell::default(),
    })
    .with(|p| p.focusable = true)
}

/// A field for one line
pub fn text_box(text: &str) -> TextBox {
    field(text, None, false)
}

/// A field with a button that empties it
pub fn clearable_text_box(text: &str) -> TextBox {
    field(text, None, true)
}

pub fn search_box(icon: Symbol) -> TextBox {
    field("", Some(icon), true)
}

fn field(content: &str, icon: Option<Symbol>, clearable: bool) -> TextBox {
    let area = area(content, false);
    let left = icon.map(|i| symbol(i, 14).margin((10, 8, 0, 0)).vertical(Place::Start));
    let parts = grid(&[AUTO, STAR, AUTO], &[])
        .child_if(left)
        .child(panel().margin((10, 8, 10, 7)).child(area.clone().vertical(Place::Center)).column(1));

    if clearable {
        let look = |s: State| Look {
            background: Some(if s.hovered { Res::ControlFillColorSecondary } else { Res::ControlFillColorTransparent }.into()),
            border: None,
            foreground: Some(Res::TextFillColorTertiary.into()),
        };
        let clear = boxed(0, 4, look)
            .width(24)
            .height(24)
            .margin((0, 5, 4, 0))
            .vertical(Place::Start)
            .column(2)
            .with(|p| p.cursor = Some(Cursor::Arrow))
            .child(symbol(Symbol::DISMISS24, 14).centered());
        clear.widget::<Boxed>().clickable.set(true);
        clear.widget::<Boxed>().thickness.set(Thickness::default());
        let target = Rc::downgrade(&area);
        clear.on_click(move || {
            if let Some(area) = target.upgrade() {
                area.widget::<TextArea>().edited(&area, |m| {
                    let all = 0..m.len();
                    m.replace(all, "");
                });
            }
        });
        clear.set_visible(false);

        // it is only there while something is written
        let button = Rc::downgrade(&clear);
        let update = move |area: &El, focused: bool| {
            if let Some(button) = button.upgrade() {
                button.set_visible(focused && !area.widget::<TextArea>().model.borrow().is_empty());
            }
        };
        let after = update.clone();
        area.on_event(move |el, event| {
            match event {
                Event::FocusIn => update(el, true),
                Event::FocusOut => update(el, false),
                _ => {}
            }
            false
        });
        let target = Rc::downgrade(&area);
        area.widget::<TextArea>().changed.borrow_mut().push(Rc::new(move |_| {
            if let Some(area) = target.upgrade() {
                after(&area, area.is_focused());
            }
        }));
        parts.add(&clear);
    }

    let el = Element::new(TextFrame { area: area.clone(), plain: false }).child(parts).min_height(24).vertical(Place::Center);
    TextBox { el, area }
}

/// A field for several lines, which scrolls when it is full
pub fn multiline_text_box(text: &str) -> TextBox {
    let area = area(text, true);
    let content = scroll::scroll_beside(panel().margin((10, 8, 10, 7)).child(&area));
    let el = Element::new(TextFrame { area: area.clone(), plain: false }).child(content).vertical(Place::Center);
    TextBox { el, area }
}

/// Text that can only be selected and copied
pub fn read_only_text(text: &str, padding: impl Into<Thickness>) -> TextBox {
    let area = area(text, true);
    area.widget::<TextArea>().read_only.set(true);
    let content = scroll::scroll_beside(panel().margin(padding).child(&area));
    let el = Element::new(TextFrame { area: area.clone(), plain: false }).child(content);
    TextBox { el, area }
}

impl TextBox {
    fn widget(&self) -> &TextArea {
        self.area.widget()
    }

    pub fn text(&self) -> String {
        self.widget().model.borrow().text()
    }

    /// Does not tell the handlers
    pub fn set_text(&self, text: &str) {
        if self.text() != text {
            self.widget().model.borrow_mut().set_text(text);
            self.widget().offset.set(0.0);
            self.area.invalidate_layout();
        }
    }

    /// Like `set_text`, but as if the user did it
    #[cfg(test)]
    pub fn type_text(&self, text: &str) {
        self.set_text(text);
        for handler in self.widget().changed.borrow().clone() {
            handler(text);
        }
    }

    pub fn placeholder(self, text: impl Into<String>) -> Self {
        *self.widget().placeholder.borrow_mut() = text.into();
        self
    }

    pub fn accepts_tab(self) -> Self {
        self.widget().accepts_tab.set(true);
        self
    }

    pub fn line_height(self, height: f32) -> Self {
        self.widget().line_height.set(Some(height));
        self
    }

    /// Called when the user changes the text
    pub fn changed(self, handler: impl Fn(&str) + 'static) -> Self {
        self.widget().changed.borrow_mut().push(Rc::new(handler));
        self
    }

    pub fn select_all(&self) {
        let mut model = self.widget().model.borrow_mut();
        let all = 0..model.len();
        model.select(all);
    }

    pub fn focus(&self) {
        self.area.focus();
    }
}
