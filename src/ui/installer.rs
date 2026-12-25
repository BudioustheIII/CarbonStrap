//! The window that installs the app.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use super::{
    controls::{nav::{Navigation, show_page}, *},
    element::*,
    geometry::*,
    gfx::Brush,
    image::Picture,
    platform,
    text::Symbol,
    theme::Res,
    window::{Options, Window},
};
use crate::{
    app::{self, PROJECT_REPOSITORY, VERSION, urls},
    assets,
    enums::NextAction,
    fmt, frontend,
    i18n::{self, keys as S, tr},
    installer::Installer,
    logger, util,
    util::{file_dialog, version},
};

pub struct InstallResult {
    pub close_action: NextAction,
    pub finished: bool,
}

const LAST: usize = 2;

struct Wizard {
    window: Rc<Window>,
    frame: El,
    title: Label,
    nav: Rc<Navigation>,
    back: El,
    next: El,
    page: Cell<usize>,
    last_navigation: Cell<Option<Instant>>,
    installer: RefCell<Installer>,
    action: Cell<NextAction>,
    pages: RefCell<[Option<El>; 3]>,
    /// Shows what is wrong with the location
    refresh: RefCell<Option<Rc<dyn Fn()>>>,
}

fn title(key: i18n::Key) -> El {
    text(tr(key)).wrap().font_size(20).weight(600).el().clone()
}

fn page(content: El) -> El {
    scroll(content.margin((0, 0, 14, 14)))
}

impl Wizard {
    fn show_page(self: &Rc<Self>, index: usize) {
        self.page.set(index);
        self.nav.select(Some(index));
        self.title.set(&tr([S::Installer_Welcome_Title, S::Installer_Install_Title, S::Installer_Completion_Title][index]));
        let made = self.pages.borrow()[index].clone();
        let content = made.unwrap_or_else(|| {
            let content = match index {
                0 => self.welcome(),
                1 => self.location(),
                _ => self.completion(),
            };
            self.pages.borrow_mut()[index] = Some(content.clone());
            content
        });
        set_button_text(&self.next, &tr(if index == 1 { S::Common_Navigation_Install } else { S::Common_Navigation_Next }));
        self.next.set_enabled(index != LAST);
        self.back.set_enabled(index != 0);
        show_page(&self.frame, &content);
    }

    /// Clicks that follow each other too quickly don't count
    fn navigate(self: &Rc<Self>, forward: bool) {
        if self.last_navigation.get().is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        let at = self.page.get();
        if forward && at < LAST {
            if at != 1 || self.install() {
                self.show_page(at + 1);
            }
        } else if !forward && at > 0 {
            self.show_page(at - 1);
        }
        self.last_navigation.set(Some(Instant::now()));
    }

    fn install(&self) -> bool {
        // other windows may open, so nothing can stay borrowed
        let mut installer = std::mem::take(&mut *self.installer.borrow_mut());
        let is_ok = installer.check_install_location();
        let result = if is_ok { installer.do_install() } else { Ok(()) };
        *self.installer.borrow_mut() = installer;
        self.refresh();
        if !is_ok {
            self.next.set_enabled(false);
            return false;
        }
        if let Err(e) = result {
            app::finalize_exception_handling(&e);
            return false;
        }
        true
    }

    fn refresh(&self) {
        let refresh = self.refresh.borrow().clone();
        if let Some(refresh) = refresh {
            refresh();
        }
    }

    fn welcome(self: &Rc<Self>) -> El {
        let source = format!("[github.com/{PROJECT_REPOSITORY}](https://github.com/{PROJECT_REPOSITORY})");
        let releases = format!("[itsbud.is-a.dev/CarbonStrap]({})", urls::WEBSITE);
        let notice = text("").wrap();
        let download = icon_button(Symbol::ARROW_DOWNLOAD16, "Download").clicked(|| util::shell_execute_logged(urls::DOWNLOAD));
        let warning = grid(&[AUTO, STAR, AUTO], &[])
            .margin((0, 24, 0, 0))
            .visible(false)
            .child(image(Picture::load(assets::MESSAGE_BOX_WARNING).ok()).width(32))
            .child((&notice).margin((12, 0)).vertical(Place::Center).column(1))
            .child(download.vertical(Place::Center).column(2));
        let ready = text(tr(S::Installer_Welcome_NextToContinue)).wrap().margin((0, 24, 0, 0)).visible(false);

        let (wizard, shown, hint) = (self.clone(), warning.clone(), ready.el().clone());
        self.next.set_enabled(false);
        platform::run_async(app::get_latest_release, move |release| {
            if let Some(release) = release
                && version::compare(VERSION, &release.tag_name).is_ok_and(|o| o.is_lt())
            {
                notice.set(&fmt!(S::Installer_Welcome_UpdateNotice, VERSION, release.tag_name.replace('v', "")));
                shown.set_visible(true);
            }
            hint.set_visible(true);
            if wizard.page.get() == 0 {
                wizard.next.set_enabled(true);
            }
        });
        page(stack().child(markdown(&fmt!(S::Installer_Welcome_MainText, source, releases)).wrap()).child(warning).child(ready))
    }

