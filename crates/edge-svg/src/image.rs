//! An SVG file read into shapes of Bézier curves in mm: a port of
//! NanoSVG's parser (`deps_src/nanosvg/nanosvg.h`, `nsvgParse` with units
//! "mm" at 96 dpi), which the reference reads its SVGs with.
//!
//! Read: `path`, `rect`, `circle`, `ellipse`, `line`, `polyline` and
//! `polygon`, in groups, with their fill, stroke, transform and
//! `display:none`, given as attributes or in `style`. As in the reference
//! nothing is read of text, pictures, `use` and style sheets.
//!
//! Not as NanoSVG, where it is plainly wrong (each also in the flaw notes):
//! - `preserveAspectRatio` left out means "xMidYMid meet", as the SVG
//!   standard has it; NanoSVG stretches the drawing over width and height
//!   (`alignType` starts as `NSVG_ALIGN_NONE`), and with only one of width
//!   and height given takes the other from the view box unscaled;
//! - what is in `clipPath`, `mask`, `pattern`, `symbol` and `marker` is
//!   never drawn, in `defs` or not (NanoSVG draws it outside `defs`);
//! - a gradient's own attributes stay its own (NanoSVG gives them to the
//!   group the gradient is in), and a gradient is found through `href` as
//!   through `xlink:href`;
//! - an `svg` within the `svg` is a group, and does not replace the outer
//!   one's view box;
//! - groups nest to [`MAX_DEPTH`]; NanoSVG loses count from 128 on.

use std::collections::HashMap;
use std::sync::Arc;

use crate::SvgError;
use crate::colour::colour;
use crate::number::{
    IDENTITY, Matrix, Unit, apply, average_scale, length, number, skip_separators, starts_number,
    then, transform,
};
use crate::xml::{Tag, Tags};

/// UntrustedInput.hpp `SVG_SIZE_LIMIT`: no larger file is read.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// `SVG_MAX_SHAPES`.
const MAX_SHAPES: usize = 20_000;
/// `SVG_MAX_PATHS`: over all shapes.
const MAX_PATHS: usize = 50_000;
/// `SVG_MAX_POINTS`: control points over all paths.
const MAX_POINTS: usize = 250_000;
/// How deep groups may nest.
const MAX_DEPTH: usize = 1024;
/// No coordinate is further out than this, in mm: a hundred metres, far
/// past any bed and far inside what whole nanometres can hold.
const MAX_COORDINATE: f32 = 1e5;

const DPI: f32 = 96.0;
/// `NSVG_KAPPA90`: the handles of a quarter circle.
const KAPPA: f32 = 0.552_284_8;

/// What a fill or stroke is painted with (`NSVGpaintType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Paint {
    #[default]
    None,
    Color,
    LinearGradient,
    RadialGradient,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    Square,
}

/// A run of cubic Bézier curves in mm, Y down: a point, then three for
/// each curve (`NSVGpath`).
#[derive(Clone, Debug, PartialEq)]
pub struct Curves {
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
}

/// One element drawn (`NSVGshape`).
#[derive(Clone, Debug)]
pub struct Shape {
    pub id: Arc<str>,
    pub visible: bool,
    pub opacity: f32,
    pub fill: Paint,
    /// Of a gradient, its first stop's.
    pub fill_colour: [u8; 3],
    /// The gradient named for the fill, if one was.
    pub fill_gradient: Arc<str>,
    pub even_odd: bool,
    pub stroke: Paint,
    pub stroke_colour: [u8; 3],
    pub stroke_gradient: Arc<str>,
    /// In mm, as the dashes.
    pub stroke_width: f32,
    pub dash_offset: f32,
    pub dashes: Vec<f32>,
    pub join: LineJoin,
    pub cap: LineCap,
    pub miter_limit: f32,
    pub paths: Vec<Curves>,
}

/// A file's shapes in the order they are painted, and its size in mm.
#[derive(Clone, Debug, Default)]
pub struct Image {
    pub shapes: Vec<Shape>,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone)]
enum Painted {
    No,
    Color,
    /// `url(#name)`: known once the whole file is read.
    Gradient,
}

/// What a group hands on to what is in it (`NSVGattrib`).
#[derive(Clone)]
struct State {
    id: Arc<str>,
    matrix: Matrix,
    opacity: f32,
    fill: Painted,
    fill_colour: [u8; 3],
    fill_gradient: Arc<str>,
    stroke: Painted,
    stroke_colour: [u8; 3],
    stroke_gradient: Arc<str>,
    stroke_width: f32,
    dash_offset: f32,
    dashes: Arc<[f32]>,
    join: LineJoin,
    cap: LineCap,
    miter_limit: f32,
    even_odd: bool,
    font_size: f32,
    visible: bool,
}

struct Gradient {
    paint: Paint,
    refers: String,
    /// Where its first stop is, and its colour.
    first: Option<(f32, [u8; 3])>,
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Min,
    Mid,
    Max,
}

#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Stretch,
    Meet,
    Slice,
}

