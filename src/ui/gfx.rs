//! Drawing with Direct2D.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device},
            DirectComposition::{DCompositionCreateDevice, IDCompositionDevice},
            Dxgi::IDXGIDevice,
        },
    },
    core::{Interface, Result},
};
use windows_numerics::Vector2;

use super::{
    geometry::*,
    image::Image,
    text::TextLayout,
    theme::{Color, Palette, Res},
};

/// A device for drawing, which may stop working at any time
pub struct Device {
    pub d3d: ID3D11Device,
    pub dxgi: IDXGIDevice,
    pub d2d: ID2D1Device,
    pub composition: Option<IDCompositionDevice>,
    /// Distinguishes devices, for caches
    pub id: u32,
}

thread_local! {
    static FACTORY: ID2D1Factory1 = unsafe {
        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).expect("Direct2D is not available")
    };
    static HARDWARE: RefCell<Option<Rc<Device>>> = const { RefCell::new(None) };
    static SOFTWARE: RefCell<Option<Rc<Device>>> = const { RefCell::new(None) };
    static NEXT_DEVICE: Cell<u32> = const { Cell::new(1) };
}

pub fn factory() -> ID2D1Factory1 {
    FACTORY.with(Clone::clone)
}

impl Device {
    fn create(driver: D3D_DRIVER_TYPE) -> Result<Self> {
        unsafe {
            let mut d3d = None;
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
            let d3d = d3d.ok_or_else(windows::core::Error::empty)?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let d2d = factory().CreateDevice(&dxgi)?;
            let composition = DCompositionCreateDevice(&dxgi).ok();
            let id = NEXT_DEVICE.with(|n| n.replace(n.get() + 1));
            Ok(Self { d3d, dxgi, d2d, composition, id })
        }
    }

    pub fn get(software: bool) -> Result<Rc<Self>> {
        let cache = if software { &SOFTWARE } else { &HARDWARE };
        if let Some(device) = cache.with_borrow(Clone::clone) {
            return Ok(device);
        }

        let device = if software {
            Self::create(D3D_DRIVER_TYPE_WARP)
        } else {
            Self::create(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| Self::create(D3D_DRIVER_TYPE_WARP))
        };
        let device = Rc::new(device?);
        cache.set(Some(device.clone()));
        Ok(device)
    }

