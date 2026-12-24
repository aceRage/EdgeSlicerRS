use std::io::Read;

use edge_config::Value;

use super::*;

fn set(pairs: &[(&str, &[&str])]) -> Settings {
    let mut settings = Settings::default();
    for (key, values) in pairs {
        let values: Vec<String> = values.iter().map(|value| (*value).to_owned()).collect();
        settings.insert(
            *key,
            match values.as_slice() {
                [one] => Value::One(one.clone()),
                _ => Value::Many(values),
            },
        );
    }
    settings
}

fn listed(pairs: &[(&str, &[&str])]) -> Vec<(PictureFormat, u32, u32)> {
    pictures_wanted(&set(pairs))
        .unwrap()
        .iter()
        .map(|one| (one.format, one.width, one.height))
        .collect()
}

/// A picture with a slope of colours, flat ground, an unlike corner in
/// the first row and nothing behind it on the right.
fn drawn(width: u32, height: u32) -> Vec<u8> {
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            rgba.extend(if x >= width * 3 / 4 {
                [0, 0, 0, 0]
            } else if x < 4 && y < 4 {
                [250, 20, 30, 255]
            } else if y < height / 2 {
                [(x * 2) as u8, (y * 3) as u8, 90, 255]
            } else {
                [255, 140, 0, 255]
            });
        }
    }
    rgba
}

fn drawing(rgba: &[u8], width: u32, height: u32) -> Drawing<'_> {
    Drawing {
        width,
        height,
        rgba,
    }
}

fn from_base64(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut word, mut bits) = (0u32, 0);
    for sign in text.bytes().filter(|sign| *sign != b'=') {
        let value = match sign {
            b'A'..=b'Z' => sign - b'A',
            b'a'..=b'z' => sign - b'a' + 26,
            b'0'..=b'9' => sign - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            other => panic!("{other} in base64"),
        };
        word = (word << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((word >> bits) as u8);
        }
    }
    out
}

/// A block's tag, its size and its bytes, read as Moonraker does: the
/// length in its first line, then rows after "; ".
fn block(text: &str) -> (String, u32, u32, Vec<u8>) {
    let mut lines = text.lines();
    let first = lines.find(|line| line.contains(" begin ")).unwrap();
    let words: Vec<&str> = first.split(' ').collect();
    let (width, height) = words[3].split_once('x').unwrap();
    let end = format!("; {} end", words[1]);
    let rows: Vec<&str> = lines.take_while(|line| *line != end).collect();
    assert!(rows.iter().all(|row| row.len() <= 80));
    let data: String = rows.iter().map(|row| &row[2..]).collect();
    assert_eq!(data.len(), words[4].parse::<usize>().unwrap());
    (
        words[1].to_owned(),
        width.parse().unwrap(),
        height.parse().unwrap(),
        from_base64(&data),
    )
}

fn number(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().unwrap())
}

fn read_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let (mut at, mut size, mut packed) = (8, (0, 0), Vec::new());
    while at < bytes.len() {
        let long = number(&bytes[at..]) as usize;
        let (name, data) = bytes[at + 4..at + 8 + long].split_at(4);
        let mut sum = flate2::Crc::new();
        sum.update(&bytes[at + 4..at + 8 + long]);
        assert_eq!(sum.sum(), number(&bytes[at + 8 + long..]));
        match name {
            b"IHDR" => {
                size = (number(data), number(&data[4..]));
                assert_eq!(&data[8..], [8, 6, 0, 0, 0]);
            }
            b"IDAT" => packed.extend(data),
            _ => assert_eq!(name, b"IEND"),
        }
        at += long + 12;
    }
    let mut rows = Vec::new();
    flate2::read::ZlibDecoder::new(&packed[..])
        .read_to_end(&mut rows)
        .unwrap();
    let mut rgba = Vec::new();
    for row in rows.chunks_exact(size.0 as usize * 4 + 1) {
        assert_eq!(row[0], 0);
        rgba.extend(&row[1..]);
    }
    (size.0, size.1, rgba)
}

