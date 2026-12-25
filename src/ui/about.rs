//! Information about the app.

use std::{cell::RefCell, rc::Rc, time::Duration};

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_1, VK_A, VK_M, VK_RSHIFT, VK_SHIFT, VK_T};

use super::{
    controls::{
        nav::{Navigation, show_page},
        *,
    },
    element::*,
    geometry::*,
    gfx::Animated,
    image::Picture,
    text::{MEDIUM, Symbol},
    theme::Res,
    window::{Options, Window},
};
use crate::{
    app::{PROJECT_NAME, PROJECT_REPOSITORY, VERSION, build, urls},
    assets, fmt,
    i18n::{Key as Text, keys as S, tr, tr_name},
    logger, util,
};

const CONTRIBUTORS: &str = include_str!("../../assets/contributors.txt");
const TRANSLATORS: &str = include_str!("../../assets/translators.txt");

fn page(content: El) -> El {
    scroll(content.margin((0, 0, 14, 14)))
}

fn title(key: Text) -> El {
    text(tr(key)).font_size(24).weight(MEDIUM).el().clone()
}

fn dim(content: impl Into<String>) -> Label {
    text(content).foreground(Res::TextFillColorTertiary)
}

/// Icon, name and version. The icon becomes another one if the right keys are pressed.
fn header(window: &Rc<Window>) -> El {
    let shown = Rc::new(std::cell::Cell::new(false));
    let icon = |data: &[u8], second: bool| {
        let picture = image(Picture::load(data).ok()).width(72).height(72).vertical(Place::Center).el().clone();
        let (fade, state) = (Animated::starting_at(if second { 0.0 } else { 1.0 }), shown.clone());
        picture.set_motion(move |canvas, _| {
            let target = f32::from(u8::from(state.get() == second));
            (Matrix::identity(), fade.get(canvas, target, Duration::from_secs(3)))
        });
        picture
    };
    let icons = panel().child(icon(assets::APP_ICON, false)).child(icon(assets::MATT, true));

    let (pressed, state, target) = (RefCell::new(Vec::new()), shown.clone(), Rc::downgrade(&icons));
    window.on_key(move |event| {
        if let Event::KeyDown { key, .. } = *event
            && !state.get()
        {
            let mut pressed = pressed.borrow_mut();
            pressed.push(if key == VK_RSHIFT { VK_SHIFT } else { key });
            if pressed.ends_with(&[VK_M, VK_A, VK_T, VK_T, VK_SHIFT, VK_1]) {
                state.set(true);
                if let Some(icons) = target.upgrade() {
                    icons.invalidate();
                }
            }
        }
        false
    });

    let name = row()
        .child(text(PROJECT_NAME).font_size(24).weight(MEDIUM).margin((0, 0, 4, 0)))
        .child(dim(fmt!(S::Menu_About_Version, VERSION)).font_size(16).weight(MEDIUM).margin((4, 0, 0, 2)).vertical(Place::End));
    row()
        .horizontal(Place::Center)
        .margin((0, 0, 0, 24))
        .child(icons)
        .child(stack().margin((12, 0, 0, 0)).vertical(Place::Center).child(name).child(dim(tr(S::Menu_About_Description))))
}

fn build_information() -> El {
    let mut lines = vec![("Timestamp", dim(build::timestamp().format_friendly())), ("Machine", dim(build::MACHINE))];
    if build::is_action() {
        let commit = format!("[{0}](https://github.com/{PROJECT_REPOSITORY}/commit/{0})", build::COMMIT_HASH);
        lines.push(("Commit Hash", markdown(&commit).plain_links().foreground(Res::TextFillColorTertiary)));
        lines.push(("Commit Ref", dim(build::COMMIT_REF)));
    }
    let table = grid(&[AUTO, STAR], &vec![AUTO; lines.len()]).margin((0, 8, 0, 0));
    for (index, (name, value)) in lines.into_iter().enumerate() {
        table.add(text(name).font_size(14).weight(MEDIUM).margin((0, 4, 16, 4)).row(index).el());
        table.add(value.margin((0, 0, 0, 4)).vertical(Place::End).row(index).column(1).el());
    }
    // only for builds that are not releases, so there are no translations
    stack().visible(!build::is_production()).child(heading("Build Information").margin((0, 16, 0, 0))).child(table)
}

