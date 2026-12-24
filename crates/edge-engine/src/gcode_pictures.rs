//! The preview pictures a printer shows for a file, in the G-code itself:
//! which ones the machine preset asks for (`thumbnails`,
//! `thumbnails_format`), and the blocks they stand in.
//!
//! From the reference's GCode/Thumbnails.cpp and Thumbnails.hpp
//! (`make_and_check_thumbnail_list`, `export_thumbnails_to_file`) and
//! GCode.cpp `_do_export`. The engine draws nothing: whoever has a view of
//! the plate draws it ([`Drawing`]), as the reference's window does for its
//! slicer, and gives the pixels here. The pictures go into a finished file
//! ([`with_pictures`]): everything else in it stays as it was, byte for
//! byte.

mod colpic;
mod jpg;
mod png;
mod qoi;
#[cfg(test)]
mod tests;

use std::fmt::Write;

use edge_config::{Settings, reference_defaults};

/// How a picture is written (PrintConfig.cpp `GCodeThumbnailsFormat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFormat {
    Png,
    Jpg,
    Qoi,
    /// Rows of colours in hex, for BIGTREETECH's touch screens.
    BttTft,
    /// ChiTu's packed colours, for Elegoo's and Qidi's screens.
    ColPic,
}

impl PictureFormat {
    /// The names the settings use, in any case.
    fn named(name: &str) -> Option<Self> {
        Some(match name.to_ascii_uppercase().as_str() {
            "PNG" => Self::Png,
            "JPG" => Self::Jpg,
            "QOI" => Self::Qoi,
            "BTT_TFT" => Self::BttTft,
            "COLPIC" => Self::ColPic,
            _ => return None,
        })
    }
}

/// One picture the settings ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureWanted {
    pub format: PictureFormat,
    /// As it goes into the file; draw it at this size.
    pub width: u32,
    pub height: u32,
    /// What stands behind the objects, for a format without transparency
    /// that has a colour for it (ColPic).
    pub behind: [u8; 3],
}

/// A picture drawn of the plate: four bytes a pixel (red, green, blue,
/// opacity), the top row first, nothing behind the objects.
#[derive(Clone, Copy, Debug)]
pub struct Drawing<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// The largest side of a ColPic picture (`compress_thumbnail_colpic`).
const COLPIC_MOST: u32 = 512;
/// What the reference puts behind the objects in a ColPic picture.
const COLPIC_BEHIND: [u8; 3] = [46, 51, 72];
/// The characters in a row of base64 (`max_row_length`).
const ROW: usize = 78;

/// The pictures the settings ask for, in their order. An entry that can't
/// be read is an error, as in the reference, which refuses the file.
pub fn pictures_wanted(settings: &Settings) -> Result<Vec<PictureWanted>, String> {
    // Without any settings there is no printer to ask for one. Settings
    // that say nothing of pictures have the reference's default.
    if settings.is_empty() {
        return Ok(Vec::new());
    }
    let key = "thumbnails";
    let list = settings
        .texts(key)
        .or_else(|| reference_defaults().texts(key))
        .map(|entries| entries.join(","))
        .unwrap_or_default();
    let usual = settings
        .texts("thumbnails_format")
        .and_then(<[String]>::first)
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or("PNG");
    read_list(&list, usual)
}