    fn location(self: &Rc<Self>) -> El {
        let original = self.installer.borrow().install_location.clone();
        let location = text_box(&original);
        let found = text(tr(S::Installer_Install_Location_DataFound)).wrap().margin((0, 8, 0, 0));
        let problem = text("").wrap().margin((0, 8, 0, 0)).foreground(Res::SystemFillColorCritical);

        let (wizard, input, message, problem_text) = (Rc::downgrade(self), location.clone(), found.el().clone(), problem.clone());
        let refresh: Rc<dyn Fn()> = Rc::new(move || {
            let Some(wizard) = wizard.upgrade() else { return };
            let installer = wizard.installer.borrow();
            if input.text() != installer.install_location {
                input.set_text(&installer.install_location);
            }
            message.set_visible(installer.existing_data_present());
            problem_text.set(&installer.install_location_error);
            problem_text.el().set_visible(!installer.install_location_error.is_empty());
        });
        refresh();
        *self.refresh.borrow_mut() = Some(refresh);

        let wizard = Rc::downgrade(self);
        let set_location = Rc::new(move |new: &str| {
            let Some(wizard) = wizard.upgrade() else { return };
            let had_error = {
                let mut installer = wizard.installer.borrow_mut();
                installer.install_location = new.to_owned();
                !std::mem::take(&mut installer.install_location_error).is_empty()
            };
            if had_error {
                wizard.next.set_enabled(true);
            }
            wizard.refresh();
        });
        let apply = set_location.clone();
        let _ = location.clone().changed(move |new| apply(new));
        let apply = set_location.clone();
        let browse = icon_button(Symbol::FOLDER24, tr(S::Common_Browse)).height(35).clicked(move || {
            if let Some(folder) = file_dialog::pick_folder() {
                apply(&folder.to_string_lossy());
            }
        });
        let reset = icon_button(Symbol::ARROW_COUNTERCLOCKWISE24, tr(S::Common_Reset)).height(35).clicked(move || set_location(&original));
        let line = grid(&[STAR, AUTO, AUTO], &[])
            .child((&location).margin((0, 0, 4, 0)))
            .child(browse.margin((4, 0)).column(1))
            .child(reset.margin((4, 0, 0, 0)).column(2));

        let toggle = |on: bool, change: fn(&mut Installer, bool)| {
            let wizard = self.clone();
            switch(on).changed(move |on| change(&mut wizard.installer.borrow_mut(), on))
        };
        let shortcuts = grid(&[STAR, STAR], &[])
            .child(
                option(tr(S::Common_Shortcuts_Desktop), None, None, toggle(true, |i, on| i.create_desktop_shortcuts = on))
                    .margin((0, 8, 4, 0)),
            )
            .child(
                option(tr(S::Common_Shortcuts_StartMenu), None, None, toggle(true, |i, on| i.create_start_menu_shortcuts = on))
                    .margin((4, 8, 0, 0))
                    .column(1),
            );
        let policy = fmt!(S::Menu_Bloxstrap_Analytics_Description, "https://corestrap.app/wiki/info/privacy-policy/");
        page(
            stack()
                .child(title(S::Installer_Install_Location_Title))
                .child(text(tr(S::Installer_Install_Location_Text)).wrap())
                .child(card_with(line).margin((0, 8, 0, 0)))
                .child(found)
                .child(problem)
                .child(title(S::Common_Shortcuts).margin((0, 16, 0, 0)))
                .child(text(tr(S::Installer_Install_Shortcuts_Description)).wrap())
                .child(shortcuts)
                .child(title(S::Common_Analytics).margin((0, 16, 0, 0)))
                .child(markdown(&policy).wrap())
                .child(option(tr(S::Menu_Bloxstrap_Analytics_Title), None, None, toggle(true, |i, on| i.enable_analytics = on))),
        )
    }

