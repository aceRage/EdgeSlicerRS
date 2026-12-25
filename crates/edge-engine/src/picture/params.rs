//! How a picture lies on a part, as a project writes it (ImageFill.cpp
//! `ImageFillParams`): one line of `key=value` by `;`, under
//! `image_fill_params` on a part and, in hex, in a mixed filament's row.

/// Red, green and blue from 0 to 1.
pub(crate) type Rgb = [f32; 3];

/// Which way a picture is laid on (`ImageFillProjection`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Projection {
    /// Flat, along one axis, stretched over the box in the other two.
    #[default]
    Planar,
    /// Once round an axis.
    Cylindrical,
    /// By the mesh's own coordinates, which a print has none of.
    MeshUv,
    /// Flat onto each side of the box, by the way a surface faces.
    Box,
}

/// Which surfaces a picture lands on (`ImageFillFaces`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Faces {
    /// Those that face where it comes from.
    #[default]
    Facing,
    /// Those that face away from it as well.
    Through,
    /// Every one.
    All,
}

/// Colours that run into one another, in place of a picture
/// (`ImageFillGradient`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Gradient {
    pub(crate) stops: [Rgb; 3],
    pub(crate) three: bool,
    /// 0 across, 1 up, anything else from the middle out.
    pub(crate) direction: i32,
}

impl Default for Gradient {
    fn default() -> Self {
        Self {
            stops: [[0.0; 3], [1.0; 3], [1.0; 3]],
            three: false,
            direction: 1,
        }
    }
}

/// Where a picture lies, and what it is laid with. The numbers are single
/// precision where the reference's are.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Params {
    /// The picture's name, the SHA-256 of its file; empty for a gradient.
    pub(crate) asset: String,
    pub(crate) gradient: Option<Gradient>,
    pub(crate) projection: Projection,
    /// 0 to 2 for x, y and z.
    pub(crate) axis: usize,
    pub(crate) from_below: bool,
    pub(crate) faces: Faces,
    pub(crate) flip_u: bool,
    pub(crate) flip_v: bool,
    pub(crate) box_mirror: bool,
    pub(crate) offset: [f32; 2],
    pub(crate) scale: [f32; 2],
    /// Degrees.
    pub(crate) turned: f32,
    pub(crate) tile: bool,
    /// Whether tops and walls are to have it (`surfaces`); neither where the
    /// line does not say.
    pub(crate) tops: bool,
    pub(crate) walls: bool,
    /// Walls whole, each layer in the row's next filament, wider where the
    /// picture has more of it (`IMAGE_FILL_WALL_STRIPES`).
    pub(crate) stripes: bool,
    /// How much wider or narrower at the most, as a share.
    pub(crate) stripe_depth: f32,
    /// The box it is stretched over, where that is not the mesh's own.
    pub(crate) area: Option<[f64; 6]>,
    /// From the mesh to where that box was taken, row by row.
    pub(crate) frame: Option<[[f64; 4]; 3]>,
    /// What the window that laid it was set to: how often each triangle was
    /// cut in four for a piece of `detail` mm, the filament of what it did not
    /// reach and the one it was laid over (0 for none), the filaments it may
    /// use, and whether it keeps its proportions.
    pub(crate) cuts: u32,
    pub(crate) detail: f32,
    pub(crate) background: usize,
    pub(crate) only: usize,
    pub(crate) allowed: Vec<usize>,
    pub(crate) keep_aspect: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            asset: String::new(),
            gradient: None,
            projection: Projection::Planar,
            axis: 2,
            from_below: false,
            faces: Faces::Facing,
            flip_u: false,
            flip_v: false,
            box_mirror: false,
            offset: [0.0; 2],
            scale: [1.0; 2],
            turned: 0.0,
            tile: false,
            tops: false,
            walls: false,
            stripes: false,
            stripe_depth: 0.4,
            area: None,
            frame: None,
            cuts: 0,
            detail: 0.0,
            background: 0,
            only: 0,
            allowed: Vec::new(),
            keep_aspect: false,
        }
    }
}

/// The whole number a text begins with, 0 where it begins with none (`atoi`).
fn whole(text: &str) -> i64 {
    let text = text.trim_start();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let count = digits.bytes().take_while(u8::is_ascii_digit).count();
    let value = digits[..count].parse::<i64>().unwrap_or(match count {
        0 => 0,
        _ => i64::from(i32::MAX),
    });
    if text.starts_with('-') { -value } else { value }
}

