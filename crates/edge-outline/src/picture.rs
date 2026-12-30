//! Pictures: PNG and JPEG files from anywhere, read into eight-bit RGBA,
//! made smaller, and written as the small PNG a project keeps
//! (ImageTrace.cpp `decode_trace_image`, `downscale_trace_image`,
//! `encode_trace_source`).
//!
//! A file's size and its picture's are bounded from the header, before a
//! point is unpacked. Of what else a file carries (where and when a photo
//! was taken, colour profiles) nothing is kept but which way up a JPEG is
//! to be shown, which the reference leaves out: a photo of a phone held
//! upright was traced lying on its side.

use png::{BitDepth, ColorType, Transformations};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::{OutlineError, Said};

/// `IMAGE_TRACE_MAX_FILE_SIZE`.
pub const MAX_BYTES: usize = 64 << 20;
/// `IMAGE_TRACE_MAX_SIDE`.
pub const MAX_SIDE: usize = 20_000;
/// `IMAGE_TRACE_MAX_PIXELS`.
pub const MAX_POINTS: usize = 100_000_000;

/// Rows from the top, four bytes a point (`TraceImage`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl Picture {
    /// `None` where the bytes are not `width * height * 4`, or there are
    /// none.
    pub fn new(width: usize, height: usize, rgba: Vec<u8>) -> Option<Self> {
        let bytes = width.checked_mul(height)?.checked_mul(4)?;
        (bytes > 0 && rgba.len() == bytes).then_some(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub(crate) fn points(&self) -> impl Iterator<Item = [u8; 4]> + '_ {
        self.rgba.as_chunks::<4>().0.iter().copied()
    }

    /// Whether a point can be seen through, by more than a rounding.
    pub fn has_alpha(&self) -> bool {
        self.points().any(|[.., a]| a < 250)
    }

    /// Reads a PNG or JPEG.
    pub fn read(data: &[u8]) -> Result<Self, OutlineError> {
        if data.is_empty() {
            return Err(OutlineError::said("The image file is empty."));
        }
        if data.len() > MAX_BYTES {
            return Err(OutlineError::said("The image file is too large."));
        }
        let Some((width, height)) = dimensions(data) else {
            return Err(OutlineError::said(
                "Unsupported image format. Use a PNG or JPG image.",
            ));
        };
        if width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_POINTS {
            return Err(OutlineError::Said(Said {
                id: "The image is too large (%1% x %2% px).",
                with: vec![width.to_string(), height.to_string()],
            }));
        }
        let jpeg = data.starts_with(&[0xff, 0xd8]);
        let read = if jpeg {
            read_jpeg(data)
        } else {
            read_png(data)
        };
        let picture = read
            .filter(|picture| (picture.width, picture.height) == (width, height))
            .ok_or_else(|| OutlineError::said("The image could not be decoded."))?;
        Ok(if jpeg {
            picture.shown_as(orientation(data).unwrap_or(1))
        } else {
            picture
        })
    }

    /// Turned and mirrored as Exif's orientation says.
    fn shown_as(self, orientation: u16) -> Self {
        if !(2..=8).contains(&orientation) {
            return self;
        }
        let (w, h) = (self.width, self.height);
        let (width, height) = if orientation > 4 { (h, w) } else { (w, h) };
        let mut rgba = Vec::with_capacity(self.rgba.len());
        for y in 0..height {
            for x in 0..width {
                let (from_x, from_y) = match orientation {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (y, h - 1 - x),
                    7 => (w - 1 - y, h - 1 - x),
                    _ => (w - 1 - y, x),
                };
                let at = (from_y * w + from_x) * 4;
                rgba.extend_from_slice(&self.rgba[at..at + 4]);
            }
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    /// Smaller, so that its longest side is `side` at most: each point the
    /// mean of what it covers (OpenCV's INTER_AREA), colours weighed by how
    /// far they can be seen, so that none of a clear point's bleeds into an
    /// edge.
    pub fn smaller(&self, side: usize) -> Self {
        let side = side.max(1);
        let longest = self.width.max(self.height);
        if longest <= side {
            return self.clone();
        }
        let scale = side as f64 / longest as f64;
        let to = |from: usize| ((from as f64 * scale).round() as usize).max(1);
        let (width, height) = (to(self.width), to(self.height));
        let columns = shares(self.width, width);
        let rows = shares(self.height, height);
        let mut rgba = Vec::with_capacity(width * height * 4);
        let mut line = vec![[0.0f64; 4]; width];
        for row in &rows {
            line.fill([0.0; 4]);
            for &(y, tall) in row {
                let from = &self.rgba[y * self.width * 4..(y + 1) * self.width * 4];
                for (sum, column) in line.iter_mut().zip(&columns) {
                    for &(x, wide) in column {
                        let [r, g, b, a] = [0, 1, 2, 3].map(|c| f64::from(from[x * 4 + c]));
                        let seen = a / 255.0 * tall * wide;
                        sum[0] += r * seen;
                        sum[1] += g * seen;
                        sum[2] += b * seen;
                        sum[3] += seen;
                    }
                }
            }
            for [r, g, b, seen] in &line {
                let colour = |sum: &f64| {
                    if *seen > 1e-6 {
                        (sum / seen).round_ties_even() as u8
                    } else {
                        0
                    }
                };
                rgba.extend([
                    colour(r),
                    colour(g),
                    colour(b),
                    (seen * 255.0).round_ties_even() as u8,
                ]);
            }
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    /// The picture as a PNG, with nothing but its points.
    pub fn png(&self) -> Option<Vec<u8>> {
        let alpha = self.has_alpha();
        let grey = !alpha && self.points().all(|[r, g, b, _]| r == g && r == b);
        let (colour, channels) = match (alpha, grey) {
            (true, _) => (ColorType::Rgba, 4),
            (_, true) => (ColorType::Grayscale, 1),
            _ => (ColorType::Rgb, 3),
        };
        let mut points = Vec::with_capacity(self.width * self.height * channels);
        for point in self.points() {
            points.extend_from_slice(&point[..channels]);
        }
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(
            &mut out,
            u32::try_from(self.width).ok()?,
            u32::try_from(self.height).ok()?,
        );
        encoder.set_color(colour);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&points).ok()?;
        writer.finish().ok()?;
        Some(out)
    }

    /// The small copy kept with an object: at most `side` long, and made
    /// smaller until its PNG is no more than `bytes`.
    pub fn small_png(&self, side: usize, bytes: usize) -> Option<Vec<u8>> {
        let mut side = side.max(16);
        loop {
            let png = self.smaller(side).png()?;
            if png.len() <= bytes {
                return Some(png);
            }
            if side <= 64 {
                return None;
            }
            side = side * 3 / 4;
        }
    }
}

/// Of each new point, the old ones it covers and by how much; the shares
/// of one add up to 1.
fn shares(from: usize, to: usize) -> Vec<Vec<(usize, f64)>> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (low, high) = (i as f64 * step, ((i + 1) as f64 * step).min(from as f64));
            let mut covered: Vec<(usize, f64)> = (low as usize..from)
                .map(|x| {
                    let part = high.min((x + 1) as f64) - low.max(x as f64);
                    (x, part)
                })
                .take_while(|(_, part)| *part > 1e-9)
                .collect();
            let all: f64 = covered.iter().map(|(_, part)| part).sum();
            for (_, part) in &mut covered {
                *part /= all;
            }
            covered
        })
        .collect()
}

