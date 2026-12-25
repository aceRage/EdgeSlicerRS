//! A picture out of a project. It comes from whoever made the file, so its
//! size is held to a bound before anything is set aside for it, and what is
//! broken in it is an error (PNGReadWrite.cpp `decode_colored_png`, which
//! takes the same two kinds, and which the reference's window turns every
//! picture into).

use std::io::{Read, Write};

use super::params::Rgb;

/// The largest file taken, as in the reference
/// (`_extract_image_fill_asset_from_archive`).
pub(crate) const LARGEST_FILE: usize = 64 << 20;
/// The most pixels taken: the reference has no bound of its own.
const MOST_PIXELS: usize = 50_000_000;
const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// A picture's pixels, the top row first.
#[derive(Debug, PartialEq)]
pub(crate) struct Pixels {
    pub(crate) width: usize,
    pub(crate) height: usize,
    rgb: Vec<u8>,
}

impl Pixels {
    /// The colour at a place from 0 to 1 across and up
    /// (`image_fill_sample_pixel`).
    pub(crate) fn at(&self, u: f32, v: f32) -> Rgb {
        let place = |along: f32, count: usize| {
            ((along * count as f32).floor().max(0.0) as usize).min(count - 1)
        };
        let (x, y) = (place(u, self.width), place(1.0 - v, self.height));
        let from = (y * self.width + x) * 3;
        std::array::from_fn(|channel| f32::from(self.rgb[from + channel]) / 255.0)
    }

    /// All of them, three bytes to each.
    pub(crate) fn rgb(&self) -> &[u8] {
        &self.rgb
    }

    /// Reads a file.
    pub(crate) fn read(file: &[u8]) -> Result<Self, String> {
        if file.len() > LARGEST_FILE {
            return Err("it is larger than 64 MB".to_owned());
        }
        let mut rest = file.strip_prefix(SIGNATURE).ok_or("it is not a PNG file")?;
        let mut shape = None;
        let mut packed: Vec<&[u8]> = Vec::new();
        loop {
            let (kind, data) = chunk(&mut rest)?;
            match (kind, shape) {
                (b"IHDR", None) => shape = Some(header(data)?),
                (b"IDAT", Some(_)) => packed.push(data),
                (b"IEND", Some(_)) => break,
                (_, None) => return Err("it does not begin with its size".to_owned()),
                _ => {}
            }
        }
        let (width, height, depth) = shape.ok_or("it has no size")?;
        let rgb = unpack(&packed, width, height, depth)?;
        Ok(Self { width, height, rgb })
    }

    /// The file of it, with nothing in it but its colours.
    pub(crate) fn to_png(&self) -> Vec<u8> {
        let mut packer =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let row = self.width * 3;
        for (at, own) in self.rgb.chunks(row).enumerate() {
            // Each row as it differs from the one above it.
            let above = at.checked_sub(1).map(|at| &self.rgb[at * row..][..row]);
            let own = (own.iter().enumerate())
                .map(|(at, part)| part.wrapping_sub(above.map_or(0, |above| above[at])));
            let line: Vec<u8> = std::iter::once(2).chain(own).collect();
            packer.write_all(&line).expect("a list takes all of it");
        }
        let packed = packer.finish().expect("a list takes all of it");
        let mut head = Vec::new();
        for size in [self.width, self.height] {
            head.extend((size as u32).to_be_bytes());
        }
        head.extend([8, 2, 0, 0, 0]);
        let mut out = SIGNATURE.to_vec();
        for (kind, data) in [(b"IHDR", &head[..]), (b"IDAT", &packed), (b"IEND", &[])] {
            put(&mut out, kind, data);
        }
        out
    }
}

/// A part of a file, with its length before it and its sum after.
fn put(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    out.extend(crc.sum().to_be_bytes());
}

/// The next of a file's chunks, by its kind.
fn chunk<'a>(rest: &mut &'a [u8]) -> Result<(&'a [u8; 4], &'a [u8]), String> {
    const SHORT: &str = "it ends too early";
    let (length, after) = rest.split_first_chunk::<4>().ok_or(SHORT)?;
    let length = u32::from_be_bytes(*length) as usize;
    let end = length.checked_add(4).ok_or(SHORT)?;
    let named = after.get(..end).ok_or(SHORT)?;
    let (sum, next) = after[end..].split_first_chunk::<4>().ok_or(SHORT)?;
    let mut crc = flate2::Crc::new();
    crc.update(named);
    if crc.sum() != u32::from_be_bytes(*sum) {
        return Err("it is damaged".to_owned());
    }
    *rest = next;
    named
        .split_first_chunk::<4>()
        .ok_or_else(|| SHORT.to_owned())
}

