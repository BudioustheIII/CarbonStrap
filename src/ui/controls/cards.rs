//! Boxes that group settings.

use std::{
    cell::Cell,
    rc::Rc,
};

use super::{basic::*, button::*, markdown};
use crate::ui::{
    element::*,
    geometry::*,
    gfx::{Animated, Brush, FAST},
    text::{BOLD, MEDIUM, Symbol},
    theme::Res,
};

pub fn card(content: impl AsEl) -> El {
    border(Some(Res::ControlFillColorDefault.into()), Some(Brush::Elevation), 1, (14, 16), 4).child(content)
}

/// Text with a second, smaller line below it
pub fn title_and_description(title: String, description: Option<El>) -> El {
    stack().child(text(title).wrap()).child_if(description.map(|d| d.margin((0, 2, 0, 0)).font_size(12)))
}

/// A setting: its name, an explanation, and something to change it
pub fn option(title: impl Into<String>, description: Option<&str>, help: Option<&'static str>, control: impl AsEl) -> El {
    let title = grid(&[AUTO, AUTO], &[]).child(text(title)).child_if(help.map(|h| help_link(h).column(1)));
    let texts = stack()
        .vertical(Place::Center)
        .child(title)
        .child_if(description.map(|d| {
            markdown(d).wrap().margin((0, 2, 0, 0)).font_size(12).foreground(Res::TextFillColorTertiary)
        }));
    let holder = panel().vertical(Place::Center).margin((16, 0, 0, 0)).child(control);
    card(grid(&[STAR, AUTO], &[]).child(texts).child(holder.column(1))).margin((0, 8, 0, 0))
}

/// A large button with an arrow
pub fn card_action(icon: impl Into<Option<Symbol>>, content: impl AsEl, chevron: bool) -> El {
    let look = |s: State| Look {
        background: Some(
            match (s.enabled, s.pressed, s.hovered) {
                (false, ..) => Res::ControlFillColorDisabled,
                (_, true, _) => Res::ControlFillColorTertiary,
                (_, _, true) => Res::ControlFillColorSecondary,
                _ => Res::ControlFillColorDefault,
            }
            .into(),
        ),
        border: Some(Brush::Elevation),
        foreground: Some(if s.enabled { Res::TextFillColorPrimary } else { Res::TextFillColorDisabled }.into()),
    };
    let content = grid(&[AUTO, STAR, AUTO], &[])
        .child_if(icon.into().map(|i| symbol(i, 24).margin((0, 0, 14, 0)).vertical(Place::Center)))
        .child(panel().vertical(Place::Center).child(content).column(1))
        .child_if(chevron.then(|| {
            symbol(Symbol::CHEVRON_RIGHT24, 16).margin((4, 0, 0, 0)).vertical(Place::Center).column(2)
        }));
    let el = boxed((16, 13, 16, 12), 4, look).child(content);
    el.widget::<Boxed>().clickable.set(true);
    el.with(|p| p.focusable = true)
}

/// Shrinks its content to nothing and back
struct Collapse {
    open: Cell<bool>,
    height: Animated,
    now: Cell<f32>,
}

impl Widget for Collapse {
    fn measure(&self, el: &El, available: Size) -> Size {
        let full = measure_children(el, size(available.w, f32::INFINITY));
        size(full.w, full.h * self.now.get())
    }

    fn arrange(&self, el: &El, area: Size) -> Size {
        for child in el.children().iter() {
            let full = child.measure(size(area.w, f32::INFINITY));
            child.arrange(rect(0.0, 0.0, area.w, full.h));
        }
        area
    }

    fn clip(&self, el: &El) -> Option<Rect> {
        // borders of what is inside may touch the edge
        (self.now.get() < 1.0).then(|| el.bounds())
    }
}

#[derive(Clone)]
pub struct Expander {
    pub el: El,
    collapse: El,
    arrow: Rc<Cell<bool>>,
}

impl AsEl for Expander {
    fn el(&self) -> &El {
        &self.el
    }
}

/// The arrow that turns when something opens
fn arrow(open: Rc<Cell<bool>>, glyph: Symbol, glyph_size: f32) -> El {
    let el = symbol(glyph, glyph_size).el().clone().vertical(Place::Center);
    let turn = Animated::default();
    el.set_motion(move |canvas, size| {
        let angle = turn.get(canvas, if open.get() { 180.0 } else { 0.0 }, FAST);
        let center = windows_numerics::Vector2 { X: size.w / 2.0, Y: size.h / 2.0 };
        (Matrix::rotation_around(angle, center), 1.0)
    });
    el
}