/// Width and height from the header (`trace_image_dimensions`); `None`
/// for what is neither a PNG nor a JPEG.
pub fn dimensions(data: &[u8]) -> Option<(usize, usize)> {
    let be = |at: usize, long: usize| -> Option<usize> {
        let bytes = data.get(at..at.checked_add(long)?)?;
        Some(bytes.iter().fold(0, |v, b| v << 8 | usize::from(*b)))
    };
    let (width, height) =
        if data.starts_with(b"\x89PNG\r\n\x1a\n") && data.get(12..16) == Some(b"IHDR") {
            (be(16, 4)?, be(20, 4)?)
        } else {
            let (_, frame) = segments(data)?.find(|(marker, _)| {
                (0xc0..=0xcf).contains(marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc)
            })?;
            let [_, h1, h0, w1, w0, ..] = *frame else {
                return None;
            };
            (
                usize::from(u16::from_be_bytes([w1, w0])),
                usize::from(u16::from_be_bytes([h1, h0])),
            )
        };
    (width > 0 && height > 0).then_some((width, height))
}

/// The segments of a JPEG up to its first scan: marker and what is in it.
fn segments(data: &[u8]) -> Option<impl Iterator<Item = (u8, &[u8])>> {
    let mut rest = data.strip_prefix(&[0xff, 0xd8])?;
    Some(std::iter::from_fn(move || {
        loop {
            let [0xff, marker, after @ ..] = rest else {
                return None;
            };
            match marker {
                // A filling byte.
                0xff => rest = &rest[1..],
                0xd8 | 0x01 | 0xd0..=0xd7 => rest = after,
                0xd9 | 0xda => return None,
                _ => {
                    let long = usize::from(u16::from_be_bytes([*after.first()?, *after.get(1)?]));
                    let inside = after.get(2..long.min(after.len()))?;
                    rest = after.get(long..).unwrap_or(&[]);
                    return Some((*marker, inside));
                }
            }
        }
    }))
}

