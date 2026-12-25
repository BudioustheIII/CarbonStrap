use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use super::{Navigation, Page, description, note, page, section};
use crate::{
    app::SETTINGS,
    app_data::AppData,
    builds::{self, Build as RobloxBuild},
    deployment::{self, DEFAULT_CHANNEL},
    error::{Error, Result},
    fmt,
    i18n::{Key, keys as S, tr},
    logger,
    ui::{controls::*, element::*, platform, text::Symbol, theme::Res},
    util::{archive, file_dialog, version},
};

const EXAMPLE: &str = "version-0123456789abcdef";

const NEUTRAL: Res = Res::TextFillColorSecondary;
const GOOD: Res = Res::SystemFillColorSuccess;
const CAUTION: Res = Res::SystemFillColorCaution;
const BAD: Res = Res::SystemFillColorCritical;

fn show(status: &Label, colour: Res, message: &str) {
    status.set(message);
    status.el().set(|p| p.foreground = Some(colour.into()));
}

fn megabytes(bytes: i64) -> i64 {
    (bytes + 999_999) / 1_000_000
}

fn details(build: &RobloxBuild) -> String {
    let uploaded = build.uploaded.map_or_else(|| "?".to_owned(), |d| d.format_long_date());
    fmt!(S::Menu_Deployment_Status_Details, build.product.product_name(), uploaded, megabytes(build.packed_size()))
}

fn status_line() -> Label {
    text("").wrap()
}

/// A card with a text box, buttons below it, and a line that tells how things are
fn input_card(title: &str, explanation: Option<Key>, input: &TextBox, buttons: &[&El], status: &Label) -> El {
    let explanation = explanation.map(|k| text(tr(k)).wrap().foreground(Res::TextFillColorTertiary).el().clone());
    let tools = wrap_panel();
    for button in buttons {
        tools.add(&(*button).clone().margin((0, 8, 8, 0)));
    }
    card(
        stack()
            .child(title_and_description(title.to_owned(), explanation))
            .child(input.el().clone().margin((0, 10, 0, 0)))
            .child(tools)
            .child(status.el().clone().font_size(12).margin((0, 10, 0, 0))),
    )
    .margin((0, 8, 0, 0))
}

/// A card and what can be used in it
struct Checked {
    el: El,
    #[cfg_attr(not(test), allow(dead_code))]
    parts: (TextBox, El, El, Label),
}

fn chosen_version(product: AppData) -> String {
    SETTINGS.with(|s| if product == AppData::Player { s.player_version.clone() } else { s.studio_version.clone() })
}

fn choose_version(product: AppData, name: &str) {
    SETTINGS.update(|s| *(if product == AppData::Player { &mut s.player_version } else { &mut s.studio_version }) = name.to_owned());
}

