//! A small TrueType font of the drawings of a text, for the box the text is
//! typed in, so that they stand there as the letters do (the reference adds
//! them to the font of its own text box, `create_text_box_glyphs`).

use crate::{Glyph, SHAPE_SCALE};

/// What the font calls itself.
const NAME: &str = "Drawings";

/// The font: one glyph for each character, on an em of `em` units, `ascent`
/// over the base line and `descent` (negative) under it. Glyphs are in
/// shape units; a figure a font cannot hold is held in its limits.
pub fn font(em: i32, ascent: i32, descent: i32, glyphs: &[(char, Glyph)]) -> Vec<u8> {
    let short = |v: f64| v.round().clamp(-16_000.0, 16_000.0) as i16;
    let mut glyphs: Vec<&(char, Glyph)> = glyphs
        .iter()
        .filter(|(ch, _)| u32::from(*ch) < 0xFFFF)
        .collect();
    glyphs.sort_unstable_by_key(|(ch, _)| *ch);
    glyphs.dedup_by_key(|(ch, _)| *ch);

    // Glyph 0 is the one of missing characters, and empty.
    let (mut glyf, mut loca) = (Vec::new(), vec![0_u32, 0]);
    let mut hmtx = words(&[0, 0]);
    let (mut low, mut high) = ([0_i16; 2], [0_i16; 2]);
    let (mut most_points, mut most_contours, mut widest) = (0, 0, 0);
    for (_, glyph) in &glyphs {
        let rings: Vec<Vec<[i16; 2]>> = glyph
            .shape
            .iter()
            .flat_map(|region| region.rings())
            .map(|ring| {
                let at = |p: &edge_geom::Point2| [p.x, p.y].map(|v| short(v as f64 * SHAPE_SCALE));
                let mut points: Vec<[i16; 2]> = ring.points.iter().map(at).collect();
                points.dedup();
                points
            })
            .filter(|points| points.len() > 2)
            .collect();
        let points: Vec<[i16; 2]> = rings.iter().flatten().copied().collect();
        let of = |axis: usize| points.iter().map(move |p| p[axis]);
        let box_low = [0, 1].map(|axis| of(axis).min().unwrap_or(0));
        let box_high = [0, 1].map(|axis| of(axis).max().unwrap_or(0));
        let advance = short(glyph.advance as f64 * SHAPE_SCALE).max(0);
        hmtx.extend(words(&[advance, box_low[0]]));
        widest = widest.max(advance);
        if !points.is_empty() && points.len() < 0xFFFF && rings.len() < 0x7FFF {
            for axis in 0..2 {
                low[axis] = low[axis].min(box_low[axis]);
                high[axis] = high[axis].max(box_high[axis]);
            }
            most_points = most_points.max(points.len());
            most_contours = most_contours.max(rings.len());
            let [x0, y0] = box_low;
            let [x1, y1] = box_high;
            glyf.extend(words(&[rings.len() as i16, x0, y0, x1, y1]));
            let mut end = 0;
            for ring in &rings {
                end += ring.len();
                glyf.extend(((end - 1) as u16).to_be_bytes());
            }
            glyf.extend([0, 0]); // no instructions
            glyf.extend(std::iter::repeat_n(1, points.len())); // on the curve
            for axis in 0..2 {
                let mut last = 0;
                for point in &points {
                    glyf.extend((point[axis] - last).to_be_bytes());
                    last = point[axis];
                }
            }
            glyf.resize(glyf.len().next_multiple_of(4), 0);
        }
        loca.push(glyf.len() as u32);
    }

    let count = glyphs.len() as u16 + 1;
    let (em, ascent, descent) = (em.clamp(16, 16384) as u16, ascent as i16, descent as i16);
    // Also over the drawings, which would be cut off.
    let (top, bottom) = (ascent.max(high[1]), descent.min(low[1]));
    let mut head = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    head.extend(0x5F0F_3CF5_u32.to_be_bytes());
    head.extend([0, 3]);
    head.extend(em.to_be_bytes());
    head.extend([0; 16]);
    // Its box, no style, eight pixels at least, wide offsets.
    head.extend(words(&[low[0], low[1], high[0], high[1], 0, 8, 2, 1, 0]));
    let mut hhea = vec![0, 1, 0, 0];
    hhea.extend(words(&[ascent, descent, 0, widest, 0, 0, high[0], 1]));
    hhea.extend([0; 14]);
    hhea.extend(count.to_be_bytes());
    let mut maxp = vec![0, 1, 0, 0];
    maxp.extend(count.to_be_bytes());
    maxp.extend((most_points as u16).to_be_bytes());
    maxp.extend((most_contours as u16).to_be_bytes());
    maxp.extend(words(&[0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]));
    let mut post = vec![0, 3, 0, 0];
    post.extend([0; 28]);
    let tables = [
        (*b"OS/2", os2(&glyphs, em, [ascent, descent, top, bottom])),
        (*b"cmap", cmap(&glyphs)),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (
            *b"loca",
            loca.iter().flat_map(|at| at.to_be_bytes()).collect(),
        ),
        (*b"maxp", maxp),
        (*b"name", names()),
        (*b"post", post),
    ];
    file(&tables)
}

