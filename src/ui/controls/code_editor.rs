//! A field for code: with line numbers, colours and suggestions.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::{Rc, Weak},
};

use windows::Win32::{Graphics::DirectWrite::DWRITE_TEXT_RANGE, UI::Input::KeyboardAndMouse::*};

use super::{
    basic::*,
    menu::Highlight,
    popup_frame,
    scroll::{self, Scroll},
    textbox::*,
};
use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Brush, Canvas},
    text::{LayoutOptions, TextLayout, line_height, measure},
    theme::{Color, Res, argb},
    window::{Dismiss, Placement, Window},
};

/// A part of the code with its own colour, in UTF-16 units
#[derive(Clone, PartialEq, Debug)]
pub struct Mark {
    pub range: Range<usize>,
    /// None for an address, which is opened by a click with Ctrl
    pub colour: Option<Color>,
}

/// Something that can be written at the caret
#[derive(Clone)]
pub struct Completion {
    pub text: String,
    /// Written after the text, with the caret in the middle of it
    pub around: Option<(&'static str, &'static str)>,
    pub after: Option<Rc<dyn Fn(&CodeEditor)>>,
}

/// Suggestions that are open at the moment
struct Session {
    range: Range<usize>,
    all: Vec<Completion>,
    /// Those that fit to what is written
    shown: Vec<Completion>,
    length: usize,
    highlight: Rc<Highlight>,
    popup: Weak<Window>,
}

type Marks = (u64, Rc<Vec<Mark>>);

struct State {
    area: RefCell<Weak<Element>>,
    marker: Box<dyn Fn(&[u16]) -> Vec<Mark>>,
    marks: RefCell<Option<Marks>>,
    typed: RefCell<Option<Rc<dyn Fn(&CodeEditor, char)>>>,
    session: RefCell<Option<Session>>,
    /// Changes while a suggestion is written do not count
    busy: Cell<bool>,
}

#[derive(Clone)]
pub struct CodeEditor {
    pub el: El,
    area: El,
    state: Rc<State>,
}

impl AsEl for CodeEditor {
    fn el(&self) -> &El {
        &self.el
    }
}

/// How well a suggestion fits to what is written, 0 if it does not
fn quality(item: &str, written: &str) -> u32 {
    let (lower_item, lower) = (item.to_lowercase(), written.to_lowercase());
    let initials = || {
        let mut letters = item.chars().enumerate().filter(|(i, c)| *i == 0 || c.is_uppercase()).map(|(_, c)| c);
        written.chars().all(|w| letters.next().is_some_and(|l| l.to_uppercase().eq(w.to_uppercase())))
    };
    if item == written {
        8
    } else if lower_item == lower {
        7
    } else if item.starts_with(written) {
        6
    } else if lower_item.starts_with(&lower) {
        5
    } else if written.chars().count() <= 2 && initials() {
        4
    } else if item.contains(written) {
        3
    } else if lower_item.contains(&lower) {
        2
    } else {
        u32::from(initials())
    }
}

impl CodeStyle for State {
    fn key(&self, el: &El, key: Key, m: Modifiers) -> bool {
        if m.alt {
            return false;
        }
        let area = el.widget::<TextArea>();
        match key {
            VK_RETURN if !m.ctrl => area.edited(el, |t| {
                // the new line starts where the old one does
                let blank = |u: &u16| *u == u16::from(b' ') || *u == u16::from(b'\t');
                let selection = t.selection();
                let start = t.line_start(selection.start);
                let indent = t.units()[start..selection.start].iter().take_while(|u| blank(u)).count();
                let following = t.units()[selection.end..].iter().take_while(|u| blank(u)).count();
                let text = format!("\n{}", t.slice(start..start + indent));
                t.replace(selection.start..selection.end + following, &text);
            }),
            VK_TAB if !m.ctrl => area.edited(el, |t| {
                let selection = t.selection();
                let (start, end) = (t.line_start(selection.start), t.line_end(selection.end));
                if !m.shift && !t.slice(selection.clone()).contains('\n') {
                    t.insert("\t");
                    return;
                }
                // all the lines are moved
                let old = t.slice(start..end);
                let last = old.split('\n').count() - 1;
                let is_untouched = |i: usize| i > 0 && i == last && t.line_start(selection.end) == selection.end;
                let lines: Vec<String> = old
                    .split('\n')
                    .enumerate()
                    .map(|(i, line)| {
                        if is_untouched(i) {
                            line.to_owned()
                        } else if m.shift {
                            let spaces = line.chars().take(4).take_while(|c| *c == ' ').count();
                            line.strip_prefix('\t').unwrap_or(&line[spaces..]).to_owned()
                        } else {
                            format!("\t{line}")
                        }
                    })
                    .collect();
                let new = lines.join("\n");
                if new == old {
                    return;
                }
                let length = new.encode_utf16().count();
                t.replace(start..end, &new);
                if selection.is_empty() {
                    let removed = end - start - length;
                    t.move_to(selection.start.saturating_sub(removed).max(start), false);
                } else {
                    t.select(start..start + length);
                }
            }),
            VK_D if m.ctrl => area.edited(el, |t| {
                let (start, end) = (t.line_start(t.caret), t.line_end(t.caret));
                t.replace(start..end + 1, "");
            }),
            _ => return false,
        }
        true
    }

