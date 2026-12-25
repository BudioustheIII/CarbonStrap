//! The window with all settings.

mod app_page;
mod appearance;
mod behaviour;
mod deployment;
mod fast_flags;
mod flag_editor;
mod integrations;
mod mods;
mod shortcuts;

use std::{cell::RefCell, rc::Rc, time::Duration};

use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN};

use super::{
    controls::{
        nav::{Navigation, show_page},
        *,
    },
    element::*,
    geometry::*,
    image::Picture,
    platform,
    text::{MEDIUM, Symbol},
    theme::Res,
    window::{Options, Start, Window},
};
use crate::{
    app::{self, ErrorCode, PROJECT_NAME, SETTINGS, STATE},
    assets, builds,
    enums::{Choice, LaunchMode},
    fastflags::FAST_FLAGS,
    frontend::{self, Answer, Buttons, Image},
    i18n::{Key, keys as S, tr},
    launch_handler, logger,
    settings::{Settings, WindowState},
    tasks,
};

/// Position of the pages in the navigation
const FLAG_EDITOR_PAGE: usize = 5;
/// This and the ones after it are at the bottom
const APP_PAGE: usize = 8;

/// Pages are kept, so what they show may have to be refreshed when they are opened again
struct Page {
    el: El,
    opened: Option<Rc<dyn Fn()>>,
}

impl From<El> for Page {
    fn from(el: El) -> Self {
        Self { el, opened: None }
    }
}

type Create = fn(&Rc<Navigation>) -> Page;

/// Everything on a page, below each other
fn page(content: El) -> El {
    scroll(content.margin((0, 0, 14, 14)))
}

fn description(key: Key) -> El {
    text(tr(key)).wrap().font_size(14).foreground(Res::TextFillColorSecondary).el().clone()
}

/// The explanation below a heading
fn note(content: &str) -> El {
    markdown(content).wrap().foreground(Res::TextFillColorSecondary).el().clone()
}

fn section(key: Key) -> El {
    heading(tr(key)).margin((0, 16, 0, 0))
}

/// A switch for one of the settings
fn setting(get: fn(&Settings) -> bool, set: fn(&mut Settings, bool)) -> Switch {
    switch(SETTINGS.with(get)).changed(move |on| SETTINGS.update(|s| set(s, on)))
}

fn choice<T: Choice + std::fmt::Debug>(all: &'static [T], current: T, width: i32, set: impl Fn(T) + 'static) -> Combo {
    combo_box(all.iter().map(|c| c.name()), all.iter().position(|c| *c == current)).changed(move |i| set(all[i])).width(width)
}

/// Two lines for the large buttons
fn action_text(title: Key, description: &str) -> El {
    let description = markdown(description).wrap().foreground(Res::TextFillColorTertiary).el().clone();
    title_and_description(tr(title), Some(description))
}

fn show_error(message: &str) {
    frontend::show_message_box(message, Image::Error, Buttons::Ok);
}

fn save(snackbar: &Rc<Snackbar>) {
    const LOG_IDENT: &str = "MainWindowViewModel::SaveSettings";

    SETTINGS.save();
    STATE.save();
    FAST_FLAGS.save();

    for task in tasks::pending() {
        if task.changed() {
            logger::write_line(LOG_IDENT, format!("Executing pending task '{}'", task.name()));
            if let Err(e) = task.execute() {
                app::finalize_exception_handling(&e);
            }
        }
    }
    tasks::clear_pending();

    snackbar.show(
        Symbol::CHECKMARK_CIRCLE32,
        &tr(S::Menu_SettingsSaved_Title),
        &tr(S::Menu_SettingsSaved_Message),
        Appearance::Success,
        Duration::from_secs(3),
    );
}

/// Where the window was the last time, if that is still on the screen
fn place(options: &mut Options, state: WindowState) {
    let screen = |metric| unsafe { GetSystemMetrics(metric) } as f64 / f64::from(scale());
    if state.width > 0.0 {
        options.width = state.width as f32;
    }
    if state.height > 0.0 {
        options.height = state.height as f32;
    }
    let left = if state.left > screen(SM_CXVIRTUALSCREEN) { 0.0 } else { state.left };
    let top = if state.top > screen(SM_CYVIRTUALSCREEN) { 0.0 } else { state.top };
    if left > 0.0 && top > 0.0 {
        options.start = Start::At(left as f32, top as f32);
    }
}

fn test_mode_switch() -> Switch {
    let test_mode = switch(app::launch().test_mode.active);
    let target = Rc::downgrade(test_mode.el());
    test_mode.changed(move |on| {
        if on && frontend::show_message_box(&tr(S::Menu_TestMode_Prompt), Image::Information, Buttons::YesNo) != Answer::Yes {
            if let Some(el) = target.upgrade() {
                Switch(el).set_checked(false);
            }
            return;
        }
        app::update_launch(|l| l.test_mode.active = on);
    })
}