fn contributors() -> El {
    let columns = grid(&[STAR, STAR, STAR], &[]).margin((0, 8, 0, 0));
    let icons = [Symbol::CODE24, Symbol::APPS_ADD_IN28, Symbol::HEART16];
    let margins = [(0, 0, 4, 0), (4, 0, 4, 0), (4, 0, 0, 0)];
    for (index, group) in CONTRIBUTORS.split("# ").skip(1).enumerate() {
        let mut lines = group.lines().map(str::trim).filter(|l| !l.is_empty());
        let key = lines.next().unwrap_or_default().replace('_', ".");
        let names = stack();
        for line in lines {
            names.add(markdown(line).el());
        }
        columns.add(&expander(icons[index], tr_name(&key), names, true).margin(margins[index]).vertical(Place::Start).column(index).el);
    }
    columns
}

fn about(window: &Rc<Window>) -> El {
    let link = |icon, key: Text, address: String| {
        icon_button(icon, tr(key)).margin((0, 0, 8, 8)).clicked(move || util::shell_execute_logged(&address))
    };
    let links = wrap_panel()
        .horizontal(Place::Center)
        .child(link(Symbol::CODE24, S::Menu_About_GithubRepository, format!("https://github.com/{PROJECT_REPOSITORY}")))
        .child(link(Symbol::BOOK_QUESTION_MARK24, S::Menu_About_HelpInformation, urls::HELP.to_owned()))
        .child(link(
            Symbol::BOOK_EXCLAMATION_MARK24,
            S::Menu_About_ReportIssue,
            format!("https://github.com/{PROJECT_REPOSITORY}/issues"),
        ))
        .child(icon_button(Symbol::LINK24, "Website").clicked(|| util::shell_execute_logged(urls::WEBSITE)).margin((0, 0, 0, 8)));
    page(
        stack()
            .child(header(window))
            .child(links)
            .child(build_information())
            .child(heading(tr(S::Menu_About_Contributors)).margin((0, 16, 0, 0)))
            .child(dim(tr(S::Menu_About_Contributors_Description)).wrap())
            .child(contributors()),
    )
}

fn translators() -> El {
    let columns = grid(&[STAR; 4], &[]).margin((0, 16, 0, 0));
    for (index, group) in TRANSLATORS.split('|').skip(1).enumerate() {
        let column = stack().column(index);
        for (line, name) in group.lines().map(str::trim).filter(|l| !l.is_empty()).enumerate() {
            let label = match name.strip_prefix("# ") {
                Some(language) => text(language)
                    .font_size(16)
                    .weight(MEDIUM)
                    .margin((0, if line == 0 { 0 } else { 16 }, 0, 0))
                    .foreground(Res::SystemAccentColorSecondary),
                None => text(name),
            };
            column.add(label.trim().el());
        }
        columns.add(&column);
    }
    let description = markdown(&fmt!(S::About_Translators_Description, "https://crowdin.com/project/bloxstrap"));
    page(
        stack()
            .child(title(S::About_Translators_Title))
            .child(description.wrap().foreground(Res::TextFillColorTertiary))
            .child(columns),
    )
}