fn version_card(product: AppData) -> Checked {
    let input = text_box(&chosen_version(product)).placeholder(EXAMPLE);
    let accept = primary_button(tr(S::Menu_Deployment_Use));
    let keep = button(tr(S::Menu_Deployment_KeepInstalled));
    let latest = button(tr(S::Menu_Deployment_UseLatest));
    let status = status_line();
    let installed = product.state().with(|s| s.version_guid.clone());
    keep.set_visible(!installed.is_empty());

    // what the text and the buttons should be like, unless something is being checked
    let update: Rc<dyn Fn()> = {
        let (input, accept, latest, status) = (input.clone(), accept.clone(), latest.clone(), status.clone());
        Rc::new(move || {
            let (typed, chosen) = (input.text(), chosen_version(product));
            latest.set_enabled(!chosen.is_empty());
            accept.set_enabled(false);
            match builds::parse_name(&typed) {
                _ if typed.trim().is_empty() && !chosen.is_empty() => {
                    show(&status, NEUTRAL, &fmt!(S::Menu_Deployment_Status_Chosen, chosen));
                }
                _ if typed.trim().is_empty() => show(&status, NEUTRAL, &tr(S::Menu_Deployment_Status_Latest)),
                Ok(name) if name == chosen => show(&status, NEUTRAL, &fmt!(S::Menu_Deployment_Status_Chosen, chosen)),
                Ok(_) => {
                    accept.set_enabled(true);
                    show(&status, NEUTRAL, &tr(S::Menu_Deployment_Status_Unchecked));
                }
                Err(problem) => show(&status, BAD, &problem),
            }
        })
    };
    update();
    let changed = update.clone();
    let _ = input.clone().changed(move |_| changed());

    let check: Rc<dyn Fn()> = {
        let (input, accept, keep, latest, status, update) =
            (input.clone(), accept.clone(), keep.clone(), latest.clone(), status.clone(), update.clone());
        Rc::new(move || {
            let typed = input.text();
            let busy = {
                let (input, keep) = (input.clone(), keep.clone());
                move |on: bool| {
                    input.el().set_enabled(!on);
                    keep.set_enabled(!on);
                }
            };
            busy(true);
            accept.set_enabled(false);
            latest.set_enabled(false);
            show(&status, NEUTRAL, &tr(S::Menu_Deployment_Status_Checking));
            let (input, status, update) = (input.clone(), status.clone(), update.clone());
            platform::run_async(
                move || builds::find(&typed, Some(product)),
                move |result| {
                    busy(false);
                    match result {
                        Ok(build) => {
                            choose_version(product, &build.name);
                            input.set_text(&build.name);
                            update();
                            let accepted = fmt!(S::Menu_Deployment_Status_Accepted, build.name);
                            show(&status, GOOD, &format!("{accepted}\n{}", details(&build)));
                        }
                        Err(e) => {
                            update();
                            logger::write_exception("DeploymentPage::CheckVersion", &e);
                            show(&status, BAD, &e.message);
                        }
                    }
                },
            );
        })
    };
    let run = check.clone();
    accept.on_click(move || run());
    let target = input.clone();
    keep.on_click(move || {
        target.set_text(&installed);
        check();
    });
    let target = input.clone();
    latest.on_click(move || {
        choose_version(product, "");
        target.set_text("");
        update();
    });

    let el = input_card(product.product_name(), None, &input, &[&accept, &keep, &latest], &status);
    Checked { el, parts: (input, accept, latest, status) }
}

/// What a channel has, and whether that is older than the normal version
fn check_channel(name: &str) -> Result<(String, String, bool)> {
    let binary_type = AppData::Player.binary_type();
    let info = deployment::get_info_for(name, binary_type)?;
    let normal = deployment::get_info_for(DEFAULT_CHANNEL, binary_type)?;
    let outdated = version::compare(&info.version, &normal.version).is_ok_and(|o| o.is_lt());
    Ok((info.version, info.version_guid, outdated))
}

