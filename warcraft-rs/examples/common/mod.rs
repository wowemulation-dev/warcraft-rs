//! Shared software rasterizer for the PNG model/WMO inspection examples.

use image::{Rgb, RgbImage};

/// Orthographic view axes as `(component index, sign)` pairs.
#[derive(Clone, Copy)]
pub struct View {
    pub horizontal: (usize, f32),
    pub vertical: (usize, f32),
    pub depth: (usize, f32),
}

/// Render triangles into an orthographic view using flat shading and a depth buffer.
///
/// Positive depth is closer.
pub fn render_orthographic(
    positions: &[[f32; 3]],
    triangles: &[[u16; 3]],
    view: View,
    width: u32,
    height: u32,
    tint: [u8; 3],
) -> RgbImage {
    let mut image = RgbImage::from_pixel(width, height, Rgb([18, 18, 22]));
    if positions.is_empty() || triangles.is_empty() {
        return image;
    }

    let project = |p: &[f32; 3]| -> (f32, f32, f32) {
        (
            p[view.horizontal.0] * view.horizontal.1,
            p[view.vertical.0] * view.vertical.1,
            p[view.depth.0] * view.depth.1,
        )
    };
    let projected: Vec<(f32, f32, f32)> = positions.iter().map(project).collect();
    let min_h = projected.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
    let max_h = projected
        .iter()
        .map(|p| p.0)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_v = projected.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    let max_v = projected
        .iter()
        .map(|p| p.1)
        .fold(f32::NEG_INFINITY, f32::max);
    let span_h = (max_h - min_h).max(1e-3);
    let span_v = (max_v - min_v).max(1e-3);
    let scale = ((width as f32 - 20.0) / span_h).min((height as f32 - 20.0) / span_v);
    let center_h = (min_h + max_h) * 0.5;
    let center_v = (min_v + max_v) * 0.5;
    let screen: Vec<(f32, f32, f32)> = projected
        .iter()
        .map(|&(h, v, d)| {
            (
                (h - center_h) * scale + width as f32 * 0.5,
                -(v - center_v) * scale + height as f32 * 0.5,
                d,
            )
        })
        .collect();
    let mut z_buffer = vec![f32::NEG_INFINITY; (width * height) as usize];

    for tri in triangles {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= screen.len() || b >= screen.len() || c >= screen.len() {
            continue;
        }
        let (p0, p1, p2) = (screen[a], screen[b], screen[c]);
        let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
        if area.abs() < 1e-4 {
            continue;
        }

        let va = positions[a];
        let vb = positions[b];
        let vc = positions[c];
        let u = [vb[0] - va[0], vb[1] - va[1], vb[2] - va[2]];
        let v = [vc[0] - va[0], vc[1] - va[1], vc[2] - va[2]];
        let mut normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2])
            .sqrt()
            .max(1e-6);
        for component in &mut normal {
            *component /= length;
        }
        let light = (normal[0] * 0.35 + normal[1] * 0.45 + normal[2] * 0.82)
            .abs()
            .clamp(0.0, 1.0);
        let shade = 0.22 + 0.78 * light;
        let color = Rgb([
            (shade * tint[0] as f32) as u8,
            (shade * tint[1] as f32) as u8,
            (shade * tint[2] as f32) as u8,
        ]);

        let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as i32;
        let max_x = p0.0.max(p1.0).max(p2.0).ceil().min(width as f32 - 1.0) as i32;
        let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as i32;
        let max_y = p0.1.max(p1.1).max(p2.1).ceil().min(height as f32 - 1.0) as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = ((p1.0 - px) * (p2.1 - py) - (p1.1 - py) * (p2.0 - px)) / area;
                let w1 = ((p2.0 - px) * (p0.1 - py) - (p2.1 - py) * (p0.0 - px)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 >= -0.001 && w1 >= -0.001 && w2 >= -0.001 {
                    let z = w0 * p0.2 + w1 * p1.2 + w2 * p2.2;
                    let index = (y * width as i32 + x) as usize;
                    if z > z_buffer[index] {
                        z_buffer[index] = z;
                        image.put_pixel(x as u32, y as u32, color);
                    }
                }
            }
        }
    }
    image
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

/// Render front and side views and combine them.
pub fn render_two_views(
    positions: &[[f32; 3]],
    triangles: &[[u16; 3]],
    width: u32,
    height: u32,
    tint: [u8; 3],
) -> RgbImage {
    let front = render_orthographic(
        positions,
        triangles,
        View {
            horizontal: (0, 1.0),
            vertical: (2, 1.0),
            depth: (1, 1.0),
        },
        width,
        height,
        tint,
    );
    let side = render_orthographic(
        positions,
        triangles,
        View {
            horizontal: (1, 1.0),
            vertical: (2, 1.0),
            depth: (0, -1.0),
        },
        width,
        height,
        tint,
    );
    combine_side_by_side(&front, &side)
}
