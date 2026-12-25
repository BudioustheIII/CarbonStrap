//! The loading screen: a small box that lists what is being done, one step below the other.
//!
//! It shows how the app starts, and it is also one of the styles for launching Roblox.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

use super::{
    controls::*,
    element::*,
    geometry::*,
    gfx::{Animated, Brush, Canvas, Effect, Pen},
    image::Image,
    platform,
    text::{LayoutOptions, MEDIUM, TextLayout, TextStyle, Trim},
    theme::{Color, Res},
    window::{Corner, Options, Window},
};
use crate::{
    app::{self, ErrorCode, SETTINGS, launch},
    enums::{BootstrapperStyle, LaunchMode},
    i18n::{keys as S, tr},
};

/// Distance between steps
const ROW: f32 = 34.0;
const BULLET: f32 = 4.0;
/// Space between a bullet and the lines at it
const GAP: f32 = 5.0;
/// Steps are not shown faster than this, so that they can be read
const PACE: Duration = Duration::from_millis(170);
const APPEAR: f32 = 0.28;
/// How long the last step stays before the next window opens
const HOLD: Duration = Duration::from_millis(320);

struct Step {
    text: String,
    appeared: Instant,
    done: Option<Instant>,
}

#[derive(Default)]
struct StepList {
    waiting: RefCell<VecDeque<String>>,
    steps: RefCell<Vec<Step>>,
    progress: Cell<Option<f32>>,
    failed: Cell<bool>,
    scroll: Animated,
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

fn since(canvas: &Canvas, start: Instant, duration: f32) -> f32 {
    if canvas.settled { 1.0 } else { (canvas.now.saturating_duration_since(start).as_secs_f32() / duration).min(1.0) }
}

impl StepList {
    /// The text that was added last
    fn latest(&self) -> Option<String> {
        self.waiting.borrow().back().cloned().or_else(|| self.steps.borrow().last().map(|s| s.text.clone()))
    }

    /// Moves steps from the queue to the screen
    fn reveal(&self, canvas: &Canvas) {
        let (mut waiting, mut steps) = (self.waiting.borrow_mut(), self.steps.borrow_mut());
        while !waiting.is_empty() {
            if let Some(last) = steps.last()
                && !canvas.settled
            {
                let shown = canvas.now.saturating_duration_since(last.appeared);
                if shown < PACE {
                    canvas.wake_in(PACE - shown);
                    return;
                }
            }
            if let Some(last) = steps.last_mut() {
                last.done = Some(canvas.now);
            }
            if let Some(text) = waiting.pop_front() {
                steps.push(Step { text, appeared: canvas.now, done: None });
            }
        }
    }

    fn is_calm(&self) -> bool {
        self.waiting.borrow().is_empty() && self.steps.borrow().last().is_none_or(|s| s.appeared.elapsed() >= HOLD)
    }