fn channel_card() -> Checked {
    let current = || SETTINGS.with(|s| s.channel.clone());
    let input = text_box(&current()).placeholder(DEFAULT_CHANNEL);
    let accept = primary_button(tr(S::Menu_Deployment_Channel_Use));
    let default = button(tr(S::Menu_Deployment_Channel_UseDefault));
    let status = status_line();

    let update: Rc<dyn Fn()> = {
        let (input, accept, default, status) = (input.clone(), accept.clone(), default.clone(), status.clone());
        Rc::new(move || {
            let (typed, chosen) = (input.text(), current());
            default.set_enabled(!chosen.is_empty());
            accept.set_enabled(false);
            match builds::parse_channel(&typed) {
                _ if typed.trim().is_empty() && chosen.is_empty() => {
                    show(&status, NEUTRAL, &tr(S::Menu_Deployment_Channel_Status_Default));
                }
                _ if typed.trim().is_empty() => show(&status, NEUTRAL, &fmt!(S::Menu_Deployment_Channel_Status_Chosen, chosen)),
                Ok(name) if name == chosen => show(&status, NEUTRAL, &fmt!(S::Menu_Deployment_Channel_Status_Chosen, chosen)),
                Ok(_) => {
                    accept.set_enabled(true);
                    show(&status, NEUTRAL, &tr(S::Menu_Deployment_Channel_Status_Unchecked));
                }
                Err(problem) => show(&status, BAD, &problem),
            }
        })
    };
    update();
    let changed = update.clone();
    let _ = input.clone().changed(move |_| changed());

    let (field, button, other, line, refresh) = (input.clone(), accept.clone(), default.clone(), status.clone(), update.clone());
    accept.on_click(move || {
        let Ok(name) = builds::parse_channel(&field.text()) else { return };
        field.el().set_enabled(false);
        button.set_enabled(false);
        other.set_enabled(false);
        show(&line, NEUTRAL, &tr(S::Menu_Deployment_Status_Checking));
        let (field, line, refresh, wanted) = (field.clone(), line.clone(), refresh.clone(), name.clone());
        platform::run_async(
            move || check_channel(&wanted),
            move |result| {
                field.el().set_enabled(true);
                match result {
                    Ok((version, guid, outdated)) => {
                        SETTINGS.update(|s| s.channel = name.clone());
                        field.set_text(&name);
                        refresh();
                        let mut message = fmt!(S::Menu_Deployment_Channel_Status_Accepted, name, version, guid);
                        if outdated {
                            message = format!("{message}\n{}", tr(S::Menu_Deployment_Channel_Outdated));
                        }
                        show(&line, if outdated { CAUTION } else { GOOD }, &message);
                    }
                    Err(e) => {
                        refresh();
                        logger::write_exception("DeploymentPage::CheckChannel", &e);
                        let missing = matches!(e.kind, crate::error::Kind::InvalidChannel(_));
                        let message = if missing { fmt!(S::Menu_Deployment_Channel_NotFound, name) } else { e.message };
                        show(&line, BAD, &message);
                    }
                }
            },
        );
    });
    let field = input.clone();
    default.on_click(move || {
        SETTINGS.update(|s| s.channel.clear());
        field.set_text("");
        update();
    });

    let el = input_card(&tr(S::Common_Channel), Some(S::Menu_Deployment_Channel_Description), &input, &[&accept, &default], &status);
    Checked { el, parts: (input, accept, default, status) }
}

struct Downloader {
    input: TextBox,
    start: El,
    latest: [El; 2],
    cancel: El,
    open: El,
    bar: Progress,
    status: Label,
    busy: Cell<bool>,
    saved: RefCell<Option<PathBuf>>,
}

