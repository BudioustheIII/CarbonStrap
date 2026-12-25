//! A table with two columns whose cells can be edited.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

use windows::Win32::UI::Input::KeyboardAndMouse::*;

use super::{
    basic::*,
    scroll::{bring_area_into_view, scroll},
    textbox::{TextBox, text_box},
};
use crate::{
    i18n, logger,
    ui::{
        element::*,
        geometry::*,
        gfx::{Brush, Canvas},
        platform,
        text::{LayoutOptions, MEDIUM, NORMAL, Symbol, TextLayout, Trim, default_font},
        theme::Res,
    },
    util,
};

pub type Row = [String; 2];

/// Height of a line including the thin line below it
const ROW: f32 = 33.0;
const PADDING: f32 = 6.0;
const MAX_NAME: f32 = 520.0;

/// Decides whether a new text is accepted: row, column, text
type EditHandler = Rc<dyn Fn(&Row, usize, &str) -> bool>;

struct Editor {
    row: usize,
    column: usize,
    field: TextBox,
}

struct Body {
    rows: RefCell<Vec<Row>>,
    /// Counts replacements of the rows
    version: Cell<u32>,
    selected: RefCell<BTreeSet<usize>>,
    /// Where a selection of several rows starts
    anchor: Cell<usize>,
    current: Cell<(usize, usize)>,
    name_width: Cell<f32>,
    /// Column, and whether it is ascending
    order: Cell<Option<(usize, bool)>>,
    editor: RefCell<Option<Editor>>,
    committing: Cell<bool>,
    on_edit: RefCell<Option<EditHandler>>,
    on_selection: RefCell<Option<Rc<dyn Fn()>>>,
}

impl Body {
    fn count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn cell(&self, row: usize, column: usize, width: f32) -> Rect {
        let name = self.name_width.get().min(width);
        let (x, w) = if column == 0 { (0.0, name) } else { (name, width - name) };
        rect(x, row as f32 * ROW, w, ROW - 1.0)
    }

    fn position(&self, at: Point) -> Option<(usize, usize)> {
        let row = (at.y / ROW) as usize;
        (at.y >= 0.0 && row < self.count()).then(|| (row, usize::from(at.x >= self.name_width.get())))
    }

    fn selection_changed(&self, el: &El) {
        el.invalidate();
        let handler = self.on_selection.borrow().clone();
        if let Some(handler) = handler {
            handler();
        }
    }

    fn select_range(&self, el: &El, from: usize, to: usize) {
        *self.selected.borrow_mut() = (from.min(to)..=from.max(to)).collect();
        self.selection_changed(el);
    }

    fn show(&self, el: &El, row: usize) {
        if let Some(window) = el.window() {
            window.root.update_layout(window.root.size());
            bring_area_into_view(el, rect(0.0, row as f32 * ROW, 1.0, ROW));
        }
    }

    /// Moves to a cell with the keyboard
    fn go(&self, el: &El, row: usize, column: usize, extend: bool) {
        let count = self.count();
        if count == 0 {
            return;
        }
        let row = row.min(count - 1);
        self.current.set((row, column));
        if !extend {
            self.anchor.set(row);
        }
        self.select_range(el, self.anchor.get().min(count - 1), row);
        self.show(el, row);
    }

    fn edit(&self, el: &El, row: usize, column: usize, start: Option<char>) {
        if self.editor.borrow().is_some() || self.on_edit.borrow().is_none() {
            return;
        }
        let Some(old) = self.rows.borrow().get(row).map(|r| r[column].clone()) else { return };
        let field = text_box(&old);
        if let Some(parent) = field.area.parent() {
            parent.set(|p| p.margin = (PADDING - 1.0, 6.0, PADDING - 1.0, 5.0).into());
        }
        let field = field.with(|p| p.vertical = Place::Stretch);
        let grid = Rc::downgrade(el);
        field.area.on_event(move |_, event| {
            if let (Event::FocusOut, Some(grid)) = (event, grid.upgrade()) {
                platform::defer(move || {
                    let body = grid.widget::<Body>();
                    if body.editor.borrow().as_ref().is_some_and(|e| !e.field.area.is_focused()) {
                        body.commit(&grid);
                    }
                });
            }
            false
        });
        el.add(&field.el);
        *self.editor.borrow_mut() = Some(Editor { row, column, field: field.clone() });
        el.invalidate_layout();
        self.show(el, row);
        field.focus();
        field.select_all();
        if let Some(character) = start {
            field.area.dispatch(&Event::Char(character));
        }
    }

