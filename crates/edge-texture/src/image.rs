//! A height image: one byte for each point, black low and white high.
//!
//! It is kept in a project as a PNG, which is read and written here. A
//! reader of its own, for what images are saved as: 1 to 16 bits, grey,
//! colour, a palette, with or without alpha, not interlaced. Its size is
//! bounded before anything is unpacked, and unpacking stops at the size
//! the header gives.

use std::io::{Read, Write};

use crate::layer::Tiling;

/// The most points of an image that are read.
pub const MOST_POINTS: usize = 64 << 20;

const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    width: usize,
    height: usize,
    /// Row by row from the top.
    grey: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image {}x{}", self.width, self.height)
    }
}

impl Image {
    /// From grey points, row by row from the top; none when they are not
    /// `width` times `height`, or there are none, or too many.
    pub fn new(width: usize, height: usize, grey: Vec<u8>) -> Option<Self> {
        let points = width.checked_mul(height)?;
        (points > 0 && points <= MOST_POINTS && points == grey.len()).then_some(Self {
            width,
            height,
            grey,
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn grey(&self) -> &[u8] {
        &self.grey
    }

    /// How bright it is there, 0 to 1, between the four points round it
    /// (`DecodedHeightTexture::sample`). `at` is in tiles.
    pub fn at(&self, at: [f64; 2], tiling: Tiling) -> f64 {
        if !at.iter().all(|c| c.is_finite()) {
            return 0.0;
        }
        let once = tiling == Tiling::Once;
        // Outside its one place there is no image, not its last row.
        if once && at.iter().any(|c| !(0.0..1.0).contains(c)) {
            return 0.0;
        }
        let [u, v] = at.map(|c| match tiling {
            Tiling::Once => c,
            Tiling::Repeat => c.rem_euclid(1.0),
            Tiling::Mirror => {
                let c = c.abs() % 2.0;
                if c > 1.0 { 2.0 - c } else { c }
            }
        });
        let next = |along: f64, many: usize| {
            let exact = along * many as f64;
            let first = (exact.floor() as usize).min(many - 1);
            let other = match once {
                true => (first + 1).min(many - 1),
                false => (first + 1) % many,
            };
            (first, other, exact - exact.floor())
        };
        let (x, x1, tx) = next(u, self.width);
        let (y, y1, ty) = next(v, self.height);
        let grey = |x: usize, y: usize| f64::from(self.grey[y * self.width + x]);
        let row = |y| grey(x, y) + (grey(x1, y) - grey(x, y)) * tx;
        (row(y) + (row(y1) - row(y)) * ty) / 255.0
    }

    /// Blurred by `amount`, 0 to 1 (`smooth_height_pixels`): round the
    /// edges too, so that what tiled without a seam still does.
    pub fn smoothed(&self, amount: f64) -> Self {
        let span = 0.05 * self.width.min(self.height) as f64;
        let radius = amount.clamp(0.0, 1.0) * span.min(48.0);
        if radius <= 0.0 || radius.is_nan() {
            return self.clone();
        }
        // A radius between two whole ones is a mix of what is and the
        // larger one's.
        let whole = radius.ceil().max(1.0);
        let mix = (radius / whole).clamp(0.0, 1.0);
        let mut soft = self.grey.clone();
        for _ in 0..2 {
            let across = boxed(&soft, self.width, self.height, whole as usize, true);
            soft = boxed(&across, self.width, self.height, whole as usize, false);
        }
        if mix < 0.999 {
            for (soft, raw) in soft.iter_mut().zip(&self.grey) {
                let raw = f64::from(*raw);
                *soft = (raw + (f64::from(*soft) - raw) * mix).round() as u8;
            }
        }
        Self {
            grey: soft,
            ..*self
        }
    }

    /// Reads a PNG; says what is wrong with one that cannot be read.
    pub fn from_png(bytes: &[u8]) -> Result<Self, &'static str> {
        const CUT: &str = "the image ends too soon";
        let mut rest = bytes.strip_prefix(&SIGNATURE).ok_or("it is not a PNG")?;
        let (mut head, mut palette, mut packed) = (None, &[][..], Vec::new());
        loop {
            let (size, after) = rest.split_first_chunk::<4>().ok_or(CUT)?;
            let (kind, after) = after.split_first_chunk::<4>().ok_or(CUT)?;
            let size = u32::from_be_bytes(*size) as usize;
            if after.len() < size.saturating_add(4) {
                return Err(CUT);
            }
            let data = &after[..size];
            rest = &after[size + 4..];
            match kind {
                b"IHDR" => head = Some(Head::read(data)?),
                b"PLTE" => palette = data,
                b"IDAT" => packed.extend_from_slice(data),
                b"IEND" => break,
                _ => {}
            }
        }
        head.ok_or("the image has no header")?
            .unpack(&packed, palette)
    }

    /// As an 8-bit grey PNG, which is what the reference keeps.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let from = out.len();
            out.extend(kind);
            out.extend(data);
            let mut sum = flate2::Crc::new();
            sum.update(&out[from..]);
            out.extend(sum.sum().to_be_bytes());
        };
        let mut head = Vec::new();
        head.extend((self.width as u32).to_be_bytes());
        head.extend((self.height as u32).to_be_bytes());
        head.extend([8, 0, 0, 0, 0]);
        chunk(b"IHDR", &head);
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
        // Each row as the difference to the one over it, which is what
        // smooth heights pack best as.
        let mut over = vec![0u8; self.width];
        for row in self.grey.chunks_exact(self.width) {
            let line: Vec<u8> = std::iter::once(2)
                .chain(
                    row.iter()
                        .zip(&over)
                        .map(|(at, over)| at.wrapping_sub(*over)),
                )
                .collect();
            // Writing to memory does not fail.
            let _ = packed.write_all(&line);
            over.copy_from_slice(row);
        }
        chunk(b"IDAT", &packed.finish().unwrap_or_default());
        chunk(b"IEND", &[]);
        out
    }
}