struct Parser {
    states: Vec<State>,
    /// The curves of the path being read, in the file's units.
    points: Vec<[f32; 2]>,
    paths: Vec<Curves>,
    shapes: Vec<Shape>,
    gradients: HashMap<String, Gradient>,
    /// The gradient whose stops come next.
    gradient: Option<String>,
    path_count: usize,
    point_count: usize,
    /// Its `svg` was read.
    rooted: bool,
    width: f32,
    height: f32,
    view: [f32; 4],
    align: [Align; 2],
    fit: Fit,
}

/// Reads an SVG file's bytes.
pub fn parse(data: &[u8]) -> Result<Image, SvgError> {
    if data.len() as u64 > MAX_BYTES {
        return Err(SvgError::TooLarge);
    }
    let text = String::from_utf8_lossy(data);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut parser = Parser::new();
    // Inside `defs` only gradients are read, inside these nothing else.
    let mut hidden: Vec<&str> = Vec::new();
    for tag in Tags::new(text) {
        match tag {
            Tag::Open {
                name,
                attributes,
                closed,
            } => {
                if matches!(
                    name,
                    "defs" | "clipPath" | "mask" | "pattern" | "symbol" | "marker"
                ) {
                    if !closed {
                        if hidden.len() >= MAX_DEPTH {
                            return Err(SvgError::TooComplex);
                        }
                        hidden.push(name);
                    }
                    continue;
                }
                parser.open(name, &attributes, closed, !hidden.is_empty())?;
            }
            Tag::Close(name) => {
                if let Some(at) = hidden.iter().rposition(|open| *open == name) {
                    hidden.truncate(at);
                } else if hidden.is_empty() {
                    parser.close(name);
                }
            }
        }
    }
    if !parser.rooted {
        return Err(SvgError::NotSvg);
    }
    parser.finish()
}

impl Parser {
    fn new() -> Self {
        let none: Arc<str> = Arc::from("");
        Self {
            states: vec![State {
                id: none.clone(),
                matrix: IDENTITY,
                opacity: 1.0,
                fill: Painted::Color,
                fill_colour: [0; 3],
                fill_gradient: none.clone(),
                stroke: Painted::No,
                stroke_colour: [0; 3],
                stroke_gradient: none,
                stroke_width: 1.0,
                dash_offset: 0.0,
                dashes: Arc::from([]),
                join: LineJoin::Miter,
                cap: LineCap::Butt,
                miter_limit: 4.0,
                even_odd: false,
                font_size: 0.0,
                visible: true,
            }],
            points: Vec::new(),
            paths: Vec::new(),
            shapes: Vec::new(),
            gradients: HashMap::new(),
            gradient: None,
            path_count: 0,
            point_count: 0,
            rooted: false,
            width: 0.0,
            height: 0.0,
            view: [0.0; 4],
            align: [Align::Mid; 2],
            fit: Fit::Meet,
        }
    }

    fn state(&mut self) -> &mut State {
        let last = self.states.len() - 1;
        &mut self.states[last]
    }

    fn open(
        &mut self,
        name: &str,
        attributes: &[(&str, &str)],
        closed: bool,
        hidden: bool,
    ) -> Result<(), SvgError> {
        match name {
            "linearGradient" => self.gradient(attributes, Paint::LinearGradient),
            "radialGradient" => self.gradient(attributes, Paint::RadialGradient),
            "stop" => {
                if let Some(gradient) = self
                    .gradient
                    .as_ref()
                    .and_then(|id| self.gradients.get_mut(id))
                {
                    let (offset, colour) = stop(attributes);
                    // Two at one place stay in the file's order.
                    if gradient.first.is_none_or(|(first, _)| offset < first) {
                        gradient.first = Some((offset, colour));
                    }
                }
            }
            _ if hidden => {}
            "svg" if !self.rooted => {
                self.rooted = true;
                self.root(attributes);
            }
            "g" | "svg" => {
                if !closed {
                    self.push()?;
                    for (key, value) in attributes {
                        self.attribute(key, value);
                    }
                }
            }
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {
                self.push()?;
                self.points.clear();
                let drawn = match name {
                    "path" => self.path(attributes),
                    "rect" => self.rect(attributes),
                    "circle" | "ellipse" => self.ellipse(attributes),
                    "line" => self.line(attributes),
                    _ => self.poly(attributes, name == "polygon"),
                };
                drawn?;
                self.shape()?;
                self.states.pop();
            }
            _ => {}
        }
        Ok(())
    }

    fn close(&mut self, name: &str) {
        if matches!(name, "g" | "svg") && self.states.len() > 1 {
            self.states.pop();
        }
    }

    fn push(&mut self) -> Result<(), SvgError> {
        if self.states.len() >= MAX_DEPTH {
            return Err(SvgError::TooComplex);
        }
        let top = self.state().clone();
        self.states.push(top);
        Ok(())
    }

