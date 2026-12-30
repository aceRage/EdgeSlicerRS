//! A QR code (ISO/IEC 18004) of the link a phone is paired with: bytes,
//! error correction M (15 %), up to version 10, which is 213 letters.

/// Each version's error correction M: the correction bytes of a block, and
/// its blocks as (how many, data bytes in each).
const BLOCKS: [(usize, &[(usize, usize)]); 10] = [
    (10, &[(1, 16)]),
    (16, &[(1, 28)]),
    (26, &[(1, 44)]),
    (18, &[(2, 32)]),
    (24, &[(2, 43)]),
    (16, &[(4, 27)]),
    (18, &[(4, 31)]),
    (22, &[(2, 38), (2, 39)]),
    (22, &[(3, 36), (2, 37)]),
    (26, &[(4, 43), (1, 44)]),
];

/// The last centre of a version's alignment patterns, and the one in the
/// middle from version 7 on; the first is always 6.
const CENTRES: [&[usize]; 10] = [
    &[],
    &[6, 18],
    &[6, 22],
    &[6, 26],
    &[6, 30],
    &[6, 34],
    &[6, 22, 38],
    &[6, 24, 42],
    &[6, 26, 46],
    &[6, 28, 50],
];

/// The modules of a code, without the quiet border it needs around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub size: usize,
    dark: Vec<bool>,
    /// Those that are not data: patterns, format and version.
    fixed: Vec<bool>,
}

/// Multiplies in the field the correction is worked out in (x^8 + x^4 +
/// x^3 + x^2 + 1).
fn times(a: u8, b: u8) -> u8 {
    let mut out = 0u8;
    for bit in (0..8).rev() {
        out = (out << 1) ^ ((out >> 7) * 0x1d);
        out ^= ((b >> bit) & 1) * a;
    }
    out
}

/// The correction bytes of `data`: the rest of a division.
fn correction(data: &[u8], count: usize) -> Vec<u8> {
    let mut divisor = vec![0u8; count];
    divisor[count - 1] = 1;
    let mut root = 1;
    for _ in 0..count {
        for at in 0..count {
            divisor[at] = times(divisor[at], root);
            if at + 1 < count {
                divisor[at] ^= divisor[at + 1];
            }
        }
        root = times(root, 2);
    }
    let mut rest = vec![0u8; count];
    for byte in data {
        let factor = byte ^ rest.remove(0);
        rest.push(0);
        for (r, d) in rest.iter_mut().zip(&divisor) {
            *r ^= times(*d, factor);
        }
    }
    rest
}

/// The bytes of the code: the text, the filling and the correction, block
/// by block and then laid in turns.
fn words(text: &[u8], version: usize) -> Vec<u8> {
    let (count, groups) = BLOCKS[version - 1];
    let room: usize = groups.iter().map(|(n, each)| n * each).sum();
    let mut bits: Vec<bool> = Vec::with_capacity(room * 8);
    let mut push = |value: usize, length: usize| {
        bits.extend((0..length).rev().map(|bit| value >> bit & 1 == 1));
    };
    push(4, 4);
    push(text.len(), if version < 10 { 8 } else { 16 });
    for byte in text {
        push(usize::from(*byte), 8);
    }
    bits.resize((bits.len() + 4).min(room * 8), false);
    bits.resize(bits.len().next_multiple_of(8), false);
    let mut data: Vec<u8> = (bits.chunks(8))
        .map(|byte| byte.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit)))
        .collect();
    data.extend([0xec, 0x11].iter().cycle().take(room - data.len()));

    let mut blocks: Vec<(&[u8], Vec<u8>)> = Vec::new();
    let mut rest = data.as_slice();
    for (n, each) in groups {
        for _ in 0..*n {
            let (block, after) = rest.split_at(*each);
            blocks.push((block, correction(block, count)));
            rest = after;
        }
    }
    let longest = groups.iter().map(|(_, each)| *each).max().unwrap_or(0);
    let mut out = Vec::new();
    for at in 0..longest {
        out.extend(blocks.iter().filter_map(|(block, _)| block.get(at)));
    }
    for at in 0..count {
        out.extend(blocks.iter().map(|(_, correction)| correction[at]));
    }
    out
}

