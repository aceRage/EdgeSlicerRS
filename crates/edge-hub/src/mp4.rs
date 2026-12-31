//! H.264 as it comes from a camera (Annex B, one picture at a time), put
//! into the pieces of a fragmented MP4 that the apps and browsers play:
//! what go2rtc sends the C++ hub's phones, box for box. Only the packing
//! changes, never the video, so it costs next to nothing.

/// Ticks of the media's clock in a second: the camera's times are in
/// microseconds.
const SCALE: u32 = 1_000_000;
/// The flags of a picture that needs no other, and of one that does.
const KEY: u32 = 0x0200_0000;
const NOT_KEY: u32 = 0x0101_0000;

/// The units of an Annex B stream: what is between its start codes.
pub fn units(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at + 3 <= data.len() {
        if data[at..at + 3] == [0, 0, 1] {
            starts.push(at);
            at += 3;
        } else {
            at += 1;
        }
    }
    let ends = starts.iter().skip(1).copied().chain([data.len()]);
    (starts.iter().zip(ends))
        .map(|(start, end)| {
            let unit = &data[start + 3..end];
            // Zeros after a unit belong to the next start code.
            let end = unit.iter().rposition(|b| *b != 0).map_or(0, |at| at + 1);
            &unit[..end]
        })
        .filter(|unit| !unit.is_empty())
        .collect()
}

fn kind(unit: &[u8]) -> u8 {
    unit[0] & 0x1f
}

/// What a player is told before the first picture.
#[derive(Debug, PartialEq)]
pub struct Track {
    /// "avc1.64001f".
    pub codec: String,
    pub width: u16,
    pub height: u16,
    pub start: Vec<u8>,
}

impl Track {
    /// From a key picture, which has its parameter sets before it.
    pub fn of(units: &[&[u8]]) -> Option<Self> {
        let sps = *units.iter().find(|unit| kind(unit) == 7)?;
        let pps = *units.iter().find(|unit| kind(unit) == 8)?;
        let (width, height) = size(sps)?;
        let (sps_length, pps_length) = (
            u16::try_from(sps.len()).ok()?,
            u16::try_from(pps.len()).ok()?,
        );
        let mut avcc = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
        avcc.extend(sps_length.to_be_bytes());
        avcc.extend(sps);
        avcc.push(1);
        avcc.extend(pps_length.to_be_bytes());
        avcc.extend(pps);
        Some(Self {
            codec: format!("avc1.{:02x}{:02x}{:02x}", sps[1], sps[2], sps[3]),
            width,
            height,
            start: start(width, height, &avcc),
        })
    }
}

/// A picture as an MP4 holds it: each unit after its length, without the
/// parameter sets, which are in the track's start.
pub fn sample(units: &[&[u8]]) -> Vec<u8> {
    let kept = units.iter().filter(|unit| !matches!(kind(unit), 7..=9));
    let mut out = Vec::with_capacity(units.iter().map(|unit| unit.len() + 4).sum());
    for unit in kept {
        out.extend((unit.len() as u32).to_be_bytes());
        out.extend(*unit);
    }
    out
}

fn boxed(out: &mut Vec<u8>, name: &[u8; 4], fill: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.extend([0; 4]);
    out.extend(name);
    fill(out);
    let size = (out.len() - at) as u32;
    out[at..at + 4].copy_from_slice(&size.to_be_bytes());
}

fn words(out: &mut Vec<u8>, words: &[u32]) {
    out.extend(words.iter().flat_map(|word| word.to_be_bytes()));
}

