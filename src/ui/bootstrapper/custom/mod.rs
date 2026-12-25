//! Launch styles that users have written in XML.

pub mod values;

use std::{path::PathBuf, rc::Rc};

use roxmltree::Node;
use windows_numerics::Matrix3x2;

use self::values::*;
use super::{
    CancelHandler, State,
    drawn::{Drawn, show_progress},
    icon,
};
use crate::{
    app::{self, SETTINGS, VERSION},
    error::{Error, Kind, Result},
    fmt,
    frontend::{self, Buttons, Image as Picto},
    i18n::{self, keys as S},
    logger, paths,
    ui::{
        controls::*,
        element::*,
        geometry::*,
        gfx::{Brush, Cap, Effect, Gradient, ImageBrush, Join, Pen, Spread, Stretch, Tile},
        image::{Image, Picture},
        text::{Align, Font, Trim, Wrap},
        theme::{Color, Palette, Res},
        window::{Corner, Options},
    },
};

const ROOT: &str = "BloxstrapCustomBootstrapper";
const THEME_VERSION: u32 = 1;
const MAX_ELEMENTS: usize = 100;

/// What an element of the XML turns into
enum Part {
    Element(El),
    /// Something that changes the window and is not part of the content
    Window,
    Brush(Brush),
    Stop(f32, Color),
    Transform(Matrix),
    Effect(Effect),
    Row(Track),
    Column(Track),
}

type Update = Box<dyn Fn(&State)>;

/// Settings of the title bar
struct TitleBar {
    props: Props,
    padding: Thickness,
    background: Option<Brush>,
    title: String,
    minimize: bool,
    close: bool,
}

struct Reader {
    folder: PathBuf,
    names: Vec<String>,
    updates: Vec<Update>,
    title_bar: Option<TitleBar>,
    /// Buttons that cancel, which need the window
    cancel: Vec<El>,
}

/// What all controls have in common
struct Control {
    props: Props,
    padding: Option<Thickness>,
    thickness: Option<Thickness>,
    background: Option<Brush>,
    border: Option<Brush>,
}

fn name_of(node: Node) -> String {
    let name = node.tag_name();
    match name.namespace() {
        Some(space) => format!("{{{space}}}{}", name.name()),
        None => name.name().to_owned(),
    }
}

fn elements<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(Node::is_element)
}

/// `Element.Name` inside of an element
fn property<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    let wanted = format!("{}.{name}", name_of(node));
    elements(node).find(|n| name_of(*n) == wanted)
}

fn is_property_of(child: Node, parent: &str) -> bool {
    name_of(child).strip_prefix(parent).is_some_and(|rest| rest.starts_with('.'))
}

/// The first thing in a property, which has to be an element
fn first_element<'a, 'i>(property: Node<'a, 'i>, owner: Node, name: &str) -> Result<Node<'a, 'i>> {
    let mut content = property.children().filter(|n| !n.is_comment() && !n.text().is_some_and(|t| n.is_text() && t.trim().is_empty()));
    content.next().filter(Node::is_element).ok_or_else(|| error("ElementAttributeMissingChild", &[&name_of(owner), &name]))
}

fn missing(node: Node, name: &str) -> Error {
    error("ElementAttributeMissing", &[&name_of(node), &name])
}

fn read<T: Value>(node: Node, name: &str, default: T) -> Result<T> {
    node.attribute(name).map_or(Ok(default), T::read)
}

/// Errors of these also name the attribute
fn convert<T: Value>(node: Node, name: &str) -> Result<Option<T>> {
    let Some(text) = node.attribute(name) else { return Ok(None) };
    T::read(text)
        .map(Some)
        .map_err(|e| error("ElementAttributeConversionError", &[&name_of(node), &name, &e.message]).with_inner(e))
}

/// One of the texts of the app, if it is written like `{Common.Cancel}`
fn translated(text: &str) -> String {
    match text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        Some("Version") => VERSION.to_owned(),
        Some(name) => i18n::tr_name(name),
        None => text.to_owned(),
    }
}

fn font_weight(node: Node) -> Result<u16> {
    Ok(match node.attribute("FontWeight").filter(|v| !v.is_empty()).unwrap_or("Normal") {
        "Thin" => 100,
        "ExtraLight" | "UltraLight" => 200,
        "Normal" | "Regular" => 400,
        "Medium" => 500,
        "DemiBold" | "SemiBold" => 600,
        "Bold" => 700,
        "ExtraBold" | "UltraBold" => 800,
        "Black" | "Heavy" => 900,
        "ExtraBlack" | "UltraBlack" => 950,
        other => return Err(error("UnknownEnumValue", &[&name_of(node), &"FontWeight", &other])),
    })
}

fn is_italic(node: Node) -> Result<bool> {
    match node.attribute("FontStyle").filter(|v| !v.is_empty()).unwrap_or("Normal") {
        "Normal" => Ok(false),
        "Italic" | "Oblique" => Ok(true),
        other => Err(error("UnknownEnumValue", &[&name_of(node), &"FontStyle", &other])),
    }
}

/// Transforms happen around a point
fn around(node: Node, matrix: Matrix) -> Result<Matrix> {
    let (x, y) = (read(node, "CenterX", 0.0)? as f32, read(node, "CenterY", 0.0)? as f32);
    Ok(Matrix3x2::translation(-x, -y) * matrix * Matrix3x2::translation(x, y))
}