impl Downloader {
    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.input.el().set_enabled(!busy);
        for button in &self.latest {
            button.set_enabled(!busy);
        }
        self.start.set_enabled(!busy && builds::parse_name(&self.input.text()).is_ok());
    }

    fn typed(&self) {
        if self.busy.get() {
            return;
        }
        self.open.set_visible(false);
        let text = self.input.text();
        let name = builds::parse_name(&text);
        self.start.set_enabled(name.is_ok());
        match name {
            _ if text.trim().is_empty() => show(&self.status, NEUTRAL, &tr(S::Menu_Deployment_Download_Status_Idle)),
            Ok(_) => show(&self.status, NEUTRAL, &tr(S::Menu_Deployment_Download_Status_Ready)),
            Err(problem) => show(&self.status, BAD, &problem),
        }
    }

    fn failed(&self, error: &Error) {
        logger::write_exception("DeploymentPage::Download", error);
        show(&self.status, BAD, &error.message);
    }

    fn enter_latest(self: &Rc<Self>, product: AppData) {
        self.set_busy(true);
        show(&self.status, NEUTRAL, &tr(S::Menu_Deployment_Status_Checking));
        let this = self.clone();
        platform::run_async(
            move || deployment::get_info_for(DEFAULT_CHANNEL, product.binary_type()),
            move |result| {
                if let Ok(info) = &result {
                    this.input.set_text(&info.version_guid);
                }
                this.set_busy(false);
                match result {
                    Ok(_) => this.typed(),
                    Err(e) => this.failed(&e),
                }
            },
        );
    }

    fn check(self: &Rc<Self>) {
        self.open.set_visible(false);
        self.set_busy(true);
        show(&self.status, NEUTRAL, &tr(S::Menu_Deployment_Status_Checking));
        let (this, name) = (self.clone(), self.input.text());
        platform::run_async(
            move || builds::find(&name, None),
            move |result| match result {
                Ok(build) => {
                    show(&this.status, NEUTRAL, &details(&build));
                    match file_dialog::pick_folder() {
                        Some(folder) => this.download(build, folder),
                        None => {
                            this.set_busy(false);
                            this.typed();
                        }
                    }
                }
                Err(e) => {
                    this.set_busy(false);
                    this.failed(&e);
                }
            },
        );
    }

    fn download(self: &Rc<Self>, build: RobloxBuild, folder: PathBuf) {
        let current = builds::start(&build);
        self.bar.set(0.0, 1.0);
        self.bar.el().set_visible(true);
        self.cancel.set_enabled(true);
        self.cancel.set_visible(true);

        let (this, watched, name) = (self.clone(), current.clone(), build.name.clone());
        let refresh = move || {
            let progress = watched.progress();
            this.bar.set(progress, 1.0);
            let done = megabytes((watched.total as f64 * f64::from(progress)) as i64);
            show(&this.status, NEUTRAL, &fmt!(S::Menu_Deployment_Download_Status_Running, name, done, megabytes(watched.total)));
        };
        refresh();
        let timer = platform::set_interval(Duration::from_millis(100), refresh);

        let this = self.clone();
        platform::run_async(
            move || builds::run(&build, &folder, &current),
            move |result| {
                platform::cancel_timer(timer);
                this.bar.el().set_visible(false);
                this.cancel.set_visible(false);
                this.set_busy(false);
                match result {
                    Ok(target) => {
                        show(&this.status, GOOD, &fmt!(S::Menu_Deployment_Download_Status_Done, target.display()));
                        *this.saved.borrow_mut() = Some(target);
                        this.open.set_visible(true);
                    }
                    Err(e) if e.kind == crate::error::Kind::Cancelled => {
                        show(&this.status, NEUTRAL, &tr(S::Menu_Deployment_Download_Status_Cancelled));
                    }
                    Err(e) => this.failed(&e),
                }
            },
        );
    }
}

fn download_card() -> (El, Rc<Downloader>) {
    let downloader = Rc::new(Downloader {
        input: text_box("").placeholder(EXAMPLE),
        start: button_styled(Some(Symbol::ARROW_DOWNLOAD16), tr(S::Common_Download), Appearance::Primary),
        latest: [button(tr(S::Menu_Deployment_Download_LatestPlayer)), button(tr(S::Menu_Deployment_Download_LatestStudio))],
        cancel: button(tr(S::Common_Cancel)).visible(false),
        open: icon_button(Symbol::FOLDER24, tr(S::Menu_Deployment_Download_OpenFolder)).visible(false),
        bar: progress_bar(),
        status: status_line(),
        busy: Cell::new(false),
        saved: RefCell::default(),
    });
    downloader.typed();

    let this = downloader.clone();
    let _ = downloader.input.clone().changed(move |_| this.typed());
    let this = downloader.clone();
    downloader.start.on_click(move || this.check());
    for (button, product) in downloader.latest.iter().zip([AppData::Player, AppData::Studio]) {
        let this = downloader.clone();
        button.on_click(move || this.enter_latest(product));
    }
    let this = downloader.clone();
    downloader.cancel.on_click(move || {
        this.cancel.set_enabled(false);
        // waiting for the end would block the window
        std::thread::spawn(builds::stop);
    });
    let this = downloader.clone();
    downloader.open.on_click(move || {
        if let Some(folder) = &*this.saved.borrow() {
            archive::show_in_explorer(folder);
        }
    });

    let d = &downloader;
    let el = input_card(
        &tr(S::Menu_Deployment_Download_Title),
        Some(S::Menu_Deployment_Download_Description),
        &d.input,
        &[&d.start, &d.latest[0], &d.latest[1], &d.cancel, &d.open],
        &d.status,
    );
    let el = stack().child(el).child(d.bar.el().clone().height(6).margin((0, 8, 0, 0)).visible(false));
    (el, downloader)
}

