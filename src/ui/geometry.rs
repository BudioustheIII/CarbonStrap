//! Sizes and positions, in device-independent pixels.

pub use windows_numerics::Matrix3x2 as Matrix;
use windows_numerics::Vector2;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Thickness {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Corners {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

pub const fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

pub const fn size(w: f32, h: f32) -> Size {
    Size { w, h }
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

pub const INFINITE: Size = Size { w: f32::INFINITY, h: f32::INFINITY };

impl Size {
    pub fn at(self, x: f32, y: f32) -> Rect {
        rect(x, y, self.w, self.h)
    }

    pub fn shrink(self, t: Thickness) -> Size {
        size((self.w - t.l - t.r).max(0.0), (self.h - t.t - t.b).max(0.0))
    }

    pub fn grow(self, t: Thickness) -> Size {
        size((self.w + t.l + t.r).max(0.0), (self.h + t.t + t.b).max(0.0))
    }

    pub fn max(self, other: Size) -> Size {
        size(self.w.max(other.w), self.h.max(other.h))
    }

    pub fn min(self, other: Size) -> Size {
        size(self.w.min(other.w), self.h.min(other.h))
    }
}

impl Rect {
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn size(self) -> Size {
        size(self.w, self.h)
    }

    pub fn origin(self) -> Point {
        point(self.x, self.y)
    }

    pub fn center(self) -> Point {
        point(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }

    pub fn shrink(self, t: Thickness) -> Rect {
        rect(self.x + t.l, self.y + t.t, (self.w - t.l - t.r).max(0.0), (self.h - t.t - t.b).max(0.0))
    }

    pub fn inflate(self, by: f32) -> Rect {
        rect(self.x - by, self.y - by, (self.w + 2.0 * by).max(0.0), (self.h + 2.0 * by).max(0.0))
    }

    pub fn intersects(self, other: Rect) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }

    pub fn intersect(self, other: Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        rect(x, y, (self.right().min(other.right()) - x).max(0.0), (self.bottom().min(other.bottom()) - y).max(0.0))
    }

    pub fn mirrored(self, width: f32) -> Rect {
        rect(width - self.right(), self.y, self.w, self.h)
    }
}

impl Thickness {
    pub const fn all(v: f32) -> Self {
        Self { l: v, t: v, r: v, b: v }
    }

    pub fn is_uniform(self) -> bool {
        self.l == self.t && self.t == self.r && self.r == self.b
    }

    pub fn is_zero(self) -> bool {
        self == Self::default()
    }

    pub fn horizontal(self) -> f32 {
        self.l + self.r
    }

    pub fn vertical(self) -> f32 {
        self.t + self.b
    }
}

impl std::ops::Add for Thickness {
    type Output = Thickness;

    fn add(self, o: Self) -> Self {
        Thickness { l: self.l + o.l, t: self.t + o.t, r: self.r + o.r, b: self.b + o.b }
    }
}

impl Corners {
    pub const fn all(v: f32) -> Self {
        Self { tl: v, tr: v, br: v, bl: v }
    }

    pub fn is_uniform(self) -> bool {
        self.tl == self.tr && self.tr == self.br && self.br == self.bl
    }
}

macro_rules! conversions {
    ($($number:ty),+) => {
        $(
            impl From<$number> for Thickness {
                fn from(v: $number) -> Self {
                    Self::all(v as f32)
                }
            }

            /// Horizontal and vertical
            impl From<($number, $number)> for Thickness {
                fn from((h, v): ($number, $number)) -> Self {
                    Self { l: h as f32, t: v as f32, r: h as f32, b: v as f32 }
                }
            }

            /// Left, top, right and bottom
            impl From<($number, $number, $number, $number)> for Thickness {
                fn from((l, t, r, b): ($number, $number, $number, $number)) -> Self {
                    Self { l: l as f32, t: t as f32, r: r as f32, b: b as f32 }
                }
            }

            impl From<$number> for Corners {
                fn from(v: $number) -> Self {
                    Self::all(v as f32)
                }
            }

            /// Clockwise from the top left
            impl From<($number, $number, $number, $number)> for Corners {
                fn from((tl, tr, br, bl): ($number, $number, $number, $number)) -> Self {
                    Self { tl: tl as f32, tr: tr as f32, br: br as f32, bl: bl as f32 }
                }
            }
        )+
    };
}

conversions!(i32, f32);

/// Lets sizes be written as whole numbers
pub trait Num: Copy {
    fn f(self) -> f32;
}

impl Num for i32 {
    fn f(self) -> f32 {
        self as f32
    }
}

impl Num for f32 {
    fn f(self) -> f32 {
        self
    }
}

pub fn vector(p: Point) -> Vector2 {
    Vector2 { X: p.x, Y: p.y }
}

pub fn transform(m: &Matrix, p: Point) -> Point {
    point(p.x * m.M11 + p.y * m.M21 + m.M31, p.x * m.M12 + p.y * m.M22 + m.M32)
}

/// The smallest upright rectangle around a transformed one
pub fn transform_bounds(m: &Matrix, r: Rect) -> Rect {
    let corners = [
        transform(m, point(r.x, r.y)),
        transform(m, point(r.right(), r.y)),
        transform(m, point(r.x, r.bottom())),
        transform(m, point(r.right(), r.bottom())),
    ];
    let (mut l, mut t, mut right, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for c in corners {
        (l, t, right, b) = (l.min(c.x), t.min(c.y), right.max(c.x), b.max(c.y));
    }
    rect(l, t, right - l, b - t)
}

pub fn invert(m: &Matrix) -> Option<Matrix> {
    let det = m.M11 * m.M22 - m.M12 * m.M21;
    if det.abs() < 1e-9 || !det.is_finite() {
        return None;
    }
    let (a, b, c, d) = (m.M22 / det, -m.M12 / det, -m.M21 / det, m.M11 / det);
    Some(Matrix {
        M11: a,
        M12: b,
        M21: c,
        M22: d,
        M31: -(m.M31 * a + m.M32 * c),
        M32: -(m.M31 * b + m.M32 * d),
    })
}

/// Swaps left and right within a width
pub fn mirror(width: f32) -> Matrix {
    Matrix { M11: -1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: width, M32: 0.0 }
}