    fn typed(&self, _: &El, letter: char) {
        let handler = self.typed.borrow().clone();
        if let (Some(handler), Some(editor)) = (handler, self.editor()) {
            handler(&editor, letter);
        }
    }

    fn moved(&self, _: &El) {
        if !self.busy.get()
            && let Some(editor) = self.editor()
        {
            editor.follow_caret();
        }
    }

    fn follow(&self, position: usize) -> bool {
        let Some(editor) = self.editor() else { return false };
        let marks = self.marks(editor.widget());
        let Some(mark) = marks.iter().find(|m| m.colour.is_none() && m.range.contains(&position)) else { return false };
        let address = editor.widget().model.borrow().slice(mark.range.clone());
        let address = if address.starts_with("www.") { format!("http://{address}") } else { address };
        crate::util::shell_execute_logged(&address);
        true
    }

    fn paint(&self, area: &TextArea, layout: &TextLayout, canvas: &Canvas) {
        for mark in self.marks(area).iter() {
            if let Some(brush) = canvas.text_brush(&mark.colour.map_or(Res::NewTextEditorLink.into(), Brush::from), Rect::default()) {
                let range = DWRITE_TEXT_RANGE { startPosition: mark.range.start as u32, length: mark.range.len() as u32 };
                unsafe {
                    let _ = layout.layout.SetDrawingEffect(&brush, range);
                    if mark.colour.is_none() {
                        let _ = layout.layout.SetUnderline(true, range);
                    }
                }
            }
        }
    }
}

impl State {
    fn editor(&self) -> Option<CodeEditor> {
        let area = self.area.borrow().upgrade()?;
        // the outermost part is the frame around everything
        let el = area.ancestors().find(|e| e.try_widget::<Frame>().is_some())?;
        let state = el.widget::<Frame>().0.clone();
        Some(CodeEditor { el, area, state })
    }

    fn marks(&self, area: &TextArea) -> Rc<Vec<Mark>> {
        let model = area.model.borrow();
        if let Some((version, marks)) = &*self.marks.borrow()
            && *version == model.version
        {
            return marks.clone();
        }
        let marks = Rc::new((self.marker)(model.units()));
        *self.marks.borrow_mut() = Some((model.version, marks.clone()));
        marks
    }
}

struct Frame(Rc<State>);

impl Widget for Frame {
    fn render(&self, el: &El, canvas: &mut Canvas) {
        canvas.fill(el.bounds(), 4.0, Res::NewTextEditorBackground);
        canvas.foreground = Res::NewTextEditorForeground.into();
    }
}

const NUMBER_COLOUR: Color = argb(0xFF80_8080);

/// The numbers next to the lines, which only move up and down
struct Numbers {
    area: El,
    scroll: El,
}

impl Numbers {
    fn count(&self) -> usize {
        self.area.widget::<TextArea>().model.borrow().units().iter().filter(|u| **u == u16::from(b'\n')).count() + 1
    }
}

