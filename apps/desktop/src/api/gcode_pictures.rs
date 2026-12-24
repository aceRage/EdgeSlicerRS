//! The preview pictures in a plate's G-code (`thumbnails`): the page is
//! asked which it should draw, draws them with its 3D view, as the
//! reference has its own draw them while it writes the file (Plater.cpp
//! `generate_thumbnails`), and hands the pixels back with the call that
//! takes the G-code out of the app. They go into the bytes written or
//! sent; the G-code the session keeps, which the preview reads by its
//! lines, stays without.

use std::{borrow::Cow, collections::HashMap};

use edge_engine::{Drawing, PictureWanted};
use serde_json::{Value, json};

use super::{Done, Session, export::from_base64, lock, slot};

/// The call answered here.
pub(super) const JSON: [&str; 1] = ["gcode_pictures"];

/// What the page drew: by plate, by size ("48x48"), the pixels.
#[derive(Default)]
pub(super) struct Drawn(HashMap<(u32, String), Vec<u8>>);

fn size(picture: &PictureWanted) -> String {
    format!("{}x{}", picture.width, picture.height)
}

impl Drawn {
    /// `{ gcode_pictures: { "1": { "48x48": pixels in base64 } } }`: four
    /// bytes a pixel, the top row first.
    pub(super) fn of(args: &Value) -> Result<Self, String> {
        let mut drawn = HashMap::new();
        let plates = args.get("gcode_pictures").and_then(Value::as_object);
        for (plate, sizes) in plates.into_iter().flatten() {
            let plate: u32 = plate
                .parse()
                .map_err(|_| format!("there is no plate {plate}"))?;
            for (size, pixels) in sizes.as_object().into_iter().flatten() {
                let pixels = pixels.as_str().ok_or("a picture is not in base64")?;
                drawn.insert((plate, size.clone()), from_base64(pixels)?);
            }
        }
        Ok(Drawn(drawn))
    }

    /// A plate's G-code with the pictures its printer asks for in it, and
    /// what is to be said of any that are not.
    pub(super) fn put<'a>(
        &self,
        done: &'a Done,
        plate: Option<u32>,
    ) -> Result<(Cow<'a, [u8]>, Vec<String>), String> {
        let gcode = done.gcode.as_ref().map_err(String::clone)?;
        let wanted = done.sliced.pictures_wanted()?;
        if wanted.is_empty() {
            return Ok((Cow::Borrowed(&gcode.text), Vec::new()));
        }
        let plate = plate.unwrap_or(1);
        let (text, notes) = edge_engine::with_pictures(&gcode.text, &wanted, |picture| {
            let rgba = self.0.get(&(plate, size(picture)))?;
            Some(Drawing {
                width: picture.width,
                height: picture.height,
                rgba,
            })
        });
        Ok((Cow::Owned(text), notes))
    }
}

impl Session {
    /// The pictures to draw for the G-code of the plate shown (the one
    /// named, or with `all` every plate sliced): `{ plates: [{ plate,
    /// sizes: [[width, height]] }] }`.
    pub(super) fn gcode_pictures(&self, args: &Value) -> Result<Value, String> {
        let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
        let slices: Vec<_> = if all {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.sliceable().into_iter())
                .filter_map(|plate| Some((project.results.get(&slot(plate))?.clone(), plate)))
                .collect()
        } else {
            vec![self.done(args)?]
        };
        let mut plates = Vec::new();
        for (done, plate) in slices {
            let mut sizes: Vec<[u32; 2]> = Vec::new();
            for picture in done.sliced.pictures_wanted()? {
                let size = [picture.width, picture.height];
                if !sizes.contains(&size) {
                    sizes.push(size);
                }
            }
            if !sizes.is_empty() {
                plates.push(json!({ "plate": plate.unwrap_or(1), "sizes": sizes }));
            }
        }
        Ok(json!({ "plates": plates }))
    }
}

#[cfg(test)]
mod tests;