/// Where a picture is
enum Source {
    Icon,
    File(PathBuf),
}

impl Reader {
    fn new(folder: PathBuf) -> Self {
        Self { folder, names: Vec::new(), updates: Vec::new(), title_bar: None, cancel: Vec::new() }
    }

    fn full_path(&self, text: &str) -> String {
        text.replace("theme://", &format!("{}\\", self.folder.display()))
    }

    // reading any element

    fn part(&mut self, node: Node) -> Result<Part> {
        let number = |name, default| read::<f64>(node, name, default).map(|v| v as f32);
        Ok(match name_of(node).as_str() {
            // a second one would be inside of the first
            ROOT => return Err(self.unexpected(node)),
            "TitleBar" => self.title_bar(node)?,
            "Button" => Part::Element(self.button(node)?),
            "ProgressBar" => Part::Element(self.progress(node, false)?),
            "ProgressRing" => Part::Element(self.progress(node, true)?),
            "TextBlock" | "MarkdownTextBlock" => Part::Element(self.text_block(node)?),
            "Image" => Part::Element(self.image(node)?),
            "Grid" => Part::Element(self.grid(node)?),
            "StackPanel" => Part::Element(self.stack_panel(node)?),
            "Border" => Part::Element(self.border(node)?),
            "Ellipse" | "Line" | "Rectangle" => Part::Element(self.shape(node)?),
            "SolidColorBrush" => {
                let opacity = read(node, "Opacity", 1.0)?;
                Part::Brush(with_opacity(convert(node, "Color")?.unwrap_or(Color::TRANSPARENT), opacity).into())
            }
            "ImageBrush" => Part::Brush(self.image_brush(node)?),
            "LinearGradientBrush" => Part::Brush(self.gradient(node)?),
            "GradientStop" => {
                let colour = convert(node, "Color")?.unwrap_or(Color::TRANSPARENT);
                Part::Stop(number("Offset", 0.0)?, colour)
            }
            "ScaleTransform" => {
                Part::Transform(around(node, Matrix3x2::scale(number("ScaleX", 1.0)?, number("ScaleY", 1.0)?))?)
            }
            "SkewTransform" => {
                let (x, y) = (number("AngleX", 0.0)?.to_radians().tan(), number("AngleY", 0.0)?.to_radians().tan());
                Part::Transform(around(node, Matrix { M11: 1.0, M12: y, M21: x, M22: 1.0, M31: 0.0, M32: 0.0 })?)
            }
            "RotateTransform" => {
                let (sin, cos) = number("Angle", 0.0)?.to_radians().sin_cos();
                Part::Transform(around(node, Matrix { M11: cos, M12: sin, M21: -sin, M22: cos, M31: 0.0, M32: 0.0 })?)
            }
            "TranslateTransform" => Part::Transform(Matrix3x2::translation(number("X", 0.0)?, number("Y", 0.0)?)),
            "BlurEffect" => {
                read(node, "KernelType", Kernel)?;
                let radius = number("Radius", 5.0)?;
                read(node, "RenderingBias", Ignored)?;
                Part::Effect(Effect::Blur { radius })
            }
            "DropShadowEffect" => {
                let (radius, depth) = (number("BlurRadius", 5.0)?, number("ShadowDepth", 5.0)?);
                let (sin, cos) = number("Direction", 315.0)?.to_radians().sin_cos();
                let opacity = number("Opacity", 1.0)?;
                read(node, "RenderingBias", Ignored)?;
                let color = convert(node, "Color")?.unwrap_or(Color::BLACK);
                Part::Effect(Effect::Shadow { radius, offset: point(cos * depth, -sin * depth), color, opacity })
            }
            "RowDefinition" => Part::Row(self.track(node, "Height")?),
            "ColumnDefinition" => Part::Column(self.track(node, "Width")?),
            _ => return Err(error("UnknownElement", &[&name_of(node)])),
        })
    }

    fn unexpected(&self, node: Node) -> Error {
        let parent = node.parent_element().map(name_of).unwrap_or_default();
        error("ElementInvalidChild", &[&parent, &name_of(node)])
    }

    /// Reads an element that has to be visible. None if it only changes the window.
    fn element(&mut self, node: Node) -> Result<Option<El>> {
        match self.part(node)? {
            Part::Element(el) => Ok(Some(el)),
            Part::Window => Ok(None),
            _ => Err(self.unexpected(node)),
        }
    }