    /// `nsvg__convertToPixels`.
    fn pixels(&self, (value, unit): (f32, Unit), origin: f32, whole: f32) -> f32 {
        let font = self.states.last().map_or(0.0, |state| state.font_size);
        match unit {
            Unit::User => value,
            Unit::Pt => value / 72.0 * DPI,
            Unit::Pc => value / 6.0 * DPI,
            Unit::Mm => value / 25.4 * DPI,
            Unit::Cm => value / 2.54 * DPI,
            Unit::In => value * DPI,
            Unit::Em => value * font,
            Unit::Ex => value * font * 0.52,
            Unit::Percent => origin + value / 100.0 * whole,
        }
    }

    fn along_x(&self, value: &str) -> f32 {
        self.pixels(length(value), self.view[0], self.view[2])
    }

    fn along_y(&self, value: &str) -> f32 {
        self.pixels(length(value), self.view[1], self.view[3])
    }

    fn wide(&self, value: &str) -> f32 {
        self.pixels(length(value), 0.0, self.view[2])
    }

    fn high(&self, value: &str) -> f32 {
        self.pixels(length(value), 0.0, self.view[3])
    }

    /// Of the view box's diagonal (`nsvg__actualLength`).
    fn long(&self, value: &str) -> f32 {
        let [_, _, w, h] = self.view;
        self.pixels(length(value), 0.0, (w * w + h * h).sqrt() / 2f32.sqrt())
    }

    /// A presentation attribute (`nsvg__parseAttr`); whether it was one.
    fn attribute(&mut self, key: &str, value: &str) -> bool {
        let value = value.trim();
        let paint = |value: &str| {
            if value == "none" {
                (Painted::No, None)
            } else if let Some(url) = value.strip_prefix("url(") {
                let url = url.trim_start_matches(['"', '\'', ' ']);
                let url = url.strip_prefix('#').unwrap_or(url);
                let end = url.find([')', '"', '\'']).unwrap_or(url.len());
                (Painted::Gradient, Some(Arc::from(&url[..end])))
            } else {
                (Painted::Color, None)
            }
        };
        let share = |value: &str| (number(value).0 as f32).clamp(0.0, 1.0);
        match key {
            "style" => {
                for one in value.split(';') {
                    if let Some((key, value)) = one.split_once(':')
                        && key.trim() != "style"
                    {
                        let value = value.trim();
                        let value = value.strip_suffix("!important").unwrap_or(value);
                        self.attribute(key.trim(), value);
                    }
                }
            }
            "display" => {
                if value == "none" {
                    self.state().visible = false;
                }
            }
            "fill" => {
                let (fill, name) = paint(value);
                let state = self.state();
                if matches!(fill, Painted::Color) {
                    state.fill_colour = colour(value);
                }
                state.fill = fill;
                if let Some(name) = name {
                    state.fill_gradient = name;
                }
            }
            "stroke" => {
                let (stroke, name) = paint(value);
                let state = self.state();
                if matches!(stroke, Painted::Color) {
                    state.stroke_colour = colour(value);
                }
                state.stroke = stroke;
                if let Some(name) = name {
                    state.stroke_gradient = name;
                }
            }
            "opacity" => self.state().opacity = share(value),
            "stroke-width" => self.state().stroke_width = self.long(value),
            "stroke-dasharray" => {
                let mut dashes = Vec::new();
                if !value.starts_with('n') {
                    for one in value.split(|c: char| c == ',' || c.is_ascii_whitespace()) {
                        // `NSVG_MAX_DASHES`.
                        if !one.is_empty() && dashes.len() < 8 {
                            dashes.push(self.long(one).abs());
                        }
                    }
                }
                if dashes.iter().sum::<f32>() <= 1e-6 {
                    dashes.clear();
                }
                self.state().dashes = Arc::from(dashes);
            }
            "stroke-dashoffset" => self.state().dash_offset = self.long(value),
            "stroke-linecap" => {
                self.state().cap = match value {
                    "round" => LineCap::Round,
                    "square" => LineCap::Square,
                    _ => LineCap::Butt,
                }
            }
            "stroke-linejoin" => {
                self.state().join = match value {
                    "round" => LineJoin::Round,
                    "bevel" => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                }
            }
            "stroke-miterlimit" => {
                self.state().miter_limit = (number(value).0 as f32).max(0.0);
            }
            "fill-rule" => self.state().even_odd = value == "evenodd",
            "font-size" => self.state().font_size = self.long(value),
            "transform" => {
                let own = transform(value);
                let state = self.state();
                state.matrix = then(&own, &state.matrix);
            }
            "id" => self.state().id = Arc::from(value),
            // Read by NanoSVG and of no use to a shape.
            "fill-opacity" | "stroke-opacity" | "stop-color" | "stop-opacity" | "offset" => {}
            _ => return false,
        }
        true
    }

