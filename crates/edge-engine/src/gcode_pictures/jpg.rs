//! JPEG as libjpeg writes it with the reference's settings
//! (`compress_thumbnail_jpg`: quality 85, all else as it comes): baseline,
//! the colour at half the size each way, the standard's own Huffman
//! tables. What is behind the objects comes out black, there being no
//! opacity.

use super::Drawing;

/// The standard's quantisation (ITU T.81, annex K), brightness and colour.
#[rustfmt::skip]
const STEPS: [[u16; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55,
        14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62,
        18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92,
        49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99,
        24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

/// The order a block's values are written in.
#[rustfmt::skip]
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// A Huffman table: how many codes there are of each length, and what they
/// stand for.
struct Table {
    lengths: [u8; 16],
    values: &'static [u8],
}

const FIRSTS: [Table; 2] = [
    Table {
        lengths: [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
        values: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    },
    Table {
        lengths: [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0],
        values: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    },
];

#[rustfmt::skip]
const RESTS: [Table; 2] = [
    Table {
        lengths: [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d],
        values: &[
            0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
            0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
            0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
            0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
            0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
            0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
            0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
            0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
            0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
            0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
            0xf9, 0xfa,
        ],
    },
    Table {
        lengths: [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77],
        values: &[
            0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
            0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
            0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
            0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
            0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
            0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
            0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
            0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
            0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
            0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
            0xf9, 0xfa,
        ],
    },
];

impl Table {
    /// Each value's code and its length.
    fn codes(&self) -> [(u16, u8); 256] {
        let mut codes = [(0, 0); 256];
        let mut values = self.values.iter();
        let mut code = 0;
        for (length, count) in (1..).zip(self.lengths) {
            for value in values.by_ref().take(usize::from(count)) {
                codes[usize::from(*value)] = (code, length);
                code += 1;
            }
            code <<= 1;
        }
        codes
    }
}

/// The bits of the picture, a stuffed zero after every 0xff.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: u32,
    count: u8,
}

impl Bits {
    fn put(&mut self, bits: u16, length: u8) {
        self.held = (self.held << length) | u32::from(bits);
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.held >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
        self.held &= (1 << self.count) - 1;
    }

    /// A value's own bits: as many as it takes, one less than it when it
    /// is under nothing.
    fn value(&mut self, value: i32, length: u8) {
        let bits = if value < 0 { value - 1 } else { value };
        self.put((bits & ((1 << length) - 1)) as u16, length);
    }
}

fn length_of(value: i32) -> u8 {
    (32 - value.unsigned_abs().leading_zeros()) as u8
}

/// One plane of a picture, filled up to whole blocks with its last column
/// and row.
struct Plane {
    width: usize,
    values: Vec<f32>,
}

impl Plane {
    fn block(&self, left: usize, top: usize) -> [f32; 64] {
        std::array::from_fn(|at| self.values[(top + at / 8) * self.width + left + at % 8] - 128.0)
    }

    /// At half the size each way, each value the mean of four.
    fn halved(&self) -> Plane {
        let width = self.width / 2;
        let height = self.values.len() / self.width / 2;
        let values = (0..width * height)
            .map(|at| {
                let (x, y) = (at % width * 2, at / width * 2);
                let row = |y: usize| {
                    self.values[y * self.width + x] + self.values[y * self.width + x + 1]
                };
                (row(y) + row(y + 1)) / 4.0
            })
            .collect();
        Plane { width, values }
    }
}

/// A block's cosines along one side: `[wave][place]`.
fn waves() -> [[f32; 8]; 8] {
    std::array::from_fn(|wave| {
        std::array::from_fn(|place| {
            let scale = if wave == 0 { 0.125f64.sqrt() } else { 0.5 };
            let angle = (2 * place + 1) as f64 * wave as f64 * std::f64::consts::PI / 16.0;
            (scale * angle.cos()) as f32
        })
    })
}

fn transformed(block: &[f32; 64], waves: &[[f32; 8]; 8]) -> [f32; 64] {
    let across: [f32; 64] = std::array::from_fn(|at| {
        (0..8)
            .map(|x| block[at / 8 * 8 + x] * waves[at % 8][x])
            .sum()
    });
    std::array::from_fn(|at| {
        (0..8)
            .map(|y| across[y * 8 + at % 8] * waves[at / 8][y])
            .sum()
    })
}

pub(super) fn encode(drawing: &Drawing) -> Vec<u8> {
    let (width, height) = (drawing.width as usize, drawing.height as usize);
    // jcparam.c `jpeg_quality_scaling`: 200 - 2 * 85.
    let steps = STEPS.map(|steps| steps.map(|step| ((step * 30 + 50) / 100).clamp(1, 255)));

    let mut out = vec![0xff, 0xd8];
    let mut segment = |mark: u8, data: &[u8]| {
        out.extend([0xff, mark]);
        out.extend((data.len() as u16 + 2).to_be_bytes());
        out.extend(data);
    };
    segment(0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    for (id, steps) in (0..).zip(&steps) {
        let mut data = vec![id];
        data.extend(ZIGZAG.map(|at| steps[at] as u8));
        segment(0xdb, &data);
    }
    let mut frame = vec![8];
    frame.extend((height as u16).to_be_bytes());
    frame.extend((width as u16).to_be_bytes());
    frame.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    segment(0xc0, &frame);
    for id in 0..2 {
        for (kind, table) in [(0, &FIRSTS[id]), (0x10, &RESTS[id])] {
            let mut data = vec![kind | id as u8];
            data.extend(table.lengths);
            data.extend(table.values);
            segment(0xc4, &data);
        }
    }
    segment(0xda, &[3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0]);

    // The picture in whole blocks of 16: brightness, and the two colours.
    let (wide, high) = (width.next_multiple_of(16), height.next_multiple_of(16));
    let plane = |weights: [f32; 3], middle: f32| Plane {
        width: wide,
        values: (0..wide * high)
            .map(|at| {
                let (x, y) = ((at % wide).min(width - 1), (at / wide).min(height - 1));
                let pixel = &drawing.rgba[4 * (y * width + x)..][..3];
                middle
                    + pixel
                        .iter()
                        .zip(weights)
                        .map(|(part, weight)| f32::from(*part) * weight)
                        .sum::<f32>()
            })
            .collect(),
    };
    let bright = plane([0.299, 0.587, 0.114], 0.0);
    let blue = plane([-0.168_735_9, -0.331_264_1, 0.5], 128.0).halved();
    let red = plane([0.5, -0.418_687_6, -0.081_312_4], 128.0).halved();

    let waves = waves();
    let firsts = FIRSTS.map(|table| table.codes());
    let rests = RESTS.map(|table| table.codes());
    let mut bits = Bits::default();
    let mut before = [0i32; 3];
    for top in (0..high).step_by(16) {
        for left in (0..wide).step_by(16) {
            let of_bright = [(0, 0), (8, 0), (0, 8), (8, 8)]
                .map(|(x, y)| (0, 0, bright.block(left + x, top + y)));
            let of_colour = [(1, &blue), (2, &red)]
                .map(|(part, plane)| (part, 1, plane.block(left / 2, top / 2)));
            for (part, table, block) in of_bright.into_iter().chain(of_colour) {
                let values = transformed(&block, &waves);
                let values =
                    ZIGZAG.map(|at| (values[at] / f32::from(steps[table][at])).round() as i32);
                let change = values[0] - before[part];
                before[part] = values[0];
                let length = length_of(change);
                let (code, long) = firsts[table][usize::from(length)];
                bits.put(code, long);
                bits.value(change, length);
                let mut zeros = 0u8;
                for value in &values[1..] {
                    if *value == 0 {
                        zeros += 1;
                        continue;
                    }
                    while zeros >= 16 {
                        let (code, long) = rests[table][0xf0];
                        bits.put(code, long);
                        zeros -= 16;
                    }
                    let length = length_of(*value);
                    let (code, long) = rests[table][usize::from((zeros << 4) | length)];
                    bits.put(code, long);
                    bits.value(*value, length);
                    zeros = 0;
                }
                if zeros > 0 {
                    let (code, long) = rests[table][0];
                    bits.put(code, long);
                }
            }
        }
    }
    // The last byte is filled up with ones.
    let short = (8 - bits.count) % 8;
    bits.put((1 << short) - 1, short);
    out.extend(bits.out);
    out.extend([0xff, 0xd9]);
    out
}
