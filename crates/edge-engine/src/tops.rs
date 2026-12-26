//! Curved tops: gentle top surfaces laid as a few whole layers that follow
//! the model, over a body printed that much lower (the reference's
//! CurvedTops.cpp; off by default, and experimental there too).
//!
//! The head goes down beside plastic already laid, so the feature is as
//! much its refusals as its paths: [`limits`] has what the head allows,
//! [`guards`] what the print must not have, [`risk`] what a user has to
//! accept first.

pub(crate) mod apply;
pub(crate) mod check;
pub mod guards;
pub mod limits;
mod paths;
mod plan;
pub mod risk;
mod spiral;
mod surface;
mod under;