    fn draw_step(&self, canvas: &Canvas, style: &TextStyle, rtl: bool, area: Rect, y: f32, index: usize) {
        let steps = self.steps.borrow();
        let step = &steps[index];
        // steps that leave at the top fade out before they would be cut off
        let visible = ((y - 7.0) / (ROW / 2.0 - 7.0)).clamp(0.0, 1.0);
        let appeared = since(canvas, step.appeared, APPEAR);
        if appeared < 1.0 {
            canvas.animate();
        }
        let (line, rest) = (ease(appeared * 1.8), ease((appeared - 0.25) / 0.75));
        let done = step.done.map_or(0.0, |d| {
            let t = since(canvas, d, 0.2);
            if t < 1.0 {
                canvas.animate();
            }
            t
        });

        let center = point(area.x + 10.0, y);
        if index > 0 {
            let top = y - ROW + BULLET + GAP;
            let length = (ROW - 2.0 * (BULLET + GAP)) * line;
            canvas.line(
                point(center.x, top),
                point(center.x, top + length),
                &Pen::round(1.5),
                Brush::ResOpacity(Res::SystemAccentColorSecondary, 0.45 * visible),
            );
        }

        let colour = if self.failed.get() && step.done.is_none() { Res::PaletteRedColor } else { Res::SystemAccentColorSecondary };
        let circle = |radius: f32| rect(center.x - radius, center.y - radius, 2.0 * radius, 2.0 * radius);
        if done < 1.0 && !self.failed.get() {
            // the current step glows slowly
            let wave = if canvas.settled {
                0.5
            } else {
                canvas.animate();
                (step.appeared.elapsed().as_secs_f32() * 3.6).sin() * 0.5 + 0.5
            };
            let glow = (0.14 + 0.16 * wave) * (1.0 - done) * rest * visible;
            canvas.fill_ellipse(circle(BULLET + 2.0 + 2.0 * wave), Brush::ResOpacity(colour, glow));
        }
        canvas.fill_ellipse(circle(BULLET * rest), Brush::ResOpacity(colour, visible));

        // the text of finished steps steps back
        let left = area.x + 30.0;
        let mut width = area.right() - left;
        if let (Some(progress), None) = (self.progress.get(), step.done) {
            let percent = format!("{}%", (progress * 100.0).clamp(0.0, 100.0) as i32);
            let small = TextStyle { size: 12.0, ..style.clone() };
            let layout = TextLayout::new(&percent, &small, f32::INFINITY, LayoutOptions::default(), &[]);
            let at = rect(area.right() - layout.size.w, y - layout.size.h / 2.0, layout.size.w, layout.size.h);
            canvas.text(&layout, at, &Brush::ResOpacity(Res::TextFillColorSecondary, rest * visible));
            width -= layout.size.w + 12.0;
        }
        let options = LayoutOptions { trim: Trim::Character, right_to_left: rtl, ..Default::default() };
        let layout = TextLayout::new(&step.text, style, width.max(0.0), options, &[]);
        let at = rect(left, snap(y - layout.size.h / 2.0) - 6.0 * (1.0 - rest), width.max(0.0), layout.size.h);
        let part = rest * visible;
        if done < 1.0 {
            canvas.text(&layout, at, &Brush::ResOpacity(Res::TextFillColorPrimary, part * (1.0 - done)));
        }
        if done > 0.0 {
            canvas.text(&layout, at, &Brush::ResOpacity(Res::TextFillColorTertiary, part * done));
        }
    }
}

impl Widget for StepList {
    fn measure(&self, _: &El, available: Size) -> Size {
        available.min(size(200.0, ROW))
    }

    fn render(&self, el: &El, canvas: &mut Canvas) {
        self.reveal(canvas);
        let area = el.bounds();
        let count = self.steps.borrow().len();
        let hidden = (count as f32 * ROW - area.h).max(0.0);
        let scroll = self.scroll.get(canvas, hidden, Duration::from_millis(220));
        let style = el.text_style();
        let rtl = el.is_rtl();

        canvas.push_clip(area);
        for i in 0..count {
            let y = i as f32 * ROW + ROW / 2.0 - scroll;
            if y > 0.0 {
                self.draw_step(canvas, &style, rtl, area, y, i);
            }
        }
        canvas.pop_clip();
    }
}

type Handler = RefCell<Option<Rc<dyn Fn()>>>;

pub struct LoadingWindow {
    pub window: Rc<Window>,
    card: El,
    list: El,
    cancel: El,
    /// Called when the user closes the window or cancels
    on_cancel: Handler,
    closing: Cell<bool>,
}

pub const WIDTH: f32 = 360.0;
pub const HEIGHT: f32 = 336.0;
/// Space for the shadow around the box
const SHADOW: f32 = 24.0;

/// The box, its list and the button to cancel
fn build(icon: Option<Image>, title: &str) -> (El, El, El) {
    let list = Element::new(StepList::default()).row(1);
    let cancel = button(tr(S::Common_Cancel)).visible(false).horizontal(Place::End).column(1);
    let version = text(format!("v{}", app::VERSION)).font_size(11).foreground(Res::TextFillColorTertiary).vertical(Place::Center);
    let header = grid(&[AUTO, STAR], &[])
        .margin((0, 0, 0, 14))
        .child(image(icon).width(22).height(22).vertical(Place::Center))
        .child(text(title).trim().font_size(15).weight(MEDIUM).margin((10, 0, 0, 0)).vertical(Place::Center).column(1));
    let footer = grid(&[STAR, AUTO], &[]).min_height(32).margin((0, 12, 0, 0)).row(2).child(version).child(&cancel);

    let look = (Some(Brush::Res(Res::ApplicationBackgroundColor)), Some(Brush::Res(Res::ControlStrokeColorDefault)));
    let card = border(look.0, look.1, 1, (22, 20, 22, 16), 14)
        .foreground(Res::TextFillColorPrimary)
        .margin(SHADOW)
        .with(|p| {
            p.caption = true;
            p.effect = Some(Effect::Shadow { radius: 9.0, offset: point(0.0, 4.0), color: Color::BLACK, opacity: 0.35 });
        })
        .child(grid(&[STAR], &[AUTO, STAR, AUTO]).child(header).child(&list).child(footer));
    (card, list, cancel)
}

impl LoadingWindow {
    pub fn new(icon: Option<Image>, title: &str) -> Rc<Self> {
        let (card, list, cancel) = build(icon.clone(), title);

        // it draws its own corners and shadow, so that they are the same in every version of Windows
        let window = Window::new(Options {
            title: title.to_owned(),
            width: WIDTH + 2.0 * SHADOW,
            height: HEIGHT + 2.0 * SHADOW,
            background: None,
            bare: true,
            corner: Corner::Square,
            icon,
            ..Default::default()
        });
        window.content.add(&card);

        let appear = Animated::starting_at(0.0);
        card.set_motion(move |canvas, size| {
            let t = ease(appear.get(canvas, 1.0, Duration::from_millis(200)));
            let center = windows_numerics::Vector2 { X: size.w / 2.0, Y: size.h / 2.0 };
            (Matrix::scale_around(0.96 + 0.04 * t, 0.96 + 0.04 * t, center), t)
        });

        let this = Rc::new(Self { window, card, list, cancel, on_cancel: RefCell::default(), closing: Cell::new(false) });
        let weak = Rc::downgrade(&this);
        this.cancel.on_click(move || {
            if let Some(this) = weak.upgrade() {
                this.window.close();
            }
        });
        let weak = Rc::downgrade(&this);
        this.window.on_closing(move || {
            if let Some(this) = weak.upgrade()
                && !this.closing.replace(true)
            {
                let handler = this.on_cancel.borrow().clone();
                if let Some(handler) = handler {
                    handler();
                }
            }
            true
        });
        this
    }