fn build() -> (Rc<Window>, Rc<Navigation>, Rc<Snackbar>) {
    logger::write_line("MainWindow", "Initializing settings window");

    let title = tr(S::Menu_Title);
    let mut options = Options {
        title: title.clone(),
        width: 1000.0,
        height: 580.0,
        min: size(1000.0, 0.0),
        resizable: true,
        icon: Picture::load(assets::APP_ICON).ok(),
        ..Default::default()
    };
    place(&mut options, STATE.with(|s| s.settings_window));
    let window = Window::new(options);
    let (bar, _) = title_bar(&window, &title, TitleBarOptions { icon: true, minimize: true, maximize: true, ..Default::default() });

    let pages: [(Symbol, String, Create); 9] = [
        (Symbol::ADD28, tr(S::Menu_Integrations_Title), integrations::create),
        (Symbol::PLAY_SETTINGS20, tr(S::Menu_Behaviour_Title), behaviour::create),
        (Symbol::CLOUD_ARCHIVE24, tr(S::Common_Deployment), deployment::create),
        (Symbol::WRENCH_SCREWDRIVER20, tr(S::Menu_Mods_Title), mods::create),
        (Symbol::FLAG24, tr(S::Menu_FastFlags_Title), fast_flags::create),
        (Symbol::EDIT_SETTINGS24, tr(S::Menu_FastFlagEditor_Title), flag_editor::create),
        (Symbol::PAINT_BRUSH24, tr(S::Menu_Appearance_Title), appearance::create),
        (Symbol::APPS28, tr(S::Common_Shortcuts), shortcuts::create),
        (Symbol::SETTINGS24, PROJECT_NAME.to_owned(), app_page::create),
    ];
    let nav = Navigation::new();
    for (index, (icon, name, _)) in pages.iter().enumerate() {
        nav.add(*icon, name, index >= APP_PAGE);
    }
    nav.add_action(Symbol::QUESTION_CIRCLE48, &tr(S::Menu_About_Title), super::about::show).set(|p| p.margin = (0, 0, 0, 12).into());

    let (frame, page_title) = (panel(), text("").trim());
    let made: RefCell<[Option<Page>; 9]> = RefCell::default();
    let (target, heading, weak) = (frame.clone(), page_title.clone(), Rc::downgrade(&nav));
    nav.on_change(move |index| {
        let Some(nav) = weak.upgrade() else { return };
        heading.set(&pages[index].1);
        let known = made.borrow()[index].as_ref().map(|p| (p.el.clone(), p.opened.clone()));
        let (el, opened) = known.unwrap_or_else(|| {
            let page = pages[index].2(&nav);
            let parts = (page.el.clone(), page.opened.clone());
            made.borrow_mut()[index] = Some(page);
            parts
        });
        if let Some(opened) = opened {
            opened();
        }
        show_page(&target, &el);
    });

    let snackbar = Snackbar::new();
    let (save_button, close) = (primary_button(tr(S::Menu_Save)), button(tr(S::Common_Close)));
    let notice = snackbar.clone();
    save_button.on_click(move || save(&notice));
    let target = Rc::downgrade(&window);
    close.on_click(move || {
        if let Some(window) = target.upgrade() {
            window.close();
        }
    });

    let test_mode = row()
        .vertical(Place::Center)
        .child(test_mode_switch())
        .child(text(tr(S::Menu_TestMode)).font_size(14).margin((12, 0, 0, 0)).vertical(Place::Center));
    let strip = grid(&[AUTO, STAR, AUTO, AUTO], &[])
        .child(test_mode)
        .child(save_button.margin((0, 0, 4, 0)).column(2))
        .child(close.margin((4, 0, 0, 0)).column(3));
    let strip = border(None, Some(Res::ControlStrokeColorDefault.into()), (0, 1, 0, 0), (14, 10), 0).row(2).child(strip);

    let right = grid(&[STAR], &[AUTO, STAR])
        .column(1)
        .child((&page_title).font_size(26).weight(MEDIUM).margin((0, 0, 0, 5)))
        .child(frame.row(1));
    let main = grid(&[AUTO, STAR], &[]).margin((12, 12, 0, 0)).row(1).child(nav.el.clone().margin((0, 0, 12, 0))).child(right);
    window.content.add(
        &grid(&[STAR], &[AUTO, STAR, AUTO]).child(bar).child(main).child(strip).child(snackbar.el.clone().row_span(3)),
    );

    let target = Rc::downgrade(&window);
    window.on_closing(move || {
        let unsaved = FAST_FLAGS.changed() || !tasks::pending().is_empty();
        let confirm = |key| frontend::show_message_box(&tr(key), Image::Warning, Buttons::YesNo) == Answer::Yes;
        let closes = (!unsaved || confirm(S::Menu_UnsavedChanges))
            && (!builds::is_downloading() || confirm(S::Menu_Deployment_Download_CloseWarning));
        if let Some(window) = target.upgrade() {
            let r = window.placement();
            STATE.update(|s| {
                s.settings_window =
                    WindowState { width: r.w.into(), height: r.h.into(), left: r.x.into(), top: r.y.into() };
            });
            STATE.save();
        }
        closes
    });
    (window, nav, snackbar)
}

/// Shows the window, and ends the app or launches Roblox once it is closed
pub fn show(already_running_warning: bool) {
    let (window, nav, snackbar) = build();
    nav.select(Some(0));

    if already_running_warning {
        let notice = Rc::downgrade(&snackbar);
        // everything should have finished loading
        platform::set_timeout(Duration::from_millis(500), move || {
            if let Some(notice) = notice.upgrade() {
                notice.show(
                    Symbol::INFO20,
                    &tr(S::Menu_AlreadyRunning_Title),
                    &tr(S::Menu_AlreadyRunning_Caption),
                    Appearance::Secondary,
                    Duration::from_secs(10),
                );
            }
        });
    }
    window.show_dialog();
    builds::stop();

    if app::launch().test_mode.active {
        if let Err(e) = launch_handler::launch_roblox(LaunchMode::Player) {
            app::finalize_exception_handling(&e);
        }
    } else {
        app::soft_terminate(ErrorCode::Success);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages() {
        platform::initialize();
        for index in 0..9 {
            let (window, nav, _) = build();
            nav.select(Some(index));
            super::super::shots::draw(&format!("settings_{index}"), &window, size(1000.0, 780.0));
        }
        assert!(tasks::pending().is_empty());
    }
}
