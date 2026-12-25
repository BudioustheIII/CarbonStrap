//! Things to click.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use super::basic::*;
use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Animated, Brush, Canvas, FAST},
    text::Symbol,
    theme::Res,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Appearance {
    #[default]
    Secondary,
    Primary,
    Danger,
    Success,
    Caution,
    Info,
    Transparent,
}

impl Appearance {
    /// The colour that fills the control, if it has one of its own
    pub fn fill(self) -> Option<Res> {
        match self {
            Self::Secondary | Self::Transparent => None,
            Self::Primary => Some(Res::SystemAccentColorSecondary),
            Self::Danger => Some(Res::PaletteRedColor),
            Self::Success => Some(Res::PaletteGreenColor),
            Self::Caution => Some(Res::PaletteOrangeColor),
            Self::Info => Some(Res::PaletteLightBlueColor),
        }
    }
}

pub fn button_look(appearance: Appearance, state: State) -> Look {
    if !state.enabled {
        return Look {
            background: Some(Res::ControlFillColorDisabled.into()),
            border: Some(Res::ControlStrokeColorDefault.into()),
            foreground: Some(Res::TextFillColorDisabled.into()),
        };
    }
    let elevation = Some(if state.pressed { Res::ControlStrokeColorDefault.into() } else { Brush::Elevation });
    let Some(fill) = appearance.fill() else {
        if appearance == Appearance::Transparent {
            let background = if state.hovered { Res::ControlFillColorSecondary } else { Res::ControlFillColorTransparent };
            return Look { background: Some(background.into()), border: None, foreground: None };
        }
        let background = match (state.pressed, state.hovered) {
            (true, _) => Res::ControlFillColorTertiary,
            (_, true) => Res::ControlFillColorSecondary,
            _ => Res::ControlFillColorDefault,
        };
        let foreground = if state.pressed { Res::TextFillColorSecondary } else { Res::TextFillColorPrimary };
        return Look { background: Some(background.into()), border: elevation, foreground: Some(foreground.into()) };
    };

    let opacity = match (state.pressed, state.hovered) {
        (true, _) => 0.7,
        (_, true) => 0.9,
        _ => 1.0,
    };
    let foreground =
        if appearance == Appearance::Primary { Res::TextOnAccentFillColorPrimary } else { Res::TextFillColorPrimary };
    Look { background: Some(Brush::ResOpacity(fill, opacity)), border: elevation, foreground: Some(foreground.into()) }
}

/// A button around any content
pub fn button_with(content: impl AsEl, appearance: Appearance) -> El {
    let el = boxed((11, 5, 11, 6), 4, move |s| button_look(appearance, s)).child(content);
    el.widget::<Boxed>().clickable.set(true);
    el.with(|p| {
        p.focusable = true;
        p.horizontal = Place::Start;
        p.vertical = Place::Center;
    })
}

pub fn button(label: impl Into<String>) -> El {
    button_styled(None, label, Appearance::Secondary)
}

pub fn primary_button(label: impl Into<String>) -> El {
    button_styled(None, label, Appearance::Primary)
}

pub fn icon_button(icon: Symbol, label: impl Into<String>) -> El {
    button_styled(Some(icon), label, Appearance::Secondary)
}

pub fn button_styled(icon: Option<Symbol>, label: impl Into<String>, appearance: Appearance) -> El {
    let label = text(label).el().clone().vertical(Place::Center);
    let content = match icon {
        Some(icon) => row().child(super::symbol(icon, 14).margin((0, 0, 8, 0)).vertical(Place::Center)).child(label),
        None => row().child(label),
    };
    button_with(content.centered(), appearance)
}

/// Replaces the text of a button made by the functions above
pub fn set_button_text(button: &El, label: &str) {
    if let Some(content) = button.children().first()
        && let Some(last) = content.children().last()
    {
        Label(last.clone()).set(label);
    }
}

/// Something that is on or off
#[derive(Default)]
pub struct Check {
    on: Cell<bool>,
    changed: RefCell<Vec<Rc<dyn Fn(bool)>>>,
}

pub trait Checkable: Widget {
    fn check(&self) -> &Check;
}

/// Common to switches, check boxes and buttons that stay pressed
pub trait CheckHandle: AsEl + Sized {
    fn check(&self) -> &Check;

    fn is_checked(&self) -> bool {
        self.check().on.get()
    }

    /// Does not tell the handlers
    fn set_checked(&self, on: bool) {
        if self.check().on.replace(on) != on {
            self.el().invalidate();
        }
    }

    fn checked(self, on: bool) -> Self {
        self.check().on.set(on);
        self
    }