    fn list(&self) -> &StepList {
        self.list.widget()
    }

    /// Adds a step below the others, unless it is already the current one
    pub fn add_step(&self, text: &str) {
        let list = self.list();
        if list.latest().as_deref() != Some(text) {
            list.waiting.borrow_mut().push_back(text.to_owned());
            list.progress.set(None);
            self.list.invalidate();
        }
    }

    /// How much of the current step is done
    pub fn set_progress(&self, progress: Option<f32>) {
        if self.list().progress.replace(progress) != progress {
            self.list.invalidate();
        }
    }

    pub fn set_failed(&self) {
        self.list().failed.set(true);
        self.list.invalidate();
    }

    pub fn set_cancel_enabled(&self, enabled: bool) {
        self.cancel.set_visible(enabled);
    }

    pub fn set_cancel_handler(&self, handler: impl Fn() + 'static) {
        *self.on_cancel.borrow_mut() = Some(Rc::new(handler));
    }

    /// Lets the user see the steps that are still waiting
    fn catch_up(&self) {
        let limit = Instant::now() + Duration::from_secs(3);
        let timer = platform::set_interval(Duration::from_millis(15), || {});
        platform::run_loop(|| self.list().is_calm() || self.window.is_closed() || Instant::now() > limit);
        platform::cancel_timer(timer);
    }

    /// Closes the window without treating it as cancelled
    pub fn close(&self) {
        self.closing.set(true);
        self.window.destroy();
    }

