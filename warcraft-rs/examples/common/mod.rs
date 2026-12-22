//! Shared software rasterizer for the PNG model/WMO inspection examples.

#[allow(dead_code)]
pub mod m2_scene;
#[allow(dead_code)]
pub mod nav;
#[allow(dead_code)]
pub mod textured;

use image::{Rgb, RgbImage};

/// Orthographic view axes as `(component index, sign)` pairs.
#[derive(Clone, Copy)]
pub struct View {
    pub horizontal: (usize, f32),
    pub vertical: (usize, f32),
    pub depth: (usize, f32),
}

/// Combine two same-sized renders side by side.
pub fn combine_side_by_side(left: &RgbImage, right: &RgbImage) -> RgbImage {
    let mut combined = RgbImage::from_pixel(
        left.width() + right.width(),
        left.height().max(right.height()),
        Rgb([10, 10, 12]),
    );
    image::imageops::overlay(&mut combined, left, 0, 0);
    image::imageops::overlay(&mut combined, right, left.width() as i64, 0);
    combined
}