impl Code {
    /// The code of `text`; None when it is too long.
    pub fn of(text: &str) -> Option<Self> {
        let version = (1..=10).find(|version| {
            let room: usize = BLOCKS[version - 1].1.iter().map(|(n, each)| n * each).sum();
            text.len() + if *version < 10 { 2 } else { 3 } <= room
        })?;
        let mut code = Self::blank(version);
        code.lay(&words(text.as_bytes(), version));
        // The mask that leaves the fewest shapes a reader could mistake.
        (0..8)
            .map(|mask| {
                let mut masked = code.clone();
                masked.mask(mask);
                masked.format(mask);
                masked
            })
            .min_by_key(Self::penalty)
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.size + x]
    }

    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.dark[y * self.size + x] = dark;
        self.fixed[y * self.size + x] = true;
    }

    /// The patterns of a version, and the places of its format.
    fn blank(version: usize) -> Self {
        let size = 17 + 4 * version;
        let mut code = Self {
            size,
            dark: vec![false; size * size],
            fixed: vec![false; size * size],
        };
        for at in 0..size {
            code.set(6, at, at % 2 == 0);
            code.set(at, 6, at % 2 == 0);
        }
        for (cx, cy) in [(3, 3), (size - 4, 3), (3, size - 4)] {
            for y in (cy.max(4) - 4)..=(cy + 4).min(size - 1) {
                for x in (cx.max(4) - 4)..=(cx + 4).min(size - 1) {
                    let away = x.abs_diff(cx).max(y.abs_diff(cy));
                    code.set(x, y, away != 2 && away != 4);
                }
            }
        }
        let centres = CENTRES[version - 1];
        let last = centres.last().copied().unwrap_or(0);
        for cy in centres {
            for cx in centres {
                // Not where the three corners are.
                if (*cx == 6 && (*cy == 6 || *cy == last)) || (*cx == last && *cy == 6) {
                    continue;
                }
                for y in cy - 2..=cy + 2 {
                    for x in cx - 2..=cx + 2 {
                        code.set(x, y, x.abs_diff(*cx).max(y.abs_diff(*cy)) != 1);
                    }
                }
            }
        }
        code.format(0);
        if version >= 7 {
            let mut rest = version;
            for _ in 0..12 {
                rest = (rest << 1) ^ ((rest >> 11) * 0x1f25);
            }
            let bits = version << 12 | rest;
            for at in 0..18 {
                let dark = bits >> at & 1 == 1;
                let (far, near) = (size - 11 + at % 3, at / 3);
                code.set(far, near, dark);
                code.set(near, far, dark);
            }
        }
        code
    }

    /// Writes the correction's level (M is 0) and the mask, twice.
    fn format(&mut self, mask: usize) {
        let mut rest = mask;
        for _ in 0..10 {
            rest = (rest << 1) ^ ((rest >> 9) * 0x537);
        }
        let bits = (mask << 10 | rest) ^ 0x5412;
        let bit = |at: usize| bits >> at & 1 == 1;
        let size = self.size;
        for at in 0..6 {
            self.set(8, at, bit(at));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for at in 9..15 {
            self.set(14 - at, 8, bit(at));
        }
        for at in 0..8 {
            self.set(size - 1 - at, 8, bit(at));
        }
        for at in 8..15 {
            self.set(8, size + at - 15, bit(at));
        }
        self.set(8, size - 8, true);
    }

    /// Lays the bytes in pairs of columns, up and down in turns, from the
    /// lower right corner.
    fn lay(&mut self, words: &[u8]) {
        let size = self.size;
        let mut bits =
            (words.iter()).flat_map(|word| (0..8).rev().map(move |b| word >> b & 1 == 1));
        let mut right = size - 1;
        let mut up = true;
        loop {
            for step in 0..size {
                let y = if up { size - 1 - step } else { step };
                for x in [right, right - 1] {
                    let at = y * size + x;
                    if !self.fixed[at] {
                        self.dark[at] = bits.next().unwrap_or(false);
                    }
                }
            }
            up = !up;
            // The column of the timing pattern is left out.
            right = match right {
                0..=2 => return,
                8 => 5,
                _ => right - 2,
            };
        }
    }

    fn mask(&mut self, mask: usize) {
        for y in 0..self.size {
            for x in 0..self.size {
                let turn = match mask {
                    0 => (x + y) % 2,
                    1 => y % 2,
                    2 => x % 3,
                    3 => (x + y) % 3,
                    4 => (x / 3 + y / 2) % 2,
                    5 => x * y % 2 + x * y % 3,
                    6 => (x * y % 2 + x * y % 3) % 2,
                    _ => ((x + y) % 2 + x * y % 3) % 2,
                };
                let at = y * self.size + x;
                self.dark[at] ^= turn == 0 && !self.fixed[at];
            }
        }
    }

    /// The standard's four counts of what makes a code hard to read.
    fn penalty(&self) -> usize {
        let size = self.size;
        let mut sum = 0;
        let finder = [true, false, true, true, true, false, true];
        for line in 0..size {
            for down in [false, true] {
                let row: Vec<bool> = (0..size)
                    .map(|at| {
                        if down {
                            self.is_dark(line, at)
                        } else {
                            self.is_dark(at, line)
                        }
                    })
                    .collect();
                for run in row.chunk_by(|a, b| a == b).filter(|run| run.len() >= 5) {
                    sum += run.len() - 2;
                }
                for at in 0..=size - 7 {
                    let light = |from: usize, to: usize| (from..to).all(|i| !row[i]);
                    if row[at..at + 7] == finder
                        && ((at >= 4 && light(at - 4, at))
                            || (at + 11 <= size && light(at + 7, at + 11)))
                    {
                        sum += 40;
                    }
                }
            }
        }
        for y in 1..size {
            for x in 1..size {
                let one = self.is_dark(x, y);
                let alike = self.is_dark(x - 1, y) == one
                    && self.is_dark(x, y - 1) == one
                    && self.is_dark(x - 1, y - 1) == one;
                sum += 3 * usize::from(alike);
            }
        }
        let dark = self.dark.iter().filter(|dark| **dark).count();
        sum + (dark * 20).abs_diff(size * size * 10) / (size * size) * 10
    }

    /// As a picture (SVG), dark on white with the quiet border, whatever
    /// the page around it is.
    pub fn svg(&self) -> String {
        let whole = self.size + 8;
        let mut path = String::new();
        for y in 0..self.size {
            for x in (0..self.size).filter(|x| self.is_dark(*x, y)) {
                path.push_str(&format!("M{} {}h1v1h-1z", x + 4, y + 4));
            }
        }
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {whole} {whole}" shape-rendering="crispEdges"><path fill="#fff" d="M0 0h{whole}v{whole}H0z"/><path fill="#000" d="{path}"/></svg>"##
        )
    }

    /// For a terminal: two rows to a line, light on what is taken for a
    /// dark ground.
    pub fn text(&self) -> String {
        let light = |x: isize, y: isize| {
            let inside = |at: isize| (0..self.size as isize).contains(&at);
            !(inside(x) && inside(y) && self.is_dark(x as usize, y as usize))
        };
        let edge = self.size as isize + 2;
        let mut out = String::new();
        for y in (-2..edge).step_by(2) {
            for x in -2..edge {
                out.push(match (light(x, y), light(x, y + 1)) {
                    (true, true) => '\u{2588}',
                    (true, false) => '\u{2580}',
                    (false, true) => '\u{2584}',
                    (false, false) => ' ',
                });
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The standard's worked example of version 1-M ("01234567" in digits)
    /// has these correction bytes (ISO/IEC 18004, annex I).
    #[test]
    fn the_correction_is_that_of_the_standards_example() {
        let data = [
            0x10, 0x20, 0x0c, 0x56, 0x61, 0x80, 0xec, 0x11, 0xec, 0x11, 0xec, 0x11, 0xec, 0x11,
            0xec, 0x11,
        ];
        let sum = [0xa5, 0x24, 0xd4, 0xc1, 0xed, 0x36, 0xc7, 0x87, 0x2c, 0x55];
        assert_eq!(correction(&data, 10), sum);
    }

    #[test]
    fn a_link_of_any_length_has_a_code_that_reads_back() {
        for length in [1, 14, 15, 42, 62, 63, 84, 106, 122, 152, 180, 181, 213] {
            let text: String = "http://192.168.1.20:13640/r/abcdefghijkm/"
                .chars()
                .cycle()
                .take(length)
                .collect();
            let code = Code::of(&text).unwrap();
            assert_eq!(read(&code), text, "{length}");
        }
        assert!(Code::of(&"x".repeat(214)).is_none());
    }

    /// Reads a code's data back without its correction: the mask from the
    /// format, the bytes along the same way, the blocks out of their turns.
    fn read(code: &Code) -> String {
        let version = (code.size - 17) / 4;
        let format = (0..6)
            .map(|at| (at, (8, at)))
            .chain([(6, (8, 7)), (7, (8, 8)), (8, (7, 8))]);
        let format = format.chain((9..15).map(|at| (at, (14 - at, 8))));
        let bits = format.fold(0usize, |sum, (at, (x, y))| {
            sum | usize::from(code.is_dark(x, y)) << at
        });
        let mask = (bits ^ 0x5412) >> 10;
        assert!(mask < 8, "error correction M");
        let mut plain = code.clone();
        plain.mask(mask);
        let mut taken = Vec::new();
        let mut columns: Vec<usize> = (0..code.size).rev().filter(|x| *x != 6).collect();
        columns.truncate(code.size / 2 * 2);
        for (turn, pair) in columns.chunks(2).enumerate() {
            for step in 0..code.size {
                let y = if turn % 2 == 0 {
                    code.size - 1 - step
                } else {
                    step
                };
                for x in pair {
                    if !plain.fixed[y * code.size + x] {
                        taken.push(plain.is_dark(*x, y));
                    }
                }
            }
        }
        let bytes: Vec<u8> = (taken.as_chunks::<8>().0.iter())
            .map(|byte| byte.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit)))
            .collect();
        let sizes: Vec<usize> = (BLOCKS[version - 1].1.iter())
            .flat_map(|(n, each)| std::iter::repeat_n(*each, *n))
            .collect();
        let mut blocks = vec![Vec::new(); sizes.len()];
        let mut next = bytes.iter();
        for at in 0..*sizes.iter().max().unwrap() {
            for (block, _) in blocks
                .iter_mut()
                .zip(&sizes)
                .filter(|(_, size)| at < **size)
            {
                block.push(*next.next().unwrap());
            }
        }
        let data = blocks.concat();
        let bits: Vec<bool> = data
            .iter()
            .flat_map(|b| (0..8).rev().map(move |i| b >> i & 1 == 1))
            .collect();
        let number = |from: usize, length: usize| {
            bits[from..from + length]
                .iter()
                .fold(0usize, |s, b| s << 1 | usize::from(*b))
        };
        assert_eq!(number(0, 4), 4);
        let wide = if version < 10 { 8 } else { 16 };
        let length = number(4, wide);
        let text = (0..length)
            .map(|at| number(4 + wide + 8 * at, 8) as u8)
            .collect();
        String::from_utf8(text).unwrap()
    }

    #[test]
    fn it_is_drawn_dark_on_white() {
        let code = Code::of("http://127.0.0.1/").unwrap();
        assert_eq!(code.size, 25);
        assert!(code.svg().starts_with("<svg ") && code.svg().contains("viewBox=\"0 0 33 33\""));
        assert_eq!(code.text().lines().count(), 15);
    }
}
