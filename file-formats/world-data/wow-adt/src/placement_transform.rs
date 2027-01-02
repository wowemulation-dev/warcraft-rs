//! Placement transform math shared by ADT, WDT, and renderer consumers.

use crate::chunks::{DoodadPlacement, WmoPlacement};

/// Offset that maps model placement space to ADT world space.
pub const ZEROPOINT: f32 = 17066.666;

/// Convert raw ADT/WDT placement coordinates to engine ADT world coordinates
/// (x north, y west, z up).
#[must_use]
pub const fn placement_world_position(raw: [f32; 3]) -> [f32; 3] {
    [ZEROPOINT - raw[2], ZEROPOINT - raw[0], raw[1]]
}

/// Convert engine ADT world coordinates back to raw placement coordinates.
#[must_use]
pub const fn placement_raw_position(world: [f32; 3]) -> [f32; 3] {
    [ZEROPOINT - world[1], world[2], ZEROPOINT - world[0]]
}

fn effective_scale(scale: f32) -> f32 {
    if scale > 0.0 { scale } else { 1.0 }
}

fn rotation_columns(rotation: [f32; 3]) -> [[f32; 3]; 3] {
    [
        rotate_euler_yzx([1.0, 0.0, 0.0], rotation),
        rotate_euler_yzx([0.0, 1.0, 0.0], rotation),
        rotate_euler_yzx([0.0, 0.0, 1.0], rotation),
    ]
}

fn delta_matrix(
    old_columns: [[f32; 3]; 3],
    new_columns: [[f32; 3]; 3],
    scale_ratio: f32,
) -> [[f32; 3]; 3] {
    let mut matrix = [[0.0f32; 3]; 3];
    for row in 0..3 {
        for col in 0..3 {
            let mut sum = 0.0f32;
            for axis in 0..3 {
                sum += new_columns[axis][row] * old_columns[col][axis];
            }
            matrix[row][col] = sum * scale_ratio;
        }
    }
    matrix
}

fn apply_matrix(matrix: [[f32; 3]; 3], value: [f32; 3]) -> [f32; 3] {
    [
        matrix[0][0] * value[0] + matrix[0][1] * value[1] + matrix[0][2] * value[2],
        matrix[1][0] * value[0] + matrix[1][1] * value[1] + matrix[1][2] * value[2],
        matrix[2][0] * value[0] + matrix[2][1] * value[1] + matrix[2][2] * value[2],
    ]
}