/// By qoiformat.org's own description.
fn read_qoi(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    assert_eq!((&bytes[..4], &bytes[12..14]), (&b"qoif"[..], &[4u8, 0][..]));
    let (width, height) = (number(&bytes[4..]), number(&bytes[8..]));
    let (body, end) = bytes[14..].split_at(bytes.len() - 22);
    assert_eq!(end, [0, 0, 0, 0, 0, 0, 0, 1]);
    let mut body = body.iter().copied();
    let mut seen = [[0u8; 4]; 64];
    let mut last = [0u8, 0, 0, 255];
    let mut out = Vec::new();
    while let Some(first) = body.next() {
        let mut next = || body.next().unwrap();
        let mut times = 1;
        match first {
            0xfe => last = [next(), next(), next(), last[3]],
            0xff => last = [next(), next(), next(), next()],
            _ => match first >> 6 {
                0 => last = seen[usize::from(first)],
                1 => {
                    for (part, shift) in [(0, 4), (1, 2), (2, 0)] {
                        last[part] = last[part]
                            .wrapping_add((first >> shift) & 3)
                            .wrapping_sub(2);
                    }
                }
                2 => {
                    let green = (first & 63).wrapping_sub(32);
                    let rest = next();
                    last[0] = last[0]
                        .wrapping_add(green)
                        .wrapping_add(rest >> 4)
                        .wrapping_sub(8);
                    last[1] = last[1].wrapping_add(green);
                    last[2] = last[2]
                        .wrapping_add(green)
                        .wrapping_add(rest & 15)
                        .wrapping_sub(8);
                }
                _ => times = (first & 63) + 1,
            },
        }
        let [r, g, b, a] = last.map(usize::from);
        seen[(r * 3 + g * 5 + b * 7 + a * 11) % 64] = last;
        for _ in 0..times {
            out.extend(last);
        }
    }
    (width, height, out)
}

/// The colours of a ColPic picture, by the reference's header.
fn read_colpic(text: &str) -> (u32, u32, Vec<u16>) {
    let mut bytes = Vec::new();
    for four in text.as_bytes().as_chunks::<4>().0 {
        let word = four.iter().fold(0u32, |word, sign| {
            let sign = if *sign == b'~' { b'\\' } else { *sign };
            (word << 6) | u32::from(sign - 48)
        });
        bytes.extend(&word.to_be_bytes()[1..]);
    }
    let field = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!((bytes[0], field(12)), (3, 0x05DD_C33C));
    let (listed, long) = (field(16) as usize, field(20) as usize);
    let colours: Vec<u16> = bytes[32..32 + listed]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|two| u16::from_le_bytes([two[0], two[1]]))
        .collect();
    let mut runs = bytes[32 + listed..32 + listed + long].iter();
    let (mut page, mut out) = (0, Vec::new());
    while let Some(byte) = runs.next() {
        let (times, at) = (byte >> 5, usize::from(byte & 31));
        let times = match times {
            7 => {
                page = at;
                continue;
            }
            0 => *runs.next().unwrap(),
            times => times,
        };
        out.extend(std::iter::repeat_n(
            colours[page * 32 + at],
            usize::from(times),
        ));
    }
    (field(4), field(8), out)
}

#[test]
fn the_list_is_read_as_the_reference_reads_it() {
    use PictureFormat::{BttTft, ColPic, Jpg, Png, Qoi};
    // Snapmaker U1, Elegoo Centauri Carbon.
    assert_eq!(
        listed(&[("thumbnails", &["48x48/PNG, 300x300/PNG"])]),
        [(Png, 48, 48), (Png, 300, 300)]
    );
    assert_eq!(listed(&[("thumbnails", &["144x144"])]), [(Png, 144, 144)]);
    // An entry's own format over the preset's.
    assert_eq!(
        listed(&[
            ("thumbnails", &["320x320/PNG", "32x32/colpic", "64x48"]),
            ("thumbnails_format", &["JPG"]),
        ]),
        [(Png, 320, 320), (ColPic, 32, 32), (Jpg, 64, 48)]
    );
    assert_eq!(
        listed(&[("thumbnails", &["16x16/QOI,70x80/BTT_TFT"])]),
        [(Qoi, 16, 16), (BttTft, 70, 80)]
    );
    // Asked for none; and not said: the reference's own default.
    assert_eq!(listed(&[("thumbnails", &[""])]), []);
    assert_eq!(listed(&[("thumbnails", &[])]), []);
    assert_eq!(
        listed(&[("printer_model", &["X"])]),
        [(Png, 48, 48), (Png, 300, 300)]
    );
    assert_eq!(listed(&[]), []);
}

#[test]
fn a_list_that_cannot_be_read_is_refused_with_the_reasons() {
    let said = |list: &str| pictures_wanted(&set(&[("thumbnails", &[list])])).unwrap_err();
    assert!(said("48x48,big").ends_with("\"XxY/EXT, XxY/EXT, ...\""));
    assert!(said("1000x20").ends_with("\n - Input value is out of range"));
    assert!(said("0x20").ends_with("\n - Input value is out of range"));
    assert!(said("20x20/GIF").ends_with("\n - Some extension in the input is invalid"));
}

