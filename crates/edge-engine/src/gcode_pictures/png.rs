//! PNG, eight bits a part with opacity, the rows unfiltered as the
//! reference's (miniz `tdefl_write_image_to_png_file_in_memory_ex`).

use std::io::Write;

use flate2::{Compression, Crc, write::ZlibEncoder};

use super::Drawing;

pub(super) fn encode(drawing: &Drawing) -> Vec<u8> {
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::new(6));
    for row in drawing.rgba.chunks_exact(4 * drawing.width as usize) {
        packed.write_all(&[0]).expect("writing to memory");
        packed.write_all(row).expect("writing to memory");
    }
    let packed = packed.finish().expect("writing to memory");

    let mut size = Vec::with_capacity(13);
    size.extend(drawing.width.to_be_bytes());
    size.extend(drawing.height.to_be_bytes());
    size.extend([8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in [(b"IHDR", &size[..]), (b"IDAT", &packed), (b"IEND", &[])] {
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(name);
        out.extend(data);
        let mut sum = Crc::new();
        sum.update(name);
        sum.update(data);
        out.extend(sum.sum().to_be_bytes());
    }
    out
}