    fn close_editor(&self, el: &El, keep_focus: bool) {
        let editor = self.editor.borrow_mut().take();
        if let Some(editor) = editor {
            el.remove(&editor.field.el);
            if keep_focus {
                el.focus();
            }
            el.invalidate_layout();
        }
    }

    /// Takes over what was written. False if it is not acceptable, in which case the editor stays open.
    fn commit(&self, el: &El) -> bool {
        if self.committing.get() {
            return false;
        }
        let Some((row, column, field)) = self.editor.borrow().as_ref().map(|e| (e.row, e.column, e.field.clone())) else {
            return true;
        };
        let had_focus = field.area.is_focused();
        let new = field.text();
        let Some(old) = self.rows.borrow().get(row).cloned() else {
            self.close_editor(el, had_focus);
            return true;
        };
        if new == old[column] {
            self.close_editor(el, had_focus);
            return true;
        }

        // the handler may show a message or replace the rows
        let (handler, version) = (self.on_edit.borrow().clone(), self.version.get());
        self.committing.set(true);
        let accepted = handler.is_some_and(|h| h(&old, column, &new));
        self.committing.set(false);
        if !accepted {
            field.set_text(&old[column]);
            field.focus();
            field.select_all();
            return false;
        }
        if self.version.get() == version {
            if let Some(row) = self.rows.borrow_mut().get_mut(row) {
                row[column] = new;
            }
        }
        self.close_editor(el, had_focus);
        true
    }

    fn copy(&self) {
        let rows = self.rows.borrow();
        let lines: Vec<String> = self.selected.borrow().iter().filter_map(|i| rows.get(*i)).map(|r| r.join("\t")).collect();
        if !lines.is_empty()
            && let Err(e) = util::set_clipboard_text(&(lines.join("\r\n") + "\r\n"))
        {
            logger::write_exception("DataGrid::Copy", &e);
        }
    }

    fn sort(&self) {
        let Some((column, ascending)) = self.order.get() else { return };
        self.rows.borrow_mut().sort_by(|a, b| {
            let order = i18n::compare(&a[column], &b[column]);
            if ascending { order } else { order.reverse() }
        });
    }

    fn key(&self, el: &El, key: Key, m: Modifiers) -> bool {
        let (row, column) = self.current.get();
        let page = (el.parent().map_or(300.0, |p| p.size().h) / ROW) as usize;
        if self.editor.borrow().is_some() {
            let target = match key {
                VK_ESCAPE => {
                    self.close_editor(el, true);
                    return true;
                }
                VK_RETURN | VK_DOWN => (row + 1, column),
                VK_UP => (row.saturating_sub(1), column),
                VK_TAB if m.shift => (row, 0),
                VK_TAB => (row, 1),
                _ => return false,
            };
            if self.commit(el) {
                self.go(el, target.0, target.1, false);
            }
            return true;
        }
        match key {
            VK_UP => self.go(el, row.saturating_sub(1), column, m.shift),
            VK_DOWN | VK_RETURN => self.go(el, row + 1, column, m.shift),
            VK_PRIOR => self.go(el, row.saturating_sub(page), column, m.shift),
            VK_NEXT => self.go(el, row + page, column, m.shift),
            VK_HOME if m.ctrl => self.go(el, 0, column, m.shift),
            VK_END if m.ctrl => self.go(el, usize::MAX, column, m.shift),
            VK_LEFT | VK_HOME => self.go(el, row, 0, m.shift),
            VK_RIGHT | VK_END => self.go(el, row, 1, m.shift),
            VK_F2 => self.edit(el, row, column, None),
            VK_A if m.ctrl && self.count() > 0 => self.select_range(el, 0, self.count() - 1),
            VK_C if m.ctrl => self.copy(),
            _ => return false,
        }
        true
    }
}