/// Width, height and bytes to a pixel.
fn header(data: &[u8]) -> Result<(usize, usize, usize), String> {
    let data: &[u8; 13] = data.try_into().map_err(|_| "its size can't be read")?;
    let side = |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    let (width, height) = (side(0) as usize, side(4) as usize);
    if width == 0 || height == 0 {
        return Err("it has no pixels".to_owned());
    }
    if width
        .checked_mul(height)
        .is_none_or(|all| all > MOST_PIXELS)
    {
        return Err(format!(
            "{width} x {height} pixels are more than 50 million"
        ));
    }
    // The reference takes the last two for eight bits row by row, and prints
    // noise.
    match (data[8], data[9], data[12]) {
        (8, 2, 0) => Ok((width, height, 3)),
        (8, 6, 0) => Ok((width, height, 4)),
        (8, 2 | 6, _) => Err("an interlaced PNG file is not read".to_owned()),
        (16, 2 | 6, _) => Err("16 bits to a colour are not read, only 8".to_owned()),
        _ => Err("only PNG files in RGB or RGBA are read".to_owned()),
    }
}

/// The parts of a file's pixels one after the other, however many it has.
struct Parts<'a> {
    parts: &'a [&'a [u8]],
    /// How much of the first is taken.
    taken: usize,
}

impl Read for Parts<'_> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        while let [part, rest @ ..] = self.parts {
            let left = &part[self.taken..];
            if !left.is_empty() {
                let count = left.len().min(into.len());
                into[..count].copy_from_slice(&left[..count]);
                self.taken += count;
                return Ok(count);
            }
            (self.parts, self.taken) = (rest, 0);
        }
        Ok(0)
    }
}

/// The colours of every row, without how clear they are.
fn unpack(packed: &[&[u8]], width: usize, height: usize, depth: usize) -> Result<Vec<u8>, String> {
    let mut data = flate2::read::ZlibDecoder::new(Parts {
        parts: packed,
        taken: 0,
    });
    let mut before = vec![0u8; width * depth];
    let mut row = before.clone();
    // Grown row by row, so that a small file can't ask for much.
    let mut rgb = Vec::new();
    for _ in 0..height {
        let mut filter = [0u8];
        (data.read_exact(&mut filter))
            .and_then(|()| data.read_exact(&mut row))
            .map_err(|_| "its pixels are damaged or end too early")?;
        for at in 0..row.len() {
            let left = if at >= depth { row[at - depth] } else { 0 };
            let above = before[at];
            let corner = if at >= depth { before[at - depth] } else { 0 };
            let guess = match filter[0] {
                0 => 0,
                1 => left,
                2 => above,
                3 => ((u16::from(left) + u16::from(above)) / 2) as u8,
                4 => paeth(left, above, corner),
                _ => return Err("its pixels are damaged".to_owned()),
            };
            row[at] = row[at].wrapping_add(guess);
        }
        rgb.extend(row.chunks_exact(depth).flat_map(|pixel| &pixel[..3]));
        std::mem::swap(&mut before, &mut row);
    }
    Ok(rgb)
}