    /// The outer `svg` (`nsvg__parseSVG`).
    fn root(&mut self, attributes: &[(&str, &str)]) {
        for (key, value) in attributes {
            if self.attribute(key, value) {
                continue;
            }
            match *key {
                "width" => self.width = self.pixels(length(value), 0.0, 0.0),
                "height" => self.height = self.pixels(length(value), 0.0, 0.0),
                "viewBox" => {
                    let mut rest = skip_separators(value);
                    for side in 0..4 {
                        if rest.is_empty() {
                            break;
                        }
                        let (side_value, after) = number(rest);
                        self.view[side] = side_value as f32;
                        rest = skip_separators(after.trim_start_matches('%'));
                    }
                }
                "preserveAspectRatio" => {
                    if value.contains("none") {
                        self.fit = Fit::Stretch;
                        continue;
                    }
                    let along = |axis: &str| {
                        if value.contains(&format!("{axis}Min")) {
                            Align::Min
                        } else if value.contains(&format!("{axis}Max")) {
                            Align::Max
                        } else {
                            Align::Mid
                        }
                    };
                    self.align = [along("x"), along("Y")];
                    self.fit = if value.contains("slice") {
                        Fit::Slice
                    } else {
                        Fit::Meet
                    };
                }
                _ => {}
            }
        }
    }

    fn gradient(&mut self, attributes: &[(&str, &str)], paint: Paint) {
        let of = |names: [&str; 2]| {
            attributes
                .iter()
                .find(|(key, _)| names.contains(key))
                .map(|(_, value)| value.trim())
        };
        let id = of(["id", "id"]).unwrap_or_default().to_owned();
        let refers = of(["xlink:href", "href"]).unwrap_or_default();
        let refers = refers.strip_prefix('#').unwrap_or(refers).to_owned();
        self.gradients.insert(
            id.clone(),
            Gradient {
                paint,
                refers,
                first: None,
            },
        );
        self.gradient = Some(id);
    }

    fn move_to(&mut self, p: [f32; 2]) {
        self.points.clear();
        self.points.push(p);
    }

    fn line_to(&mut self, [x, y]: [f32; 2]) {
        if let Some(&[px, py]) = self.points.last() {
            let (dx, dy) = (x - px, y - py);
            self.points.extend([
                [px + dx / 3.0, py + dy / 3.0],
                [x - dx / 3.0, y - dy / 3.0],
                [x, y],
            ]);
        }
    }

    fn curve_to(&mut self, a: [f32; 2], b: [f32; 2], to: [f32; 2]) {
        if !self.points.is_empty() {
            self.points.extend([a, b, to]);
        }
    }

    /// Ends the path being read (`nsvg__addPath`).
    fn end_path(&mut self, closed: bool) -> Result<(), SvgError> {
        if self.points.len() < 4 {
            return Ok(());
        }
        if closed {
            self.line_to(self.points[0]);
        }
        self.path_count += 1;
        self.point_count += self.points.len();
        if self.path_count > MAX_PATHS || self.point_count > MAX_POINTS {
            return Err(SvgError::TooComplex);
        }
        let matrix = self.state().matrix;
        self.paths.push(Curves {
            points: self
                .points
                .iter()
                .map(|p| apply(&matrix, p[0], p[1]))
                .collect(),
            closed,
        });
        Ok(())
    }

    /// Ends the shape being read (`nsvg__addShape`).
    fn shape(&mut self) -> Result<(), SvgError> {
        if self.paths.is_empty() {
            return Ok(());
        }
        if self.shapes.len() >= MAX_SHAPES {
            return Err(SvgError::TooComplex);
        }
        let paths = std::mem::take(&mut self.paths);
        let state = self.state();
        let scale = average_scale(&state.matrix);
        let paint = |painted: &Painted, name: &Arc<str>| match painted {
            Painted::No => Paint::None,
            // A gradient of no name is none; a named one's kind is settled
            // in `finish`.
            Painted::Gradient if name.is_empty() => Paint::None,
            Painted::Color | Painted::Gradient => Paint::Color,
        };
        let gradient = |painted: &Painted, name: &Arc<str>| match painted {
            Painted::Gradient => name.clone(),
            _ => Arc::from(""),
        };
        let shape = Shape {
            id: state.id.clone(),
            visible: state.visible,
            opacity: state.opacity,
            fill: paint(&state.fill, &state.fill_gradient),
            fill_colour: state.fill_colour,
            fill_gradient: gradient(&state.fill, &state.fill_gradient),
            even_odd: state.even_odd,
            stroke: paint(&state.stroke, &state.stroke_gradient),
            stroke_colour: state.stroke_colour,
            stroke_gradient: gradient(&state.stroke, &state.stroke_gradient),
            stroke_width: state.stroke_width * scale,
            dash_offset: state.dash_offset * scale,
            dashes: state.dashes.iter().map(|dash| dash * scale).collect(),
            join: state.join,
            cap: state.cap,
            miter_limit: state.miter_limit,
            paths,
        };
        self.shapes.push(shape);
        Ok(())
    }