impl Widget for Body {
    fn measure(&self, el: &El, available: Size) -> Size {
        if let Some(editor) = &*self.editor.borrow() {
            editor.field.el.measure(self.cell(editor.row, editor.column, available.w).size());
        }
        let width = if available.w.is_finite() { available.w } else { self.name_width.get() * 2.0 };
        let _ = el;
        size(width, self.count() as f32 * ROW)
    }

    fn arrange(&self, _: &El, area: Size) -> Size {
        if let Some(editor) = &*self.editor.borrow() {
            let cell = self.cell(editor.row, editor.column, area.w);
            editor.field.el.measure(cell.size());
            editor.field.el.arrange(cell);
        }
        area
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        let width = el.size().w;
        let (rows, selected, style) = (self.rows.borrow(), self.selected.borrow(), el.text_style());
        let options = LayoutOptions { trim: Trim::Character, right_to_left: el.is_rtl(), ..Default::default() };
        let normal = canvas.foreground.clone();
        for (index, row) in rows.iter().enumerate() {
            let line = rect(0.0, index as f32 * ROW, width, ROW);
            if !canvas.is_visible(line) {
                continue;
            }
            let is_selected = selected.contains(&index);
            if is_selected {
                canvas.fill(rect(0.0, line.y, width, ROW - 1.0), 0.0, Res::SystemAccentColorSecondary);
            }
            canvas.fill(rect(0.0, line.bottom() - 1.0, width, 1.0), 0.0, Res::DividerStrokeColorDefault);
            let brush: Brush = if is_selected { Res::TextOnAccentFillColorPrimary.into() } else { normal.clone() };
            for (column, content) in row.iter().enumerate() {
                let cell = self.cell(index, column, width).shrink((PADDING, 0.0).into());
                if cell.w <= 0.0 {
                    continue;
                }
                let first = content.lines().next().unwrap_or_default();
                let layout = TextLayout::new(first, &style, cell.w, options, &[]);
                let y = cell.y + ((cell.h - layout.size.h) / 2.0).floor();
                canvas.text(&layout, rect(cell.x, y, cell.w, layout.size.h), &brush);
            }
        }
        let (row, column) = self.current.get();
        if el.is_focused() && row < rows.len() && el.window().is_some_and(|w| w.shows_focus()) {
            canvas.border(self.cell(row, column, width), 1.0, 0.0, Res::KeyboardFocusBorderColor);
        }
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        match *event {
            Event::MouseDown { at, button: Button::Left, modifiers, .. } => {
                let was_focused = el.is_focused() || self.editor.borrow().is_some();
                if !self.commit(el) {
                    return true;
                }
                el.focus();
                let Some((row, column)) = self.position(at) else { return true };
                let again = was_focused && self.current.get() == (row, column) && self.selected.borrow().contains(&row);
                self.current.set((row, column));
                if modifiers.shift {
                    self.select_range(el, self.anchor.get().min(self.count() - 1), row);
                    return true;
                }
                self.anchor.set(row);
                if modifiers.ctrl {
                    let mut selected = self.selected.borrow_mut();
                    if !selected.remove(&row) {
                        selected.insert(row);
                    }
                    drop(selected);
                    self.selection_changed(el);
                    return true;
                }
                self.select_range(el, row, row);
                if again {
                    self.edit(el, row, column, None);
                } else if let Some(window) = el.window() {
                    window.capture(el);
                }
                true
            }
            // dragging selects as well
            Event::MouseMove(at) if el.window().is_some_and(|w| w.has_capture(el)) => {
                let row = ((at.y.max(0.0) / ROW) as usize).min(self.count().saturating_sub(1));
                if self.current.get().0 != row && self.count() > 0 {
                    self.go(el, row, self.current.get().1, true);
                }
                true
            }
            Event::MouseUp { button: Button::Left, .. } => {
                if let Some(window) = el.window()
                    && window.has_capture(el)
                {
                    window.release_capture();
                }
                true
            }
            Event::KeyDown { key, modifiers } if !modifiers.alt => self.key(el, key, modifiers),
            Event::Char(c) if c >= ' ' && c != '\u{7F}' && self.editor.borrow().is_none() => {
                let (row, column) = self.current.get();
                self.edit(el, row, column, Some(c));
                true
            }
            Event::FocusIn | Event::FocusOut => {
                el.invalidate();
                false
            }
            _ => false,
        }
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }

