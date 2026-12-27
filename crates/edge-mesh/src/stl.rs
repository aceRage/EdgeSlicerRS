//! STL reading (binary and ASCII) and binary writing.

use std::{fs, io, path::Path};

use crate::{Mesh, Triangle};

#[derive(Debug, thiserror::Error)]
pub enum StlError {
    #[error("cannot read STL: {0}")]
    Io(#[from] io::Error),
    #[error("not a valid STL: {0}")]
    Malformed(&'static str),
}

const HEADER_LEN: usize = 84;
const RECORD_LEN: usize = 50;

pub fn load(path: impl AsRef<Path>) -> Result<Mesh, StlError> {
    parse(&fs::read(path)?)
}

/// Corners a hair apart are joined and stray triangles left out
/// ([`crate::seams`]), then triangles that face the wrong way are turned
/// ([`crate::orient`]).
///
/// A triangle with a corner that is not a number is left out, as the
/// reference leaves it out (admesh `stl_read`); so is one with a corner at
/// infinity, which the reference keeps and then can't place the object.
pub fn parse(bytes: &[u8]) -> Result<Mesh, StlError> {
    let soup = match binary_records(bytes) {
        Some(records) => records.iter().map(binary_record).collect(),
        None => parse_ascii(bytes)?,
    };
    let finite = |triangle: &Triangle| triangle.as_flattened().iter().all(|c| c.is_finite());
    let mut mesh = Mesh::from_triangle_soup(soup.into_iter().filter(finite));
    // A triangle that is only a point, as a tail of zeros reads, is no part
    // of the object's size.
    mesh.drop_unused_vertices();
    crate::seams::mend(&mut mesh);
    crate::orient::orient(&mut mesh);
    Ok(mesh)
}

pub fn to_binary(mesh: &Mesh) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    let count = u32::try_from(mesh.triangles.len()).expect("STL holds at most u32::MAX triangles");
    out.extend_from_slice(&count.to_le_bytes());
    for index in 0..mesh.triangles.len() {
        let [a, b, c] = mesh.triangle(index);
        let (u, v): ([f32; 3], [f32; 3]) = (
            std::array::from_fn(|i| b[i] - a[i]),
            std::array::from_fn(|i| c[i] - a[i]),
        );
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let length = normal.iter().map(|c| c * c).sum::<f32>().sqrt();
        for component in normal.map(|c| if length > 0.0 { c / length } else { 0.0 }) {
            out.extend_from_slice(&component.to_le_bytes());
        }
        for component in [a, b, c].as_flattened() {
            out.extend_from_slice(&component.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}

/// The triangles of a binary STL; `None` for a file that is not one.
///
/// Binary files may begin with the word "solid" too, so a triangle count
/// that fits the file's size is the surest sign. Programs that write a file
/// as they go often leave the count at 0 or at -1, though, so a file with
/// control characters goes by its size alone, as in the reference (admesh
/// `stl_open_count_facets`, which looks for bytes over 127 in the first 128
/// after the header). A few bytes after the last triangle are passed over
/// when the count says where the triangles end; the reference refuses the
/// file.
fn binary_records(bytes: &[u8]) -> Option<&[[u8; RECORD_LEN]]> {
    let count = bytes.get(80..HEADER_LEN)?;
    let count = u32::from_le_bytes(count.try_into().unwrap()) as usize;
    let (records, rest) = bytes[HEADER_LEN..].as_chunks::<RECORD_LEN>();
    if rest.is_empty() && count == records.len() {
        return Some(records);
    }
    let sample = &bytes[HEADER_LEN..bytes.len().min(HEADER_LEN + 128)];
    let text = |b: &u8| (*b >= 0x20 && *b != 0x7f) || b.is_ascii_whitespace();
    if sample.iter().all(text) {
        return None;
    }
    match rest.is_empty() {
        true => Some(records),
        false => (count > 0).then(|| records.get(..count)).flatten(),
    }
}

fn binary_record(record: &[u8; RECORD_LEN]) -> Triangle {
    // Bytes 0..12 are the normal, which is recomputed from winding when needed.
    std::array::from_fn(|corner| {
        std::array::from_fn(|axis| {
            let at = 12 + corner * 12 + axis * 4;
            f32::from_le_bytes(record[at..at + 4].try_into().unwrap())
        })
    })
}

fn parse_ascii(bytes: &[u8]) -> Result<Vec<Triangle>, StlError> {
    let text = String::from_utf8_lossy(bytes);
    let mut corners: Vec<[f32; 3]> = Vec::new();
    // Old programs end a line with a carriage return alone.
    for line in text.split(['\n', '\r']) {
        let mut words = line.split_ascii_whitespace();
        if !words
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case("vertex"))
        {
            continue;
        }
        let mut corner = [0.0f32; 3];
        for value in &mut corner {
            *value = words
                .next()
                .and_then(|w| w.parse().ok())
                .ok_or(StlError::Malformed("vertex line without three numbers"))?;
        }
        corners.push(corner);
    }
    if corners.is_empty() {
        return Err(StlError::Malformed(
            "neither a sized binary STL nor ASCII with vertices",
        ));
    }
    if !corners.len().is_multiple_of(3) {
        return Err(StlError::Malformed(
            "ASCII vertex count is not a multiple of three",
        ));
    }
    Ok(corners.as_chunks::<3>().0.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::cuboid;

    #[test]
    fn binary_round_trip() {
        let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [10.0, 20.0, 30.0]));
        let parsed = parse(&to_binary(&mesh)).unwrap();
        assert_eq!(parsed.vertices, mesh.vertices);
        assert_eq!(parsed.triangles, mesh.triangles);
    }

    #[test]
    fn ascii_parses_any_case_and_indent() {
        let text = "solid t\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   VERTEX 1e1 0 0\n\tvertex 0 10.5 0\n  endloop\n endfacet\nendsolid t\n";
        let mesh = parse(text.as_bytes()).unwrap();
        assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
        assert_eq!(mesh.vertices[1], [10.0, 0.0, 0.0]);
        assert_eq!(mesh.vertices[2], [0.0, 10.5, 0.0]);
    }

    /// Files as other programs write them: the count left at 0 or -1, or
    /// wrong; bytes after the last triangle. The reference reads all but
    /// the last two, by the file's size.
    #[test]
    fn a_binary_file_with_a_wrong_count_or_a_tail_is_read_whole() {
        let mesh = Mesh::from_triangle_soup(cuboid([40.0; 3], [50.0, 60.0, 70.0]));
        let sound = to_binary(&mesh);
        for count in [0, u32::MAX, 6, 20] {
            let mut bytes = sound.clone();
            bytes[80..84].copy_from_slice(&count.to_le_bytes());
            assert_eq!(
                parse(&bytes).unwrap().triangles,
                mesh.triangles,
                "count {count}"
            );
        }
        for tail in [50, 1, 512] {
            let mut bytes = sound.clone();
            bytes.resize(bytes.len() + tail, 0);
            let read = parse(&bytes).unwrap();
            assert_eq!(read.triangles, mesh.triangles, "tail {tail}");
            assert_eq!(read.bounds(), mesh.bounds(), "tail {tail}");
        }
    }

    #[test]
    fn a_corner_that_is_no_number_leaves_out_its_triangle_only() {
        for value in [f32::NAN, f32::INFINITY] {
            let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [10.0, 20.0, 30.0]));
            let mut bytes = to_binary(&mesh);
            let record: Vec<u8> = bytes[HEADER_LEN..HEADER_LEN + RECORD_LEN].to_vec();
            bytes.extend_from_slice(&record);
            let at = bytes.len() - RECORD_LEN + 12;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            bytes[80..84].copy_from_slice(&13u32.to_le_bytes());
            let parsed = parse(&bytes).unwrap();
            assert_eq!(parsed.triangles, mesh.triangles);
            assert_eq!(parsed.bounds(), mesh.bounds());
        }
    }

    #[test]
    fn a_carriage_return_alone_ends_a_line() {
        let text = "solid t\rvertex 0 0 0\rvertex 10 0 0\rvertex 0 10.5 0\rendsolid t\r";
        assert_eq!(parse(text.as_bytes()).unwrap().triangles, vec![[0, 1, 2]]);
    }

    #[test]
    fn rejects_garbage_and_truncated_files() {
        assert!(matches!(parse(b"not an stl"), Err(StlError::Malformed(_))));
        let mut bytes = to_binary(&Mesh::from_triangle_soup(cuboid([0.0; 3], [1.0; 3])));
        bytes.truncate(bytes.len() - 7);
        assert!(matches!(parse(&bytes), Err(StlError::Malformed(_))));
        assert!(matches!(
            parse(b"solid\nvertex 1 2\n"),
            Err(StlError::Malformed(_))
        ));
    }
}