/// The app this one is made from, and what is built into it
fn licenses() -> El {
    let mit = S::Menu_About_Licenses_MIT;
    let apache = S::Menu_About_Licenses_Apache;
    let entries = [
        ("Corestrap", mit, "https://github.com/selvoxel/corestrap/blob/main/LICENSE"),
        ("WPF-UI", mit, "https://github.com/lepoco/wpfui/blob/main/LICENSE"),
        ("Roblox Studio Mod Manager", mit, "https://github.com/MaximumADHD/Roblox-Studio-Mod-Manager/blob/main/LICENSE"),
        ("windows-rs", mit, "https://github.com/microsoft/windows-rs/blob/master/license-mit"),
        ("reqwest", mit, "https://github.com/seanmonstar/reqwest/blob/master/LICENSE-MIT"),
        ("serde", mit, "https://github.com/serde-rs/serde/blob/master/LICENSE-MIT"),
        ("image", mit, "https://github.com/image-rs/image/blob/main/LICENSE-MIT"),
        ("zip", mit, "https://github.com/zip-rs/zip2/blob/master/LICENSE"),
        ("pulldown-cmark", mit, "https://github.com/pulldown-cmark/pulldown-cmark/blob/master/LICENSE"),
        ("roxmltree", mit, "https://github.com/RazrFalcon/roxmltree/blob/master/LICENSE-MIT"),
        ("regex", mit, "https://github.com/rust-lang/regex/blob/master/LICENSE-MIT"),
        ("indexmap", apache, "https://github.com/indexmap-rs/indexmap/blob/main/LICENSE-APACHE"),
    ];
    let cards = grid(&[STAR; 3], &[AUTO; 4]);
    for (index, (name, license, address)) in entries.into_iter().enumerate() {
        let texts = title_and_description(name.to_owned(), Some(dim(tr(license)).el().clone()));
        cards.add(
            &card_action(None::<Symbol>, texts, true)
                .margin((0, 8, if index % 3 == 2 { 0 } else { 8 }, 0))
                .row(index / 3)
                .column(index % 3)
                .clicked(move || util::shell_execute_logged(address)),
        );
    }
    page(stack().child(title(S::Menu_About_Licenses).margin((0, 0, 0, 16))).child(cards))
}

fn build_window() -> (Rc<Window>, Rc<Navigation>) {
    logger::write_line("MainWindow", "Initializing about window");

    let name = tr(S::About_Title);
    let window = Window::new(Options {
        title: name.clone(),
        width: 800.0,
        height: 440.0,
        min: size(800.0, 0.0),
        resizable: true,
        icon: Picture::load(assets::APP_ICON).ok(),
        ..Default::default()
    });
    let (bar, _) = title_bar(&window, &name, TitleBarOptions { icon: true, minimize: true, maximize: true, ..Default::default() });
    let nav = Navigation::compact();
    nav.add(Symbol::QUESTION_CIRCLE48, &tr(S::Menu_About_Title), false);
    nav.add(Symbol::TRANSLATE24, &tr(S::About_Translators_Title), false);
    nav.add(Symbol::CODE24, &tr(S::About_Licenses_Title), false);

    let frame = panel().column(1);
    let made: RefCell<[Option<El>; 3]> = RefCell::default();
    let (target, owner) = (frame.clone(), Rc::downgrade(&window));
    nav.on_change(move |index| {
        let known = made.borrow()[index].clone();
        let page = known.or_else(|| {
            Some(match index {
                0 => about(&owner.upgrade()?),
                1 => translators(),
                _ => licenses(),
            })
        });
        if let Some(page) = page {
            made.borrow_mut()[index] = Some(page.clone());
            show_page(&target, &page);
        }
    });
    let main = grid(&[AUTO, STAR], &[]).margin((12, 12, 0, 0)).row(1).child(nav.el.clone().margin((0, 0, 12, 0))).child(frame);
    window.content.add(&grid(&[STAR], &[AUTO, STAR]).child(bar).child(main));
    (window, nav)
}

pub fn show() {
    let (window, nav) = build_window();
    nav.select(Some(0));
    window.show_dialog();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages() {
        super::super::platform::initialize();
        let (window, nav) = build_window();
        for index in 0..3 {
            nav.select(Some(index));
            super::super::shots::draw(&format!("about_{index}"), &window, size(800.0, 640.0));
        }
    }

    #[test]
    fn lists() {
        assert_eq!(CONTRIBUTORS.split("# ").skip(1).count(), 3);
        assert_eq!(TRANSLATORS.split('|').skip(1).count(), 4);
        for group in CONTRIBUTORS.split("# ").skip(1) {
            let key = group.lines().next().unwrap().replace('_', ".");
            assert!(crate::i18n::KEY_NAMES.contains(&key.as_str()), "{key}");
        }
    }
}