/// The number a text begins with, 0 where it begins with none or with one
/// that is not finite (`atof`).
fn number(text: &str) -> f64 {
    let text = text.trim();
    (1..=text.len())
        .rev()
        .filter_map(|end| text.get(..end))
        .find_map(|start| start.parse::<f64>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or(0.0)
}

fn numbers(text: &str) -> Vec<f64> {
    // No list in the line is longer than the twelve of a frame.
    (text.split(',').take(16))
        .filter(|one| !one.is_empty())
        .map(number)
        .collect()
}

fn colour(text: &str) -> Option<Rgb> {
    match numbers(text)[..] {
        [r, g, b] => Some([r as f32, g as f32, b as f32]),
        _ => None,
    }
}

impl Params {
    /// From the line a project has, none where it is not one of these
    /// (`from_string`). What it does not know is passed over, as there.
    pub(crate) fn read(line: &str) -> Option<Self> {
        let mut own = Self::default();
        let mut gradient = Gradient::default();
        let (mut has_gradient, mut versioned) = (false, false);
        for (key, value) in line.split(';').filter_map(|token| token.split_once('=')) {
            let on = value != "0";
            match key {
                "v" => versioned = true,
                "img" => value.clone_into(&mut own.asset),
                "proj" => {
                    own.projection = match whole(value) {
                        ..=0 => Projection::Planar,
                        1 => Projection::Cylindrical,
                        2 => Projection::MeshUv,
                        3.. => Projection::Box,
                    }
                }
                "axis" => own.axis = whole(value).clamp(0, 2) as usize,
                "pf" => {
                    own.faces = match whole(value) {
                        ..=0 => Faces::Facing,
                        1 => Faces::Through,
                        2.. => Faces::All,
                    }
                }
                "an" => own.from_below = on,
                "fu" => own.flip_u = on,
                "fv" => own.flip_v = on,
                "bm" => own.box_mirror = on,
                "rs" => {
                    let which = whole(value).clamp(0, 3);
                    own.tops = which & 1 != 0;
                    own.walls = which & 2 != 0;
                }
                "wm" => own.stripes = whole(value) >= 1,
                "wd" => own.stripe_depth = whole(value).clamp(5, 80) as f32 / 100.0,
                "pu" => own.offset[0] = number(value) as f32,
                "pv" => own.offset[1] = number(value) as f32,
                "su" => own.scale[0] = (number(value) as f32).max(0.01),
                "sv" => own.scale[1] = (number(value) as f32).max(0.01),
                "pr" => own.turned = number(value) as f32,
                "pt" => own.tile = on,
                "bx" => {
                    if let Ok(area) = <[f64; 6]>::try_from(numbers(value)) {
                        own.area = Some(area);
                    }
                }
                "fr" => {
                    if let Ok(all) = <[f64; 12]>::try_from(numbers(value)) {
                        own.frame = Some(std::array::from_fn(|row| {
                            std::array::from_fn(|column| all[row * 4 + column])
                        }));
                    }
                }
                "sub" => own.cuts = whole(value).clamp(0, 6) as u32,
                "det" => own.detail = number(value) as f32,
                "bg" => own.background = whole(value).max(0) as usize,
                "sel" => own.only = whole(value).max(0) as usize,
                "pk" => own.keep_aspect = on,
                "f" => {
                    own.allowed = (value.split(',').take(256))
                        .map(|one| whole(one).max(0) as usize)
                        .filter(|filament| *filament > 0)
                        .collect();
                }
                "g" => has_gradient = on,
                "g3" => gradient.three = on,
                "gd" => gradient.direction = whole(value) as i32,
                "ga" => gradient.stops[0] = colour(value).unwrap_or(gradient.stops[0]),
                "gb" => gradient.stops[1] = colour(value).unwrap_or(gradient.stops[1]),
                "gc" => gradient.stops[2] = colour(value).unwrap_or(gradient.stops[2]),
                _ => {}
            }
        }
        own.gradient = has_gradient.then_some(gradient);
        versioned.then_some(own)
    }

    /// The line of it, as the reference writes one (`to_string`): what is as
    /// it is without being said is left out, but for the faces, which a line
    /// from before they were chosen does not say.
    pub(crate) fn text(&self) -> String {
        let short = |value: f32| edge_gcode::calib::general(f64::from(value), 6);
        let list = |all: &[f64], digits: usize| {
            let all: Vec<String> = (all.iter())
                .map(|value| edge_gcode::calib::general(*value, digits))
                .collect();
            all.join(",")
        };
        let mut line = "v=1".to_owned();
        let mut say = |key: &str, value: String| {
            line.push_str(&format!(";{key}={value}"));
        };
        if !self.asset.is_empty() {
            say("img", self.asset.clone());
        }
        let projection = match self.projection {
            Projection::Planar => 0,
            Projection::Cylindrical => 1,
            Projection::MeshUv => 2,
            Projection::Box => 3,
        };
        say("proj", projection.to_string());
        say("axis", self.axis.to_string());
        let faces = match self.faces {
            Faces::Facing => 0,
            Faces::Through => 1,
            Faces::All => 2,
        };
        say("pf", faces.to_string());
        for (key, on) in [
            ("an", self.from_below),
            ("fu", self.flip_u),
            ("fv", self.flip_v),
            ("bm", self.box_mirror),
        ] {
            if on {
                say(key, "1".to_owned());
            }
        }
        say("sub", self.cuts.to_string());
        if self.detail > 0.0 {
            say("det", short(self.detail));
        }
        if self.background != 0 {
            say("bg", self.background.to_string());
        }
        if self.only != 0 {
            say("sel", self.only.to_string());
        }
        if self.tops || self.walls {
            let surfaces = u8::from(self.tops) + 2 * u8::from(self.walls);
            say("rs", surfaces.to_string());
        }
        if self.stripes {
            say("wm", "1".to_owned());
            let percent = (self.stripe_depth * 100.0).round();
            if percent != 40.0 {
                say("wd", percent.to_string());
            }
        }
        for (key, value, usual) in [
            ("pu", self.offset[0], 0.0),
            ("pv", self.offset[1], 0.0),
            ("su", self.scale[0], 1.0),
            ("sv", self.scale[1], 1.0),
            ("pr", self.turned, 0.0),
        ] {
            if value != usual {
                say(key, short(value));
            }
        }
        if self.tile {
            say("pt", "1".to_owned());
        }
        if self.keep_aspect {
            say("pk", "1".to_owned());
        }
        if let Some(area) = &self.area {
            say("bx", list(area, 12));
        }
        if let Some(frame) = &self.frame {
            say("fr", list(frame.as_flattened(), 12));
        }
        if !self.allowed.is_empty() {
            let all: Vec<String> = self.allowed.iter().map(usize::to_string).collect();
            say("f", all.join(","));
        }
        if let Some(gradient) = &self.gradient {
            let stop = |at: usize| list(&gradient.stops[at].map(f64::from), 6);
            say("g", "1".to_owned());
            say("ga", stop(0));
            say("gb", stop(1));
            if gradient.three {
                say("gc", stop(2));
                say("g3", "1".to_owned());
            }
            say("gd", gradient.direction.to_string());
        }
        line
    }

    /// Where on the picture a place of the area is, both from 0 to 1 across
    /// and up: moved, turned, scaled and tiled as asked. None beside the
    /// picture (`image_fill_place_uv`).
    pub(crate) fn put(&self, (u, v): (f32, f32)) -> Option<(f32, f32)> {
        let still = self.offset == [0.0; 2] && self.scale == [1.0; 2];
        if still && self.turned == 0.0 && !self.tile {
            return Some((u, v));
        }
        let mut x = f64::from(u) - 0.5 - f64::from(self.offset[0]);
        let mut y = f64::from(v) - 0.5 - f64::from(self.offset[1]);
        if self.turned != 0.0 {
            let (sin, cos) = (-f64::from(self.turned)).to_radians().sin_cos();
            (x, y) = (cos * x - sin * y, sin * x + cos * y);
        }
        x = x / f64::from(self.scale[0]).max(1e-3) + 0.5;
        y = y / f64::from(self.scale[1]).max(1e-3) + 0.5;
        if self.tile {
            (x, y) = (x - x.floor(), y - y.floor());
        } else if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return None;
        }
        Some((x.clamp(0.0, 1.0) as f32, y.clamp(0.0, 1.0) as f32))
    }

    /// From a mixed filament's row, which has the line in hex
    /// (`decode_image_fill_ref`).
    pub(crate) fn of_row(hex: &str) -> Option<Self> {
        let digit = |byte: u8| char::from(byte).to_digit(16);
        let bytes: Vec<u8> = (hex.as_bytes().chunks(2))
            .map(|pair| match pair {
                [high, low] => Some((digit(*high)? * 16 + digit(*low)?) as u8),
                _ => None,
            })
            .collect::<Option<_>>()?;
        Self::read(std::str::from_utf8(&bytes).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_as_the_reference_writes_it() {
        let line = "v=1;img=3d27;proj=1;axis=0;pf=1;an=1;fu=1;sub=4;det=0.35;bg=2;sel=3;rs=3;\
                    wm=1;wd=25;pu=0.1;su=0.001;pr=90;pt=1;bx=0,0,0,10,20,5;\
                    fr=1,0,0,5,0,1,0,6,0,0,1,7;f=1,3,5";
        let own = Params::read(line).unwrap();
        assert_eq!(own.asset, "3d27");
        assert_eq!(own.projection, Projection::Cylindrical);
        assert_eq!((own.axis, own.faces), (0, Faces::Through));
        assert!(own.from_below && own.flip_u && !own.flip_v);
        assert!(own.tops && own.walls && own.stripes && own.tile);
        assert_eq!(own.stripe_depth, 0.25);
        assert_eq!((own.offset, own.scale), ([0.1, 0.0], [0.01, 1.0]));
        assert_eq!(own.area, Some([0.0, 0.0, 0.0, 10.0, 20.0, 5.0]));
        assert_eq!(own.frame.unwrap()[1], [0.0, 1.0, 0.0, 6.0]);
        assert_eq!(own.gradient, None);
    }

    #[test]
    fn a_gradient_has_its_stops_and_what_is_no_line_is_none() {
        let line = "v=1;g=1;ga=0,0,0;gb=0.5,0.25,0.125;gc=1,1,1;g3=1;gd=2";
        let own = Params::read(line).unwrap().gradient.unwrap();
        assert_eq!(own.stops[1], [0.5, 0.25, 0.125]);
        assert!(own.three && own.direction == 2);
        assert_eq!(Params::read(""), None);
        assert_eq!(Params::read("img=ab"), None, "it has no version");
    }

    #[test]
    fn a_rows_line_is_in_hex() {
        assert_eq!(Params::of_row("763d313b617869733d31").unwrap().axis, 1);
        for broken in ["", "7", "zz", "ff", "763d3"] {
            assert_eq!(Params::of_row(broken), None, "{broken}");
        }
    }

    #[test]
    fn numbers_that_are_none_do_not_get_through() {
        let own =
            Params::read("v=1;pu=nan;su=inf;pr=1e999;axis=99999999999999999999;bx=1,2").unwrap();
        assert_eq!((own.offset[0], own.scale[0], own.turned), (0.0, 0.01, 0.0));
        assert_eq!((own.axis, own.area), (2, None));
        assert_eq!((whole("12px"), whole("-3"), number("2.5mm")), (12, -3, 2.5));
    }

    #[test]
    fn a_line_is_written_as_the_reference_writes_it() {
        for line in [
            "v=1;img=3d27;proj=1;axis=0;pf=1;an=1;fu=1;sub=4;det=0.35;bg=2;sel=3;f=1,3,5",
            "v=1;img=ab;proj=3;axis=2;pf=0;bm=1;sub=0;rs=3;wm=1;wd=25;pu=0.1;pv=-0.25;su=0.5;\
             sv=1.33333;pr=-90;pt=1;pk=1;bx=-6,-6,-1.5,6,6,1.5;fr=1,0,0,0.123456789,0,1,0,-2,0,0,1,1e-07",
            "v=1;proj=0;axis=2;pf=2;sub=6;f=1,2,3;g=1;ga=0.878431,0.12549,0.12549;gb=1,1,1;\
             gc=0,0,0;g3=1;gd=1",
        ] {
            assert_eq!(Params::read(line).unwrap().text(), line);
        }
    }
}