fn transform_aabb(
    matrix: [[f32; 3]; 3],
    old_origin: [f32; 3],
    new_origin: [f32; 3],
    min: [f32; 3],
    max: [f32; 3],
) -> ([f32; 3], [f32; 3]) {
    let mut out_min = [f32::INFINITY; 3];
    let mut out_max = [f32::NEG_INFINITY; 3];
    for index in 0..8u8 {
        let corner = [
            if index & 1 == 0 { min[0] } else { max[0] },
            if index & 2 == 0 { min[1] } else { max[1] },
            if index & 4 == 0 { min[2] } else { max[2] },
        ];
        let relative = [
            corner[0] - old_origin[0],
            corner[1] - old_origin[1],
            corner[2] - old_origin[2],
        ];
        let transformed = apply_matrix(matrix, relative);
        for axis in 0..3 {
            let value = new_origin[axis] + transformed[axis];
            out_min[axis] = out_min[axis].min(value);
            out_max[axis] = out_max[axis].max(value);
        }
    }
    (out_min, out_max)
}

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

    /// Convert an ADT world point back into raw model local coordinates.
    ///
    /// Returns `None` when the transform or input contains non-finite values
    /// or the placement scale is effectively zero.
    #[must_use]
    pub fn inverse_transform_point(&self, world: [f32; 3]) -> Option<[f32; 3]> {
        let finite = world
            .iter()
            .chain(self.position.iter())
            .chain(self.rotation.iter())
            .chain(std::iter::once(&self.scale))
            .all(|value| value.is_finite());
        if !finite || self.scale.abs() <= 1e-12 {
            return None;
        }
        let file = [ZEROPOINT - world[1], world[2], ZEROPOINT - world[0]];
        let relative = [
            file[0] - self.position[0],
            file[1] - self.position[1],
            file[2] - self.position[2],
        ];
        let columns = rotation_columns(self.rotation);
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let rotated = [
            dot(columns[0], relative),
            dot(columns[1], relative),
            dot(columns[2], relative),
        ];
        let inverse_scale = 1.0 / self.scale;
        Some([
            rotated[0] * inverse_scale,
            -rotated[2] * inverse_scale,
            rotated[1] * inverse_scale,
        ])
    }

    /// Transform a world-space clip view-projection matrix into raw model
    /// local coordinates.
    ///
    /// This is the placement matrix inverse applied to the projection, used
    /// to evaluate portal and frustum visibility against raw model-space
    /// bounds.
    #[must_use]
    pub fn local_view_projection(&self, view_projection: [f32; 16]) -> Option<[f32; 16]> {
        let finite = view_projection
            .iter()
            .chain(self.position.iter())
            .chain(self.rotation.iter())
            .chain(std::iter::once(&self.scale))
            .all(|value| value.is_finite());
        if !finite || self.scale.abs() <= 1e-12 {
            return None;
        }
        let (origin, x_axis, y_axis, z_axis) = self.world_basis();
        let model_to_world = [
            x_axis[0], x_axis[1], x_axis[2], 0.0, y_axis[0], y_axis[1], y_axis[2], 0.0, z_axis[0],
            z_axis[1], z_axis[2], 0.0, origin[0], origin[1], origin[2], 1.0,
        ];
        let mut local = [0.0f32; 16];
        for column in 0..4 {
            for row in 0..4 {
                let mut sum = 0.0f32;
                for inner in 0..4 {
                    sum += view_projection[inner * 4 + row] * model_to_world[column * 4 + inner];
                }
                local[column * 4 + row] = sum;
            }
        }
        Some(local)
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

    /// Transform a world-space AABB from a previous placement transform to
    /// the current placement transform.
    ///
    /// Bounds are relative to each placement's world origin so large world
    /// coordinates do not lose precision during rotation or scaling.
    #[must_use]
    pub fn transform_world_bounds(
        previous: &Self,
        current: &Self,
        bounds_min: [f32; 3],
        bounds_max: [f32; 3],
    ) -> ([f32; 3], [f32; 3]) {
        let old_scale = effective_scale(previous.scale);
        let new_scale = effective_scale(current.scale);
        let old_transform = Self::new(previous.position, previous.rotation, old_scale);
        let new_transform = Self::new(current.position, current.rotation, new_scale);
        let (old_origin, old_x, old_y, old_z) = old_transform.world_basis();
        let (new_origin, new_x, new_y, new_z) = new_transform.world_basis();
        let old_columns = [
            [
                old_x[0] / old_scale,
                old_x[1] / old_scale,
                old_x[2] / old_scale,
            ],
            [
                old_y[0] / old_scale,
                old_y[1] / old_scale,
                old_y[2] / old_scale,
            ],
            [
                old_z[0] / old_scale,
                old_z[1] / old_scale,
                old_z[2] / old_scale,
            ],
        ];
        let new_columns = [
            [
                new_x[0] / new_scale,
                new_x[1] / new_scale,
                new_x[2] / new_scale,
            ],
            [
                new_y[0] / new_scale,
                new_y[1] / new_scale,
                new_y[2] / new_scale,
            ],
            [
                new_z[0] / new_scale,
                new_z[1] / new_scale,
                new_z[2] / new_scale,
            ],
        ];
        let matrix = delta_matrix(old_columns, new_columns, new_scale / old_scale);
        transform_aabb(matrix, old_origin, new_origin, bounds_min, bounds_max)
    }

    /// Return world-space origin and raw-basis images without large-coordinate
    /// subtraction in the caller.
    #[must_use]
    pub fn world_basis(&self) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        let origin = self.transform_point([0.0, 0.0, 0.0]);
        let delta = |v: [f32; 3]| -> [f32; 3] {
            let r = rotate_euler_yzx(v, self.rotation);
            [-r[2], -r[0], r[1]]
        };
        (
            origin,
            delta([self.scale, 0.0, 0.0]),
            delta([0.0, 0.0, -self.scale]),
            delta([0.0, self.scale, 0.0]),
        )
    }

    /// Recover a placement transform from a world-space origin and raw basis images.
    ///
    /// `origin` and the axis vectors are ADT world-space coordinates matching
    /// `transform_point([0, 0, 0])` and the differences for `[1, 0, 0]`,
    /// `[0, 1, 0]`, and `[0, 0, 1]`. Non-uniform scale or shear returns `None`.
    #[must_use]
    pub fn from_world_basis(
        origin: [f32; 3],
        x_axis: [f32; 3],
        y_axis: [f32; 3],
        z_axis: [f32; 3],
    ) -> Option<Self> {
        let finite = origin
            .iter()
            .chain(x_axis.iter())
            .chain(y_axis.iter())
            .chain(z_axis.iter())
            .all(|value| value.is_finite());
        if !finite {
            return None;
        }
        let to_file = |delta: [f32; 3]| -> [f32; 3] { [-delta[1], delta[2], -delta[0]] };
        let file_x = to_file(x_axis);
        let file_y = to_file(y_axis);
        let file_z = to_file(z_axis);
        let length = |value: [f32; 3]| -> f32 {
            (value[0] * value[0] + value[1] * value[1] + value[2] * value[2]).sqrt()
        };
        let scale = length(file_x);
        if scale <= 1e-6 || !scale.is_finite() {
            return None;
        }
        let scale_y = length(file_y);
        let scale_z = length(file_z);
        let tolerance = scale * 1e-2;
        if (scale_y - scale).abs() > tolerance || (scale_z - scale).abs() > tolerance {
            return None;
        }
        let dot = |left: [f32; 3], right: [f32; 3]| -> f32 {
            left[0] * right[0] + left[1] * right[1] + left[2] * right[2]
        };
        let limit = scale * scale * 1e-2;
        if dot(file_x, file_y).abs() > limit
            || dot(file_x, file_z).abs() > limit
            || dot(file_y, file_z).abs() > limit
        {
            return None;
        }

        // Columns of the pure Euler rotation matrix R = Ry * Rz * Rx.
        let c0 = [file_x[0] / scale, file_x[1] / scale, file_x[2] / scale];
        let c1 = [file_z[0] / scale, file_z[1] / scale, file_z[2] / scale];
        let c2 = [-file_y[0] / scale, -file_y[1] / scale, -file_y[2] / scale];

        let b = c0[1].clamp(-1.0, 1.0).asin();
        let cb = b.cos();
        let (a, c) = if cb.abs() > 1e-6 {
            ((-c0[2]).atan2(c0[0]), (-c2[1]).atan2(c1[1]))
        } else {
            (c2[0].atan2(c2[2]), 0.0)
        };
        let rotation = [(-b).to_degrees(), a.to_degrees() + 90.0, c.to_degrees()];
        let position = [ZEROPOINT - origin[1], origin[2], ZEROPOINT - origin[0]];
        Some(Self::new(position, rotation, scale))
    }
}

