//! Text that can be edited, with a selection and undo. Lines end with `\n`, positions are UTF-16 units.

use std::ops::Range;

#[derive(Clone, Debug)]
struct Change {
    at: usize,
    removed: Vec<u16>,
    inserted: Vec<u16>,
    before: (usize, usize),
    after: (usize, usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Typing,
    Deleting,
    Other,
}

pub struct TextModel {
    text: Vec<u16>,
    pub caret: usize,
    /// Where the selection starts, equal to the caret if nothing is selected
    pub anchor: usize,
    undo: Vec<Change>,
    redo: Vec<Change>,
    last: Kind,
    /// Goes up with every change
    pub version: u64,
}

const NEW_LINE: u16 = b'\n' as u16;
const UNDO_LIMIT: usize = 1000;

fn to_units(text: &str) -> Vec<u16> {
    text.replace("\r\n", "\n").replace('\r', "\n").encode_utf16().collect()
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Class {
    Space,
    Word,
    Other,
    Line,
}

fn class(unit: u16) -> Class {
    match unit {
        NEW_LINE => Class::Line,
        // surrogates are treated as letters
        0xD800..=0xDFFF => Class::Word,
        _ => match char::from_u32(u32::from(unit)) {
            Some(c) if c.is_whitespace() => Class::Space,
            Some(c) if c.is_alphanumeric() || c == '_' => Class::Word,
            _ => Class::Other,
        },
    }
}

/// Belongs to the character before it
fn is_continuation(unit: u16) -> bool {
    matches!(unit, 0xDC00..=0xDFFF | 0x0300..=0x036F | 0x200D | 0xFE00..=0xFE0F)
}

impl TextModel {
    pub fn new(text: &str) -> Self {
        Self { text: to_units(text), caret: 0, anchor: 0, undo: Vec::new(), redo: Vec::new(), last: Kind::Other, version: 0 }
    }

    pub fn units(&self) -> &[u16] {
        &self.text
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        String::from_utf16_lossy(&self.text[range.start.min(self.len())..range.end.min(self.len())])
    }

    /// Replaces everything, which cannot be undone
    pub fn set_text(&mut self, text: &str) {
        self.text = to_units(text);
        self.caret = self.caret.min(self.len());
        self.anchor = self.caret;
        self.undo.clear();
        self.redo.clear();
        self.last = Kind::Other;
        self.version += 1;
    }

    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn selected_text(&self) -> String {
        self.slice(self.selection())
    }

    pub fn move_to(&mut self, position: usize, extend: bool) {
        self.caret = position.min(self.len());
        if !extend {
            self.anchor = self.caret;
        }
        self.last = Kind::Other;
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.anchor = range.start.min(self.len());
        self.caret = range.end.min(self.len());
        self.last = Kind::Other;
    }

    fn edit(&mut self, range: Range<usize>, inserted: Vec<u16>, kind: Kind) {
        if range.is_empty() && inserted.is_empty() {
            return;
        }
        let before = (self.caret, self.anchor);
        let removed: Vec<u16> = self.text.splice(range.clone(), inserted.iter().copied()).collect();
        self.caret = range.start + inserted.len();
        self.anchor = self.caret;
        self.version += 1;
        self.redo.clear();

        // letters that are typed one after the other are undone together
        let after = (self.caret, self.anchor);
        if kind == self.last
            && let Some(last) = self.undo.last_mut()
        {
            let ends_word = inserted.first().is_some_and(|u| class(*u) != Class::Word);
            if kind == Kind::Typing && removed.is_empty() && range.start == last.at + last.inserted.len() && !ends_word {
                last.inserted.extend(inserted);
                last.after = after;
                return;
            }
            if kind == Kind::Deleting && last.inserted.is_empty() && range.end == last.at {
                last.at = range.start;
                last.removed.splice(0..0, removed);
                last.after = after;
                return;
            }
        }
        self.last = kind;
        self.undo.push(Change { at: range.start, removed, inserted, before, after });
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
    }

    /// Puts text in the place of the selection
    pub fn insert(&mut self, text: &str) {
        self.edit(self.selection(), to_units(text), Kind::Other);
    }

    pub fn type_text(&mut self, text: &str) {
        self.edit(self.selection(), to_units(text), Kind::Typing);
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        let range = range.start.min(self.len())..range.end.min(self.len());
        self.edit(range, to_units(text), Kind::Other);
    }

    pub fn backspace(&mut self, word: bool) {
        let mut range = self.selection();
        if range.is_empty() {
            range.start = if word { self.previous_word(self.caret) } else { self.previous(self.caret) };
        }
        self.edit(range, Vec::new(), Kind::Deleting);
    }

    pub fn delete(&mut self, word: bool) {
        let mut range = self.selection();
        if range.is_empty() {
            range.end = if word { self.next_word(self.caret) } else { self.next(self.caret) };
        }
        self.edit(range, Vec::new(), Kind::Other);
    }

    pub fn undo(&mut self) -> bool {
        let Some(change) = self.undo.pop() else {
            return false;
        };
        self.text.splice(change.at..change.at + change.inserted.len(), change.removed.iter().copied());
        (self.caret, self.anchor) = change.before;
        self.redo.push(change);
        self.last = Kind::Other;
        self.version += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(change) = self.redo.pop() else {
            return false;
        };
        self.text.splice(change.at..change.at + change.removed.len(), change.inserted.iter().copied());
        (self.caret, self.anchor) = change.after;
        self.undo.push(change);
        self.last = Kind::Other;
        self.version += 1;
        true
    }

    // positions

    pub fn previous(&self, mut at: usize) -> usize {
        at = at.saturating_sub(1);
        while at > 0 && is_continuation(self.text[at]) {
            at -= 1;
        }
        at
    }

    pub fn next(&self, mut at: usize) -> usize {
        at = (at + 1).min(self.len());
        while at < self.len() && is_continuation(self.text[at]) {
            at += 1;
        }
        at
    }

    /// The start of the word before a position
    pub fn previous_word(&self, mut at: usize) -> usize {
        while at > 0 && class(self.text[at - 1]) == Class::Space {
            at -= 1;
        }
        if at > 0 {
            let kind = class(self.text[at - 1]);
            at -= 1;
            while kind != Class::Line && at > 0 && class(self.text[at - 1]) == kind {
                at -= 1;
            }
        }
        at
    }

    /// The start of the word after a position
    pub fn next_word(&self, mut at: usize) -> usize {
        if at < self.len() {
            let kind = class(self.text[at]);
            at += 1;
            while kind != Class::Line && at < self.len() && class(self.text[at]) == kind {
                at += 1;
            }
        }
        while at < self.len() && class(self.text[at]) == Class::Space {
            at += 1;
        }
        at
    }

    pub fn word_at(&self, at: usize) -> Range<usize> {
        if self.is_empty() {
            return 0..0;
        }
        let inside = |i: usize| i < self.len() && class(self.text[i]) != Class::Line;
        let at = if inside(at) { at } else { at.saturating_sub(1) };
        if !inside(at) {
            return at..at;
        }
        let kind = class(self.text[at]);
        let start = (0..at).rev().find(|i| class(self.text[*i]) != kind).map_or(0, |i| i + 1);
        let end = (at..self.len()).find(|i| class(self.text[*i]) != kind).unwrap_or(self.len());
        start..end
    }

    pub fn line_start(&self, at: usize) -> usize {
        self.text[..at.min(self.len())].iter().rposition(|u| *u == NEW_LINE).map_or(0, |i| i + 1)
    }

    /// The end of the line, in front of the line break
    pub fn line_end(&self, at: usize) -> usize {
        let at = at.min(self.len());
        self.text[at..].iter().position(|u| *u == NEW_LINE).map_or(self.len(), |i| at + i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_undoing() {
        let mut m = TextModel::new("");
        for c in ["a", "b", " ", "c"] {
            m.type_text(c);
        }
        assert_eq!(m.text(), "ab c");
        assert!(m.undo());
        assert_eq!(m.text(), "ab");
        assert!(m.undo());
        assert_eq!((m.text().as_str(), m.undo()), ("", false));
        assert!(m.redo() && m.redo());
        assert_eq!((m.text().as_str(), m.caret), ("ab c", 4));

        m.backspace(false);
        m.backspace(false);
        assert_eq!(m.text(), "ab");
        assert!(m.undo());
        assert_eq!(m.text(), "ab c");
    }

    #[test]
    fn selection_is_replaced() {
        let mut m = TextModel::new("one two\r\nthree");
        assert_eq!(m.text(), "one two\nthree");
        m.select(m.word_at(5));
        assert_eq!(m.selected_text(), "two");
        m.insert("2");
        assert_eq!((m.text().as_str(), m.caret), ("one 2\nthree", 5));
        assert!(m.undo());
        assert_eq!(m.selected_text(), "two");
    }

    #[test]
    fn words_lines_and_characters() {
        let m = TextModel::new("ab  cd.\n😀x");
        assert_eq!((m.next_word(0), m.next_word(4), m.previous_word(4)), (4, 6, 0));
        assert_eq!((m.line_start(9), m.line_end(2), m.line_end(9)), (8, 7, 11));
        assert_eq!((m.next(8), m.previous(10)), (10, 8));
        assert_eq!(m.word_at(7), 6..7);
        assert_eq!(TextModel::new("").word_at(0), 0..0);
    }
}