    /// `nsvg__parsePath`.
    fn path(&mut self, attributes: &[(&str, &str)]) -> Result<(), SvgError> {
        let mut data = None;
        for (key, value) in attributes {
            if *key == "d" {
                data = Some(*value);
            } else {
                self.attribute(key, value);
            }
        }
        let Some(mut rest) = data else {
            return Ok(());
        };
        let mut command = 0u8;
        let mut args = [0f32; 7];
        let mut count = 0;
        let mut started = false;
        // The current point, and the last curve's second handle.
        let mut at = [0f32; 2];
        let mut handle = [0f32; 2];
        loop {
            rest = skip_separators(rest);
            let Some(&first) = rest.as_bytes().first() else {
                break;
            };
            if command == 0 || !starts_number(first) {
                // A command; anything unknown is passed over with its
                // numbers.
                let width = rest.chars().next().map_or(1, char::len_utf8);
                rest = &rest[width..];
                count = 0;
                command = match first {
                    b'M' | b'm' => {
                        self.end_path(false)?;
                        self.points.clear();
                        started = true;
                        first
                    }
                    // "Do not allow other commands until initial point has
                    // been set".
                    _ if !started => 0,
                    b'Z' | b'z' => {
                        if let Some(&start) = self.points.first() {
                            at = start;
                            handle = start;
                            self.end_path(true)?;
                            self.move_to(start);
                        }
                        0
                    }
                    _ if wanted(first) > 0 => first,
                    _ => 0,
                };
                continue;
            }
            // The flags of an arc may stand without a space between.
            let flag = matches!(command, b'A' | b'a') && (count == 3 || count == 4);
            if flag && matches!(first, b'0' | b'1') {
                args[count] = f32::from(first - b'0');
                rest = &rest[1..];
            } else {
                let (value, after) = number(rest);
                args[count] = value as f32;
                // A lone sign or point is passed over.
                rest = if after.len() == rest.len() {
                    &rest[1..]
                } else {
                    after
                };
            }
            count += 1;
            if count < wanted(command) {
                continue;
            }
            count = 0;
            // One path alone may not run away either.
            if self.point_count + self.points.len() > MAX_POINTS {
                return Err(SvgError::TooComplex);
            }
            let base = if command.is_ascii_lowercase() {
                at
            } else {
                [0.0; 2]
            };
            let point = |k: usize| [base[0] + args[k], base[1] + args[k + 1]];
            match command.to_ascii_lowercase() {
                b'm' => {
                    at = point(0);
                    handle = at;
                    self.move_to(at);
                    // "Moveto can be followed by multiple coordinate pairs,
                    // which should be treated as linetos."
                    command = if command == b'm' { b'l' } else { b'L' };
                }
                b'l' => {
                    at = point(0);
                    handle = at;
                    self.line_to(at);
                }
                b'h' => {
                    at[0] = base[0] + args[0];
                    handle = at;
                    self.line_to(at);
                }
                b'v' => {
                    at[1] = base[1] + args[0];
                    handle = at;
                    self.line_to(at);
                }
                b'c' => {
                    handle = point(2);
                    self.curve_to(point(0), handle, point(4));
                    at = point(4);
                }
                b's' => {
                    let first = [2.0 * at[0] - handle[0], 2.0 * at[1] - handle[1]];
                    handle = point(0);
                    self.curve_to(first, handle, point(2));
                    at = point(2);
                }
                b'q' => {
                    handle = point(0);
                    self.quadratic(at, handle, point(2));
                    at = point(2);
                }
                b't' => {
                    handle = [2.0 * at[0] - handle[0], 2.0 * at[1] - handle[1]];
                    self.quadratic(at, handle, point(0));
                    at = point(0);
                }
                _ => {
                    self.arc(at, &args, point(5));
                    at = point(5);
                    handle = at;
                }
            }
        }
        self.end_path(false)
    }

    fn quadratic(&mut self, from: [f32; 2], c: [f32; 2], to: [f32; 2]) {
        let near = |end: [f32; 2]| {
            [
                end[0] + 2.0 / 3.0 * (c[0] - end[0]),
                end[1] + 2.0 / 3.0 * (c[1] - end[1]),
            ]
        };
        self.curve_to(near(from), near(to), to);
    }