fn words(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn os2(glyphs: &[&(char, Glyph)], em: u16, [up, down, top, bottom]: [i16; 4]) -> Vec<u8> {
    let small = (em / 20) as i16;
    let mut out = words(&[4, (em / 2) as i16, 400, 5, 0]);
    // Sub- and superscripts, the strike through, no class.
    out.extend(words(&[small; 8]));
    out.extend(words(&[small, small, 0]));
    out.extend([0; 10 + 16]);
    out.extend(b"    ");
    out.extend(0x40_u16.to_be_bytes());
    for (ch, _) in [glyphs.first(), glyphs.last()]
        .into_iter()
        .map(|one| one.copied().unwrap_or(const { &('\u{f700}', EMPTY) }))
    {
        out.extend((u32::from(*ch) as u16).to_be_bytes());
    }
    out.extend(words(&[up, down, 0]));
    out.extend((top.max(0) as u16).to_be_bytes());
    out.extend(bottom.saturating_neg().max(0).to_be_bytes());
    out.extend([0; 8]);
    out.extend(words(&[(em / 2) as i16, (em / 10 * 7) as i16, 0, 32, 1]));
    out
}

const EMPTY: Glyph = Glyph {
    shape: Vec::new(),
    advance: 0,
};

/// One segment for each character, as no two need stand side by side.
fn cmap(glyphs: &[&(char, Glyph)]) -> Vec<u8> {
    let codes: Vec<u16> = (glyphs.iter())
        .map(|(ch, _)| u32::from(*ch) as u16)
        .chain([0xFFFF])
        .collect();
    let n = codes.len() as u16;
    let half = n.ilog2() as u16;
    let range = 2 << half;
    let mut out = Vec::new();
    // One table, of Unicode's first plane on Windows; format 4.
    for v in [0, 1, 3, 1, 0, 12, 4, 16 + 8 * n, 0] {
        out.extend(v.to_be_bytes());
    }
    for v in [2 * n, range, half, 2 * n - range] {
        out.extend(v.to_be_bytes());
    }
    let ends = codes.iter().copied();
    let deltas = (codes.iter().zip(1_u16..)).map(|(code, id)| match code {
        0xFFFF => 1,
        _ => id.wrapping_sub(*code),
    });
    let all = ends
        .clone()
        .chain([0])
        .chain(ends)
        .chain(deltas)
        .chain(codes.iter().map(|_| 0));
    out.extend(all.flat_map(u16::to_be_bytes));
    out
}

fn names() -> Vec<u8> {
    let texts = [(1_u16, NAME), (2, "Regular"), (4, NAME), (6, NAME)];
    let mut out = Vec::new();
    for v in [0, texts.len() as u16, 6 + 12 * texts.len() as u16] {
        out.extend(v.to_be_bytes());
    }
    let mut data: Vec<u8> = Vec::new();
    for (id, text) in texts {
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        for v in [3, 1, 0x409, id, wide.len() as u16, data.len() as u16] {
            out.extend(v.to_be_bytes());
        }
        data.extend(wide);
    }
    out.extend(data);
    out
}

/// The tables in one file, each with its sum.
fn file(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let sum = |data: &[u8]| {
        data.chunks(4).fold(0_u32, |sum, chunk| {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sum.wrapping_add(u32::from_be_bytes(word))
        })
    };
    let n = tables.len() as u16;
    let half = n.ilog2() as u16;
    let mut out = vec![0, 1, 0, 0];
    for v in [n, 16 << half, half, 16 * n - (16 << half)] {
        out.extend(v.to_be_bytes());
    }
    let mut at = 12 + 16 * tables.len();
    let mut head = 0;
    for (tag, data) in tables {
        if tag == b"head" {
            head = at;
        }
        out.extend(tag);
        for v in [sum(data), at as u32, data.len() as u32] {
            out.extend(v.to_be_bytes());
        }
        at += data.len().next_multiple_of(4);
    }
    for (_, data) in tables {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let whole = 0xB1B0_AFBA_u32.wrapping_sub(sum(&out));
    out[head + 8..head + 12].copy_from_slice(&whole.to_be_bytes());
    out
}