#[test]
fn a_colpic_picture_keeps_to_its_largest_size_and_its_own_ground() {
    let wanted = pictures_wanted(&set(&[(
        "thumbnails",
        &["200x200/COLPIC/#30394F", "800x400/COLPIC"],
    )]))
    .unwrap();
    assert_eq!(wanted[0].behind, [0x30, 0x39, 0x4f]);
    assert_eq!(
        (wanted[1].width, wanted[1].height, wanted[1].behind),
        (512, 256, [46, 51, 72])
    );
}

const FILE: &str = "; HEADER_BLOCK_START\n; generated by X\n; HEADER_BLOCK_END\n\n; outer wall \
                    extrusion width = 0.42mm\n\n; EXECUTABLE_BLOCK_START\nG28\n; HEADER_BLOCK_END\n\n";

fn put(list: &str) -> String {
    let wanted = pictures_wanted(&set(&[("thumbnails", &[list])])).unwrap();
    let pictures: Vec<_> = wanted
        .iter()
        .map(|one| drawn(one.width, one.height))
        .collect();
    let (text, notes) = with_pictures(FILE.as_bytes(), &wanted, |one| {
        let at = wanted.iter().position(|other| other == one)?;
        Some(drawing(&pictures[at], one.width, one.height))
    });
    assert!(notes.is_empty(), "{notes:?}");
    String::from_utf8(text).unwrap()
}

#[test]
fn the_blocks_follow_the_header_and_change_nothing_else() {
    let text = put("48x48/PNG, 300x300/PNG");
    let header = "; HEADER_BLOCK_START\n; generated by X\n; HEADER_BLOCK_END\n\n";
    let rest = text.strip_prefix(header).unwrap();
    assert!(rest.starts_with("; THUMBNAIL_BLOCK_START\n\n;\n; thumbnail begin 48x48 "));
    let end = "; thumbnail end\n; THUMBNAIL_BLOCK_END\n\n";
    let blocks: Vec<&str> = rest.split_inclusive(end).collect();
    assert_eq!(blocks.len(), 3);
    assert_eq!(format!("{header}{}", blocks[2]), FILE);
    for (block_, side) in blocks.iter().zip([48, 300]) {
        let (tag, width, height, bytes) = block(block_);
        assert_eq!((tag.as_str(), width, height), ("thumbnail", side, side));
        assert_eq!(read_png(&bytes), (side, side, drawn(side, side)));
    }
}

#[test]
fn qoi_is_read_back_as_it_was_drawn() {
    // Prusa's sizes, one wider than a run is long.
    for (width, height) in [(16, 16), (313, 173)] {
        let text = put(&format!("{width}x{height}/QOI"));
        let (tag, _, _, bytes) = block(&text);
        assert_eq!(tag, "thumbnail_QOI");
        assert_eq!(read_qoi(&bytes), (width, height, drawn(width, height)));
    }
}

#[test]
fn colpic_is_read_back_and_the_first_is_the_large_one() {
    let text = put("100x90/COLPIC, 32x32/COLPIC, 20x20/PNG");
    assert!(text.contains("; HEADER_BLOCK_END\n\n\n\n;gimage:"));
    assert_eq!(text.matches(";gimage:").count(), 1);
    for (name, width, height) in [(";gimage:", 100, 90), (";simage:", 32, 32)] {
        let line = text.lines().find(|line| line.starts_with(name)).unwrap();
        let colours: Vec<u16> = drawn(width, height)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| match pixel[3] {
                0 => rgb565(46, 51, 72),
                _ => rgb565(pixel[0], pixel[1], pixel[2]),
            })
            .collect();
        assert_eq!(read_colpic(&line[name.len()..]), (width, height, colours));
    }
    assert!(text.contains("; thumbnail begin 20x20 "));
}

/// More colours than the list holds: what is left out is shown as one
/// near it, where the reference shows it as the one used most.
#[test]
fn colpic_with_too_many_colours_takes_the_nearest() {
    let rgba: Vec<u8> = (0..64 * 64u32)
        .flat_map(|at| [(at % 64 * 4) as u8, (at / 64 * 4) as u8, 0, 255])
        .collect();
    let packed = colpic::encode(&drawing(&rgba, 64, 64), [0; 3]);
    let (_, _, colours) = read_colpic(&packed);
    assert_eq!(colours.len(), 64 * 64);
    for (at, colour) in (0u16..).zip(colours) {
        let red = (colour >> 11).abs_diff(at % 64 / 2);
        let green = (colour >> 5 & 63).abs_diff(at / 64);
        assert!(red + green <= 32, "{at}: {red} {green}");
    }
}