impl Widget for Numbers {
    fn measure(&self, el: &El, available: Size) -> Size {
        let digits = self.count().to_string().len().max(2);
        // some space, and a dotted line
        size(snap_up(measure(&"9".repeat(digits), &el.text_style()) + 9.0), available.h.min(1.0))
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        let (area, style) = (el.bounds(), el.text_style());
        let (height, top) = (line_height(&style), self.scroll.widget::<Scroll>().offset().y);
        canvas.push_clip(area);
        let first = (top / height).max(0.0) as usize;
        let last = (((top + area.h) / height) as usize + 1).min(self.count());
        for line in first..last {
            let layout = TextLayout::new(&(line + 1).to_string(), &style, f32::INFINITY, LayoutOptions::default(), &[]);
            let at = rect(area.w - 9.0 - layout.size.w, line as f32 * height - top, layout.size.w, height);
            canvas.text(&layout, at, &NUMBER_COLOUR.into());
        }
        let mut y = 0.0;
        while y < area.h {
            canvas.fill(rect(area.w - 4.0, y, 1.0, 1.0), 0.0, NUMBER_COLOUR);
            y += 3.0;
        }
        canvas.pop_clip();
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        let Event::MouseDown { at, button: Button::Left, .. } = *event else { return false };
        let area = self.area.widget::<TextArea>();
        let y = at.y + self.scroll.widget::<Scroll>().offset().y;
        let line = (y / line_height(&el.text_style())).max(0.0) as usize;
        {
            let mut model = area.model.borrow_mut();
            let mut start = 0;
            for _ in 0..line {
                let end = model.line_end(start);
                if end == model.len() {
                    break;
                }
                start = end + 1;
            }
            let end = model.line_end(start) + 1;
            model.select(start..end);
        }
        self.area.focus();
        area.moved(&self.area);
        true
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }
}

impl CodeEditor {
    /// `marker` finds the parts that have their own colour. The code is always written from the left.
    pub fn new(text: &str, marker: impl Fn(&[u16]) -> Vec<Mark> + 'static) -> Self {
        let area = area(text, true);
        let state = Rc::new(State {
            area: RefCell::new(Rc::downgrade(&area)),
            marker: Box::new(marker),
            marks: RefCell::default(),
            typed: RefCell::default(),
            session: RefCell::default(),
            busy: Cell::new(false),
        });
        *area.widget::<TextArea>().code.borrow_mut() = Some(state.clone());

        let content = scroll::scroll_both(&area);
        let numbers = Element::new(Numbers { area: area.clone(), scroll: content.clone() });
        let (weak, target) = (Rc::downgrade(&numbers), state.clone());
        content.widget::<Scroll>().on_change(move || {
            if let Some(numbers) = weak.upgrade() {
                numbers.invalidate();
            }
            // suggestions would stay where they are
            if !target.busy.get()
                && let Some(editor) = target.editor()
            {
                editor.place_popup();
            }
        });
        let el = Element::new(Frame(state.clone()))
            .with(|p| p.rtl = Some(false))
            .child(grid(&[AUTO, STAR], &[]).child(numbers).child(content.column(1)));
        Self { el, area, state }
    }

    fn widget(&self) -> &TextArea {
        self.area.widget()
    }

    pub fn text(&self) -> String {
        self.widget().model.borrow().text()
    }

    pub fn units(&self) -> Vec<u16> {
        self.widget().model.borrow().units().to_vec()
    }

    pub fn caret(&self) -> usize {
        self.widget().model.borrow().caret
    }

    /// Writes something at the caret
    pub fn insert(&self, text: &str) {
        self.widget().edited(&self.area, |m| m.insert(text));
    }

    pub fn focus(&self) {
        self.area.focus();
    }

    pub fn changed(self, handler: impl Fn(&str) + 'static) -> Self {
        TextBox { el: self.el.clone(), area: self.area.clone() }.changed(handler);
        self
    }

    /// Called after a letter has been typed
    pub fn typed(self, handler: impl Fn(&CodeEditor, char) + 'static) -> Self {
        *self.state.typed.borrow_mut() = Some(Rc::new(handler));
        self
    }

    // suggestions

    pub fn close_suggestions(&self) {
        let session = self.state.session.take();
        if let (Some(session), Some(window)) = (session, self.el.window())
            && let Some(popup) = session.popup.upgrade()
        {
            window.close_popup(&popup);
        }
    }

    pub fn suggest(&self, all: Vec<Completion>) {
        self.close_suggestions();
        if all.is_empty() {
            return;
        }
        let (caret, length) = (self.caret(), self.widget().model.borrow().len());
        *self.state.session.borrow_mut() = Some(Session {
            range: caret..caret,
            all,
            shown: Vec::new(),
            length,
            highlight: Rc::default(),
            popup: Weak::new(),
        });
        self.show_suggestions();
    }