    fn brush(&mut self, node: Node, name: &str) -> Result<Option<Brush>> {
        if let Some(text) = node.attribute(name) {
            if let Some(resource) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
                return Ok(theme_brush(resource));
            }
            return Ok(convert::<Color>(node, name)?.map(Into::into));
        }
        let Some(content) = property(node, name) else { return Ok(None) };
        let first = first_element(content, node, name)?;
        match self.part(first)? {
            Part::Brush(brush) => Ok(Some(brush)),
            _ => Err(self.unexpected(first)),
        }
    }

    fn transform(&mut self, node: Node, name: &str) -> Result<Option<Matrix>> {
        let Some(content) = property(node, name) else { return Ok(None) };
        let mut all = Matrix::identity();
        for child in elements(content) {
            match self.part(child)? {
                Part::Transform(matrix) => all = all * matrix,
                _ => return Err(self.unexpected(child)),
            }
        }
        Ok(Some(all))
    }

    fn effect(&mut self, node: Node) -> Result<Option<Effect>> {
        let Some(content) = property(node, "Effect") else { return Ok(None) };
        if elements(content).count() > 1 {
            return Err(error("ElementAttributeMultipleChildren", &[&name_of(node), &"Effect"]));
        }
        let Some(child) = elements(content).next() else { return Ok(None) };
        match self.part(child)? {
            Part::Effect(effect) => Ok(Some(effect)),
            _ => Err(self.unexpected(child)),
        }
    }

    // properties that many elements have

    fn register_name(&mut self, node: Node, name: &str) -> Result<()> {
        if self.names.iter().any(|n| n == name) {
            return Err(Error::other(format!("{} has duplicate name {name}", name_of(node))));
        }
        let is_valid = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !is_valid {
            return Err(Error::other(format!("'{name}' is not a valid value for property 'Name'.")));
        }
        self.names.push(name.to_owned());
        Ok(())
    }

    fn framework_element(&mut self, node: Node) -> Result<Props> {
        if let Some(name) = node.attribute("Name") {
            self.register_name(node, name)?;
        }
        let length = |name: &str| -> Result<Option<f32>> {
            let value = read(node, name, f64::NAN)?;
            if value < 0.0 || value.is_infinite() {
                return Err(Error::other(format!("'{value}' is not a valid value for property '{name}'.")));
            }
            Ok((!value.is_nan()).then_some(value as f32))
        };
        let cell = |name: &str, default: i32, min: i32| -> Result<usize> {
            let value = read(node, &format!("Grid.{name}"), default)?;
            if value < min {
                return Err(Error::other(format!("'{value}' is not a valid value for property '{name}'.")));
            }
            Ok(value as usize)
        };
        let mut props = Props {
            visibility: read(node, "Visibility", Visibility::Visible)?,
            enabled: read(node, "IsEnabled", true)?,
            margin: convert(node, "Margin")?.unwrap_or_default(),
            height: length("Height")?,
            width: length("Width")?,
            // stretching everything would not be useful here
            horizontal: read(node, "HorizontalAlignment", Horizontal(Place::Start))?.0,
            vertical: read(node, "VerticalAlignment", Vertical(Place::Start))?.0,
            opacity: read(node, "Opacity", 1.0)?.clamp(0.0, 1.0) as f32,
            ..Default::default()
        };
        props.opacity_mask = self.brush(node, "OpacityMask")?;
        props.transform_origin = convert(node, "RenderTransformOrigin")?.unwrap_or_default();
        props.z = read(node, "Panel.ZIndex", 0)?;
        for (is_wrong, problem, limit) in [
            (props.z < 0, "ElementAttributeMustBeLargerThanMin", 0),
            (props.z > 1000, "ElementAttributeMustBeSmallerThanMax", 1000),
        ] {
            if is_wrong {
                return Err(error(problem, &[&name_of(node), &"Panel.ZIndex", &limit]));
            }
        }
        props.row = cell("Row", 0, 0)?;
        props.row_span = cell("RowSpan", 1, 1)?;
        props.column = cell("Column", 0, 0)?;
        props.column_span = cell("ColumnSpan", 1, 1)?;
        props.render_transform = self.transform(node, "RenderTransform")?;
        props.layout_transform = self.transform(node, "LayoutTransform")?;
        props.effect = self.effect(node)?;
        Ok(props)
    }

    fn font_properties(&self, node: Node, props: &mut Props) -> Result<()> {
        if let Some(size) = node.attribute("FontSize") {
            let value = f64::read(size)?;
            if value <= 0.0 || !value.is_finite() {
                return Err(Error::other(format!("'{value}' is not a valid value for property 'FontSize'.")));
            }
            props.font_size = Some(value as f32);
        }
        props.font_weight = Some(font_weight(node)?);
        props.italic = Some(is_italic(node)?);
        props.font = node.attribute("FontFamily").map(|f| Font::parse(&self.full_path(f)));
        Ok(())
    }

    fn control(&mut self, node: Node) -> Result<Control> {
        let mut props = self.framework_element(node)?;
        let (padding, thickness) = (convert(node, "Padding")?, convert(node, "BorderThickness")?);
        props.foreground = self.brush(node, "Foreground")?;
        let (background, border) = (self.brush(node, "Background")?, self.brush(node, "BorderBrush")?);
        self.font_properties(node, &mut props)?;
        Ok(Control { props, padding, thickness, background, border })
    }

    // pictures and brushes

    fn source(&self, node: Node, name: &str) -> Result<Source> {
        let text = node.attribute(name).ok_or_else(|| missing(node, name))?;
        if text == "{Icon}" {
            return Ok(Source::Icon);
        }
        let path = self.full_path(text);
        let path = path.trim();
        let scheme = path.split_once(':').map(|(s, _)| s).filter(|s| {
            s.len() > 1
                && s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        });
        match scheme {
            Some(scheme) if scheme.eq_ignore_ascii_case("file") => {
                let path = path[5..].trim_start_matches('/');
                Ok(Source::File(PathBuf::from(unescape(path).replace('/', "\\"))))
            }
            Some(scheme) => {
                Err(error("ElementAttributeBlacklistedUriScheme", &[&name_of(node), &name, &scheme.to_lowercase()]))
            }
            None if std::path::Path::new(path).is_absolute() => Ok(Source::File(PathBuf::from(path))),
            None => Err(Error::new(Kind::InvalidOperation, "This operation is not supported for a relative URI.")),
        }
    }

    fn picture(source: Source) -> Result<Image> {
        match source {
            Source::Icon => Ok(icon()),
            Source::File(path) => Picture::load_file(&path)
                .map_err(|e| error("ElementTypeCreationFailed", &[&"Image", &"BitmapImage", &e.message]).with_inner(e)),
        }
    }

    fn image_brush(&mut self, node: Node) -> Result<Brush> {
        let whole = rect(0.0, 0.0, 1.0, 1.0);
        let brush = ImageBrush {
            opacity: read(node, "Opacity", 1.0)?.clamp(0.0, 1.0) as f32,
            align: (read(node, "AlignmentX", AlignX(0.5))?.0, read(node, "AlignmentY", AlignY(0.5))?.0),
            stretch: read(node, "Stretch", Stretch::Fill)?,
            tile: read(node, "TileMode", Tile::None)?,
            viewbox_relative: read(node, "ViewboxUnits", Relative(true))?.0,
            viewport_relative: read(node, "ViewportUnits", Relative(true))?.0,
            viewbox: convert(node, "Viewbox")?.unwrap_or(whole),
            viewport: convert(node, "Viewport")?.unwrap_or(whole),
            image: Self::picture(self.source(node, "ImageSource")?)?,
        };
        Ok(Brush::Image(Rc::new(brush)))
    }

    fn gradient(&mut self, node: Node) -> Result<Brush> {
        let mut gradient = Gradient {
            opacity: read(node, "Opacity", 1.0)?.clamp(0.0, 1.0) as f32,
            start: convert(node, "StartPoint")?.unwrap_or_default(),
            end: convert(node, "EndPoint")?.unwrap_or(point(1.0, 1.0)),
            linear_light: read(node, "ColorInterpolationMode", LinearLight(false))?.0,
            relative: read(node, "MappingMode", Relative(true))?.0,
            spread: read(node, "SpreadMethod", Spread::Pad)?,
            stops: Vec::new(),
        };
        for child in elements(node) {
            match self.part(child)? {
                Part::Stop(offset, colour) => gradient.stops.push((offset, colour)),
                _ => return Err(self.unexpected(child)),
            }
        }
        Ok(Brush::Gradient(Rc::new(gradient)))
    }

    // elements

    fn title_bar(&mut self, node: Node) -> Result<Part> {
        // only one of them can exist, whatever its name is
        self.register_name(node, "TitleBar")?;
        let control = self.control_without_name(node)?;
        self.title_bar = Some(TitleBar {
            props: control.props,
            padding: control.padding.unwrap_or(Thickness::all(8.0)),
            background: control.background,
            title: node.attribute("Title").unwrap_or(app::PROJECT_NAME).to_owned(),
            minimize: read(node, "ShowMinimize", true)?,
            close: read(node, "ShowClose", true)?,
        });
        Ok(Part::Window)
    }

    /// The name has been replaced, so it does not count
    fn control_without_name(&mut self, node: Node) -> Result<Control> {
        let names = std::mem::take(&mut self.names);
        let control = self.control(node);
        self.names = names;
        control
    }

    fn content(&mut self, node: Node) -> Result<Option<El>> {
        let (attribute, element) = (node.attribute("Content"), property(node, "Content"));
        let Some(element) = element else {
            return Ok(attribute.map(|t| text(translated(t)).el().clone()));
        };
        if attribute.is_some() {
            return Err(error("ElementAttributeMultipleDefinitions", &[&name_of(node), &"Content"]));
        }
        if elements(element).count() > 1 {
            return Err(error("ElementAttributeMultipleChildren", &[&name_of(node), &"Content"]));
        }
        let first = first_element(element, node, "Content")?;
        self.element(first)
    }

    fn button(&mut self, node: Node) -> Result<El> {
        let Control { props, padding, thickness, background, border } = self.control(node)?;
        let foreground = props.foreground.clone();
        let el = boxed(padding.unwrap_or((11, 5, 11, 6).into()), 4, move |state| {
            let mut look = button_look(Appearance::Secondary, state);
            if state.enabled && !state.pressed {
                if !state.hovered && background.is_some() {
                    look.background = background.clone();
                }
                look.border = border.clone().or(look.border);
                look.foreground = foreground.clone().or(look.foreground);
            }
            look
        });
        *el.props.borrow_mut() = Props { focusable: true, ..props };
        let widget = el.widget::<Boxed>();
        widget.clickable.set(true);
        if let Some(thickness) = thickness {
            widget.thickness.set(thickness);
        }
        if let Some(content) = self.content(node)? {
            el.add(&panel().centered().child(content));
        }

        if node.attribute("Name") == Some("CancelButton") {
            self.cancel.push(el.clone());
            let button = el.clone();
            self.updates.push(Box::new(move |s| button.set_enabled(s.cancel_enabled)));
        }
        Ok(el)
    }

    fn progress(&mut self, node: Node, ring: bool) -> Result<El> {
        let control = self.control(node)?;
        let progress = if ring { progress_ring() } else { progress_bar() };
        let (width, height) = {
            let own = progress.el().props.borrow();
            (own.width, own.height)
        };
        let props = control.props;
        let props = Props { width: props.width.or(width), height: props.height.or(height), ..props };
        *progress.el().props.borrow_mut() = props;

        let widget = progress.el().widget::<ProgressWidget>();
        *widget.background.borrow_mut() = control.background;
        *widget.border.borrow_mut() = control.border;
        if let Some(thickness) = control.thickness {
            widget.thickness.set(thickness);
        }
        progress.set(read(node, "Value", 0.0)? as f32, read(node, "Maximum", 100.0)? as f32);
        progress.set_indeterminate(read(node, "IsIndeterminate", false)?);
        if !ring {
            if let Some(corners) = convert(node, "CornerRadius")? {
                widget.corners.set(corners);
            }
            if let Some(corners) = convert(node, "IndicatorCornerRadius")? {
                widget.indicator_corners.set(corners);
            }
        }

        let primary = if ring { "PrimaryProgressRing" } else { "PrimaryProgressBar" };
        let el = progress.el().clone();
        if node.attribute("Name") == Some(primary) {
            self.updates.push(Box::new(move |s| show_progress(&progress, s)));
        }
        Ok(el)
    }

    fn text_block(&mut self, node: Node) -> Result<El> {
        let mut props = self.framework_element(node)?;
        props.foreground = self.brush(node, "Foreground")?;
        let background = self.brush(node, "Background")?;
        self.font_properties(node, &mut props)?;

        let line_height = read(node, "LineHeight", f64::NAN)?;
        let exact = read(node, "LineStackingStrategy", ExactHeight(false))?.0;
        let align = read(node, "TextAlignment", Align::Center)?;
        let trim = read(node, "TextTrimming", Trim::None)?;
        let wrap = read(node, "TextWrapping", Wrap::None)?;
        let (mut underline, mut strikethrough, mut overline) = (false, false, false);
        match node.attribute("TextDecorations").filter(|v| !v.is_empty()) {
            // the difference between the first two is less than a pixel
            Some("Baseline" | "Underline") => underline = true,
            Some("Strikethrough") => strikethrough = true,
            Some("OverLine") => overline = true,
            Some(other) => return Err(error("UnknownEnumValue", &[&name_of(node), &"TextDecorations", &other])),
            None => {}
        }
        read(node, "IsHyphenationEnabled", false)?;
        read(node, "BaselineOffset", f64::NAN)?;
        let padding: Option<Thickness> = convert(node, "Padding")?;

        // lines are not made smaller than their text unless that is asked for
        let natural = {
            let style = Element::new(Panel);
            *style.props.borrow_mut() = props.clone();
            crate::ui::text::line_height(&style.text_style())
        };
        let line_height = (line_height > 0.0).then_some(line_height as f32).map(|h| if exact { h } else { h.max(natural) });

        let mut label = text(node.attribute("Text").map(translated).unwrap_or_default())
            .change(|o| {
                (o.align, o.wrap, o.trim, o.line_height) = (align, wrap, trim, line_height);
                (o.underline, o.strikethrough, o.overline) = (underline, strikethrough, overline);
            })
            .padding(padding.unwrap_or_default());
        if let Some(background) = background {
            label = label.background(background);
        }
        *label.el().props.borrow_mut() = props;

        let el = label.el().clone();
        if node.attribute("Name") == Some("StatusText") {
            self.updates.push(Box::new(move |s| label.set(s.message())));
        }
        Ok(el)
    }

    fn image(&mut self, node: Node) -> Result<El> {
        let props = self.framework_element(node)?;
        let stretch = read(node, "Stretch", Stretch::Uniform)?;
        let directions = read(node, "StretchDirection", Directions(true, true))?;
        let source = self.source(node, "Source")?;

        let mut repeats = None;
        let picture = match source {
            Source::File(path) if read(node, "IsAnimated", false)? => {
                let repeat = read(node, "RepeatBehavior", Repeat::Forever)?;
                // these are loaded later in the original, where problems are not shown either
                let animation = std::fs::read(&path).map_err(Error::from).and_then(|d| Picture::load_animation(&d));
                match animation {
                    Ok(animation) => {
                        let length: f32 = animation.frames.iter().map(|f| f.delay.as_secs_f32()).sum();
                        repeats = match repeat {
                            Repeat::Forever => None,
                            Repeat::Times(count) => Some(count),
                            Repeat::Seconds(seconds) => Some(seconds / length),
                        };
                        Some(animation)
                    }
                    Err(e) => {
                        logger::write_exception("CustomDialog::Image", &e);
                        None
                    }
                }
            }
            source => Some(Self::picture(source)?),
        };

        let view = image(picture);
        let widget = view.el().widget::<ImageWidget>();
        widget.stretch.set(stretch);
        widget.directions.set((directions.0, directions.1));
        widget.repeats.set(repeats);
        *view.el().props.borrow_mut() = props;
        Ok(view.el().clone())
    }

    fn shape(&mut self, node: Node) -> Result<El> {
        let props = self.framework_element(node)?;
        let (fill, stroke) = (self.brush(node, "Fill")?, self.brush(node, "Stroke")?);
        let stretch = read(node, "Stretch", Stretch::Fill)?;
        let number = |name, default| read::<f64>(node, name, default).map(|v| v as f32);
        let cap = |name| read(node, name, Cap::Flat);
        number("StrokeDashOffset", 0.0)?;
        let pen = Pen {
            dash_cap: cap("StrokeDashCap")?,
            end_cap: cap("StrokeEndLineCap")?,
            join: read(node, "StrokeLineJoin", Join::Miter)?,
            miter_limit: number("StrokeMiterLimit", 10.0)?,
            start_cap: cap("StrokeStartLineCap")?,
            width: number("StrokeThickness", 1.0)?.abs(),
        };
        let outline = match name_of(node).as_str() {
            "Ellipse" => Outline::Ellipse,
            "Line" => Outline::Line(
                point(number("X1", 0.0)?, number("Y1", 0.0)?),
                point(number("X2", 0.0)?, number("Y2", 0.0)?),
            ),
            _ => Outline::Rectangle { x_radius: number("RadiusX", 0.0)?.abs(), y_radius: number("RadiusY", 0.0)?.abs() },
        };
        let el = shape(Shape { outline, fill, stroke, pen, stretch });
        *el.props.borrow_mut() = props;
        Ok(el)
    }

    fn track(&mut self, node: Node, name: &str) -> Result<Track> {
        let size = convert(node, name)?.unwrap_or(STAR);
        let min = read(node, &format!("Min{name}"), 0.0)?;
        let max = read(node, &format!("Max{name}"), f64::INFINITY)?;
        Ok(limited(size, min, max))
    }

    fn grid(&mut self, node: Node) -> Result<El> {
        let props = self.framework_element(node)?;
        let (mut rows, mut columns, mut children) = (None, None, Vec::new());
        for child in elements(node) {
            let name = name_of(child);
            let is_rows = name == "Grid.RowDefinitions";
            if is_rows || name == "Grid.ColumnDefinitions" {
                let target = if is_rows { &mut rows } else { &mut columns };
                if target.is_some() {
                    return Err(error("ElementAttributeMultipleDefinitions", &[&"Grid", &&name[5..]]));
                }
                let mut tracks = Vec::new();
                for definition in elements(child) {
                    match (self.part(definition)?, is_rows) {
                        (Part::Row(track), true) | (Part::Column(track), false) => tracks.push(track),
                        _ => return Err(self.unexpected(definition)),
                    }
                }
                *target = Some(tracks);
            } else if !name.starts_with("Grid.") {
                children.extend(self.element(child)?);
            }
        }
        let el = grid(&columns.unwrap_or_default(), &rows.unwrap_or_default());
        *el.props.borrow_mut() = props;
        el.set_children(children);
        Ok(el)
    }

    fn stack_panel(&mut self, node: Node) -> Result<El> {
        let props = self.framework_element(node)?;
        let el = if read(node, "Orientation", IsHorizontal(false))?.0 { row() } else { stack() };
        *el.props.borrow_mut() = props;
        for child in elements(node).filter(|c| !is_property_of(*c, "StackPanel")) {
            if let Some(child) = self.element(child)? {
                el.add(&child);
            }
        }
        Ok(el)
    }

    fn border(&mut self, node: Node) -> Result<El> {
        let props = self.framework_element(node)?;
        let (background, line) = (self.brush(node, "Background")?, self.brush(node, "BorderBrush")?);
        let thickness: Option<Thickness> = convert(node, "BorderThickness")?;
        let padding: Option<Thickness> = convert(node, "Padding")?;
        let corners: Option<Corners> = convert(node, "CornerRadius")?;
        let el = border(
            background,
            line,
            thickness.unwrap_or_default(),
            padding.unwrap_or_default(),
            corners.unwrap_or_default(),
        );
        *el.props.borrow_mut() = props;

        let mut children = elements(node).filter(|c| !is_property_of(*c, "Border"));
        if let Some(first) = children.next() {
            if children.next().is_some() {
                return Err(error("ElementMultipleChildren", &[&"Border"]));
            }
            if let Some(child) = self.element(first)? {
                el.add(&child);
            }
        }
        Ok(el)
    }
}