    fn focus_frame(&self) -> bool {
        false
    }
}

#[derive(Clone)]
pub struct DataGrid {
    pub el: El,
    header: El,
    body: El,
    arrows: Rc<[El; 2]>,
}

impl AsEl for DataGrid {
    fn el(&self) -> &El {
        &self.el
    }
}

pub fn data_grid(headers: [String; 2]) -> DataGrid {
    let body = Element::new(Body {
        rows: RefCell::default(),
        version: Cell::new(0),
        selected: RefCell::default(),
        anchor: Cell::new(0),
        current: Cell::new((0, 0)),
        name_width: Cell::new(text_width(&headers[0], 14.0, NORMAL, default_font()) + 40.0),
        order: Cell::new(None),
        editor: RefCell::default(),
        committing: Cell::new(false),
        on_edit: RefCell::default(),
        on_selection: RefCell::default(),
    })
    .with(|p| p.focusable = true);

    let arrows = Rc::new([(); 2].map(|()| symbol(Symbol::CHEVRON_UP24, 10).margin((8, 0, 0, 0)).vertical(Place::Center).visible(false).el().clone()));
    let header = grid(&[AUTO, STAR], &[]);
    let table = DataGrid {
        el: grid(&[STAR], &[AUTO, STAR]).child(&header).child(scroll(&body).row(1)),
        header,
        body,
        arrows,
    };
    for (column, title) in headers.into_iter().enumerate() {
        let look = |s: State| Look {
            background: Some(if s.hovered { Res::ControlFillColorSecondary } else { Res::ControlFillColorTertiary }.into()),
            border: Some(Brush::Elevation),
            foreground: None,
        };
        let content = row().vertical(Place::Center).child(text(title).weight(MEDIUM)).child(&table.arrows[column]);
        let cell = boxed((8, 0), 0, look).height(32).column(column).child(content);
        cell.widget::<Boxed>().clickable.set(true);
        let (body, arrows) = (table.body.clone(), table.arrows.clone());
        cell.on_click(move || sort_by(&body, &arrows, column));
        table.header.add(&cell);
    }
    table.fit();
    table
}

fn sort_by(el: &El, arrows: &[El; 2], column: usize) {
    let body = el.widget::<Body>();
    if !body.commit(el) {
        return;
    }
    let ascending = body.order.get().is_none_or(|(c, ascending)| c != column || !ascending);
    body.order.set(Some((column, ascending)));
    for (index, arrow) in arrows.iter().enumerate() {
        arrow.set_visible(index == column);
    }
    Label(arrows[column].clone()).set(&if ascending { Symbol::CHEVRON_UP24 } else { Symbol::CHEVRON_DOWN24 }.character.to_string());

    // the same rows stay selected
    let names: Vec<String> = {
        let rows = body.rows.borrow();
        body.selected.borrow().iter().filter_map(|i| rows.get(*i)).map(|r| r[0].clone()).collect()
    };
    body.sort();
    let selected = body.rows.borrow().iter().enumerate().filter(|(_, r)| names.contains(&r[0])).map(|(i, _)| i).collect();
    *body.selected.borrow_mut() = selected;
    body.selection_changed(el);
}

impl DataGrid {
    fn body(&self) -> &Body {
        self.body.widget()
    }

    /// The first column is as wide as its longest text
    fn fit(&self) {
        let body = self.body();
        let longest = body.rows.borrow().iter().map(|r| text_width(&r[0], 14.0, NORMAL, default_font())).fold(0.0, f32::max);
        let width = (longest.ceil() + 2.0 * PADDING + 2.0).clamp(120.0, MAX_NAME);
        body.name_width.set(width);
        self.header.widget::<Grid>().set_columns(&self.header, vec![Track::Px(width), STAR]);
        self.body.invalidate_layout();
    }

