//! QOI ("Quite OK Image", qoiformat.org), as the reference's
//! `qoi_encode` writes it: four parts a pixel, sRGB.

use super::Drawing;

pub(super) fn encode(drawing: &Drawing) -> Vec<u8> {
    let mut out = b"qoif".to_vec();
    out.extend(drawing.width.to_be_bytes());
    out.extend(drawing.height.to_be_bytes());
    out.extend([4, 0]);
    let mut seen = [[0u8; 4]; 64];
    let mut last = [0, 0, 0, 255];
    let mut run = 0u8;
    for pixel in drawing.rgba.as_chunks::<4>().0 {
        let pixel = [pixel[0], pixel[1], pixel[2], pixel[3]];
        if pixel == last {
            run += 1;
            if run == 62 {
                out.push(0xc0 | (run - 1));
                run = 0;
            }
            continue;
        }
        if run > 0 {
            out.push(0xc0 | (run - 1));
            run = 0;
        }
        let [r, g, b, a] = pixel.map(usize::from);
        let place = (r * 3 + g * 5 + b * 7 + a * 11) % 64;
        if seen[place] == pixel {
            out.push(place as u8);
        } else {
            seen[place] = pixel;
            if pixel[3] == last[3] {
                let step = |part: usize| pixel[part].wrapping_sub(last[part]) as i8;
                let (red, green, blue) = (step(0), step(1), step(2));
                let red_less = red.wrapping_sub(green);
                let blue_less = blue.wrapping_sub(green);
                let near = |step: i8| (-2..2).contains(&step);
                let off = |step: i8, by: i8| (step + by) as u8;
                if near(red) && near(green) && near(blue) {
                    out.push(0x40 | (off(red, 2) << 4) | (off(green, 2) << 2) | off(blue, 2));
                } else if (-32..32).contains(&green)
                    && (-8..8).contains(&red_less)
                    && (-8..8).contains(&blue_less)
                {
                    out.push(0x80 | off(green, 32));
                    out.push((off(red_less, 8) << 4) | off(blue_less, 8));
                } else {
                    out.push(0xfe);
                    out.extend(&pixel[..3]);
                }
            } else {
                out.push(0xff);
                out.extend(pixel);
            }
        }
        last = pixel;
    }
    if run > 0 {
        out.push(0xc0 | (run - 1));
    }
    out.extend([0, 0, 0, 0, 0, 0, 0, 1]);
    out
}