fn expander_with(
    icon: Option<Symbol>,
    header: impl AsEl,
    content: impl AsEl,
    open: bool,
    padding: Thickness,
    toggles: bool,
) -> Expander {
    let arrow_state = Rc::new(Cell::new(open));
    let collapse = Element::new(Collapse {
        open: Cell::new(open),
        height: Animated::starting_at(f32::from(u8::from(open))),
        now: Cell::new(f32::from(u8::from(open))),
    });
    let inner = border(None, Some(Brush::Elevation), (0, 1, 0, 0), padding, 0).child(content);
    collapse.add(&inner);
    // the height is part of the layout, so it has to be looked at in every frame
    let weak = Rc::downgrade(&collapse);
    collapse.set_motion(move |canvas, _| {
        let Some(el) = weak.upgrade() else {
            return (Matrix::identity(), 1.0);
        };
        let widget = el.widget::<Collapse>();
        let height = widget.height.get(canvas, f32::from(u8::from(widget.open.get())), FAST);
        if widget.now.replace(height) != height {
            let el = el.clone();
            crate::ui::platform::defer(move || el.invalidate_layout());
        }
        (Matrix::identity(), height)
    });

    let header_row = grid(&[AUTO, STAR, AUTO], &[])
        .child_if(icon.map(|i| symbol(i, 24).margin((0, 0, 14, 0)).vertical(Place::Center)))
        .child(panel().vertical(Place::Center).child(header).column(1))
        .child_if(toggles.then(|| arrow(arrow_state.clone(), Symbol::CHEVRON_DOWN24, 16.0).margin((4, 0, 0, 0)).column(2)));

    let head = boxed(padding, 4, move |s| Look {
        background: (toggles && s.hovered).then(|| Res::ControlFillColorSecondary.into()),
        border: None,
        foreground: None,
    })
    .child(header_row);
    head.widget::<Boxed>().thickness.set(Thickness::default());

    let el = border(Some(Res::ControlFillColorDefault.into()), Some(Brush::Elevation), 1, 0, 4)
        .child(stack().child(&head).child(&collapse));
    let expander = Expander { el, collapse, arrow: arrow_state };
    if toggles {
        head.widget::<Boxed>().clickable.set(true);
        head.props.borrow_mut().focusable = true;
        let (collapse, state) = (Rc::downgrade(&expander.collapse), expander.arrow.clone());
        head.on_click(move || {
            if let Some(collapse) = collapse.upgrade() {
                set_open(&collapse, &state, !state.get());
            }
        });
    }
    expander
}

fn set_open(collapse: &El, state: &Cell<bool>, open: bool) {
    state.set(open);
    let widget = collapse.widget::<Collapse>();
    widget.open.set(open);
    if collapse.window().is_none() {
        // nothing draws it, so it cannot be animated
        widget.now.set(f32::from(u8::from(open)));
    }
    collapse.invalidate_layout();
}

/// A card with more settings below its header
pub fn card_expander(icon: Option<Symbol>, header: impl AsEl, content: impl AsEl, open: bool) -> Expander {
    expander_with(icon, header, content, open, (16, 13, 16, 12).into(), true)
}

/// A card that only the program opens
pub fn fixed_card_expander(header: impl AsEl, content: impl AsEl, open: bool) -> Expander {
    expander_with(None, header, content, open, (16, 13, 16, 12).into(), false)
}

pub fn expander(icon: Symbol, title: impl Into<String>, content: impl AsEl, open: bool) -> Expander {
    let header = row().child(symbol(icon, 14).margin((0, 0, 8, 0)).vertical(Place::Center)).child(text(title));
    expander_with(None, header, content, open, 11.into(), true)
}

impl Expander {
    pub fn set_open(&self, open: bool) {
        set_open(&self.collapse, &self.arrow, open);
    }

    pub fn is_open(&self) -> bool {
        self.arrow.get()
    }
}

/// A coloured note
pub fn info_bar(warning: bool, padding: impl Into<Thickness>, title: impl Into<String>, message: impl Into<String>) -> El {
    let (icon, colour, background) = if warning {
        ('\u{F3F1}', Res::PaletteBrownColor, Res::SystemFillColorCautionBackground)
    } else {
        ('\u{F4AB}', Res::PaletteBlueColor, Res::SystemFillColorNeutralBackground)
    };
    let content = grid(&[AUTO, AUTO, STAR], &[])
        .child(symbol(Symbol::filled(icon), 20).margin((0, 0, 10, 0)).foreground(colour).vertical(Place::Center))
        .child(text(title).margin((0, 0, 10, 0)).weight(BOLD).vertical(Place::Center).column(1))
        .child(text(message).wrap().vertical(Place::Center).column(2));
    border(Some(background.into()), Some(Brush::Elevation), 1, padding, 4).child(content)
}

/// A short, coloured remark
pub fn badge(appearance: Appearance, padding: impl Into<Thickness>, content: impl AsEl) -> El {
    let background = appearance.fill().unwrap_or(Res::ControlFillColorDefault);
    border(Some(background.into()), Some(Brush::Elevation), 1, padding, 4).child(content)
}

/// Title of a group of settings
pub fn heading(title: impl Into<String>) -> El {
    text(title).el().clone().font_size(20).weight(MEDIUM)
}