    fn changed(self, handler: impl Fn(bool) + 'static) -> Self {
        self.check().changed.borrow_mut().push(Rc::new(handler));
        self
    }

    fn toggle(&self) {
        let on = !self.is_checked();
        self.set_checked(on);
        let handlers = self.check().changed.borrow().clone();
        for handler in handlers {
            handler(on);
        }
    }
}

macro_rules! check_handle {
    ($name:ident, $widget:ty) => {
        #[derive(Clone)]
        pub struct $name(pub El);

        impl AsEl for $name {
            fn el(&self) -> &El {
                &self.0
            }
        }

        impl CheckHandle for $name {
            fn check(&self) -> &Check {
                &self.0.widget::<$widget>().check
            }
        }
    };
}

/// Clicking toggles it. The handler must not keep the element alive.
fn toggle_on_click<T: CheckHandle + 'static>(handle: &T, wrap: fn(El) -> T) {
    let weak = Rc::downgrade(handle.el());
    handle.el().on_click(move || {
        if let Some(el) = weak.upgrade() {
            wrap(el).toggle();
        }
    });
}

#[derive(Default)]
pub struct SwitchWidget {
    check: Check,
    position: Animated,
}

check_handle!(Switch, SwitchWidget);

pub fn switch(on: bool) -> Switch {
    let handle = Switch(Element::new(SwitchWidget::default()).with(|p| {
        p.focusable = true;
        p.horizontal = Place::Start;
        p.vertical = Place::Center;
        p.width = Some(40.0);
        p.height = Some(20.0);
    }));
    toggle_on_click(&handle, Switch);
    handle.checked(on)
}

impl Widget for SwitchWidget {
    fn render(&self, el: &El, canvas: &mut Canvas) {
        let on = self.check.on.get();
        let enabled = el.is_enabled();
        let t = self.position.get(canvas, f32::from(u8::from(on)), FAST);
        let track = el.bounds();
        let knob = rect(track.w / 2.0 - 6.0 - 9.0 + 18.0 * t, track.h / 2.0 - 6.0, 12.0, 12.0);

        if t < 1.0 {
            canvas.push_layer(1.0 - t, None, None);
            if !enabled {
                canvas.fill(track, 10.0, Res::ControlStrokeColorDefault);
            } else if el.is_hovered() {
                canvas.fill(track, 10.0, Res::ControlFillColorSecondary);
            }
            let line = if enabled { Res::ControlStrokeColorTertiary } else { Res::ControlStrokeColorDefault };
            canvas.border(track, 1.0, 10.0, line);
            canvas.fill_ellipse(knob, line);
            canvas.pop_layer();
        }
        if t > 0.0 {
            canvas.push_layer(t, None, None);
            canvas.fill(track, 10.0, Brush::ResOpacity(Res::SystemAccentColorSecondary, if enabled { 1.0 } else { 0.6 }));
            canvas.fill_ellipse(knob, Brush::ResOpacity(Res::TextOnAccentFillColorPrimary, if enabled { 1.0 } else { 0.8 }));
            canvas.pop_layer();
        }
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        click_events(el, event)
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }
}

#[derive(Default)]
pub struct CheckBoxWidget {
    check: Check,
    mark: Animated,
}

check_handle!(CheckBox, CheckBoxWidget);

pub fn check_box(label: impl Into<String>, on: bool) -> CheckBox {
    let label = text(label).wrap().el().clone().margin((30, 0, 0, 0)).vertical(Place::Center);
    let handle = CheckBox(Element::new(CheckBoxWidget::default()).child(label).with(|p| {
        p.focusable = true;
        p.horizontal = Place::Start;
        p.vertical = Place::Center;
        p.min = size(120.0, 32.0);
    }));
    toggle_on_click(&handle, CheckBox);
    handle.checked(on)
}

impl Widget for CheckBoxWidget {
    fn render(&self, el: &El, canvas: &mut Canvas) {
        let on = self.check.on.get();
        let enabled = el.is_enabled();
        let area = rect(0.0, snap((el.size().h - 22.0) / 2.0), 22.0, 22.0);
        let t = self.mark.get(canvas, f32::from(u8::from(on)), FAST);

        let background = match (enabled, el.is_pressed(), el.is_hovered()) {
            (false, ..) => Res::ControlFillColorDisabled,
            (_, true, _) => Res::ControlFillColorTertiary,
            (_, _, true) => Res::ControlFillColorSecondary,
            _ => Res::ControlFillColorDefault,
        };
        if on {
            let fill =
                if enabled { Brush::from(Res::SystemAccentColorSecondary) } else { Res::ControlStrongFillColorDisabled.into() };
            canvas.fill(area, 4.0, fill);
        } else {
            canvas.fill(area, 4.0, background);
            let line = if enabled { Res::ControlStrongStrokeColorDefault } else { Res::ControlStrongStrokeColorDisabled };
            canvas.border(area, 1.0, 4.0, line);
        }
        if t > 0.0 {
            super::draw_symbol(canvas, Symbol::CHECKMARK48, 14.0, area, Brush::ResOpacity(Res::TextOnAccentFillColorPrimary, t));
        }
        if !enabled {
            canvas.foreground = Res::TextFillColorDisabled.into();
        }
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        click_events(el, event)
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }
}