pub fn create(_: &Rc<Navigation>) -> Page {
    page(
        stack()
            .child(description(S::Menu_Deployment_Description))
            .child(section(S::Menu_Deployment_Versions))
            .child(note(&tr(S::Menu_Deployment_Versions_Note)))
            .child(version_card(AppData::Player).el)
            .child(version_card(AppData::Studio).el)
            .child(channel_card().el)
            .child(download_card().0.margin((0, 16, 0, 0))),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{geometry::size, shots, window::{Options, Window}};

    const MISSING: &str = "version-0000000000000000";

    #[test]
    fn only_proper_names_can_be_used() {
        platform::initialize();
        let (input, accept, _, status) = version_card(AppData::Player).parts;
        assert!(!accept.is_enabled());
        for wrong in ["version-12", "0.751.0.7511605", "version-hidden", "x"] {
            input.type_text(wrong);
            assert!(!accept.is_enabled());
            assert_eq!(status.content(), builds::parse_name(wrong).unwrap_err());
        }
        input.type_text(MISSING);
        assert!(accept.is_enabled());
        // typing alone changes nothing
        assert_eq!(chosen_version(AppData::Player), "");

        let (input, accept, _, _) = channel_card().parts;
        input.type_text("a b");
        assert!(!accept.is_enabled());
        input.type_text("zcanary");
        assert!(accept.is_enabled());
    }

    #[test]
    fn downloading() {
        platform::initialize();
        let (el, downloader) = download_card();
        downloader.input.type_text("version-1");
        assert!(!downloader.start.is_enabled());
        downloader.input.type_text(MISSING);
        assert!(downloader.start.is_enabled());

        downloader.set_busy(true);
        downloader.bar.el().set_visible(true);
        downloader.bar.set(0.4, 1.0);
        downloader.cancel.set_visible(true);
        show(&downloader.status, NEUTRAL, &fmt!(S::Menu_Deployment_Download_Status_Running, MISSING, 80, 200));
        assert!(!downloader.start.is_enabled());
        let wrong = version_card(AppData::Studio);
        wrong.parts.0.type_text("version-12g4");
        let window = Window::new(Options { width: 800.0, height: 480.0, ..Default::default() });
        window.content.add(&stack().margin(16).child(wrong.el).child(el));
        shots::draw("deployment_states", &window, size(800.0, 480.0));
    }

    /// Needs the internet
    #[test]
    #[ignore]
    fn names_are_checked_with_roblox() {
        platform::initialize();
        let wait = |input: &TextBox| {
            let input = input.clone();
            assert!(!input.el().is_enabled());
            platform::run_loop(move || input.el().is_enabled());
        };
        let current = |p: AppData| deployment::get_info_for(DEFAULT_CHANNEL, p.binary_type()).unwrap().version_guid;
        let (player, studio) = (current(AppData::Player), current(AppData::Studio));

        let (input, accept, latest, status) = version_card(AppData::Player).parts;
        for (name, problem) in [
            (MISSING, fmt!(S::Menu_Deployment_NotFound, MISSING)),
            (&studio, fmt!(S::Menu_Deployment_WrongProduct, "Roblox Studio", "Roblox")),
        ] {
            input.type_text(name);
            accept.click();
            wait(&input);
            assert_eq!(status.content(), problem);
            assert_eq!(chosen_version(AppData::Player), "");
        }
        input.type_text(&player.to_uppercase());
        accept.click();
        wait(&input);
        assert_eq!((chosen_version(AppData::Player), input.text()), (player.clone(), player.clone()));
        assert!(status.content().contains("uploaded") && latest.is_enabled());
        latest.click();
        assert_eq!((chosen_version(AppData::Player), input.text()), (String::new(), String::new()));

        let (input, accept, default, status) = channel_card().parts;
        input.type_text("nosuchchannelx");
        accept.click();
        wait(&input);
        assert_eq!(status.content(), fmt!(S::Menu_Deployment_Channel_NotFound, "nosuchchannelx"));
        input.type_text("LIVE");
        accept.click();
        wait(&input);
        assert_eq!(SETTINGS.with(|s| s.channel.clone()), DEFAULT_CHANNEL);
        assert!(status.content().contains(&player));
        default.click();
        assert_eq!(SETTINGS.with(|s| s.channel.clone()), "");
    }
}
