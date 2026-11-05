//! The SVG the icon data holds, flattened to polylines: path data (M, L, H, V, C, S, Q, T, A and
//! Z, absolute and relative), circles, ellipses, rounded rectangles, lines, polylines and
//! polygons. Curves and arcs become chords no longer than the tolerance asks.

use std::f32::consts::{PI, TAU};

/// One SVG element of an icon, in view-box units (24 × 24).
#[derive(Debug, Clone, Copy)]
pub(super) enum El {
    /// A `<path d>`.
    Path(&'static str),
    /// `<circle cx cy r>`.
    Circle(f32, f32, f32),
    /// `<ellipse cx cy rx ry>`.
    Ellipse(f32, f32, f32, f32),
    /// `<rect>`, its corners rounded by `rx`, `ry`.
    Rect { x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32 },
    /// `<line x1 y1 x2 y2>`.
    Line(f32, f32, f32, f32),
}

/// A flattened subpath: its points, and whether it closes back to the first.
#[derive(Debug, Clone, Default)]
pub(super) struct Line {
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
}

/// Appends `el`'s subpaths to `out`, curves cut into chords of at most `tolerance` units.
pub(super) fn flatten(el: &El, tolerance: f32, out: &mut Vec<Line>) {
    let tolerance = tolerance.max(0.01);
    match *el {
        El::Path(d) => Path::new(tolerance, out).run(d),
        El::Circle(cx, cy, r) => out.push(ellipse(cx, cy, r, r, tolerance)),
        El::Ellipse(cx, cy, rx, ry) => out.push(ellipse(cx, cy, rx, ry, tolerance)),
        El::Rect { x, y, w, h, rx, ry } => out.push(rect(x, y, w, h, rx, ry, tolerance)),
        El::Line(x1, y1, x2, y2) => out.push(Line { points: vec![[x1, y1], [x2, y2]], closed: false }),
    }
}

/// How many chords an arc of `length` units takes.
fn steps(length: f32, tolerance: f32, min: usize) -> usize {
    ((length / tolerance).ceil() as usize).clamp(min, 256)
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32, tolerance: f32) -> Line {
    let n = steps(TAU * rx.max(ry), tolerance, 12);
    let points = (0..n)
        .map(|i| {
            let a = TAU * i as f32 / n as f32;
            [cx + rx * a.cos(), cy + ry * a.sin()]
        })
        .collect();
    Line { points, closed: true }
}

fn rect(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32, tolerance: f32) -> Line {
    let rx = rx.clamp(0.0, w / 2.0);
    let ry = ry.clamp(0.0, h / 2.0);
    if rx <= 0.0 || ry <= 0.0 {
        return Line { points: vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]], closed: true };
    }
    let n = steps(PI / 2.0 * rx.max(ry), tolerance, 2);
    let mut points = Vec::with_capacity(4 * (n + 1));
    // Clockwise from the top right corner's arc, each corner a quarter turn (y down).
    let corners = [
        (x + w - rx, y + ry, -PI / 2.0),
        (x + w - rx, y + h - ry, 0.0),
        (x + rx, y + h - ry, PI / 2.0),
        (x + rx, y + ry, PI),
    ];
    for (cx, cy, from) in corners {
        for i in 0..=n {
            let a = from + PI / 2.0 * i as f32 / n as f32;
            points.push([cx + rx * a.cos(), cy + ry * a.sin()]);
        }
    }
    Line { points, closed: true }
}

/// The path data reader: the current point, the subpath being drawn, and the control point a
/// smooth curve reflects.
struct Path<'a> {
    tolerance: f32,
    out: &'a mut Vec<Line>,
    line: Line,
    current: [f32; 2],
    start: [f32; 2],
    /// The last cubic's second control point (for S), or the last quadratic's (for T).
    cubic: Option<[f32; 2]>,
    quad: Option<[f32; 2]>,
}

impl<'a> Path<'a> {
    fn new(tolerance: f32, out: &'a mut Vec<Line>) -> Self {
        Self {
            tolerance,
            out,
            line: Line::default(),
            current: [0.0, 0.0],
            start: [0.0, 0.0],
            cubic: None,
            quad: None,
        }
    }