/// Replaces codes like %20
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let code = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn check_version(root: Node) -> Result<()> {
    let text = root.attribute("Version").filter(|v| !v.is_empty()).ok_or_else(|| error("VersionNotSet", &[&ROOT]))?;
    let version: u32 = text.trim().parse().map_err(|_| error("VersionNotNumber", &[&ROOT]))?;
    match version {
        THEME_VERSION => Ok(()),
        // themes that were made before the feature was released
        0 => Err(error("VersionNotSupported", &[&ROOT, &version])),
        _ => Err(error("VersionNotRecognised", &[&ROOT, &version])),
    }
}

/// Builds the dialog of a theme from its content
pub fn create(theme: &str, xml: &str, on_cancel: CancelHandler) -> Result<Drawn> {
    // a document type cannot do any harm, but the parser refuses them unless told otherwise
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let document = roxmltree::Document::parse_with_options(xml.trim_start_matches('\u{feff}'), options)
        .map_err(|e| error("XMLParseFailed", &[&e]).with_inner(Error::new(Kind::Xml, e.to_string())))?;
    let root = document.root_element();
    if name_of(root) != ROOT {
        return Err(error("InvalidRoot", &[&ROOT]));
    }
    check_version(root)?;
    let count = root.descendants().filter(Node::is_element).count() - 1;
    if count > MAX_ELEMENTS {
        return Err(error("TooManyElements", &[&MAX_ELEMENTS, &count]));
    }

    let mut reader = Reader::new(paths::custom_themes().join(theme));
    let Control { props, thickness, background, border: line, .. } = reader.control(root)?;
    let dark = match read(root, "Theme", LocalTheme::Default)? {
        LocalTheme::Default => SETTINGS.with(|s| s.theme).is_dark(),
        LocalTheme::Light => false,
        LocalTheme::Dark => true,
    };
    let has_border = line.is_some() || thickness.is_some();
    let window = Options {
        title: root.attribute("Title").unwrap_or(app::PROJECT_NAME).to_owned(),
        width: props.width.unwrap_or(800.0),
        height: props.height.unwrap_or(450.0),
        min: size(150.0, 150.0),
        max: size(1000.0, 1000.0),
        palette: Some(Rc::new(Palette::local(dark))),
        corner: read(root, "WindowCornerPreference", Corner::Round)?,
        border: line.map(|l| (thickness.unwrap_or(Thickness::all(1.0)), l)),
        default_border: !has_border,
        background: background.or(Some(Res::ApplicationBackgroundColor.into())),
        ..Default::default()
    };
    let covers_title_bar = read(root, "IgnoreTitleBarInset", false)?;

    let content = panel();
    *content.props.borrow_mut() = Props {
        margin: props.margin,
        render_transform: props.render_transform,
        transform_origin: props.transform_origin,
        layout_transform: props.layout_transform,
        effect: props.effect,
        row: usize::from(!covers_title_bar),
        row_span: if covers_title_bar { 2 } else { 1 },
        ..Default::default()
    };
    for child in elements(root).filter(|c| !is_property_of(*c, ROOT)) {
        if let Some(child) = reader.element(child)? {
            content.add(&child);
        }
    }

    // nothing is opened if there is a mistake somewhere
    let dialog = Drawn::new(window, on_cancel);
    let bar = reader.title_bar.take().unwrap_or_else(|| TitleBar {
        props: Props::default(),
        padding: Thickness::all(8.0),
        background: None,
        title: app::PROJECT_NAME.to_owned(),
        minimize: false,
        close: false,
    });
    let buttons = TitleBarOptions { minimize: bar.minimize, close: bar.close, padding: 0.0, ..Default::default() };
    let (handle, label) = title_bar(&dialog.window, &bar.title, buttons);
    label.el().set(|p| p.margin = bar.padding);
    let handle = border(bar.background, None, 0, 0, 0).child(handle);
    *handle.props.borrow_mut() = Props {
        // always above everything else
        z: 1001,
        margin: Thickness::default(),
        width: None,
        height: None,
        horizontal: Place::Stretch,
        vertical: if covers_title_bar { Place::Start } else { bar.props.vertical },
        render_transform: None,
        layout_transform: None,
        effect: None,
        row: 0,
        row_span: 1,
        column: 0,
        column_span: 1,
        ..bar.props
    };

    let whole = grid(&[STAR], &[AUTO, STAR]).child(handle).child(content);
    whole.set(|p| {
        p.opacity_mask = props.opacity_mask;
        p.foreground = props.foreground;
        (p.font, p.font_size, p.font_weight, p.italic) = (props.font, props.font_size, props.font_weight, props.italic);
    });
    dialog.window.content.add(&whole);
    for button in &reader.cancel {
        button.on_click(dialog.cancel());
    }
    let updates = reader.updates;
    Ok(dialog.on_update(move |state| updates.iter().for_each(|u| u(state))))
}

