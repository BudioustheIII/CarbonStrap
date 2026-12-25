//! Text with a few formats, as used in the translations.

use pulldown_cmark::{Event as Mark, Options, Parser, Tag, TagEnd};

use super::basic::{Label, Run};
use crate::ui::{gfx::Brush, theme::argb};

/// Text with `*italic*`, `**bold**`, `==marked==` and `[links](https://…)`
pub fn markdown(source: &str) -> Label {
    Label::from_runs(markdown_runs(source))
}

pub fn markdown_runs(source: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let (mut bold, mut italic, mut link) = (0, 0, None);
    let mut in_paragraph = false;
    let mut waiting = false;

    let mut push = |text: &str, bold: i32, italic: i32, link: &Option<String>| {
        runs.push(Run {
            text: text.to_owned(),
            bold: bold > 0,
            italic: italic > 0,
            link: link.as_deref().map(Into::into),
            ..Default::default()
        });
    };

    for event in Parser::new_ext(source, Options::empty()) {
        match event {
            Mark::Start(Tag::Paragraph) => {
                in_paragraph = true;
                if std::mem::take(&mut waiting) {
                    push("\n\n", 0, 0, &None);
                }
            }
            Mark::End(TagEnd::Paragraph) => {
                in_paragraph = false;
                waiting = true;
            }
            // only paragraphs are shown
            _ if !in_paragraph => {}
            Mark::Start(Tag::Strong) => bold += 1,
            Mark::End(TagEnd::Strong) => bold -= 1,
            Mark::Start(Tag::Emphasis) => italic += 1,
            Mark::End(TagEnd::Emphasis) => italic -= 1,
            Mark::Start(Tag::Link { dest_url, .. }) => {
                link = (dest_url.starts_with("http://") || dest_url.starts_with("https://")).then(|| dest_url.into_string());
            }
            Mark::End(TagEnd::Link) => link = None,
            Mark::Text(text) => push(&text, bold, italic, &link),
            Mark::SoftBreak | Mark::HardBreak => push("\n", 0, 0, &None),
            _ => {}
        }
    }
    mark(runs)
}

/// Highlights what is between `==`
fn mark(runs: Vec<Run>) -> Vec<Run> {
    // the parser may have split the text in the middle of a marker
    let mut joined: Vec<Run> = Vec::new();
    for run in runs {
        match joined.last_mut() {
            Some(last) if last.bold == run.bold && last.italic == run.italic && last.link == run.link => {
                last.text.push_str(&run.text);
            }
            _ => joined.push(run),
        }
    }
    let markers: usize = joined.iter().map(|r| r.text.matches("==").count()).sum();
    if markers < 2 {
        return joined;
    }

    let mut out = Vec::new();
    let (mut marked, mut left) = (false, markers / 2 * 2);
    for run in joined {
        let parts: Vec<&str> = run.text.split("==").collect();
        let count = parts.len();
        for (i, part) in parts.into_iter().enumerate() {
            let mut text = part.to_owned();
            if i + 1 < count && left == 0 {
                text.push_str("==");
            }
            if !text.is_empty() {
                let background = marked.then(|| Brush::Solid(argb(0x32FF_FFFF)));
                out.push(Run { text, background, ..run.clone() });
            }
            if i + 1 < count && left > 0 {
                marked = !marked;
                left -= 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let runs = markdown_runs("a *b* **c** [d](https://e.f) [g](file:///h)\ni\n\nj");
        let text: String = runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "a b c d g\ni\n\nj");
        assert!(runs.iter().any(|r| r.text == "b" && r.italic) && runs.iter().any(|r| r.text == "c" && r.bold));
        let links: Vec<_> = runs.iter().filter_map(|r| r.link.as_deref()).collect();
        assert_eq!(links, ["https://e.f"]);
    }

    #[test]
    fn marking() {
        let runs = markdown_runs("x ==y== z == w");
        let marked: Vec<_> = runs.iter().filter(|r| r.background.is_some()).map(|r| r.text.as_str()).collect();
        assert_eq!(marked, ["y"]);
        assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<String>(), "x y z == w");
    }
}