/// `thumbnails`' value: "XxY/EXT, XxY/EXT, ...", `usual` being the format
/// of an entry that names none (`make_and_check_thumbnail_list`).
fn read_list(list: &str, usual: &str) -> Result<Vec<PictureWanted>, String> {
    let mut wanted = Vec::new();
    let (mut unreadable, mut out_of_range, mut no_such_format) = (false, false, false);
    // Nothing at all asks for nothing; an empty entry among others is one
    // that can't be read.
    let entries = Some(list).filter(|list| !list.trim().is_empty());
    for entry in entries.iter().flat_map(|list| list.split(',')) {
        let mut parts = entry.split('/').map(str::trim);
        let side = |text: &str| text.trim().parse::<f64>().ok();
        let Some((width, height)) = parts
            .next()
            .and_then(|size| size.split_once(['x', 'X']))
            .and_then(|(width, height)| Some((side(width)?, side(height)?)))
        else {
            unreadable = true;
            continue;
        };
        let fits = |side: f64| side.round() >= 1.0 && side < 1000.0;
        if !(fits(width) && fits(height)) {
            out_of_range = true;
            continue;
        }
        let name = parts.next().filter(|name| !name.is_empty());
        let Some(format) = PictureFormat::named(name.unwrap_or(usual)) else {
            no_such_format = true;
            continue;
        };
        let (mut width, mut height) = (width.round() as u32, height.round() as u32);
        if format == PictureFormat::ColPic {
            // The reference means to make a larger one smaller, but only
            // changes the size it reads the rows at, which leaves a
            // sheared piece of the picture. Here it is drawn at that size.
            let longest = width.max(height);
            if longest > COLPIC_MOST {
                width = (width * COLPIC_MOST / longest).max(1);
                height = (height * COLPIC_MOST / longest).max(1);
            }
        }
        wanted.push(PictureWanted {
            format,
            width,
            height,
            // Elegoo's Neptune presets name the colour behind the objects
            // ("200x200/COLPIC/#30394F"); the reference drops it.
            behind: parts.next().and_then(colour).unwrap_or(COLPIC_BEHIND),
        });
    }
    let mut wrong = String::new();
    for (is_so, what) in [
        (
            unreadable,
            "Invalid input format. Expected vector of dimensions in the following format: \"XxY/EXT, XxY/EXT, ...\"",
        ),
        (out_of_range, "Input value is out of range"),
        (no_such_format, "Some extension in the input is invalid"),
    ] {
        if is_so {
            write!(wrong, "\n - {what}").expect("writing to a string");
        }
    }
    if wrong.is_empty() {
        Ok(wanted)
    } else {
        Err(format!(
            "Invalid value provided for parameter thumbnails: {list}{wrong}"
        ))
    }
}

/// A colour as "#RRGGBB".
fn colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let whole = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = whole.to_be_bytes();
    Some([r, g, b])
}

/// The end of the header, which the pictures follow, and the start of
/// what the printer runs, which they stand before.
const HEADER_START: &[u8] = b"; HEADER_BLOCK_START\n";
const HEADER_END: &[u8] = b"; HEADER_BLOCK_END\n\n";
const RUN_START: &[u8] = b"; EXECUTABLE_BLOCK_START\n";

fn find(text: &[u8], what: &[u8]) -> Option<usize> {
    text.windows(what.len()).position(|part| part == what)
}

/// The G-code `text` with the pictures `wanted` in it, each as `drawn`
/// gives it, and a note for each that is not in it. The rest of the file
/// is as it was, but for a BTT_TFT picture, which has to be the first
/// thing in the file: there the header goes (GCode.cpp `_do_export`).
pub fn with_pictures<'a>(
    text: &[u8],
    wanted: &[PictureWanted],
    drawn: impl Fn(&PictureWanted) -> Option<Drawing<'a>>,
) -> (Vec<u8>, Vec<String>) {
    let mut notes = Vec::new();
    let mut ready = Vec::new();
    for picture in wanted {
        let missing = match drawn(picture) {
            None => "was not drawn",
            Some(drawing)
                if (drawing.width, drawing.height) != (picture.width, picture.height)
                    || drawing.rgba.len() as u64
                        != 4 * u64::from(picture.width) * u64::from(picture.height) =>
            {
                "was drawn in another size"
            }
            Some(drawing)
                if drawing
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[3] == 0) =>
            {
                "came out empty"
            }
            Some(drawing) => {
                ready.push((picture, drawing));
                continue;
            }
        };
        notes.push(format!(
            "thumbnails: the {}x{} preview picture {missing} and is not in the file",
            picture.width, picture.height
        ));
    }
    let head = &text[..find(text, RUN_START).unwrap_or(text.len())];
    let after_header = find(head, HEADER_END).map(|at| at + HEADER_END.len());
    let Some(at) = after_header else {
        if !ready.is_empty() {
            notes.push(
                "thumbnails: the G-code has no header to put the preview pictures after; none is \
                 in the file"
                    .to_owned(),
            );
        }
        return (text.to_vec(), notes);
    };
    let blocks = blocks(&ready);
    let first = ready
        .iter()
        .any(|(picture, _)| picture.format == PictureFormat::BttTft);
    let before = match find(head, HEADER_START) {
        Some(start) if first => start,
        _ => at,
    };
    let mut out = Vec::with_capacity(text.len() + blocks.len());
    out.extend_from_slice(&text[..before]);
    out.extend_from_slice(blocks.as_bytes());
    out.extend_from_slice(&text[at..]);
    (out, notes)
}