fn scale_field(scale: f32) -> u16 {
    if !scale.is_finite() || scale <= 0.0 {
        return 1024;
    }
    (scale * 1024.0).round().clamp(1.0, f32::from(u16::MAX)) as u16
}

impl DoodadPlacement {
    /// Apply an edited placement transform while preserving an unchanged raw scale field.
    pub fn apply_transform(&mut self, transform: &PlacementTransform) {
        self.position = transform.position;
        self.rotation = transform.rotation;
        let old_scale = if self.scale == 0 {
            1.0
        } else {
            f32::from(self.scale) / 1024.0
        };
        if (old_scale - transform.scale).abs() > 1e-4 {
            self.scale = scale_field(transform.scale);
        }
    }
}

impl WmoPlacement {
    /// Apply an edited placement transform while preserving an unchanged raw scale field.
    pub fn apply_transform(&mut self, transform: &PlacementTransform) {
        let delta = [
            transform.position[0] - self.position[0],
            transform.position[1] - self.position[1],
            transform.position[2] - self.position[2],
        ];
        self.position = transform.position;
        self.rotation = transform.rotation;
        let old_scale = if self.scale == 0 {
            1.0
        } else {
            f32::from(self.scale) / 1024.0
        };
        if (old_scale - transform.scale).abs() > 1e-4 {
            self.scale = scale_field(transform.scale);
        }
        for index in 0..3 {
            self.extents_min[index] += delta[index];
            self.extents_max[index] += delta[index];
        }
    }

