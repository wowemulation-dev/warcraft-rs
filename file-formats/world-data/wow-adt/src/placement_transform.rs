//! Placement transform math shared by ADT, WDT, and renderer consumers.

use crate::chunks::{DoodadPlacement, WmoPlacement};

/// Offset that maps model placement space to ADT world space.
pub const ZEROPOINT: f32 = 17066.666;

/// Transform from model local space to world space for an ADT/WDT placement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacementTransform {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: f32,
}

impl PlacementTransform {
    /// Construct a placement transform from raw placement values.
    #[must_use]
    pub fn new(position: [f32; 3], rotation: [f32; 3], scale: f32) -> Self {
        Self {
            position,
            rotation,
            scale,
        }
    }

    /// Convert a raw model vertex to ADT world coordinates (x north, y west, z up).
    ///
    /// Models are converted to the Y-up placement frame, rotated and translated
    /// there, then converted to the Z-up ADT world frame.
    #[must_use]
    pub fn transform_point(&self, raw: [f32; 3]) -> [f32; 3] {
        let v = [
            raw[0] * self.scale,
            raw[2] * self.scale,
            -raw[1] * self.scale,
        ];
        let r = rotate_euler_yzx(v, self.rotation);
        let file = [
            r[0] + self.position[0],
            r[1] + self.position[1],
            r[2] + self.position[2],
        ];
        [ZEROPOINT - file[2], ZEROPOINT - file[0], file[1]]
    }

    /// Convert a raw model normal into the ADT world frame.
    #[must_use]
    pub fn transform_normal(&self, raw: [f32; 3]) -> [f32; 3] {
        let v = [raw[0], raw[2], -raw[1]];
        let r = rotate_euler_yzx(v, self.rotation);
        let world = [-r[2], -r[0], r[1]];
        let length = (world[0] * world[0] + world[1] * world[1] + world[2] * world[2]).sqrt();
        if length > 1e-6 {
            [world[0] / length, world[1] / length, world[2] / length]
        } else {
            [0.0, 0.0, 0.0]
        }
    }
}

/// Rotate by `Ry(rot.y - 90°) * Rz(-rot.x) * Rx(rot.z)`.
fn rotate_euler_yzx(v: [f32; 3], rotation: [f32; 3]) -> [f32; 3] {
    let t1 = (rotation[1] - 90.0).to_radians();
    let t2 = (-rotation[0]).to_radians();
    let t3 = rotation[2].to_radians();

    let (s3, c3) = (t3.sin(), t3.cos());
    let x1 = v[0];
    let y1 = v[1] * c3 - v[2] * s3;
    let z1 = v[1] * s3 + v[2] * c3;

    let (s2, c2) = (t2.sin(), t2.cos());
    let x2 = x1 * c2 - y1 * s2;
    let y2 = x1 * s2 + y1 * c2;
    let z2 = z1;

    let (s1, c1) = (t1.sin(), t1.cos());
    [x2 * c1 + z2 * s1, y2, -x2 * s1 + z2 * c1]
}

impl DoodadPlacement {
    /// Build the placement transform for this MDDF doodad.
    #[must_use]
    pub fn placement_transform(&self) -> PlacementTransform {
        let scale = if self.scale == 0 {
            1.0
        } else {
            self.get_scale()
        };
        PlacementTransform::new(self.position, self.rotation, scale)
    }
}

impl WmoPlacement {
    /// Build the placement transform for this MODF WMO.
    #[must_use]
    pub fn placement_transform(&self) -> PlacementTransform {
        let scale = if self.scale == 0 {
            1.0
        } else {
            self.get_scale()
        };
        PlacementTransform::new(self.position, self.rotation, scale)
    }
}