    /// Texts of the suggestions that are shown
    #[cfg(test)]
    pub fn suggestions(&self) -> Vec<String> {
        self.state.session.borrow().as_ref().map(|s| s.shown.iter().map(|c| c.text.clone()).collect()).unwrap_or_default()
    }

    fn popup_place(&self) -> Placement {
        let caret = {
            let session = self.state.session.borrow();
            let start = session.as_ref().map_or_else(|| self.caret(), |s| s.range.start);
            let (at, height) = self.widget().layout(&self.area, 0.0).caret(start as u32);
            self.widget().from_text(&self.area, rect(at.x, at.y, 1.0, height))
        };
        Placement::Below(transform_bounds(&self.area.matrix_to_root(), caret))
    }

    fn place_popup(&self) {
        let popup = self.state.session.borrow().as_ref().and_then(|s| s.popup.upgrade());
        if let Some(popup) = popup {
            popup.move_popup(self.popup_place());
        }
    }

    /// Shows what fits to the letters between the start and the caret
    fn show_suggestions(&self) {
        let (old, rows, highlight, best) = {
            let mut session = self.state.session.borrow_mut();
            let Some(session) = session.as_mut() else { return };
            let written = self.widget().model.borrow().slice(session.range.clone());
            let fitting: Vec<(u32, Completion)> =
                session.all.iter().map(|c| (quality(&c.text, &written), c.clone())).filter(|c| c.0 > 0).collect();
            // the first one of the best
            let best = fitting.iter().map(|f| f.0).max().and_then(|q| fitting.iter().position(|f| f.0 == q));
            session.shown = fitting.into_iter().map(|f| f.1).collect();
            session.highlight = Rc::default();
            (
                session.popup.upgrade(),
                session.shown.clone(),
                session.highlight.clone(),
                // nothing is chosen until something is written
                best.filter(|_| !written.is_empty()),
            )
        };
        let Some(window) = self.el.window() else { return };
        let content = (!rows.is_empty()).then(|| self.suggestion_list(&rows, &highlight));
        match (old, content) {
            (Some(popup), Some(content)) => {
                popup.content.set_children(vec![content]);
                popup.move_popup(self.popup_place());
            }
            (Some(popup), None) => window.close_popup(&popup),
            (None, Some(content)) => {
                let popup = window.open_popup(&content, self.popup_place(), Dismiss::PassOn);
                let editor = Rc::downgrade(&self.state);
                popup.on_key(move |event| {
                    editor.upgrade().and_then(|s| s.editor()).is_some_and(|editor| editor.suggestion_key(event))
                });
                if let Some(session) = self.state.session.borrow_mut().as_mut() {
                    session.popup = Rc::downgrade(&popup);
                }
            }
            (None, None) => {}
        }
        highlight.set(best, true);
    }

    fn suggestion_list(&self, rows: &[Completion], highlight: &Rc<Highlight>) -> El {
        let list = stack();
        for (index, item) in rows.iter().enumerate() {
            let at = highlight.clone();
            let line = boxed((8, 3), 4, move |_| Look {
                background: Some(
                    if at.get() == Some(index) { Res::ControlFillColorSecondary } else { Res::ControlFillColorTransparent }.into(),
                ),
                border: None,
                foreground: None,
            })
            .margin((3, 0))
            .child(text(item.text.clone()));
            line.widget::<Boxed>().thickness.set(Thickness::default());
            line.widget::<Boxed>().clickable.set(true);
            highlight.add_row(&line);
            let (state, item) = (Rc::downgrade(&self.state), item.clone());
            line.on_click(move || {
                if let Some(editor) = state.upgrade().and_then(|s| s.editor()) {
                    editor.complete(&item);
                }
            });
            list.add(&line);
        }
        popup_frame(scroll::scroll(list), (0, 4)).min_width(200).max_height(300)
    }

    fn suggestion_key(&self, event: &Event) -> bool {
        let Event::KeyDown { key, .. } = *event else { return false };
        let (highlight, shown) = match &*self.state.session.borrow() {
            Some(session) => (session.highlight.clone(), session.shown.clone()),
            None => return false,
        };
        match key {
            VK_ESCAPE => self.close_suggestions(),
            VK_RETURN | VK_TAB => match highlight.get().and_then(|i| shown.get(i)) {
                Some(item) => self.complete(item),
                None => self.close_suggestions(),
            },
            VK_DOWN => highlight.step(true),
            VK_UP => highlight.step(false),
            VK_NEXT | VK_PRIOR => {
                let (at, last) = (highlight.get().unwrap_or(0), shown.len().saturating_sub(1));
                highlight.set(Some(if key == VK_NEXT { (at + 10).min(last) } else { at.saturating_sub(10) }), true);
            }
            _ => return false,
        }
        true
    }

