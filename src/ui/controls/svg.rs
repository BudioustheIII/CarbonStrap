//! The path syntax of SVG and XAML.

use crate::ui::{
    geometry::{Point, point, size},
    gfx::Segment,
};

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        while self.data.get(self.at).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.at += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.data.get(self.at)?;
        c.is_ascii_alphabetic().then(|| {
            self.at += 1;
            c
        })
    }

    fn has_number(&mut self) -> bool {
        self.skip();
        self.data.get(self.at).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.'))
    }

    fn number(&mut self) -> f32 {
        self.skip();
        let start = self.at;
        let mut dot = false;
        while let Some(&c) = self.data.get(self.at) {
            let previous = if self.at > start { self.data[self.at - 1] } else { b'e' };
            let part = match c {
                b'0'..=b'9' => true,
                b'-' | b'+' => matches!(previous, b'e' | b'E'),
                b'.' => !std::mem::replace(&mut dot, true),
                b'e' | b'E' => self.at > start,
                _ => false,
            };
            if !part {
                break;
            }
            self.at += 1;
        }
        let number = std::str::from_utf8(&self.data[start..self.at]).ok().and_then(|n| n.parse().ok());
        if number.is_none() {
            // not a number after all, but reading has to go on
            self.at = self.at.max(start + 1);
        }
        number.unwrap_or(0.0)
    }

    /// Flags may be written without anything between them
    fn flag(&mut self) -> bool {
        self.skip();
        let flag = self.data.get(self.at) == Some(&b'1');
        self.at += 1;
        flag
    }
}

pub fn parse(data: &str) -> Vec<Segment> {
    let mut r = Reader { data: data.as_bytes(), at: 0 };
    let mut out = Vec::new();
    let (mut now, mut start, mut control) = (Point::default(), Point::default(), None::<Point>);
    let mut command = b'M';

    loop {
        r.skip();
        if r.at >= r.data.len() {
            return out;
        }
        if let Some(c) = r.command() {
            command = c;
        } else if !r.has_number() {
            return out;
        }

        let relative = command.is_ascii_lowercase();
        let base = if relative { now } else { Point::default() };
        let pair = |r: &mut Reader| {
            let x = r.number();
            let y = r.number();
            point(base.x + x, base.y + y)
        };
        let mut next_control = None;
        match command.to_ascii_uppercase() {
            // the fill rule
            b'F' => {
                r.number();
            }
            b'M' => {
                now = pair(&mut r);
                start = now;
                out.push(Segment::Move(now));
                command = if relative { b'l' } else { b'L' };
            }
            b'L' => {
                now = pair(&mut r);
                out.push(Segment::Line(now));
            }
            b'H' => {
                now.x = base.x + r.number();
                out.push(Segment::Line(now));
            }
            b'V' => {
                now.y = base.y + r.number();
                out.push(Segment::Line(now));
            }
            c @ (b'C' | b'S') => {
                let a = if c == b'C' {
                    pair(&mut r)
                } else {
                    control.map_or(now, |k| point(2.0 * now.x - k.x, 2.0 * now.y - k.y))
                };
                let b = pair(&mut r);
                now = pair(&mut r);
                next_control = Some(b);
                out.push(Segment::Cubic(a, b, now));
            }
            c @ (b'Q' | b'T') => {
                let a = if c == b'Q' {
                    pair(&mut r)
                } else {
                    control.map_or(now, |k| point(2.0 * now.x - k.x, 2.0 * now.y - k.y))
                };
                now = pair(&mut r);
                next_control = Some(a);
                out.push(Segment::Quadratic(a, now));
            }
            b'A' => {
                let radius = size(r.number().abs(), r.number().abs());
                let rotation = r.number();
                let (large, sweep) = (r.flag(), r.flag());
                now = pair(&mut r);
                out.push(Segment::Arc(radius, rotation, large, sweep, now));
            }
            b'Z' => {
                out.push(Segment::Close);
                now = start;
                // something may follow without a new start
                r.skip();
                if r.data.get(r.at).is_some_and(|c| !matches!(c, b'M' | b'm')) {
                    out.push(Segment::Move(now));
                }
            }
            _ => return out,
        }
        control = next_control;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_notation() {
        let path = parse("M10.62,72a9.92,9.92,0,0,1-4-.86L1-2h3V.5.5Z");
        let Segment::Arc(radius, _, large, clockwise, end) = path[1] else {
            panic!("{path:?}");
        };
        assert_eq!((radius.w, large, clockwise), (9.92, false, true));
        assert!((end.x - 6.62).abs() < 0.001 && (end.y - 71.14).abs() < 0.001);
        assert!(matches!(path[2], Segment::Line(p) if p == point(1.0, -2.0)));
        assert!(matches!(path[3], Segment::Line(p) if p == point(4.0, -2.0)));
        assert!(matches!(path[4], Segment::Line(p) if p == point(4.0, 0.5)));
    }
}
