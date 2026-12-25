//! Pictures printed with the filaments at hand: a mixed filament whose row
//! has a picture (`ImageWeighted`) lays a surface's lines and the walls in
//! short stretches, each in whichever of its filaments the picture asks for
//! there (ImageFill.cpp, ImageRowWalls.cpp, Fill.cpp
//! `split_top_infill_by_image_row`).

mod lay;
mod params;
mod png;