    /// Replaces all rows. Nothing is selected afterwards.
    pub fn set_rows(&self, rows: Vec<Row>) {
        let body = self.body();
        body.close_editor(&self.body, false);
        *body.rows.borrow_mut() = rows;
        body.version.set(body.version.get() + 1);
        body.sort();
        body.selected.borrow_mut().clear();
        body.current.set((0, 0));
        body.anchor.set(0);
        self.fit();
        body.selection_changed(&self.body);
    }

    /// Adds a row at the end, or where it belongs if the user has sorted them
    pub fn add_row(&self, row: Row) {
        let body = self.body();
        body.rows.borrow_mut().push(row);
        body.sort();
        self.fit();
    }

    pub fn remove_selected(&self) -> Vec<Row> {
        let body = self.body();
        body.close_editor(&self.body, false);
        let selected = body.selected.take();
        let mut removed = Vec::new();
        for index in selected.into_iter().rev() {
            removed.push(body.rows.borrow_mut().remove(index));
        }
        body.current.set((0, 0));
        body.anchor.set(0);
        self.fit();
        body.selection_changed(&self.body);
        removed
    }

    pub fn selected(&self) -> Vec<Row> {
        let rows = self.body().rows.borrow();
        self.body().selected.borrow().iter().filter_map(|i| rows.get(*i).cloned()).collect()
    }

    /// Selects the row with a name and scrolls to it. Returns whether it is there.
    pub fn select(&self, name: &str) -> bool {
        let index = self.body().rows.borrow().iter().position(|r| r[0] == name);
        if let Some(index) = index {
            self.body().go(&self.body, index, 0, false);
        }
        index.is_some()
    }

    pub fn on_edit(&self, handler: impl Fn(&Row, usize, &str) -> bool + 'static) {
        *self.body().on_edit.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn on_selection(&self, handler: impl Fn() + 'static) {
        *self.body().on_selection.borrow_mut() = Some(Rc::new(handler));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(names: &[&str]) -> Vec<Row> {
        names.iter().map(|n| [(*n).to_owned(), "1".to_owned()]).collect()
    }

    #[test]
    fn selecting_and_sorting() {
        let grid = data_grid(["Name".into(), "Value".into()]);
        grid.set_rows(rows(&["b", "c", "a"]));
        assert!(grid.select("c") && !grid.select("x"));
        sort_by(&grid.body, &grid.arrows, 0);
        assert_eq!(grid.body().rows.borrow().iter().map(|r| r[0].as_str()).collect::<String>(), "abc");
        assert_eq!(grid.selected()[0][0], "c");
        grid.add_row(["aa".into(), String::new()]);
        assert_eq!(grid.body().rows.borrow()[1][0], "aa");
        assert_eq!(grid.remove_selected().len(), 1);
        assert_eq!(grid.body().count(), 3);
        grid.body().key(&grid.body, VK_A, Modifiers { ctrl: true, ..Default::default() });
        assert_eq!(grid.selected().len(), 3);
    }

    #[test]
    fn editing() {
        let grid = data_grid(["Name".into(), "Value".into()]);
        grid.set_rows(rows(&["a", "b"]));
        grid.on_edit(|row, column, text| column == 1 && row[0] == "a" && text != "bad");
        let body = grid.body();
        let write = |row: usize, text: &str| {
            body.edit(&grid.body, row, 1, None);
            let field = body.editor.borrow().as_ref().unwrap().field.clone();
            field.set_text(text);
            body.commit(&grid.body)
        };
        assert!(write(0, "2"));
        assert_eq!(body.rows.borrow()[0][1], "2");
        assert!(!write(0, "bad"));
        assert_eq!(body.editor.borrow().as_ref().unwrap().field.text(), "2");
        body.key(&grid.body, VK_ESCAPE, Modifiers::default());
        assert!(body.editor.borrow().is_none());
        assert!(!write(1, "3"));
        assert_eq!(body.rows.borrow()[1][1], "1");
    }
}