/// Turned by nothing, moved by nothing.
const AS_IT_IS: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// The `ftyp` and the `moov` of one H.264 track without a picture in it.
fn start(width: u16, height: u16, avcc: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(800);
    boxed(&mut out, b"ftyp", |o| {
        o.extend(b"iso5\0\0\x02\0iso5iso6mp41");
    });
    boxed(&mut out, b"moov", |o| {
        boxed(o, b"mvhd", |o| {
            words(o, &[0, 0, 0, 1000, 0, 0x1_0000, 0x0100_0000, 0, 0]);
            words(o, &AS_IT_IS);
            words(o, &[0, 0, 0, 0, 0, 0, 2]);
        });
        boxed(o, b"trak", |o| {
            boxed(o, b"tkhd", |o| {
                words(o, &[3, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
                words(o, &AS_IT_IS);
                words(o, &[u32::from(width) << 16, u32::from(height) << 16]);
            });
            boxed(o, b"mdia", |o| {
                // 0x55c4 is no language ("und").
                boxed(o, b"mdhd", |o| words(o, &[0, 0, 0, SCALE, 0, 0x55c4_0000]));
                boxed(o, b"hdlr", |o| {
                    words(o, &[0, 0]);
                    o.extend(b"vide");
                    words(o, &[0, 0, 0]);
                    o.extend(b"VideoHandler\0");
                });
                boxed(o, b"minf", |o| {
                    boxed(o, b"vmhd", |o| words(o, &[1, 0, 0]));
                    boxed(o, b"dinf", |o| {
                        boxed(o, b"dref", |o| {
                            words(o, &[0, 1]);
                            boxed(o, b"url ", |o| words(o, &[1]));
                        });
                    });
                    boxed(o, b"stbl", |o| {
                        boxed(o, b"stsd", |o| {
                            words(o, &[0, 1]);
                            boxed(o, b"avc1", |o| {
                                words(o, &[0, 1, 0, 0, 0, 0]);
                                o.extend(width.to_be_bytes());
                                o.extend(height.to_be_bytes());
                                // 72 dots an inch, one picture a sample,
                                // no name, 24 bits of colour.
                                words(o, &[0x48_0000, 0x48_0000, 0]);
                                o.extend([0, 1]);
                                o.extend([0; 32]);
                                o.extend([0, 0x18, 0xff, 0xff]);
                                boxed(o, b"avcC", |o| o.extend(avcc));
                            });
                        });
                        boxed(o, b"stts", |o| words(o, &[0, 0]));
                        boxed(o, b"stsc", |o| words(o, &[0, 0]));
                        boxed(o, b"stsz", |o| words(o, &[0, 0, 0]));
                        boxed(o, b"stco", |o| words(o, &[0, 0]));
                    });
                });
            });
        });
        boxed(o, b"mvex", |o| {
            boxed(o, b"trex", |o| words(o, &[0, 1, 1, 0, 0, 0]));
        });
    });
    out
}

/// One picture as a fragment: the `number`th (from 1) this player gets,
/// shown from `time` on for `lasts`, both in microseconds.
pub fn fragment(number: u32, time: u64, lasts: u32, key: bool, sample: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(sample.len() + 128);
    let size = sample.len() as u32;
    boxed(&mut out, b"moof", |o| {
        boxed(o, b"mfhd", |o| words(o, &[0, number]));
        boxed(o, b"traf", |o| {
            // The data counts from this `moof`; the sample's length, size
            // and flags are here.
            let flags = if key { KEY } else { NOT_KEY };
            boxed(o, b"tfhd", |o| words(o, &[0x2_0038, 1, lasts, size, flags]));
            boxed(o, b"tfdt", |o| {
                words(o, &[0x100_0000, (time >> 32) as u32, time as u32]);
            });
            // 8 + 16 (mfhd) + 8 + 28 (tfhd) + 20 (tfdt) + 20 (trun), and
            // the 8 of the `mdat` after them.
            boxed(o, b"trun", |o| words(o, &[1, 1, 108]));
        });
    });
    boxed(&mut out, b"mdat", |o| o.extend(sample));
    out
}

/// How long each picture is shown, from the times the camera gives: a
/// player that is told a gap stops at it, so one picture ends where the
/// next begins, and what a camera's uneven clock adds up to is worked off
/// little by little. A pause of the camera is no part of the video.
#[derive(Debug, Default)]
pub struct Pace {
    last: Option<i64>,
    usual: i64,
    given: i64,
    owed: i64,
}

impl Pace {
    /// Until a second picture has come.
    const FIRST: i64 = 33_333;
    /// A longer wait than this is a pause.
    const PAUSE: i64 = 1_000_000;

    pub fn lasts(&mut self, time: i64) -> u32 {
        if self.usual == 0 {
            self.usual = Self::FIRST;
        }
        let step = self.last.map_or(0, |last| time.saturating_sub(last));
        if step > 0 && step <= Self::PAUSE {
            self.owed += step - self.given;
            self.usual = ((self.usual * 7 + step) / 8).max(1000);
        } else {
            self.owed = 0;
        }
        self.last = Some(time);
        self.given = (self.usual + self.owed).clamp(self.usual / 2, self.usual * 2);
        self.given as u32
    }
}

/// The bits of a parameter set, without the bytes that only keep a start
/// code from appearing in it.
struct Bits {
    data: Vec<u8>,
    at: usize,
}

impl Bits {
    fn of(unit: &[u8]) -> Self {
        let mut data = Vec::with_capacity(unit.len());
        for byte in unit {
            if *byte == 3 && data.ends_with(&[0, 0]) {
                continue;
            }
            data.push(*byte);
        }
        Self { data, at: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.at / 8)?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }

    fn bits(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0, |all, _| Some(all << 1 | self.bit()?))
    }

    /// An Exp-Golomb number.
    fn number(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 24 {
                return None;
            }
        }
        Some((1 << zeros) - 1 + self.bits(zeros)?)
    }

    fn signed(&mut self) -> Option<i32> {
        let number = self.number()? as i32;
        Some(if number % 2 == 1 {
            number / 2 + 1
        } else {
            -number / 2
        })
    }
}