    fn run(mut self, d: &str) {
        let mut lexer = Lexer { s: d.as_bytes(), i: 0 };
        let mut command: Option<u8> = None;
        loop {
            lexer.skip();
            if lexer.done() {
                break;
            }
            let c = match lexer.command() {
                Some(c) => c,
                // Repeated arguments repeat the command; after a move, they are lines.
                None => match command {
                    Some(b'M') => b'L',
                    Some(b'm') => b'l',
                    Some(b'Z' | b'z') | None => {
                        log::warn!("Icon path data is malformed at {}: {d}", lexer.i);
                        break;
                    }
                    Some(c) => c,
                },
            };
            command = Some(c);
            if self.segment(c, &mut lexer).is_none() {
                log::warn!("Icon path data ends early at {}: {d}", lexer.i);
                break;
            }
        }
        self.finish(false);
    }

    /// Reads one command's arguments and draws it; `None` when they run out.
    fn segment(&mut self, c: u8, lexer: &mut Lexer<'_>) -> Option<()> {
        let relative = c.is_ascii_lowercase();
        let [ox, oy] = match relative {
            true => self.current,
            false => [0.0, 0.0],
        };
        let point = |lexer: &mut Lexer<'_>| -> Option<[f32; 2]> {
            let x = lexer.number()?;
            let y = lexer.number()?;
            Some([ox + x, oy + y])
        };
        let (mut cubic, mut quad) = (None, None);
        match c.to_ascii_uppercase() {
            b'M' => {
                let p = point(lexer)?;
                self.finish(false);
                self.start = p;
                self.current = p;
                self.line.points.push(p);
            }
            b'L' => {
                let p = point(lexer)?;
                self.to(p);
            }
            b'H' => {
                let x = lexer.number()? + ox;
                self.to([x, self.current[1]]);
            }
            b'V' => {
                let y = lexer.number()? + oy;
                self.to([self.current[0], y]);
            }
            b'C' => {
                let (c1, c2, p) = (point(lexer)?, point(lexer)?, point(lexer)?);
                self.cubic_to(c1, c2, p);
                cubic = Some(c2);
            }
            b'S' => {
                let c1 = reflect(self.cubic, self.current);
                let (c2, p) = (point(lexer)?, point(lexer)?);
                self.cubic_to(c1, c2, p);
                cubic = Some(c2);
            }
            b'Q' => {
                let (c1, p) = (point(lexer)?, point(lexer)?);
                self.quad_to(c1, p);
                quad = Some(c1);
            }
            b'T' => {
                let c1 = reflect(self.quad, self.current);
                let p = point(lexer)?;
                self.quad_to(c1, p);
                quad = Some(c1);
            }
            b'A' => {
                let rx = lexer.number()?;
                let ry = lexer.number()?;
                let rotation = lexer.number()?;
                let large = lexer.flag()?;
                let sweep = lexer.flag()?;
                let p = point(lexer)?;
                self.arc_to(rx, ry, rotation, large, sweep, p);
            }
            b'Z' => {
                if self.line.points.is_empty() {
                    self.line.points.push(self.current);
                }
                self.finish(true);
                self.current = self.start;
            }
            _ => return None,
        }
        self.cubic = cubic;
        self.quad = quad;
        Some(())
    }

    /// Ends the subpath under way (closing it when `closed`). A lone move draws nothing; a lone
    /// closed point is a dot, as round caps draw it.
    fn finish(&mut self, closed: bool) {
        let line = std::mem::take(&mut self.line);
        if line.points.len() > 1 || (closed && !line.points.is_empty()) {
            self.out.push(Line { closed, ..line });
        }
    }

    fn to(&mut self, p: [f32; 2]) {
        if self.line.points.is_empty() {
            self.line.points.push(self.current);
        }
        self.line.points.push(p);
        self.current = p;
    }

    fn cubic_to(&mut self, c1: [f32; 2], c2: [f32; 2], p: [f32; 2]) {
        let p0 = self.current;
        let length = dist(p0, c1) + dist(c1, c2) + dist(c2, p);
        let n = steps(length, self.tolerance, 1);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.to([
                a * p0[0] + b * c1[0] + c * c2[0] + d * p[0],
                a * p0[1] + b * c1[1] + c * c2[1] + d * p[1],
            ]);
        }
    }

    fn quad_to(&mut self, c1: [f32; 2], p: [f32; 2]) {
        let p0 = self.current;
        let n = steps(dist(p0, c1) + dist(c1, p), self.tolerance, 1);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c) = (u * u, 2.0 * u * t, t * t);
            self.to([a * p0[0] + b * c1[0] + c * p[0], a * p0[1] + b * c1[1] + c * p[1]]);
        }
    }

    /// An elliptical arc to `p`, from its endpoint form to its centre form (SVG 1.1, F.6.5).
    fn arc_to(&mut self, rx: f32, ry: f32, rotation: f32, large: bool, sweep: bool, p: [f32; 2]) {
        let p0 = self.current;
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if rx == 0.0 || ry == 0.0 || p0 == p {
            self.to(p);
            return;
        }
        let (sin, cos) = rotation.to_radians().sin_cos();
        let (dx, dy) = ((p0[0] - p[0]) / 2.0, (p0[1] - p[1]) / 2.0);
        let x1 = cos * dx + sin * dy;
        let y1 = -sin * dx + cos * dy;
        // Radii too small for the endpoints grow until they just fit.
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if lambda > 1.0 {
            rx *= lambda.sqrt();
            ry *= lambda.sqrt();
        }
        let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
        let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let mut k = (num / den).max(0.0).sqrt();
        if large == sweep {
            k = -k;
        }
        let cx1 = k * rx * y1 / ry;
        let cy1 = -k * ry * x1 / rx;
        let cx = cos * cx1 - sin * cy1 + (p0[0] + p[0]) / 2.0;
        let cy = sin * cx1 + cos * cy1 + (p0[1] + p[1]) / 2.0;
        let angle = |ux: f32, uy: f32| uy.atan2(ux);
        let theta = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
        let mut delta = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - theta;
        if sweep && delta < 0.0 {
            delta += TAU;
        } else if !sweep && delta > 0.0 {
            delta -= TAU;
        }
        let n = steps(delta.abs() * rx.max(ry), self.tolerance, 2);
        for i in 1..=n {
            if i == n {
                // The endpoint exactly, so the next segment starts where SVG says.
                self.to(p);
                break;
            }
            let a = theta + delta * i as f32 / n as f32;
            let (ex, ey) = (rx * a.cos(), ry * a.sin());
            self.to([cos * ex - sin * ey + cx, sin * ex + cos * ey + cy]);
        }
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The control point a smooth curve starts with: the last one mirrored through the current
/// point, or the current point when the last segment was not that kind of curve.
fn reflect(control: Option<[f32; 2]>, current: [f32; 2]) -> [f32; 2] {
    match control {
        Some(c) => [2.0 * current[0] - c[0], 2.0 * current[1] - c[1]],
        None => current,
    }
}

/// Path data's tokens: command letters, numbers (`-1.5.5` is two) and arc flags (`011` is three
/// arguments when flags are expected).
struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

impl Lexer<'_> {
    fn done(&self) -> bool {
        self.i >= self.s.len()
    }

    fn skip(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r' | b',') {
            self.i += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.s.get(self.i)?;
        match c.is_ascii_alphabetic() && c != b'e' && c != b'E' {
            true => {
                self.i += 1;
                Some(c)
            }
            false => None,
        }
    }

    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let flag = match self.s.get(self.i)? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.i += 1;
        Some(flag)
    }

    fn number(&mut self) -> Option<f32> {
        self.skip();
        let start = self.i;
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        let mut dot = false;
        let mut digits = false;
        while let Some(&c) = self.s.get(self.i) {
            match c {
                b'0'..=b'9' => digits = true,
                b'.' if !dot => dot = true,
                _ => break,
            }
            self.i += 1;
        }
        if digits && matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            let mark = self.i;
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
                self.i += 1;
            }
            let exponent_start = self.i;
            while matches!(self.s.get(self.i), Some(b'0'..=b'9')) {
                self.i += 1;
            }
            if self.i == exponent_start {
                self.i = mark;
            }
        }
        if !digits {
            self.i = start;
            return None;
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
    }
}