    /// Drops a device that no longer works, so that the next window to draw creates a new one
    pub fn forget(self: &Rc<Self>) {
        for cache in [&HARDWARE, &SOFTWARE] {
            cache.with_borrow_mut(|c| {
                if c.as_ref().is_some_and(|d| d.id == self.id) {
                    *c = None;
                }
            });
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Gradient {
    pub start: Point,
    pub end: Point,
    /// Points are positions in the painted area, from 0 to 1
    pub relative: bool,
    pub stops: Vec<(f32, Color)>,
    pub spread: Spread,
    pub opacity: f32,
    pub linear_light: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Spread {
    #[default]
    Pad,
    Reflect,
    Repeat,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Stretch {
    None,
    #[default]
    Fill,
    Uniform,
    UniformToFill,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tile {
    #[default]
    None,
    Tile,
    FlipX,
    FlipY,
    FlipXY,
}

#[derive(Clone)]
pub struct ImageBrush {
    pub image: Image,
    pub opacity: f32,
    pub stretch: Stretch,
    /// Where the picture goes in its area, from 0 to 1
    pub align: (f32, f32),
    pub tile: Tile,
    /// The part of the picture that is used
    pub viewbox: Rect,
    pub viewbox_relative: bool,
    /// The area for one picture
    pub viewport: Rect,
    pub viewport_relative: bool,
}

#[derive(Clone)]
pub enum Brush {
    Solid(Color),
    /// A colour of the theme
    Res(Res),
    ResOpacity(Res, f32),
    Gradient(Rc<Gradient>),
    Image(Rc<ImageBrush>),
    /// The border of controls, which is darker or lighter at one edge
    Elevation,
}

impl From<Res> for Brush {
    fn from(name: Res) -> Self {
        Brush::Res(name)
    }
}

impl From<Color> for Brush {
    fn from(colour: Color) -> Self {
        Brush::Solid(colour)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Effect {
    Blur { radius: f32 },
    Shadow { radius: f32, offset: Point, color: Color, opacity: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pen {
    pub width: f32,
    pub dash_cap: Cap,
    pub start_cap: Cap,
    pub end_cap: Cap,
    pub join: Join,
    pub miter_limit: f32,
}

impl Pen {
    pub fn new(width: f32) -> Self {
        Self { width, dash_cap: Cap::Flat, start_cap: Cap::Flat, end_cap: Cap::Flat, join: Join::Miter, miter_limit: 10.0 }
    }

    pub fn round(width: f32) -> Self {
        Self { start_cap: Cap::Round, end_cap: Cap::Round, ..Self::new(width) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cap {
    Flat,
    Square,
    Round,
    Triangle,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Join {
    Miter,
    Bevel,
    Round,
}

fn d2d_rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

fn d2d_color(c: Color, opacity: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: f32::from(c.a) / 255.0 * opacity,
    }
}

const EVERYWHERE: D2D_RECT_F = D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 };

/// Pieces of an outline
#[derive(Clone, Copy, Debug)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Cubic(Point, Point, Point),
    Quadratic(Point, Point),
    /// Radius, rotation, large, clockwise, end
    Arc(Size, f32, bool, bool, Point),
    Close,
}

pub fn path(segments: &[Segment], even_odd: bool) -> Option<ID2D1PathGeometry1> {
    unsafe {
        let geometry = factory().CreatePathGeometry().ok()?;
        let sink = geometry.Open().ok()?;
        sink.SetFillMode(if even_odd { D2D1_FILL_MODE_ALTERNATE } else { D2D1_FILL_MODE_WINDING });
        let mut open = false;
        for segment in segments {
            match *segment {
                Segment::Move(p) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(vector(p), D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                }
                Segment::Line(p) => sink.AddLine(vector(p)),
                Segment::Cubic(a, b, c) => {
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: vector(a), point2: vector(b), point3: vector(c) })
                }
                Segment::Quadratic(a, b) => {
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: vector(a), point2: vector(b) })
                }
                Segment::Arc(radius, rotation, large, clockwise, end) => sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: vector(end),
                    size: D2D_SIZE_F { width: radius.w, height: radius.h },
                    rotationAngle: rotation,
                    sweepDirection: if clockwise {
                        D2D1_SWEEP_DIRECTION_CLOCKWISE
                    } else {
                        D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                    },
                    arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                }),
                Segment::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close().ok()?;
        Some(geometry)
    }
}

/// The outline of a rectangle with rounded corners
fn rounded(r: Rect, c: Corners, out: &mut Vec<Segment>) {
    let limit = (r.w.min(r.h) / 2.0).max(0.0);
    let c = Corners { tl: c.tl.clamp(0.0, limit), tr: c.tr.clamp(0.0, limit), br: c.br.clamp(0.0, limit), bl: c.bl.clamp(0.0, limit) };
    let arc = |radius: f32, end: Point| {
        if radius > 0.0 {
            Segment::Arc(size(radius, radius), 0.0, false, true, end)
        } else {
            Segment::Line(end)
        }
    };
    out.extend([
        Segment::Move(point(r.x + c.tl, r.y)),
        Segment::Line(point(r.right() - c.tr, r.y)),
        arc(c.tr, point(r.right(), r.y + c.tr)),
        Segment::Line(point(r.right(), r.bottom() - c.br)),
        arc(c.br, point(r.right() - c.br, r.bottom())),
        Segment::Line(point(r.x + c.bl, r.bottom())),
        arc(c.bl, point(r.x, r.bottom() - c.bl)),
        Segment::Line(point(r.x, r.y + c.tl)),
        arc(c.tl, point(r.x + c.tl, r.y)),
        Segment::Close,
    ]);
}

pub enum Shape {
    Rounded(Rect, Corners),
    Geometry(ID2D1Geometry),
}

/// Where and how to draw. Positions are relative to the element that is being drawn.
pub struct Canvas {
    pub dc: ID2D1DeviceContext,
    device: u32,
    pub palette: Rc<Palette>,
    pub scale: f32,
    pub now: Instant,
    /// Colour of text and symbols that have none of their own
    pub foreground: Brush,
    /// Animations are shown as they look at their end
    pub settled: bool,
    next_frame: Cell<Option<Duration>>,
    transform: Matrix,
    /// The visible area in pixels
    clip: Rect,
    /// Left and right are swapped at the moment
    pub mirrored: bool,
}

/// What `Canvas` has to return to after drawing an element
pub struct Saved {
    transform: Matrix,
    clip: Rect,
    foreground: Brush,
    mirrored: bool,
}

impl Canvas {
    pub fn new(dc: ID2D1DeviceContext, device: u32, palette: Rc<Palette>, scale: f32, pixels: Size, settled: bool) -> Self {
        let transform = Matrix::scale(scale, scale);
        unsafe {
            dc.SetDpi(96.0, 96.0);
            dc.SetTransform(&transform);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        Self {
            dc,
            device,
            palette,
            scale,
            now: Instant::now(),
            foreground: Brush::Res(Res::TextFillColorPrimary),
            settled,
            next_frame: Cell::new(None),
            transform,
            clip: rect(0.0, 0.0, pixels.w, pixels.h),
            mirrored: false,
        }
    }

    /// Asks for another frame as soon as possible
    pub fn animate(&self) {
        self.wake_in(Duration::ZERO);
    }

    /// Asks for another frame after some time
    pub fn wake_in(&self, delay: Duration) {
        if !self.settled {
            self.next_frame.set(Some(self.next_frame.get().map_or(delay, |d| d.min(delay))));
        }
    }

    pub fn next_frame(&self) -> Option<Duration> {
        self.next_frame.get()
    }

    pub fn save(&self) -> Saved {
        Saved { transform: self.transform, clip: self.clip, foreground: self.foreground.clone(), mirrored: self.mirrored }
    }

    pub fn restore(&mut self, saved: Saved) {
        self.set_transform(saved.transform);
        self.clip = saved.clip;
        self.foreground = saved.foreground;
        self.mirrored = saved.mirrored;
    }

    fn set_transform(&mut self, transform: Matrix) {
        self.transform = transform;
        unsafe { self.dc.SetTransform(&self.transform) };
    }

    pub fn apply(&mut self, matrix: &Matrix) {
        self.set_transform(*matrix * self.transform);
    }

    pub fn translate(&mut self, x: f32, y: f32) {
        self.apply(&Matrix::translation(x, y));
    }

    pub fn is_visible(&self, area: Rect) -> bool {
        transform_bounds(&self.transform, area).intersects(self.clip)
    }

    /// Limits drawing to an area until `pop_clip`
    pub fn push_clip(&mut self, area: Rect) {
        unsafe { self.dc.PushAxisAlignedClip(&d2d_rect(area), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        self.clip = self.clip.intersect(transform_bounds(&self.transform, area));
    }

    /// The clip area of `is_visible` is only reset by `restore`
    pub fn pop_clip(&self) {
        unsafe { self.dc.PopAxisAlignedClip() };
    }

    /// Draws everything until `pop_layer` as one picture with an opacity, a mask, and rounded corners
    pub fn push_layer(&self, opacity: f32, mask: Option<(&Brush, Rect)>, corners: Option<(Rect, Corners)>) {
        let brush = mask.and_then(|(brush, bounds)| self.brush(brush, bounds));
        let geometry = corners.and_then(|(r, c)| self.geometry(r, c));
        let parameters = D2D1_LAYER_PARAMETERS1 {
            contentBounds: EVERYWHERE,
            geometricMask: std::mem::ManuallyDrop::new(geometry),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix::identity(),
            opacity,
            opacityBrush: std::mem::ManuallyDrop::new(brush),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe { self.dc.PushLayer(&parameters, None) };
        drop(std::mem::ManuallyDrop::into_inner(parameters.geometricMask));
        drop(std::mem::ManuallyDrop::into_inner(parameters.opacityBrush));
    }

    pub fn pop_layer(&self) {
        unsafe { self.dc.PopLayer() };
    }

    /// Draws what `content` draws with an effect applied to all of it
    pub fn with_effect(&mut self, effect: Effect, content: impl FnOnce(&mut Self)) {
        unsafe {
            let Ok(list) = self.dc.CreateCommandList() else {
                return content(self);
            };
            let target = self.dc.GetTarget().ok();
            self.dc.SetTarget(&list);
            content(self);
            self.dc.SetTarget(target.as_ref());
            if list.Close().is_err() {
                return;
            }

            // everything was recorded in pixels
            let before = self.transform;
            self.dc.SetTransform(&Matrix::identity());
            let _ = self.draw_effect(&list, effect, before);
            self.dc.SetTransform(&before);
        }
    }

    unsafe fn draw_effect(&self, list: &ID2D1CommandList, effect: Effect, transform: Matrix) -> Result<()> {
        let float = |e: &ID2D1Effect, index: i32, value: f32| unsafe {
            e.SetValue(index as u32, D2D1_PROPERTY_TYPE_FLOAT, &value.to_ne_bytes())
        };
        unsafe {
            let input = |e: &ID2D1Effect| e.SetInput(0, list, true);
            let draw = |e: &ID2D1Effect, offset: Vector2| -> Result<()> {
                self.dc.DrawImage(
                    &e.GetOutput()?,
                    Some(&offset),
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
                Ok(())
            };
            let zero = Vector2 { X: 0.0, Y: 0.0 };

            match effect {
                Effect::Blur { radius } => {
                    let blur = self.dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
                    input(&blur);
                    float(&blur, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0, radius / 3.0 * self.scale)?;
                    draw(&blur, zero)
                }
                Effect::Shadow { radius, offset, color, opacity } => {
                    let shadow = self.dc.CreateEffect(&CLSID_D2D1Shadow)?;
                    input(&shadow);
                    float(&shadow, D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0, radius / 3.0 * self.scale)?;
                    let c = d2d_color(color, opacity);
                    let bytes: Vec<u8> = [c.r, c.g, c.b, c.a].iter().flat_map(|v| v.to_ne_bytes()).collect();
                    shadow.SetValue(D2D1_SHADOW_PROP_COLOR.0 as u32, D2D1_PROPERTY_TYPE_VECTOR4, &bytes)?;
                    // directions turn with the element, but are not stretched by it
                    let length = (transform.M11.powi(2) + transform.M12.powi(2)).sqrt().max(1e-6);
                    let (cos, sin) = (transform.M11.abs() / length, transform.M12 / length);
                    draw(
                        &shadow,
                        Vector2 {
                            X: (offset.x * cos - offset.y * sin) * self.scale,
                            Y: (offset.x * sin + offset.y * cos) * self.scale,
                        },
                    )?;
                    self.dc.DrawImage(list, Some(&zero), None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                    Ok(())
                }
            }
        }
    }

    pub fn color(&self, name: Res) -> Color {
        self.palette.get(name)
    }

    fn solid(&self, c: Color, opacity: f32) -> Option<ID2D1Brush> {
        unsafe { self.dc.CreateSolidColorBrush(&d2d_color(c, opacity), None).ok()?.cast().ok() }
    }

    fn brush(&self, brush: &Brush, bounds: Rect) -> Option<ID2D1Brush> {
        match brush {
            Brush::Solid(c) => self.solid(*c, 1.0),
            Brush::Res(name) => self.solid(self.color(*name), 1.0),
            Brush::ResOpacity(name, opacity) => self.solid(self.color(*name), *opacity),
            Brush::Elevation => {
                let secondary = self.color(Res::ControlStrokeColorSecondary);
                if !self.palette.dark {
                    return self.solid(secondary, 1.0);
                }
                let gradient = Gradient {
                    start: bounds.origin(),
                    end: point(bounds.x, bounds.y + 3.0),
                    relative: false,
                    stops: vec![(0.33, secondary), (1.0, self.color(Res::ControlStrokeColorDefault))],
                    spread: Spread::Pad,
                    opacity: 1.0,
                    linear_light: false,
                };
                self.gradient(&gradient, bounds, point(0.0, 0.0))
            }
            Brush::Gradient(gradient) => self.gradient(gradient, bounds, bounds.origin()),
            Brush::Image(image) => self.image_brush(image, bounds),
        }
    }

    fn gradient(&self, gradient: &Gradient, bounds: Rect, origin: Point) -> Option<ID2D1Brush> {
        let place = |p: Point| {
            if gradient.relative {
                point(bounds.x + p.x * bounds.w, bounds.y + p.y * bounds.h)
            } else {
                point(origin.x + p.x, origin.y + p.y)
            }
        };
        let mut stops: Vec<_> = gradient
            .stops
            .iter()
            .map(|(at, c)| D2D1_GRADIENT_STOP { position: *at, color: d2d_color(*c, 1.0) })
            .collect();
        if stops.is_empty() {
            return None;
        }
        stops.sort_by(|a, b| a.position.total_cmp(&b.position));

        unsafe {
            let collection: ID2D1GradientStopCollection = {
                let target: &ID2D1RenderTarget = &self.dc;
                target
                    .CreateGradientStopCollection(
                        &stops,
                        if gradient.linear_light { D2D1_GAMMA_1_0 } else { D2D1_GAMMA_2_2 },
                        match gradient.spread {
                            Spread::Pad => D2D1_EXTEND_MODE_CLAMP,
                            Spread::Reflect => D2D1_EXTEND_MODE_MIRROR,
                            Spread::Repeat => D2D1_EXTEND_MODE_WRAP,
                        },
                    )
                    .ok()?
            };
            let properties = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: vector(place(gradient.start)),
                endPoint: vector(place(gradient.end)),
            };
            let brush = self.dc.CreateLinearGradientBrush(&properties, None, &collection).ok()?;
            brush.SetOpacity(gradient.opacity);
            brush.cast().ok()
        }
    }

    fn image_brush(&self, brush: &ImageBrush, bounds: Rect) -> Option<ID2D1Brush> {
        let natural = brush.image.natural_size();
        let relative = |r: Rect, whole: Rect| {
            rect(whole.x + r.x * whole.w, whole.y + r.y * whole.h, r.w * whole.w, r.h * whole.h)
        };
        let source = if brush.viewbox_relative { relative(brush.viewbox, natural.at(0.0, 0.0)) } else { brush.viewbox };
        let cell = if brush.viewport_relative {
            relative(brush.viewport, bounds)
        } else {
            rect(bounds.x + brush.viewport.x, bounds.y + brush.viewport.y, brush.viewport.w, brush.viewport.h)
        };
        if source.w <= 0.0 || source.h <= 0.0 || cell.w <= 0.0 || cell.h <= 0.0 {
            return None;
        }

        let scaled = stretched(source.size(), cell.size(), brush.stretch);
        let (sx, sy) = (scaled.w / source.w, scaled.h / source.h);
        let at = point(cell.x + (cell.w - scaled.w) * brush.align.0, cell.y + (cell.h - scaled.h) * brush.align.1);

        unsafe {
            // the content of one cell, which is then repeated
            let frame = brush.image.best_frame(natural.w * sx * self.scale);
            let bitmap = brush.image.bitmap(&self.dc, self.device, frame)?;
            let list = self.dc.CreateCommandList().ok()?;
            let target = self.dc.GetTarget().ok();
            self.dc.SetTarget(&list);
            self.dc.SetTransform(&Matrix::identity());
            self.dc.PushAxisAlignedClip(&d2d_rect(cell), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let whole = rect(at.x - source.x * sx, at.y - source.y * sy, natural.w * sx, natural.h * sy);
            self.dc.DrawBitmap(
                &bitmap,
                Some(&d2d_rect(whole)),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
            self.dc.PopAxisAlignedClip();
            self.dc.SetTarget(target.as_ref());
            self.dc.SetTransform(&self.transform);
            list.Close().ok()?;

            let extend = |flip: bool| if flip { D2D1_EXTEND_MODE_MIRROR } else { D2D1_EXTEND_MODE_WRAP };
            let (x, y) = match brush.tile {
                Tile::None => (D2D1_EXTEND_MODE_CLAMP, D2D1_EXTEND_MODE_CLAMP),
                Tile::Tile => (extend(false), extend(false)),
                Tile::FlipX => (extend(true), extend(false)),
                Tile::FlipY => (extend(false), extend(true)),
                Tile::FlipXY => (extend(true), extend(true)),
            };
            // an empty border keeps the edge from being repeated if there is only one
            let used = if brush.tile == Tile::None { cell.inflate(1.0) } else { cell };
            let result = self
                .dc
                .CreateImageBrush(
                    &list,
                    &D2D1_IMAGE_BRUSH_PROPERTIES {
                        sourceRectangle: d2d_rect(used),
                        extendModeX: x,
                        extendModeY: y,
                        interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
                    },
                    None,
                )
                .ok()?;
            result.SetTransform(&Matrix::translation(used.x, used.y));
            result.SetOpacity(brush.opacity);
            result.cast().ok()
        }
    }

    fn geometry(&self, r: Rect, c: Corners) -> Option<ID2D1Geometry> {
        let mut segments = Vec::with_capacity(10);
        rounded(r, c, &mut segments);
        path(&segments, false)?.cast().ok()
    }

    pub fn fill(&self, r: Rect, corners: impl Into<Corners>, brush: impl Into<Brush>) {
        self.fill_brush(r, corners.into(), &brush.into());
    }

    pub fn fill_brush(&self, r: Rect, corners: Corners, brush: &Brush) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(brush) = self.brush(brush, r) else {
            return;
        };
        unsafe {
            if corners == Corners::default() {
                self.dc.FillRectangle(&d2d_rect(r), &brush);
            } else if corners.is_uniform() {
                let radius = corners.tl.min(r.w / 2.0).min(r.h / 2.0);
                self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: d2d_rect(r), radiusX: radius, radiusY: radius }, &brush);
            } else if let Some(geometry) = self.geometry(r, corners) {
                self.dc.FillGeometry(&geometry, &brush, None);
            }
        }
    }

    /// Draws a border inside of a rectangle
    pub fn border(&self, r: Rect, thickness: impl Into<Thickness>, corners: impl Into<Corners>, brush: impl Into<Brush>) {
        self.border_brush(r, thickness.into(), corners.into(), &brush.into());
    }

    pub fn border_brush(&self, r: Rect, t: Thickness, c: Corners, brush: &Brush) {
        if t.is_zero() || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(brush) = self.brush(brush, r) else {
            return;
        };

        unsafe {
            if t.is_uniform() && c.is_uniform() {
                let half = t.l / 2.0;
                let line = d2d_rect(r.shrink(Thickness::all(half)));
                let radius = (c.tl.min(r.w / 2.0).min(r.h / 2.0) - half).max(0.0);
                if c.tl > 0.0 {
                    let shape = D2D1_ROUNDED_RECT { rect: line, radiusX: radius, radiusY: radius };
                    self.dc.DrawRoundedRectangle(&shape, &brush, t.l, None);
                } else {
                    self.dc.DrawRectangle(&line, &brush, t.l, None);
                }
                return;
            }

            // the space between two outlines
            let mut segments = Vec::with_capacity(20);
            rounded(r, c, &mut segments);
            let inner = Corners {
                tl: (c.tl - t.l.max(t.t)).max(0.0),
                tr: (c.tr - t.r.max(t.t)).max(0.0),
                br: (c.br - t.r.max(t.b)).max(0.0),
                bl: (c.bl - t.l.max(t.b)).max(0.0),
            };
            rounded(r.shrink(t), inner, &mut segments);
            if let Some(geometry) = path(&segments, true) {
                self.dc.FillGeometry(&geometry, &brush, None);
            }
        }
    }

    pub fn fill_ellipse(&self, r: Rect, brush: impl Into<Brush>) {
        if let Some(brush) = self.brush(&brush.into(), r) {
            unsafe { self.dc.FillEllipse(&ellipse(r), &brush) };
        }
    }

    pub fn stroke_ellipse(&self, r: Rect, width: f32, brush: impl Into<Brush>) {
        if let Some(brush) = self.brush(&brush.into(), r) {
            unsafe { self.dc.DrawEllipse(&ellipse(r.inflate(-width / 2.0)), &brush, width, None) };
        }
    }

    pub fn line(&self, from: Point, to: Point, pen: &Pen, brush: impl Into<Brush>) {
        let bounds = rect(from.x.min(to.x), from.y.min(to.y), (to.x - from.x).abs(), (to.y - from.y).abs());
        if let Some(brush) = self.brush(&brush.into(), bounds) {
            unsafe { self.dc.DrawLine(vector(from), vector(to), &brush, pen.width, stroke_style(pen).as_ref()) };
        }
    }

    pub fn fill_geometry(&self, geometry: &ID2D1Geometry, bounds: Rect, brush: &Brush) {
        if let Some(brush) = self.brush(brush, bounds) {
            unsafe { self.dc.FillGeometry(geometry, &brush, None) };
        }
    }

    pub fn stroke_geometry(&self, geometry: &ID2D1Geometry, bounds: Rect, pen: &Pen, brush: &Brush) {
        if let Some(brush) = self.brush(brush, bounds) {
            unsafe { self.dc.DrawGeometry(geometry, &brush, pen.width, stroke_style(pen).as_ref()) };
        }
    }

    /// Part of a circle, with angles in degrees clockwise from the top
    pub fn arc(&self, r: Rect, from: f32, sweep: f32, pen: &Pen, brush: impl Into<Brush>) {
        let c = r.center();
        let (rx, ry) = (r.w / 2.0, r.h / 2.0);
        let at = |angle: f32| {
            let radians = (angle - 90.0).to_radians();
            point(c.x + rx * radians.cos(), c.y + ry * radians.sin())
        };
        let sweep = sweep.clamp(-359.9, 359.9);
        let segments = [
            Segment::Move(at(from)),
            Segment::Arc(size(rx, ry), 0.0, sweep.abs() > 180.0, sweep > 0.0, at(from + sweep)),
        ];
        if let Some(geometry) = path(&segments, false).and_then(|g| g.cast().ok()) {
            self.stroke_geometry(&geometry, r, pen, &brush.into());
        }
    }

    /// Text stays readable when left and right are swapped
    fn unmirrored(&self, area: Rect, draw: impl FnOnce(&Self)) {
        if !self.mirrored {
            return draw(self);
        }
        unsafe {
            let flip = mirror(2.0 * area.x + area.w);
            self.dc.SetTransform(&(flip * self.transform));
            draw(self);
            self.dc.SetTransform(&self.transform);
        }
    }

    /// Draws text into an area as wide as the layout was made for
    pub fn text(&self, layout: &TextLayout, area: Rect, brush: &Brush) {
        let Some(brush) = self.brush(brush, area) else {
            return;
        };
        self.unmirrored(area, |c| unsafe {
            c.dc.DrawTextLayout(
                Vector2 { X: area.x, Y: c.snap_vertical(area.y) },
                &layout.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        });
    }

    /// The brush for parts of a text, which can only be chosen when drawing
    pub fn text_brush(&self, brush: &Brush, bounds: Rect) -> Option<ID2D1Brush> {
        self.brush(brush, bounds)
    }

    /// Sharp text needs to start at a whole pixel
    fn snap_vertical(&self, y: f32) -> f32 {
        let m = &self.transform;
        if m.M12 != 0.0 || m.M21 != 0.0 || m.M22 <= 0.0 {
            return y;
        }
        ((y * m.M22 + m.M32).round() - m.M32) / m.M22
    }

    pub fn image(&self, image: &Image, area: Rect, frame: Option<usize>, opacity: f32) {
        if area.w <= 0.0 || area.h <= 0.0 {
            return;
        }
        let frame = frame.unwrap_or_else(|| image.best_frame(area.w * self.scale));
        let Some(bitmap) = image.bitmap(&self.dc, self.device, frame) else {
            return;
        };
        self.unmirrored(area, |c| unsafe {
            c.dc.DrawBitmap(
                &bitmap,
                Some(&d2d_rect(area)),
                opacity,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
        });
    }
}

fn ellipse(r: Rect) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE { point: vector(r.center()), radiusX: r.w / 2.0, radiusY: r.h / 2.0 }
}

fn stroke_style(pen: &Pen) -> Option<ID2D1StrokeStyle> {
    let cap = |c: Cap| match c {
        Cap::Flat => D2D1_CAP_STYLE_FLAT,
        Cap::Square => D2D1_CAP_STYLE_SQUARE,
        Cap::Round => D2D1_CAP_STYLE_ROUND,
        Cap::Triangle => D2D1_CAP_STYLE_TRIANGLE,
    };
    let properties = D2D1_STROKE_STYLE_PROPERTIES1 {
        startCap: cap(pen.start_cap),
        endCap: cap(pen.end_cap),
        dashCap: cap(pen.dash_cap),
        lineJoin: match pen.join {
            Join::Miter => D2D1_LINE_JOIN_MITER,
            Join::Bevel => D2D1_LINE_JOIN_BEVEL,
            Join::Round => D2D1_LINE_JOIN_ROUND,
        },
        miterLimit: pen.miter_limit.max(1.0),
        dashStyle: D2D1_DASH_STYLE_SOLID,
        ..Default::default()
    };
    unsafe { factory().CreateStrokeStyle(&properties, None).ok()?.cast().ok() }
}

/// The size of a picture in an area
pub fn stretched(natural: Size, area: Size, stretch: Stretch) -> Size {
    if natural.w <= 0.0 || natural.h <= 0.0 {
        return Size::default();
    }
    let (sx, sy) = (area.w / natural.w, area.h / natural.h);
    let factor = match stretch {
        Stretch::None => return natural,
        Stretch::Fill => return area,
        Stretch::Uniform => sx.min(sy),
        Stretch::UniformToFill => sx.max(sy),
    };
    size(natural.w * factor, natural.h * factor)
}

/// A value that moves towards its target over some time
pub struct Animated {
    from: Cell<f32>,
    to: Cell<f32>,
    start: Cell<Option<Instant>>,
    started: Cell<bool>,
}

impl Default for Animated {
    fn default() -> Self {
        Self { from: Cell::new(0.0), to: Cell::new(0.0), start: Cell::new(None), started: Cell::new(false) }
    }
}

impl Animated {
    /// Starts somewhere else than at the first target
    pub fn starting_at(value: f32) -> Self {
        Self { from: Cell::new(value), to: Cell::new(value), start: Cell::new(None), started: Cell::new(true) }
    }

    /// The value for this frame
    pub fn get(&self, canvas: &Canvas, target: f32, duration: Duration) -> f32 {
        if canvas.settled || !self.started.get() || duration.is_zero() {
            self.started.set(true);
            self.from.set(target);
            self.to.set(target);
            self.start.set(None);
            return target;
        }

        let current = self.current(canvas.now, duration);
        if target != self.to.get() {
            self.from.set(current);
            self.to.set(target);
            self.start.set(Some(canvas.now));
        }
        let value = self.current(canvas.now, duration);
        if self.start.get().is_some() {
            canvas.animate();
        }
        value
    }

    fn current(&self, now: Instant, duration: Duration) -> f32 {
        let Some(start) = self.start.get() else {
            return self.to.get();
        };
        let progress = now.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32();
        if progress >= 1.0 {
            self.start.set(None);
            return self.to.get();
        }
        self.from.get() + (self.to.get() - self.from.get()) * progress
    }

    pub fn is_running(&self) -> bool {
        self.start.get().is_some()
    }
}

pub const FAST: Duration = Duration::from_millis(167);