/// The pictures as they stand in the file (`export_thumbnails_to_file`).
fn blocks(pictures: &[(&PictureWanted, Drawing)]) -> String {
    let mut out = String::new();
    let mut large_done = false;
    let last_btt = pictures
        .iter()
        .rposition(|(picture, _)| picture.format == PictureFormat::BttTft);
    for (at, (picture, drawing)) in pictures.iter().enumerate() {
        let (tag, bytes) = match picture.format {
            PictureFormat::Png => ("thumbnail", png::encode(drawing)),
            PictureFormat::Jpg => ("thumbnail_JPG", jpg::encode(drawing)),
            PictureFormat::Qoi => ("thumbnail_QOI", qoi::encode(drawing)),
            PictureFormat::BttTft => {
                btt(&mut out, drawing);
                // The reference ends it only when it is the last picture
                // of all; the screen looks for the end either way.
                if last_btt == Some(at) {
                    out.push_str("; bigtree thumbnail end\r\n\r\n");
                }
                continue;
            }
            PictureFormat::ColPic => {
                // The first is the file's large picture, the rest small.
                let name = if large_done { "simage" } else { "gimage" };
                large_done = true;
                let packed = colpic::encode(drawing, picture.behind);
                write!(out, "\n\n;{name}:{packed}\n\n").expect("writing to a string");
                continue;
            }
        };
        let text = base64(&bytes);
        write!(
            out,
            "; THUMBNAIL_BLOCK_START\n\n;\n; {tag} begin {}x{} {}\n",
            drawing.width,
            drawing.height,
            text.len()
        )
        .expect("writing to a string");
        for row in text.as_bytes().chunks(ROW) {
            out.push_str("; ");
            out.push_str(std::str::from_utf8(row).expect("base64 is ASCII"));
            out.push('\n');
        }
        write!(out, "; {tag} end\n; THUMBNAIL_BLOCK_END\n\n").expect("writing to a string");
    }
    out
}

/// Five, six and five bits of red, green and blue.
fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (u16::from(r >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(b >> 3)
}

/// `compress_thumbnail_btt_tft`: the size, then each row's colours in hex.
/// The lines end as BIGTREETECH's firmware wants them.
fn btt(out: &mut String, drawing: &Drawing) {
    write!(out, ";{:04x}{:04x}\r\n", drawing.width, drawing.height).expect("writing to a string");
    for row in drawing.rgba.chunks_exact(4 * drawing.width as usize) {
        out.push(';');
        for pixel in row.as_chunks::<4>().0 {
            let over_black = |part: u8| (u16::from(part) * u16::from(pixel[3]) / 255) as u8;
            let colour = rgb565(
                over_black(pixel[0]),
                over_black(pixel[1]),
                over_black(pixel[2]),
            );
            // Nearly black is black, as BIGTREETECH's own converter has it.
            let colour = match colour {
                0x0020 | 0x0841 | 0x0861 => 0,
                colour => colour,
            };
            write!(out, "{colour:04x}").expect("writing to a string");
        }
        out.push_str("\r\n");
    }
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let at = |index: usize| u32::from(three.get(index).copied().unwrap_or(0));
        let word = (at(0) << 16) | (at(1) << 8) | at(2);
        for sign in 0..4 {
            out.push(if sign <= three.len() {
                char::from(SIGNS[(word >> (18 - 6 * sign)) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}