    /// An elliptic arc as curves of at most a quarter turn
    /// (`nsvg__pathArcTo`).
    fn arc(&mut self, [x1, y1]: [f32; 2], args: &[f32; 7], [x2, y2]: [f32; 2]) {
        use std::f32::consts::PI;
        let (mut rx, mut ry) = (args[0].abs(), args[1].abs());
        let (sin, cos) = (args[2] / 180.0 * PI).sin_cos();
        let large = args[3].abs() > 1e-6;
        let sweep = args[4].abs() > 1e-6;
        let (dx, dy) = (x1 - x2, y1 - y2);
        if (dx * dx + dy * dy).sqrt() < 1e-6 || rx < 1e-6 || ry < 1e-6 {
            self.line_to([x2, y2]);
            return;
        }
        let sqr = |v: f32| v * v;
        let x1p = cos * dx / 2.0 + sin * dy / 2.0;
        let y1p = -sin * dx / 2.0 + cos * dy / 2.0;
        let d = sqr(x1p) / sqr(rx) + sqr(y1p) / sqr(ry);
        if d > 1.0 {
            rx *= d.sqrt();
            ry *= d.sqrt();
        }
        let sa = (sqr(rx) * sqr(ry) - sqr(rx) * sqr(y1p) - sqr(ry) * sqr(x1p)).max(0.0);
        let sb = sqr(rx) * sqr(y1p) + sqr(ry) * sqr(x1p);
        let mut s = if sb > 0.0 { (sa / sb).sqrt() } else { 0.0 };
        if large == sweep {
            s = -s;
        }
        let cxp = s * rx * y1p / ry;
        let cyp = s * -ry * x1p / rx;
        let cx = (x1 + x2) / 2.0 + cos * cxp - sin * cyp;
        let cy = (y1 + y2) / 2.0 + sin * cxp + cos * cyp;
        let angle = |ux: f32, uy: f32, vx: f32, vy: f32| {
            let r = (ux * vx + uy * vy) / ((ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt());
            let sign = if ux * vy < uy * vx { -1.0 } else { 1.0 };
            sign * r.clamp(-1.0, 1.0).acos()
        };
        let (ux, uy) = ((x1p - cxp) / rx, (y1p - cyp) / ry);
        let (vx, vy) = ((-x1p - cxp) / rx, (-y1p - cyp) / ry);
        let start = angle(1.0, 0.0, ux, uy);
        let mut turn = angle(ux, uy, vx, vy);
        if !sweep && turn > 0.0 {
            turn -= 2.0 * PI;
        } else if sweep && turn < 0.0 {
            turn += 2.0 * PI;
        }
        if !(start.is_finite() && turn.is_finite()) {
            self.line_to([x2, y2]);
            return;
        }
        let parts = (turn.abs() / (PI * 0.5) + 1.0) as i32;
        let half = turn / parts as f32 / 2.0;
        // "avoid cotangens around 0 (infinite)".
        let half = if half.abs() < 1e-3 {
            half * 0.5
        } else {
            (1.0 - half.cos()) / half.sin()
        };
        let kappa = (4.0 / 3.0 * half).abs().copysign(turn);
        let place = [cos, sin, -sin, cos, cx, cy];
        let mut before = ([0f32; 2], [0f32; 2]);
        for part in 0..=parts {
            let (dy, dx) = (start + turn * (part as f32 / parts as f32)).sin_cos();
            let p = apply(&place, dx * rx, dy * ry);
            let (tx, ty) = (-dy * rx * kappa, dx * ry * kappa);
            let tangent = [tx * cos - ty * sin, tx * sin + ty * cos];
            if part > 0 {
                let (q, t) = before;
                self.curve_to(
                    [q[0] + t[0], q[1] + t[1]],
                    [p[0] - tangent[0], p[1] - tangent[1]],
                    p,
                );
            }
            before = (p, tangent);
        }
    }

    /// `nsvg__parseRect`.
    fn rect(&mut self, attributes: &[(&str, &str)]) -> Result<(), SvgError> {
        let (mut x, mut y, mut w, mut h) = (0.0, 0.0, 0.0, 0.0);
        let (mut rx, mut ry) = (None, None);
        for (key, value) in attributes {
            if self.attribute(key, value) {
                continue;
            }
            match *key {
                "x" => x = self.along_x(value),
                "y" => y = self.along_y(value),
                "width" => w = self.wide(value),
                "height" => h = self.high(value),
                "rx" => rx = Some(self.wide(value).abs()),
                "ry" => ry = Some(self.high(value).abs()),
                _ => {}
            }
        }
        if w == 0.0 || h == 0.0 {
            return Ok(());
        }
        let rx_ = rx.or(ry).unwrap_or(0.0).min(w / 2.0);
        let ry_ = ry.or(rx).unwrap_or(0.0).min(h / 2.0);
        let (rx, ry) = (rx_, ry_);
        if rx < 0.00001 || ry < 0.0001 {
            self.move_to([x, y]);
            self.line_to([x + w, y]);
            self.line_to([x + w, y + h]);
            self.line_to([x, y + h]);
        } else {
            let (kx, ky) = (rx * (1.0 - KAPPA), ry * (1.0 - KAPPA));
            let (r, b) = (x + w, y + h);
            self.move_to([x + rx, y]);
            self.line_to([r - rx, y]);
            self.curve_to([r - kx, y], [r, y + ky], [r, y + ry]);
            self.line_to([r, b - ry]);
            self.curve_to([r, b - ky], [r - kx, b], [r - rx, b]);
            self.line_to([x + rx, b]);
            self.curve_to([x + kx, b], [x, b - ky], [x, b - ry]);
            self.line_to([x, y + ry]);
            self.curve_to([x, y + ky], [x + kx, y], [x + rx, y]);
        }
        self.end_path(true)
    }

    /// `nsvg__parseCircle` and `nsvg__parseEllipse`.
    fn ellipse(&mut self, attributes: &[(&str, &str)]) -> Result<(), SvgError> {
        let (mut cx, mut cy, mut rx, mut ry) = (0.0, 0.0, 0.0, 0.0);
        for (key, value) in attributes {
            if self.attribute(key, value) {
                continue;
            }
            match *key {
                "cx" => cx = self.along_x(value),
                "cy" => cy = self.along_y(value),
                "r" => {
                    rx = self.long(value).abs();
                    ry = rx;
                }
                "rx" => rx = self.wide(value).abs(),
                "ry" => ry = self.high(value).abs(),
                _ => {}
            }
        }
        if !(rx > 0.0 && ry > 0.0) {
            return Ok(());
        }
        let (kx, ky) = (rx * KAPPA, ry * KAPPA);
        self.move_to([cx + rx, cy]);
        self.curve_to([cx + rx, cy + ky], [cx + kx, cy + ry], [cx, cy + ry]);
        self.curve_to([cx - kx, cy + ry], [cx - rx, cy + ky], [cx - rx, cy]);
        self.curve_to([cx - rx, cy - ky], [cx - kx, cy - ry], [cx, cy - ry]);
        self.curve_to([cx + kx, cy - ry], [cx + rx, cy - ky], [cx + rx, cy]);
        self.end_path(true)
    }

    fn line(&mut self, attributes: &[(&str, &str)]) -> Result<(), SvgError> {
        let (mut a, mut b) = ([0.0; 2], [0.0; 2]);
        for (key, value) in attributes {
            if self.attribute(key, value) {
                continue;
            }
            match *key {
                "x1" => a[0] = self.along_x(value),
                "y1" => a[1] = self.along_y(value),
                "x2" => b[0] = self.along_x(value),
                "y2" => b[1] = self.along_y(value),
                _ => {}
            }
        }
        self.move_to(a);
        self.line_to(b);
        self.end_path(false)
    }

    /// `nsvg__parsePoly`.
    fn poly(&mut self, attributes: &[(&str, &str)], closed: bool) -> Result<(), SvgError> {
        let mut points = "";
        for (key, value) in attributes {
            if !self.attribute(key, value) && *key == "points" {
                points = value;
            }
        }
        let mut first = None;
        let mut rest = skip_separators(points);
        while rest.bytes().next().is_some_and(starts_number) {
            if self.point_count + self.points.len() > MAX_POINTS {
                return Err(SvgError::TooComplex);
            }
            let (value, after) = number(rest);
            if after.len() == rest.len() {
                break;
            }
            rest = skip_separators(after);
            match first.take() {
                None => first = Some(value as f32),
                Some(x) => {
                    let p = [x, value as f32];
                    if self.points.is_empty() {
                        self.move_to(p);
                    } else {
                        self.line_to(p);
                    }
                }
            }
        }
        self.end_path(closed)
    }

    /// The gradient a shape names, followed to one with stops
    /// (`nsvg__createGradient`): its kind and its first stop's colour, none
    /// when there is none.
    fn painted(&self, name: &str) -> (Paint, [u8; 3]) {
        let nothing = (Paint::None, [0; 3]);
        let Some(own) = self.gradients.get(name) else {
            return nothing;
        };
        let mut at = own;
        for _ in 0..32 {
            if let Some((_, colour)) = at.first {
                return (own.paint, colour);
            }
            match self.gradients.get(&at.refers) {
                Some(next) if !at.refers.is_empty() => at = next,
                _ => break,
            }
        }
        nothing
    }

    /// Gradients settled and everything put in mm
    /// (`nsvg__createGradients`, `nsvg__scaleToViewbox`).
    fn finish(mut self) -> Result<Image, SvgError> {
        for at in 0..self.shapes.len() {
            if !self.shapes[at].fill_gradient.is_empty() {
                let (paint, colour) = self.painted(&self.shapes[at].fill_gradient);
                (self.shapes[at].fill, self.shapes[at].fill_colour) = (paint, colour);
            }
            if !self.shapes[at].stroke_gradient.is_empty() {
                let (paint, colour) = self.painted(&self.shapes[at].stroke_gradient);
                (self.shapes[at].stroke, self.shapes[at].stroke_colour) = (paint, colour);
            }
        }
        let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for curves in self.shapes.iter().flat_map(|shape| &shape.paths) {
            for curve in curves.points.windows(4).step_by(3) {
                bounds(curve, &mut low, &mut high);
            }
        }
        if low[0] > high[0] {
            (low, high) = ([0.0; 2], [0.0; 2]);
        }
        let had_view = self.view[2] > 0.0 && self.view[3] > 0.0;
        for axis in 0..2 {
            let size = [self.width, self.height][axis];
            if self.view[axis + 2] <= 0.0 {
                if size > 0.0 {
                    self.view[axis + 2] = size;
                } else {
                    self.view[axis] = low[axis];
                    self.view[axis + 2] = high[axis] - low[axis];
                }
            }
        }
        let [min_x, min_y, view_w, view_h] = self.view;
        // One of the two given: the other keeps the view box's shape.
        if self.width <= 0.0 {
            self.width = if had_view && self.height > 0.0 {
                self.height * view_w / view_h
            } else {
                view_w
            };
        }
        if self.height <= 0.0 {
            self.height = if had_view {
                self.width * view_h / view_w
            } else {
                view_h
            };
        }
        let ratio = |size: f32, view: f32| if view > 0.0 { size / view } else { 0.0 };
        let (mut sx, mut sy) = (ratio(self.width, view_w), ratio(self.height, view_h));
        let (mut tx, mut ty) = (-min_x, -min_y);
        // A drawing with no width or no height (one straight line) has one
        // scale only.
        if view_w <= 0.0 {
            sx = sy;
        }
        if view_h <= 0.0 {
            sy = sx;
        }
        if self.fit != Fit::Stretch {
            let s = if self.fit == Fit::Meet {
                sx.min(sy)
            } else {
                sx.max(sy)
            };
            if s > 0.0 {
                let room = |view: f32, size: f32, align: Align| match align {
                    Align::Min => 0.0,
                    Align::Mid => (size - view * s) * 0.5 / s,
                    Align::Max => (size - view * s) / s,
                };
                tx += room(view_w, self.width, self.align[0]);
                ty += room(view_h, self.height, self.align[1]);
            }
            (sx, sy) = (s, s);
        }
        let mm = 1.0 / (1.0 / 25.4 * DPI);
        (sx, sy) = (sx * mm, sy * mm);
        let average = (sx + sy) / 2.0;
        for shape in &mut self.shapes {
            for p in shape.paths.iter_mut().flat_map(|path| &mut path.points) {
                *p = [(p[0] + tx) * sx, (p[1] + ty) * sy];
                if !p.iter().all(|v| v.abs() <= MAX_COORDINATE) {
                    return Err(SvgError::OutOfReach);
                }
            }
            shape.stroke_width *= average;
            shape.dash_offset *= average;
            for dash in &mut shape.dashes {
                *dash *= average;
            }
            let lengths = [shape.stroke_width, shape.dash_offset];
            if !(lengths.iter().chain(&shape.dashes)).all(|v| v.abs() <= MAX_COORDINATE) {
                return Err(SvgError::OutOfReach);
            }
        }
        Ok(Image {
            shapes: self.shapes,
            width: self.width * mm,
            height: self.height * mm,
        })
    }
}

/// Where a gradient's stop is, and its colour (`nsvg__parseGradientStop`).
fn stop(attributes: &[(&str, &str)]) -> (f32, [u8; 3]) {
    let mut found = (0.0, [0; 3]);
    let mut take = |key: &str, value: &str| match key {
        "offset" => {
            let (value, unit) = length(value);
            found.0 = if unit == Unit::Percent {
                value / 100.0
            } else {
                value
            };
        }
        "stop-color" => found.1 = colour(value),
        _ => {}
    };
    for (key, value) in attributes {
        if *key == "style" {
            for (key, value) in value.split(';').filter_map(|one| one.split_once(':')) {
                take(key.trim(), value.trim());
            }
        } else {
            take(key, value.trim());
        }
    }
    found
}

/// How many numbers a command takes; none when it is not one.
fn wanted(command: u8) -> usize {
    match command.to_ascii_lowercase() {
        b'v' | b'h' => 1,
        b'm' | b'l' | b't' => 2,
        b'q' | b's' => 4,
        b'c' => 6,
        b'a' => 7,
        _ => 0,
    }
}

/// The box round one curve added to `low` and `high`
/// (`nsvg__curveBounds`).
fn bounds(curve: &[[f32; 2]], low: &mut [f32; 2], high: &mut [f32; 2]) {
    for axis in 0..2 {
        let v: [f64; 4] = std::array::from_fn(|k| f64::from(curve[k][axis]));
        let mut take = |value: f64| {
            low[axis] = low[axis].min(value as f32);
            high[axis] = high[axis].max(value as f32);
        };
        take(v[0]);
        take(v[3]);
        let a = -3.0 * v[0] + 9.0 * v[1] - 9.0 * v[2] + 3.0 * v[3];
        let b = 6.0 * v[0] - 12.0 * v[1] + 6.0 * v[2];
        let c = 3.0 * v[1] - 3.0 * v[0];
        let roots = if a.abs() < 1e-12 {
            [-c / b, f64::NAN]
        } else {
            let root = (b * b - 4.0 * c * a).sqrt();
            [(-b + root) / (2.0 * a), (-b - root) / (2.0 * a)]
        };
        for t in roots {
            if t > 0.0 && t < 1.0 {
                let s = 1.0 - t;
                take(
                    s * s * s * v[0]
                        + 3.0 * s * s * t * v[1]
                        + 3.0 * s * t * t * v[2]
                        + t * t * t * v[3],
                );
            }
        }
    }
}
