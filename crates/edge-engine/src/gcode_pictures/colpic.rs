//! ColPic, the packed picture of ChiTu's screens (Elegoo's Neptune 3 and
//! 4 and OrangeStorm, Qidi's 3 series): Thumbnails.cpp
//! `ColPic_EncodeStr`, `ColPicEncode` and `Byte8bitEncode`. A list of at
//! most 1024 colours of 16 bits, then runs of them, as text.

use std::collections::HashMap;

use super::{Drawing, rgb565};

/// The colours a picture may have.
const COLOURS: usize = 1024;

pub(super) fn encode(drawing: &Drawing, behind: [u8; 3]) -> String {
    let pixels: Vec<u16> = drawing
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| match pixel[3] {
            0 => rgb565(behind[0], behind[1], behind[2]),
            _ => rgb565(pixel[0], pixel[1], pixel[2]),
        })
        .collect();
    let mut bytes = pack(&pixels, drawing.width, drawing.height);
    // Filled up to whole threes; three more where it is whole already, as
    // the reference has it.
    bytes.resize(bytes.len() + 3 - bytes.len() % 3, 0);
    let mut out = String::with_capacity(bytes.len() / 3 * 4);
    for three in bytes.as_chunks::<3>().0 {
        let word = u32::from_be_bytes([0, three[0], three[1], three[2]]);
        for sign in 0..4 {
            // From "0" on, but for the backslash.
            out.push(match ((word >> (18 - 6 * sign)) & 63) as u8 + 48 {
                b'\\' => '~',
                sign => char::from(sign),
            });
        }
    }
    out
}

/// The header, the list of colours and the runs.
fn pack(pixels: &[u16], width: u32, height: u32) -> Vec<u8> {
    let colours = most_used(pixels);
    let mut place: HashMap<u16, usize> = colours.iter().copied().zip(0..).collect();
    let mut runs = Vec::new();
    let mut page = 0;
    let mut rest = pixels;
    while let Some(&colour) = rest.first() {
        let run = rest
            .iter()
            .take(255)
            .take_while(|other| **other == colour)
            .count();
        rest = &rest[run..];
        // A colour that found no room is shown as the nearest that did. The
        // reference means to do that too, but shows any past the first
        // 1024 it meets as the one used most.
        let at = *place
            .entry(colour)
            .or_insert_with(|| nearest(colour, &colours));
        // The list is read in pages of 32.
        if at / 32 != page {
            page = at / 32;
            runs.push((7 << 5) | page as u8);
        }
        if run <= 6 {
            runs.push(((run as u8) << 5) | (at % 32) as u8);
        } else {
            runs.extend([(at % 32) as u8, run as u8]);
        }
    }
    let mut out = vec![3, 0, 0, 0];
    for number in [
        width,
        height,
        0x05DD_C33C,
        colours.len() as u32 * 2,
        runs.len() as u32,
        0,
        0,
    ] {
        out.extend(number.to_le_bytes());
    }
    for colour in colours {
        out.extend(colour.to_le_bytes());
    }
    out.extend(runs);
    out
}

/// The colours, the most used first; of two used alike the one met later
/// first, as the reference sorts them.
fn most_used(pixels: &[u16]) -> Vec<u16> {
    let mut uses: HashMap<u16, (usize, usize)> = HashMap::new();
    for (at, colour) in pixels.iter().enumerate() {
        uses.entry(*colour).or_insert((0, at)).0 += 1;
    }
    let mut colours: Vec<_> = uses.into_iter().collect();
    colours.sort_unstable_by_key(|(_, uses)| std::cmp::Reverse(*uses));
    colours.truncate(COLOURS);
    colours.into_iter().map(|(colour, _)| colour).collect()
}

fn nearest(colour: u16, colours: &[u16]) -> usize {
    let parts = |colour: u16| [colour >> 11, (colour >> 5) & 63, colour & 31];
    let of = parts(colour);
    let apart = |other: u16| -> u16 {
        let other = parts(other);
        (0..3).map(|part| of[part].abs_diff(other[part])).sum()
    };
    (0..colours.len())
        .min_by_key(|at| apart(colours[*at]))
        .expect("a picture has a colour")
}