    /// Apply a placement transform and update the raw MODF extents around the
    /// placement position for position, rotation, and scale changes.
    pub fn apply_transform_with_extents(&mut self, transform: &PlacementTransform) {
        let old_scale = if self.scale == 0 {
            1.0
        } else {
            f32::from(self.scale) / 1024.0
        };
        let new_scale = effective_scale(transform.scale);
        let old_columns = rotation_columns(self.rotation);
        let new_columns = rotation_columns(transform.rotation);
        let matrix = delta_matrix(old_columns, new_columns, new_scale / old_scale);
        let (min, max) = transform_aabb(
            matrix,
            self.position,
            transform.position,
            self.extents_min,
            self.extents_max,
        );
        self.position = transform.position;
        self.rotation = transform.rotation;
        if (old_scale - new_scale).abs() > 1e-4 {
            self.scale = scale_field(new_scale);
        }
        self.extents_min = min;
        self.extents_max = max;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn multiply_view_projection(matrix: [f32; 16], point: [f32; 4]) -> [f32; 4] {
        let mut out = [0.0f32; 4];
        for row in 0..4 {
            out[row] = (0..4)
                .map(|inner| matrix[inner * 4 + row] * point[inner])
                .sum();
        }
        out
    }

    #[test]
    fn local_view_projection_matches_world_projection() {
        let view_projection = [
            0.7, 0.1, -0.2, 0.0, -0.15, 0.8, 0.05, 0.0, 0.22, -0.12, 0.9, 0.0, 0.4, -0.3, 12.5, 1.0,
        ];
        let transforms = [
            PlacementTransform::new([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.0),
            PlacementTransform::new([100.0, -250.0, 42.0], [12.0, 38.5, -7.0], 1.25),
            PlacementTransform::new([-8931.635, 539.29297, 101.957016], [0.0, -212.0, 0.0], 0.75),
        ];
        for transform in transforms {
            let local_vp = transform
                .local_view_projection(view_projection)
                .expect("invertible transform");
            for raw in [[0.0, 0.0, 0.0], [12.5, -3.25, 48.0], [-250.0, 350.0, 50.0]] {
                let world = transform.transform_point(raw);
                let world_clip =
                    multiply_view_projection(view_projection, [world[0], world[1], world[2], 1.0]);
                let local_clip = multiply_view_projection(local_vp, [raw[0], raw[1], raw[2], 1.0]);
                for channel in 0..4 {
                    assert!(
                        (world_clip[channel] - local_clip[channel]).abs() < 1e-3,
                        "raw {raw:?} world {world:?} local {local_clip:?} world {world_clip:?}"
                    );
                }
            }
        }
        assert!(
            PlacementTransform::new([0.0; 3], [0.0; 3], 1.0)
                .local_view_projection([f32::NAN; 16])
                .is_none()
        );
        assert!(
            PlacementTransform::new([0.0; 3], [0.0; 3], 0.0)
                .local_view_projection(view_projection)
                .is_none()
        );
    }

    #[test]
    fn inverse_transform_point_roundtrips_rotated_scaled_placements() {
        let transforms = [
            PlacementTransform::new([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.0),
            PlacementTransform::new([100.0, -250.0, 42.0], [12.0, 38.5, -7.0], 1.25),
            PlacementTransform::new([-8931.635, 539.29297, 101.957016], [0.0, -212.0, 0.0], 0.75),
        ];
        for transform in transforms {
            for raw in [[0.0, 0.0, 0.0], [12.5, -3.25, 48.0], [-250.0, 350.0, 50.0]] {
                let world = transform.transform_point(raw);
                let recovered = transform
                    .inverse_transform_point(world)
                    .expect("invertible transform");
                for axis in 0..3 {
                    assert!(
                        (recovered[axis] - raw[axis]).abs() < 1e-3,
                        "raw {raw:?} world {world:?} recovered {recovered:?}"
                    );
                }
            }
        }
        assert!(
            PlacementTransform::new([0.0; 3], [0.0; 3], 0.0)
                .inverse_transform_point([0.0; 3])
                .is_none()
        );
        assert!(
            PlacementTransform::new([f32::NAN, 0.0, 0.0], [0.0; 3], 1.0)
                .inverse_transform_point([0.0; 3])
                .is_none()
        );
    }
}