/// Exif's orientation tag, 1 to 8, from a JPEG's first Exif segment.
fn orientation(data: &[u8]) -> Option<u16> {
    let exif = segments(data)?
        .filter(|(marker, _)| *marker == 0xe1)
        .find_map(|(_, inside)| inside.strip_prefix(b"Exif\0\0"))?;
    let little = match exif.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let number = |at: usize, long: usize| -> Option<usize> {
        let bytes = exif.get(at..at.checked_add(long)?)?;
        let add = |v: usize, b: &u8| v << 8 | usize::from(*b);
        Some(if little {
            bytes.iter().rev().fold(0, add)
        } else {
            bytes.iter().fold(0, add)
        })
    };
    let directory = number(4, 4)?;
    let entries = number(directory, 2)?;
    (0..entries)
        .map_while(|i| {
            let at = directory.checked_add(2 + i * 12)?;
            Some((number(at, 2)?, number(at + 8, 2)?))
        })
        .find(|(tag, _)| *tag == 0x0112)
        .and_then(|(_, value)| u16::try_from(value).ok())
}

fn read_png(data: &[u8]) -> Option<Picture> {
    let limits = png::Limits {
        // The rows it holds at a time; a row is 20 000 points of 8 bytes.
        bytes: 64 << 20,
    };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(data), limits);
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().ok()?;
    let mut points = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut points).ok()?;
    let points = points.get(..frame.buffer_size())?;
    if frame.bit_depth != BitDepth::Eight {
        return None;
    }
    let rgba = match frame.color_type {
        ColorType::Rgba => points.to_vec(),
        ColorType::Rgb => widened(points.as_chunks::<3>().0, |[r, g, b]| [r, g, b, 255]),
        ColorType::GrayscaleAlpha => widened(points.as_chunks::<2>().0, |[v, a]| [v, v, v, a]),
        ColorType::Grayscale => widened(points, |v| [v, v, v, 255]),
        ColorType::Indexed => return None,
    };
    Picture::new(frame.width as usize, frame.height as usize, rgba)
}

fn widened<T: Copy>(points: &[T], to: impl Fn(T) -> [u8; 4]) -> Vec<u8> {
    points.iter().flat_map(|point| to(*point)).collect()
}

fn read_jpeg(data: &[u8]) -> Option<Picture> {
    let options = DecoderOptions::default()
        .set_max_width(MAX_SIDE)
        .set_max_height(MAX_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().ok()?;
    // Inks of a printing press, as the reference: not read.
    if matches!(
        decoder.input_colorspace()?,
        ColorSpace::CMYK | ColorSpace::YCCK
    ) {
        return None;
    }
    let (width, height) = decoder.dimensions()?;
    let points = decoder.decode().ok()?;
    let rgba = widened(points.as_chunks::<3>().0, |[r, g, b]| [r, g, b, 255]);
    Picture::new(width, height, rgba)
}