/// The mean of the points up to `radius` away, along the rows or down the
/// columns, on past the edges as if the image were repeated.
fn boxed(grey: &[u8], width: usize, height: usize, radius: usize, rows: bool) -> Vec<u8> {
    let (lines, many) = if rows {
        (height, width)
    } else {
        (width, height)
    };
    let place = |line: usize, k: usize| match rows {
        true => line * width + k,
        false => k * width + line,
    };
    let window = 2 * radius + 1;
    let mut out = vec![0; grey.len()];
    for line in 0..lines {
        let at = |k: usize| u32::from(grey[place(line, k % many)]);
        // From `radius` before the first: that many whole turns on.
        let start = many * radius.div_ceil(many) - radius;
        let mut sum: u32 = (0..window).map(|k| at(start + k)).sum();
        for k in 0..many {
            out[place(line, k)] = (f64::from(sum) / window as f64).round() as u8;
            sum += at(start + k + window);
            sum -= at(start + k);
        }
    }
    out
}

struct Head {
    width: usize,
    height: usize,
    bits: usize,
    /// How many numbers a point has, and whether they are a palette's.
    parts: usize,
    listed: bool,
}

impl Head {
    fn read(data: &[u8]) -> Result<Self, &'static str> {
        let &[w0, w1, w2, w3, h0, h1, h2, h3, bits, colour, 0, 0, laced] = data else {
            return Err("the image's header cannot be read");
        };
        let [width, height] =
            [[w0, w1, w2, w3], [h0, h1, h2, h3]].map(|c| u32::from_be_bytes(c) as usize);
        let (parts, listed, depths): (_, _, &[u8]) = match colour {
            0 => (1, false, &[1, 2, 4, 8, 16]),
            2 => (3, false, &[8, 16]),
            3 => (1, true, &[1, 2, 4, 8]),
            4 => (2, false, &[8, 16]),
            6 => (4, false, &[8, 16]),
            _ => (0, false, &[]),
        };
        if !depths.contains(&bits) {
            return Err("the image's header cannot be read");
        }
        if laced != 0 {
            return Err("an interlaced image cannot be read");
        }
        let points = width.checked_mul(height).unwrap_or(usize::MAX);
        if points == 0 {
            return Err("the image is empty");
        }
        if points > MOST_POINTS {
            return Err("the image is too large");
        }
        Ok(Self {
            width,
            height,
            bits: usize::from(bits),
            parts,
            listed,
        })
    }

    fn unpack(&self, packed: &[u8], palette: &[u8]) -> Result<Image, &'static str> {
        let wide = (self.width * self.parts * self.bits).div_ceil(8);
        let back = (self.parts * self.bits).div_ceil(8);
        let mut unpacked = flate2::read::ZlibDecoder::new(packed);
        let (mut over, mut line) = (vec![0u8; wide], vec![0u8; wide]);
        let mut grey = Vec::with_capacity(self.width * self.height);
        for _ in 0..self.height {
            let mut filter = [0u8];
            (unpacked.read_exact(&mut filter))
                .and_then(|()| unpacked.read_exact(&mut line))
                .map_err(|_| "the image ends too soon")?;
            unfilter(filter[0], &mut line, &over, back)?;
            for x in 0..self.width {
                grey.push(self.grey(&line, x, palette));
            }
            std::mem::swap(&mut over, &mut line);
        }
        Image::new(self.width, self.height, grey).ok_or("the image is empty")
    }

    /// How bright a point of a row is; what is see-through is black, which
    /// stays where it is.
    fn grey(&self, line: &[u8], x: usize, palette: &[u8]) -> u8 {
        let part = |k: usize| {
            let at = x * self.parts + k;
            match self.bits {
                8 => line[at],
                16 => line[at * 2],
                bits => {
                    let byte = line[at * bits / 8];
                    let value = byte >> (8 - bits - at * bits % 8) & ((1 << bits) - 1);
                    match self.listed {
                        true => value,
                        false => value * (255 / ((1 << bits) - 1)) as u8,
                    }
                }
            }
        };
        let bright = |of: [u8; 3]| {
            let [r, g, b] = of.map(f64::from);
            (0.299 * r + 0.587 * g + 0.114 * b).round() as u8
        };
        let seen = |grey: u8, alpha: u8| (u16::from(grey) * u16::from(alpha) / 255) as u8;
        match self.parts {
            1 if self.listed => {
                let from = usize::from(part(0)) * 3;
                (palette.get(from..from + 3)).map_or(0, |c| bright([c[0], c[1], c[2]]))
            }
            1 => part(0),
            2 => seen(part(0), part(1)),
            3 => bright([part(0), part(1), part(2)]),
            _ => seen(bright([part(0), part(1), part(2)]), part(3)),
        }
    }
}

/// Undoes a row's filter; `back` is how many bytes a point is.
fn unfilter(filter: u8, line: &mut [u8], over: &[u8], back: usize) -> Result<(), &'static str> {
    for k in 0..line.len() {
        let left = if k >= back { line[k - back] } else { 0 };
        let up = over[k];
        let corner = if k >= back { over[k - back] } else { 0 };
        let guess = match filter {
            0 => 0,
            1 => left,
            2 => up,
            3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
            4 => {
                let [a, b, c] = [left, up, corner].map(i16::from);
                let near = |to: i16| (a + b - c - to).abs();
                match () {
                    _ if near(a) <= near(b) && near(a) <= near(c) => left,
                    _ if near(b) <= near(c) => up,
                    _ => corner,
                }
            }
            _ => return Err("the image is damaged"),
        };
        line[k] = line[k].wrapping_add(guess);
    }
    Ok(())
}