#[test]
fn btt_pictures_take_the_headers_place() {
    let text = put("20x10/BTT_TFT, 16x16/PNG");
    assert!(text.starts_with(";0014000a\r\n;"));
    let rows: Vec<&str> = text.split("\r\n").collect();
    // Eleven lines with the size, the end, an empty one.
    assert_eq!(rows[11], "; bigtree thumbnail end");
    assert!(rows[1..11].iter().all(|row| row.len() == 1 + 4 * 20));
    // Red in the corner, orange below, black where nothing is.
    assert!(rows[1].starts_with(";f8a3") && rows[1].ends_with("0000"));
    assert!(rows[10].starts_with(";fc60"));
    assert!(!text.contains("generated by"));
    assert!(text.contains("; thumbnail begin 16x16 "));
    assert!(text.ends_with(FILE.split_once("END\n\n").unwrap().1));
}

#[test]
fn what_is_not_drawn_is_said() {
    let wanted = pictures_wanted(&set(&[("thumbnails", &["8x8,9x9,10x10,11x11"])])).unwrap();
    let (empty, full) = (vec![0; 4 * 81], drawn(11, 11));
    let (text, notes) = with_pictures(FILE.as_bytes(), &wanted, |one| match one.width {
        8 => None,
        9 => Some(drawing(&empty, 9, 9)),
        10 => Some(drawing(&full, 11, 11)),
        _ => Some(drawing(&full, 11, 11)),
    });
    assert_eq!(
        notes,
        [
            "thumbnails: the 8x8 preview picture was not drawn and is not in the file",
            "thumbnails: the 9x9 preview picture came out empty and is not in the file",
            "thumbnails: the 10x10 preview picture was drawn in another size and is not in the file",
        ]
    );
    let text = String::from_utf8(text).unwrap();
    assert_eq!(text.matches("thumbnail begin").count(), 1);
    // None at all: the file as it was.
    let (same, notes) = with_pictures(FILE.as_bytes(), &wanted, |_| None);
    assert_eq!((same.as_slice(), notes.len()), (FILE.as_bytes(), 4));
}

/// A reader of the JPEG files written here: baseline, the colour at half
/// size, the tables as they stand in the file.
struct Jpeg<'a> {
    steps: Vec<Vec<u8>>,
    /// By class and number: each code with its length, and its value.
    codes: std::collections::HashMap<(u8, u8, u16), u8>,
    data: &'a [u8],
    at: usize,
    held: u8,
    left: u8,
}

impl Jpeg<'_> {
    fn bit(&mut self) -> u16 {
        if self.left == 0 {
            self.held = self.data[self.at];
            self.at += 1;
            if self.held == 0xff {
                assert_eq!(self.data[self.at], 0, "a marker in the picture");
                self.at += 1;
            }
            self.left = 8;
        }
        self.left -= 1;
        u16::from(self.held >> self.left & 1)
    }

    fn code(&mut self, table: u8) -> u8 {
        let mut code = 0;
        for length in 1..=16 {
            code = code << 1 | self.bit();
            if let Some(value) = self.codes.get(&(table, length, code)) {
                return *value;
            }
        }
        panic!("no such code");
    }

    fn value(&mut self, length: u8) -> i32 {
        let bits = (0..length).fold(0i32, |bits, _| bits << 1 | i32::from(self.bit()));
        if length > 0 && bits < 1 << (length - 1) {
            bits - (1 << length) + 1
        } else {
            bits
        }
    }

    fn block(&mut self, kind: u8, before: &mut i32) -> [f64; 64] {
        // The order is the file's own business, so it is worked out here.
        let mut order: Vec<(usize, usize)> = (0..64).map(|at| (at / 8, at % 8)).collect();
        order.sort_by_key(|(y, x)| (y + x, if (y + x) % 2 == 0 { *x } else { *y }));
        let mut waves = [0.0; 64];
        let length = self.code(kind);
        *before += self.value(length);
        waves[0] = f64::from(*before) * f64::from(self.steps[usize::from(kind)][0]);
        let mut at = 1;
        while at < 64 {
            let sign = self.code(0x10 | kind);
            if sign == 0 {
                break;
            }
            at += usize::from(sign >> 4);
            let value = self.value(sign & 15);
            let (y, x) = order[at];
            waves[y * 8 + x] = f64::from(value) * f64::from(self.steps[usize::from(kind)][at]);
            at += 1;
        }
        let part = |wave: usize, place: usize| {
            let scale = if wave == 0 { 0.125f64.sqrt() } else { 0.5 };
            scale * ((2 * place + 1) as f64 * wave as f64 * std::f64::consts::PI / 16.0).cos()
        };
        std::array::from_fn(|to| {
            128.0
                + (0..64)
                    .map(|from| waves[from] * part(from / 8, to / 8) * part(from % 8, to % 8))
                    .sum::<f64>()
        })
    }
}