    fn completion(self: &Rc<Self>) -> El {
        let choice = |icon, name, description, next: NextAction| {
            let description = text(tr(description)).wrap().foreground(Res::TextFillColorTertiary).el().clone();
            let wizard = self.clone();
            card_action(icon, title_and_description(tr(name), Some(description)), true).clicked(move || {
                wizard.action.set(next);
                wizard.window.close();
            })
        };
        page(
            stack()
                .child(text(tr(S::Installer_Completion_Text)).wrap().margin((0, 8, 0, 0)))
                .child(
                    choice(
                        Symbol::SETTINGS28,
                        S::Installer_Completion_Settings_Title,
                        S::Installer_Completion_Settings_Description,
                        NextAction::LaunchSettings,
                    )
                    .margin((0, 16, 0, 0)),
                )
                .child(
                    choice(
                        Symbol::ARROW_RIGHT12,
                        S::Installer_Completion_Launch_Title,
                        S::Installer_Completion_Launch_Description,
                        NextAction::LaunchRoblox,
                    )
                    .margin((0, 8, 0, 0)),
                ),
        )
    }
}

fn card_with(content: El) -> El {
    border(Some(Res::ControlFillColorDefault.into()), Some(Brush::Elevation), 1, 12, 4).child(content)
}

fn build() -> Rc<Wizard> {
    logger::write_line("MainWindow", "Initializing installer window");

    let name = tr(S::Installer_Title);
    let window = Window::new(Options {
        title: name.clone(),
        width: 840.0,
        height: 540.0,
        min: size(840.0, 0.0),
        resizable: true,
        icon: Picture::load(assets::APP_ICON).ok(),
        ..Default::default()
    });
    let (bar, _) = title_bar(&window, &name, TitleBarOptions { icon: true, minimize: true, maximize: true, ..Default::default() });
    let nav = Navigation::new();
    for key in [S::Installer_Welcome_Title, S::Installer_Install_Title, S::Installer_Completion_Title] {
        nav.add(Symbol::ARROW_CIRCLE_RIGHT48, &tr(key), false);
    }
    nav.el.set(|p| p.hit_testable = false);
    nav.el.set_enabled(false);

    let width = if i18n::culture().starts_with("bg") { 112 } else { 96 };
    let (back, next, close) =
        (button(tr(S::Common_Navigation_Back)), button(tr(S::Common_Navigation_Next)), button(tr(S::Common_Close)));
    let strip = grid(&[STAR, AUTO, AUTO, AUTO], &[])
        .child(back.clone().width(width).margin((0, 0, 4, 0)).column(1))
        .child(next.clone().width(width).margin((4, 0)).column(2))
        .child(close.clone().width(width).margin((12, 0, 0, 0)).column(3));
    let strip = border(None, Some(Res::ControlStrokeColorDefault.into()), (0, 1, 0, 0), (14, 10), 0).row(2).child(strip);

    let (frame, title) = (panel(), text("").trim());
    let right = grid(&[STAR], &[AUTO, STAR])
        .column(1)
        .child((&title).font_size(26).weight(super::text::MEDIUM).margin((0, 0, 0, 5)))
        .child(frame.clone().row(1));
    let main = grid(&[Track::Px(200.0), STAR], &[])
        .margin((12, 12, 0, 0))
        .row(1)
        .child(nav.el.clone().margin((0, 40, 12, 0)))
        .child(right);
    window.content.add(&grid(&[STAR], &[AUTO, STAR, AUTO]).child(bar).child(main).child(strip));

    let wizard = Rc::new(Wizard {
        window: window.clone(),
        frame,
        title,
        nav,
        back,
        next,
        page: Cell::new(0),
        last_navigation: Cell::new(None),
        installer: RefCell::default(),
        action: Cell::default(),
        pages: RefCell::default(),
        refresh: RefCell::default(),
    });
    let this = Rc::downgrade(&wizard);
    wizard.back.on_click(move || {
        if let Some(wizard) = this.upgrade() {
            wizard.navigate(false);
        }
    });
    let this = Rc::downgrade(&wizard);
    wizard.next.on_click(move || {
        if let Some(wizard) = this.upgrade() {
            wizard.navigate(true);
        }
    });
    let target = Rc::downgrade(&window);
    close.on_click(move || {
        if let Some(window) = target.upgrade() {
            window.close();
        }
    });
    let this = Rc::downgrade(&wizard);
    window.on_closing(move || {
        let finished = this.upgrade().is_none_or(|w| w.page.get() == LAST);
        finished
            || frontend::show_message_box(&tr(S::Installer_ShouldCancel), frontend::Image::Warning, frontend::Buttons::YesNo)
                == frontend::Answer::Yes
    });
    wizard
}

pub fn show() -> InstallResult {
    let wizard = build();
    wizard.show_page(0);
    wizard.window.show_dialog();
    InstallResult { close_action: wizard.action.get(), finished: wizard.page.get() == LAST }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages() {
        super::super::platform::initialize();
        let wizard = build();
        wizard.show_page(1);
        super::super::shots::draw("installer", &wizard.window, size(840.0, 540.0));
        wizard.page.set(LAST);
        wizard.show_page(LAST);
        super::super::shots::draw("installer_done", &wizard.window, size(840.0, 540.0));
    }
}
