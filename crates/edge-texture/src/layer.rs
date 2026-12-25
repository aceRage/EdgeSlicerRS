//! One texture and how it is laid on (`TextureDisplacementLayer`), and the
//! height the layers make together at a point.

use std::sync::Arc;

use crate::Vec3;
use crate::image::Image;
use crate::project::{Frame, places};
use crate::unwrap::Sheet;

/// The most layers a part has (`TEXTURE_DISPLACEMENT_MAX_LAYERS`).
pub const LAYERS: usize = 8;

/// How the image comes to the surface (`TextureProjectionMethod`; a model's
/// own coordinates are not here).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Projection {
    /// "Triplanar".
    #[default]
    Box,
    Cylinder,
    Sphere,
    /// "From view": along one line of sight, from which these ways, in the
    /// part's own coordinates, are to the right and up.
    View {
        right: Vec3,
        up: Vec3,
    },
    /// Through the projection frame: how far across and down the image a
    /// point of the part is, 0 to 1 in the frame, are the first two rows by
    /// the third, each times (x, y, z, 1). Size, turn and offset do not
    /// change it (`view_project_matrix`).
    Window([[f64; 4]; 3]),
    /// "Unwrap (LSCM)": as the surface lies when it is laid flat. Without
    /// that it is laid on as on a box, as in the reference.
    Unwrapped(Option<Arc<Sheet>>),
}

/// How a layer goes with what is under it (`TextureBlendMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    #[default]
    Add,
    Subtract,
    /// By the layer's height in millimetres.
    Multiply,
    Divide,
    /// "Override": what is under it is gone.
    Replace,
}

/// How the image goes on past its edge (`tile_enabled`, `tile_method`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tiling {
    /// It is there once.
    Once,
    #[default]
    Repeat,
    Mirror,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// How far white stands out, in mm.
    pub depth_mm: f64,
    /// How wide the image is on the model, in mm.
    pub tile_mm: f64,
    pub turn_deg: f64,
    /// In tiles.
    pub offset: [f64; 2],
    /// Out becomes in.
    pub invert: bool,
    /// The brightness, 0 to 1, that stays where it is.
    pub level: f64,
    /// How much the image is blurred first, 0 to 1.
    pub smoothing: f64,
    pub tiling: Tiling,
    pub projection: Projection,
    pub blend: Blend,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            depth_mm: 0.4,
            tile_mm: 12.5,
            turn_deg: 0.0,
            offset: [0.0; 2],
            invert: false,
            level: 0.0,
            smoothing: 0.0,
            tiling: Tiling::Repeat,
            projection: Projection::Box,
            blend: Blend::Add,
        }
    }
}

impl Layer {
    /// How far it moves a point of the surface out, in mm
    /// (`sample_layer_height` and what the sampler makes of it). `image`
    /// is blurred already.
    pub fn height(&self, image: &Image, at: Vec3, normal: Vec3, frame: &Frame) -> f64 {
        let aspect = image.width() as f64 / image.height().max(1) as f64;
        let bright: f64 = places(self, aspect, at, normal, frame)
            .into_iter()
            .filter(|(_, share)| *share > 0.0)
            .map(|(at, share)| share * image.at(at, self.tiling))
            .sum();
        let out = (bright - self.level) * self.depth_mm;
        if self.invert { -out } else { out }
    }
}

/// `blend_displacement`: a layer over what the ones under it made.
pub fn blend(under: f64, height: f64, how: Blend) -> f64 {
    match how {
        Blend::Add => under + height,
        Blend::Subtract => under - height,
        Blend::Multiply => under * height,
        // Black is nothing, and nothing cannot be divided by: at most
        // twenty times what is under it.
        Blend::Divide => {
            let by = match height.abs() < 0.05 {
                true if height < 0.0 => -0.05,
                true => 0.05,
                false => height,
            };
            under / by
        }
        Blend::Replace => height,
    }
}