/// Whichever of the three is nearest left + above - corner.
fn paeth(left: u8, above: u8, corner: u8) -> u8 {
    let (a, b, c) = (i16::from(left), i16::from(above), i16::from(corner));
    let (to_a, to_b, to_c) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
    if to_a <= to_b && to_a <= to_c {
        left
    } else if to_b <= to_c {
        above
    } else {
        corner
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::*;

    /// A file of rows that each begin with their filter.
    fn file(width: u32, height: u32, bits: u8, kind: u8, laced: u8, rows: &[u8]) -> Vec<u8> {
        in_parts(width, height, [bits, kind, laced], rows, 0)
    }

    /// With so many empty parts between the two that hold its pixels.
    fn in_parts(
        width: u32,
        height: u32,
        [bits, kind, laced]: [u8; 3],
        rows: &[u8],
        empty: usize,
    ) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        let mut add = |kind: &[u8; 4], data: &[u8]| put(&mut out, kind, data);
        let mut head = [width.to_be_bytes(), height.to_be_bytes()].concat();
        head.extend([bits, kind, 0, 0, laced]);
        add(b"IHDR", &head);
        let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        packer.write_all(rows).unwrap();
        let packed = packer.finish().unwrap();
        let (one, other) = packed.split_at(packed.len() / 2);
        add(b"IDAT", one);
        for _ in 0..empty {
            add(b"IDAT", &[]);
        }
        add(b"IDAT", other);
        add(b"IEND", &[]);
        out
    }

    /// A picture of `width` pixels across, the top row first.
    pub(crate) fn picture(width: usize, pixels: &[[u8; 3]]) -> Vec<u8> {
        let rows: Vec<u8> = (pixels.chunks(width))
            .flat_map(|row| std::iter::once(0).chain(row.iter().flatten().copied()))
            .collect();
        file(width as u32, (pixels.len() / width) as u32, 8, 2, 0, &rows)
    }

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [255; 3];

    #[test]
    fn the_top_row_is_at_the_top() {
        let own = Pixels::read(&picture(2, &[RED, GREEN, BLUE, WHITE])).unwrap();
        assert_eq!(
            (own.at(0.1, 0.9), own.at(0.9, 0.9)),
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        );
        assert_eq!(
            (own.at(0.1, 0.1), own.at(1.0, 0.0)),
            ([0.0, 0.0, 1.0], [1.0; 3])
        );
    }

    #[test]
    fn every_filter_is_undone_and_how_clear_it_is_left_out() {
        // Two pixels of four bytes to a row, the same colours in each.
        let rows = [
            [0, 10, 20, 30, 255, 40, 60, 80, 128],
            [1, 10, 20, 30, 255, 30, 40, 50, 129],
            [2, 0, 0, 0, 0, 0, 0, 0, 0],
            [3, 5, 10, 15, 128, 15, 20, 25, 193],
            [4, 0, 0, 0, 0, 0, 0, 0, 0],
        ];
        let own = Pixels::read(&file(2, 5, 8, 6, 0, rows.as_flattened())).unwrap();
        for row in own.rgb.chunks(6) {
            assert_eq!(row, [10, 20, 30, 40, 60, 80]);
        }
        assert_eq!(own.rgb.len(), 30);
    }

    #[test]
    fn any_number_of_parts_is_read() {
        let own = in_parts(1, 1, [8, 2, 0], &[0, 9, 8, 7], 300_000);
        assert_eq!(Pixels::read(&own).unwrap().rgb, [9, 8, 7]);
    }

    #[test]
    fn what_is_broken_or_huge_is_said() {
        let good = picture(2, &[RED, GREEN, BLUE, WHITE]);
        for end in 0..good.len() {
            assert!(Pixels::read(&good[..end]).is_err(), "cut at {end}");
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x55;
            assert!(Pixels::read(&bad).is_err(), "changed at {at}");
        }
        let said = |file: &[u8]| Pixels::read(file).unwrap_err();
        assert!(said(&file(1 << 31, 1 << 31, 8, 2, 0, &[])).contains("50 million"));
        assert!(said(&file(7000, 7000, 8, 2, 0, &[0; 9])).contains("end too early"));
        assert!(said(&file(1, 1, 16, 2, 0, &[0; 7])).contains("16 bits"));
        assert!(said(&file(1, 1, 8, 2, 1, &[0; 4])).contains("interlaced"));
        assert!(said(&file(1, 1, 8, 3, 0, &[0; 2])).contains("RGB or RGBA"));
        assert!(said(&file(1, 1, 8, 2, 0, &[9, 0, 0, 0])).contains("damaged"));
        assert!(said(b"GIF89a").contains("not a PNG"));
    }

    #[test]
    fn a_file_written_is_read_as_it_was() {
        let pixels: Vec<[u8; 3]> = (0..70u32)
            .map(|at| [at * 37, at * 91 + 5, at * at].map(|part| part as u8))
            .collect();
        let read = Pixels::read(&picture(7, &pixels)).unwrap();
        assert_eq!(Pixels::read(&read.to_png()).unwrap(), read);
    }
}