/// The theme that is chosen in the settings. None if it does not work, which the user is told.
pub fn chosen(on_cancel: CancelHandler) -> Option<Drawn> {
    let load = || {
        std::fs::create_dir_all(paths::custom_themes())?;
        let name = SETTINGS.with(|s| s.selected_custom_theme.clone()).ok_or_else(|| error("NoThemeSelected", &[]))?;
        let xml = std::fs::read_to_string(paths::custom_themes().join(&name).join("Theme.xml"))?;
        create(&name, &xml, on_cancel)
    };
    load()
        .inspect_err(|e| {
            logger::write_exception("Frontend::GetCustomBootstrapper", e);
            if !app::quiet() {
                let message = fmt!(S::CustomTheme_Errors_SetupFailed, e.message, app::PROJECT_NAME);
                frontend::show_message_box(&message, Picto::Error, Buttons::Ok);
            }
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        assets,
        ui::{platform, shots},
    };

    fn build(content: &str) -> Result<Drawn> {
        platform::initialize();
        create("Test", &format!("<{ROOT} Version=\"1\" Width=\"400\" Height=\"300\">{content}</{ROOT}>"), CancelHandler::default())
    }

    fn message(content: &str) -> String {
        build(content).err().map(|e| e.english.unwrap_or(e.message)).unwrap_or_default()
    }

    fn state() -> State {
        State {
            messages: vec!["Upgrading Roblox...".to_owned()],
            style: super::super::ProgressStyle::Continuous,
            value: 4200,
            fraction: 0.42,
            cancel_enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn templates() {
        platform::initialize();
        for (name, xml) in
            [("blank", assets::CUSTOM_BOOTSTRAPPER_TEMPLATE_BLANK), ("simple", assets::CUSTOM_BOOTSTRAPPER_TEMPLATE_SIMPLE)]
        {
            let dialog = create("Test", xml, CancelHandler::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
            use super::super::View;
            dialog.update(&state());
            shots::draw(&format!("custom_{name}"), &dialog.window, size(520.0, 320.0));
        }
    }

    #[test]
    fn everything() {
        let dialog = build(
            r##"
            <!-- a comment -->
            <TitleBar Title="Everything" ShowMinimize="False" Background="#20FFFFFF" />
            <Grid Width="380" Height="250" Margin="10">
                <Grid.RowDefinitions><RowDefinition Height="Auto" /><RowDefinition MinHeight="10" /></Grid.RowDefinitions>
                <Grid.ColumnDefinitions><ColumnDefinition Width="120" /><ColumnDefinition Width="2*" /></Grid.ColumnDefinitions>
                <Border Background="{ControlFillColorDefaultBrush}" BorderBrush="Red" BorderThickness="2" CornerRadius="8" Padding="6">
                    <TextBlock Text="{Common.Cancel}" TextDecorations="OverLine" Foreground="{PaletteGreenBrush}" FontWeight="Bold" />
                </Border>
                <StackPanel Orientation="Horizontal" Grid.Column="1" Margin="10,0,0,0">
                    <Ellipse Width="40" Height="40" Stroke="White" StrokeThickness="3">
                        <Ellipse.Fill>
                            <LinearGradientBrush StartPoint="0,0" EndPoint="0,1">
                                <GradientStop Color="Orange" Offset="0" /><GradientStop Color="Purple" Offset="1" />
                            </LinearGradientBrush>
                        </Ellipse.Fill>
                        <Ellipse.Effect><DropShadowEffect Color="Cyan" BlurRadius="10" ShadowDepth="0" /></Ellipse.Effect>
                    </Ellipse>
                    <Line X1="0" Y1="0" X2="30" Y2="30" Stroke="Yellow" StrokeThickness="4" StrokeStartLineCap="Round" Margin="10,0" />
                    <Rectangle Width="40" Height="40" RadiusX="6" RadiusY="6" RenderTransformOrigin="0.5,0.5">
                        <Rectangle.Fill><ImageBrush ImageSource="{Icon}" /></Rectangle.Fill>
                        <Rectangle.RenderTransform><RotateTransform Angle="20" /></Rectangle.RenderTransform>
                    </Rectangle>
                    <ProgressRing Name="PrimaryProgressRing" Width="40" Height="40" Margin="16,0,0,0" />
                </StackPanel>
                <Button Name="CancelButton" Grid.Row="1" Grid.ColumnSpan="2" Background="#404080" Margin="0,20,0,0" Width="200" Height="50">
                    <Button.Content><StackPanel><TextBlock Name="StatusText" /></StackPanel></Button.Content>
                </Button>
            </Grid>"##,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        use super::super::View;
        dialog.update(&state());
        shots::draw("custom_everything", &dialog.window, size(400.0, 300.0));
    }

    #[test]
    fn mistakes_are_named() {
        assert_eq!(message("<Nothing />"), "Unknown element Nothing");
        for (content, expected) in [
            ("<Button><Button.Content /></Button>", "Content"),
            ("<Button Content=\"a\"><Button.Content><Grid /></Button.Content></Button>", "Content"),
            ("<Grid><SolidColorBrush /></Grid>", "SolidColorBrush"),
            ("<Border><Grid /><Grid /></Border>", "Border"),
            ("<Image />", "Source"),
            ("<Image Source=\"https://example.com/a.png\" />", "https"),
            ("<Image Source=\"theme://missing.png\" />", "BitmapImage"),
            ("<TextBlock Margin=\"1,2,3\" />", "Margin"),
            ("<TextBlock Foreground=\"nothing\" />", "Foreground"),
            ("<TextBlock Panel.ZIndex=\"1001\" />", "1000"),
            ("<TextBlock Name=\"a\" /><Grid Name=\"a\" />", "Grid has duplicate name a"),
            ("<TitleBar /><TitleBar />", "duplicate name TitleBar"),
            ("<TextBlock Width=\"wide\" />", "wide is not a valid value for Double."),
            ("<TextBlock", "Failed to parse"),
        ] {
            let found = message(content);
            assert!(found.contains(expected), "{content}: {found}");
        }
        assert!(message(&"<Grid />".repeat(101)).contains("101"));
    }

    #[test]
    fn versions_and_root() {
        platform::initialize();
        let problem = |xml: &str| create("Test", xml, CancelHandler::default()).err().and_then(|e| e.english);
        let english = |name: &str, args: &[&dyn std::fmt::Display]| error(name, args).english;
        assert_eq!(problem("<Other Version=\"1\" />"), english("InvalidRoot", &[&ROOT]));
        assert_eq!(problem(&format!("<{ROOT} />")), english("VersionNotSet", &[&ROOT]));
        assert_eq!(problem(&format!("<{ROOT} Version=\"x\" />")), english("VersionNotNumber", &[&ROOT]));
        assert_eq!(problem(&format!("<{ROOT} Version=\"0\" />")), english("VersionNotSupported", &[&ROOT, &0]));
        assert_eq!(problem(&format!("<{ROOT} Version=\"2\" />")), english("VersionNotRecognised", &[&ROOT, &2]));
    }

    #[test]
    fn escaped_paths() {
        assert_eq!(unescape("a%20b%zz%"), "a b%zz%");
    }
}