fn read_jpg(bytes: &[u8]) -> (usize, usize, Vec<[f64; 3]>) {
    assert_eq!(bytes[..2], [0xff, 0xd8]);
    let mut jpeg = Jpeg {
        steps: Vec::new(),
        codes: Default::default(),
        data: bytes,
        at: 2,
        held: 0,
        left: 0,
    };
    let (mut width, mut height) = (0, 0);
    loop {
        let mark = bytes[jpeg.at + 1];
        let long = usize::from(u16::from_be_bytes([bytes[jpeg.at + 2], bytes[jpeg.at + 3]]));
        let data = &bytes[jpeg.at + 4..jpeg.at + 2 + long];
        jpeg.at += 2 + long;
        match mark {
            0xdb => jpeg.steps.push(data[1..].to_vec()),
            0xc0 => {
                height = usize::from(u16::from_be_bytes([data[1], data[2]]));
                width = usize::from(u16::from_be_bytes([data[3], data[4]]));
            }
            0xc4 => {
                let (mut code, mut at) = (0u16, 17);
                for length in 1..=16u8 {
                    for _ in 0..data[usize::from(length)] {
                        jpeg.codes.insert((data[0], length, code), data[at]);
                        code += 1;
                        at += 1;
                    }
                    code <<= 1;
                }
                assert_eq!(at, data.len());
            }
            0xda => break,
            _ => assert_eq!(mark, 0xe0),
        }
    }
    let mut out = vec![[0.0; 3]; width * height];
    let mut before = [0; 3];
    for top in (0..height).step_by(16) {
        for left in (0..width).step_by(16) {
            let bright: [[f64; 64]; 4] = std::array::from_fn(|_| jpeg.block(0, &mut before[0]));
            let blue = jpeg.block(1, &mut before[1]);
            let red = jpeg.block(1, &mut before[2]);
            for (y, x) in (0..256).map(|at| (at / 16, at % 16)) {
                if top + y >= height || left + x >= width {
                    continue;
                }
                let light = bright[y / 8 * 2 + x / 8][y % 8 * 8 + x % 8];
                let half = y / 2 * 8 + x / 2;
                let (blue, red) = (blue[half] - 128.0, red[half] - 128.0);
                out[(top + y) * width + left + x] = [
                    light + 1.402 * red,
                    light - 0.344_136 * blue - 0.714_136 * red,
                    light + 1.772 * blue,
                ];
            }
        }
    }
    assert_eq!(bytes[jpeg.at..], [0xff, 0xd9]);
    (width, height, out)
}

#[test]
fn jpg_is_read_back_close_to_what_was_drawn() {
    // Comgrow's and Creality's sizes, and one that is no whole block.
    for (width, height) in [(64, 64), (200, 200), (75, 41)] {
        let text = put(&format!("{width}x{height}/JPG"));
        let (tag, _, _, bytes) = block(&text);
        assert_eq!(tag, "thumbnail_JPG");
        let (wide, high, read) = read_jpg(&bytes);
        assert_eq!((wide, high), (width as usize, height as usize));
        let off: f64 = drawn(width, height)
            .as_chunks::<4>()
            .0
            .iter()
            .zip(&read)
            .flat_map(|(was, is)| (0..3).map(|part| (f64::from(was[part]) - is[part]).abs()))
            .sum::<f64>()
            / f64::from(width * height * 3);
        assert!(off < 6.0, "{width}x{height}: {off}");
        // The orange ground, away from any edge.
        let ground = read[(high - 5) * wide + 5];
        for (is, was) in ground.iter().zip([255.0, 140.0, 0.0]) {
            assert!((is - was).abs() < 4.0, "{ground:?}");
        }
    }
}