    fn complete(&self, item: &Completion) {
        let Some(range) = self.state.session.borrow().as_ref().map(|s| s.range.clone()) else { return };
        self.close_suggestions();
        self.state.busy.set(true);
        self.widget().edited(&self.area, |m| {
            let (before, after) = item.around.unwrap_or_default();
            m.replace(range, &format!("{}{before}{after}", item.text));
            let caret = m.caret - after.len();
            m.move_to(caret, false);
        });
        self.state.busy.set(false);
        self.area.focus();
        if let Some(after) = &item.after {
            after(self);
        }
    }

    /// Suggestions stay open while the caret is in what is written for them
    fn follow_caret(&self) {
        let is_inside = {
            let mut session = self.state.session.borrow_mut();
            let Some(session) = session.as_mut() else { return };
            let (caret, length) = (self.caret(), self.widget().model.borrow().len());
            let end = (session.range.end + length).checked_sub(session.length);
            session.length = length;
            session.range.end = end.unwrap_or(0).max(session.range.start);
            end.is_some_and(|e| e >= session.range.start) && session.range.start <= caret && caret <= session.range.end
        };
        if is_inside { self.show_suggestions() } else { self.close_suggestions() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::platform;

    fn press(editor: &CodeEditor, key: Key, shift: bool) {
        let modifiers = Modifiers { shift, ..Default::default() };
        editor.area.dispatch(&Event::KeyDown { key, modifiers });
    }

    fn editor(text: &str, selection: Range<usize>) -> CodeEditor {
        platform::initialize();
        let editor = CodeEditor::new(text, |_| Vec::new());
        editor.widget().model.borrow_mut().select(selection);
        editor
    }

    #[test]
    fn how_well_suggestions_fit() {
        assert_eq!(quality("Grid", "Grid"), 8);
        assert_eq!(quality("Grid", "grid"), 7);
        assert_eq!(quality("Grid.Row", "Gr"), 6);
        assert_eq!(quality("TextBlock", "tb"), 4);
        assert_eq!(quality("TextBlock", "Block"), 3);
        assert_eq!(quality("DropShadowEffect", "dse"), 1);
        assert_eq!(quality("Grid", "x"), 0);
        assert!(quality("Grid", "") > 0);
    }

    #[test]
    fn new_lines_keep_the_indentation() {
        let e = editor("\t<A>  <B>", 4..4);
        press(&e, VK_RETURN, false);
        assert_eq!((e.text().as_str(), e.caret()), ("\t<A>\n\t<B>", 6));
    }

    #[test]
    fn tab_moves_lines() {
        let e = editor("a\nb\nc", 0..3);
        press(&e, VK_TAB, false);
        assert_eq!(e.text(), "\ta\n\tb\nc");
        press(&e, VK_TAB, true);
        assert_eq!(e.text(), "a\nb\nc");

        let e = editor("ab", 1..1);
        press(&e, VK_TAB, false);
        assert_eq!(e.text(), "a\tb");

        let e = editor("    ab", 5..5);
        press(&e, VK_TAB, true);
        assert_eq!((e.text().as_str(), e.caret()), ("ab", 1));
    }

    #[test]
    fn writing_a_suggestion() {
        let e = editor("<Te", 1..1);
        *e.state.session.borrow_mut() = Some(Session {
            range: 1..1,
            all: ["Grid", "TextBlock"]
                .map(|t| Completion { text: t.to_owned(), around: Some(("=\"", "\"")), after: None })
                .to_vec(),
            shown: Vec::new(),
            length: 1,
            highlight: Rc::default(),
            popup: Weak::new(),
        });
        e.widget().model.borrow_mut().move_to(3, false);
        e.follow_caret();
        assert_eq!(e.suggestions(), ["TextBlock"]);
        let item = e.state.session.borrow().as_ref().unwrap().shown[0].clone();
        e.complete(&item);
        assert_eq!((e.text().as_str(), e.caret()), ("<TextBlock=\"\"", 12));
        assert!(e.suggestions().is_empty());
    }
}