/// The size of the picture a sequence parameter set (H.264, 7.3.2.1.1)
/// tells.
fn size(sps: &[u8]) -> Option<(u16, u16)> {
    if sps.len() < 5 {
        return None;
    }
    let mut bits = Bits::of(&sps[1..]);
    let profile = bits.bits(8)?;
    bits.bits(16)?;
    bits.number()?;
    let mut chroma = 1;
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma = bits.number()?;
        if chroma == 3 {
            bits.bit()?;
        }
        bits.number()?;
        bits.number()?;
        bits.bit()?;
        if bits.bit()? == 1 {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.bit()? == 1 {
                    let (mut last, mut next) = (8, 8);
                    for _ in 0..if list < 6 { 16 } else { 64 } {
                        if next != 0 {
                            next = (last + bits.signed()? + 256) % 256;
                        }
                        last = if next == 0 { last } else { next };
                    }
                }
            }
        }
    }
    bits.number()?;
    match bits.number()? {
        0 => {
            bits.number()?;
        }
        1 => {
            bits.bit()?;
            bits.signed()?;
            bits.signed()?;
            for _ in 0..bits.number()?.min(255) {
                bits.signed()?;
            }
        }
        _ => {}
    }
    bits.number()?;
    bits.bit()?;
    let across = bits.number()?.checked_add(1)?.checked_mul(16)?;
    let down = bits.number()?.checked_add(1)?.checked_mul(16)?;
    let frames = bits.bit()?;
    if frames == 0 {
        bits.bit()?;
    }
    bits.bit()?;
    let (mut width, mut height) = (across, down.checked_mul(2 - frames)?);
    if bits.bit()? == 1 {
        let cut = [
            bits.number()?,
            bits.number()?,
            bits.number()?,
            bits.number()?,
        ];
        let (x, y) = match chroma {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        let off = |one: u32, two: u32, by: u32| one.checked_add(two)?.checked_mul(by);
        width = width.checked_sub(off(cut[0], cut[1], x)?)?;
        height = height.checked_sub(off(cut[2], cut[3], y * (2 - frames))?)?;
    }
    let (width, height) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

#[cfg(test)]
#[path = "mp4_tests.rs"]
pub(crate) mod tests;