#[derive(Default)]
pub struct ToggleButtonWidget {
    check: Check,
}

check_handle!(ToggleButton, ToggleButtonWidget);

pub fn toggle_button(label: impl Into<String>) -> ToggleButton {
    let label = text(label).el().clone().centered().margin((12, 6, 12, 7));
    let handle = ToggleButton(Element::new(ToggleButtonWidget::default()).child(label).with(|p| {
        p.focusable = true;
        p.horizontal = Place::Start;
        p.vertical = Place::Center;
    }));
    toggle_on_click(&handle, ToggleButton);
    handle
}

impl Widget for ToggleButtonWidget {
    fn render(&self, el: &El, canvas: &mut Canvas) {
        let enabled = el.is_enabled();
        let state = State {
            hovered: enabled && el.is_hovered(),
            pressed: enabled && el.is_pressed(),
            enabled,
            checked: self.check.on.get(),
        };
        let mut look = button_look(Appearance::Secondary, state);
        if state.checked && enabled {
            let opacity = if state.hovered { 0.8 } else { 1.0 };
            look.background = Some(Brush::ResOpacity(Res::SystemAccentColorSecondary, opacity));
            look.foreground = Some(Res::TextOnAccentFillColorPrimary.into());
        }
        if let Some(background) = &look.background {
            canvas.fill_brush(el.bounds(), 4.into(), background);
        }
        if let Some(line) = &look.border {
            canvas.border_brush(el.bounds(), 1.into(), 4.into(), line);
        }
        if let Some(foreground) = look.foreground {
            canvas.foreground = foreground;
        }
    }

    fn event(&self, el: &El, event: &Event) -> bool {
        click_events(el, event)
    }

    fn hit(&self, _: &El, _: Point) -> bool {
        true
    }
}

/// Something without any decoration that can be clicked
pub fn clickable(content: impl AsEl, look: impl Fn(State) -> Look + 'static) -> El {
    let el = boxed(0, 0, look).child(content);
    let widget = el.widget::<Boxed>();
    widget.clickable.set(true);
    widget.thickness.set(Thickness::default());
    el
}

/// The question mark behind a setting
pub fn help_link(url: &'static str) -> El {
    let look = |s: State| Look {
        background: Some(Res::ControlFillColorTransparent.into()),
        border: None,
        foreground: Some(if s.hovered { Res::SystemAccentColorTertiary } else { Res::SystemAccentColorSecondary }.into()),
    };
    clickable(symbol(Symbol::QUESTION_CIRCLE48, 14).margin((0, 1, 0, 0)), look)
        .margin((4, 0, 0, 0))
        .tooltip(crate::i18n::tr(crate::i18n::keys::Menu_MoreInfo))
        .with(|p| {
            p.focusable = true;
            p.cursor = Some(Cursor::Hand);
        })
        .clicked(|| crate::util::shell_execute_logged(url))
}

/// A link with a picture, large enough to be clicked like a button
pub fn link_button(icon: Symbol, label: impl Into<String>) -> El {
    let look = |s: State| Look {
        background: Some(if s.hovered { Res::ControlFillColorSecondary } else { Res::ControlFillColorTransparent }.into()),
        border: None,
        foreground: Some(
            match (s.enabled, s.pressed) {
                (false, _) => Res::TextFillColorDisabled,
                (_, true) => Res::SystemAccentColorTertiary,
                _ => Res::SystemAccentColorSecondary,
            }
            .into(),
        ),
    };
    let content = row()
        .child(super::symbol(icon, 14).margin((0, 0, 8, 0)).vertical(Place::Center))
        .child(text(label).vertical(Place::Center));
    let el = boxed((11, 5, 11, 6), 4, look).child(content.centered());
    el.widget::<Boxed>().clickable.set(true);
    el.with(|p| {
        p.focusable = true;
        p.cursor = Some(Cursor::Hand);
    })
}