    /// Waits until the window is closed
    pub fn show(&self) {
        if self.window.is_open() {
            platform::run_loop(|| self.window.is_closed());
        } else if !self.window.is_closed() {
            self.window.show_dialog();
        }
    }
}

// starting the app

thread_local! {
    static STARTING: RefCell<Option<Rc<LoadingWindow>>> = const { RefCell::new(None) };
}

/// Whether this start opens a window that the user is waiting for
fn is_wanted() -> bool {
    let launch = launch();
    let in_background = app::quiet() || launch.watcher.active || launch.background_updater.active || launch.uninstall.active;
    let launches_roblox = launch.roblox_launch_mode != LaunchMode::None && !launch.menu.active;
    // other styles have a window of their own for that
    !in_background && (!launches_roblox || SETTINGS.with(|s| s.bootstrapper_style) == BootstrapperStyle::TimelineDialog)
}

/// Opens the loading screen with the steps that are already done
pub fn start(done: &[String]) {
    if !is_wanted() || STARTING.with_borrow(|s| s.is_some()) {
        return;
    }
    let launches_roblox = launch().roblox_launch_mode != LaunchMode::None && !launch().menu.active;
    let new = if launches_roblox {
        for_roblox()
    } else {
        LoadingWindow::new(super::image::Picture::load(crate::assets::APP_ICON).ok(), app::PROJECT_NAME)
    };
    new.set_cancel_handler(|| app::terminate(ErrorCode::Success));
    for step in done {
        new.add_step(step);
    }
    new.window.show();
    STARTING.set(Some(new));
}

/// The current step while the app starts
pub fn step(text: &str) {
    let current = STARTING.with_borrow(|s| s.clone());
    if let Some(current) = current {
        current.add_step(text);
    }
}

/// Closes the loading screen, because the next window is about to open
pub fn finish() {
    if let Some(current) = STARTING.take() {
        current.catch_up();
        current.close();
    }
}

fn for_roblox() -> Rc<LoadingWindow> {
    LoadingWindow::new(Some(super::bootstrapper::icon()), &SETTINGS.with(|s| s.bootstrapper_title.clone()))
}

/// The window for launching Roblox. It continues the list if the app has just been started for that.
pub fn take_for_roblox() -> Rc<LoadingWindow> {
    STARTING.take().filter(|s| !s.window.is_closed()).unwrap_or_else(for_roblox)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{theme::Palette, window::draw_to_file};

    fn accent() -> Color {
        crate::ui::theme::argb(0xFF00_78D4)
    }

    /// Writes pictures if CARBONSTRAP_SHOTS names a folder
    fn draw(name: &str, root: &El, area: Size, dark: bool) {
        if let Some(folder) = std::env::var_os("CARBONSTRAP_SHOTS") {
            let path = std::path::Path::new(&folder).join(format!("{name}.png"));
            draw_to_file(root, area, Rc::new(Palette::new(dark, accent())), &path);
        }
    }

    #[test]
    fn steps_follow_each_other() {
        let icon = crate::ui::image::Picture::load(crate::assets::APP_ICON).ok();
        for dark in [true, false] {
            let (card, list, cancel) = build(icon.clone(), "CarbonStrap");
            let steps = ["Finding installation", "Loading settings", "Loading FastFlags", "Checking installed version"];
            list.widget::<StepList>().waiting.borrow_mut().extend(steps.map(String::from));
            let area = size(WIDTH + 2.0 * SHADOW, HEIGHT + 2.0 * SHADOW);
            draw(if dark { "loading_dark" } else { "loading_light" }, &card, area, dark);

            let more = ["Connecting to Roblox...", "Upgrading Roblox...", "Applying Roblox modifications..."];
            list.widget::<StepList>().waiting.borrow_mut().extend(more.map(String::from));
            list.widget::<StepList>().progress.set(Some(0.42));
            cancel.set_visible(true);
            draw(if dark { "loading_roblox_dark" } else { "loading_roblox_light" }, &card, area, dark);
        }
    }

    /// Opens a real window for a moment: cargo test real_window -- --ignored
    #[test]
    #[ignore = "opens a window on the screen"]
    fn real_window() {
        platform::initialize();
        let window = LoadingWindow::new(crate::ui::image::Picture::load(crate::assets::APP_ICON).ok(), "CarbonStrap");
        window.window.show();
        for text in ["Finding installation", "Loading settings", "Loading FastFlags"] {
            window.add_step(text);
        }
        let folder = std::env::var_os("CARBONSTRAP_SHOTS").expect("CARBONSTRAP_SHOTS is not set");
        for i in 0..4 {
            let until = Instant::now() + Duration::from_millis(230);
            let timer = platform::set_interval(Duration::from_millis(15), || {});
            platform::run_loop(|| Instant::now() > until);
            platform::cancel_timer(timer);
            crate::ui::window::capture(&window.window, &std::path::Path::new(&folder).join(format!("real_{i}.png")));
        }
        window.add_step("Opening menu");
        let start = Instant::now();
        window.catch_up();
        assert!(window.list().is_calm() && start.elapsed() < Duration::from_secs(2));
        window.close();
        assert!(window.window.is_closed());
    }

    #[test]
    fn repeated_steps_are_shown_once() {
        let window = LoadingWindow::new(None, "Test");
        for text in ["One", "One", "Two", "One"] {
            window.add_step(text);
        }
        assert_eq!(window.list().waiting.borrow().len(), 3);
        assert!(!window.list().is_calm());
    }
}
