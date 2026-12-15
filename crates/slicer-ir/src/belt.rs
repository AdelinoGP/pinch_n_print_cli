// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source paths: src/libslic3r/BeltTransform.cpp,
// src/libslic3r/BeltSliceStrategy.cpp, src/libslic3r/GCode/BeltKinematics.cpp,
// src/libslic3r/GCode/MachineFrameTransform.cpp
//
// Upstream's `BeltGCode.cpp`, `BeltTransform.cpp` and
// `GCode/MachineFrameTransform.hpp` cannot be ported mechanically:
// `GCodeWriter.hpp`, `GCode.hpp`, `Print.cpp` and `PrintObjectSlice.cpp` do not
// exist in this fork. The math ports; the hooks are pnp-side (UpstreamSyncMap
// ticket 10).
// -----------------------------------------------------------------------------

//! Belt-printer kinematics: forward rotation + lift, back-transform, axis
//! remap and machine-frame shear/scale.
//!
//! # Frames
//!
//! * **Bed frame** — the plate as the GUI shows it: the belt surface is
//!   `z = 0`, Y runs along the belt.
//! * **Slicing frame** — the bed frame rotated about `belt_slice_rotation` by
//!   `belt_slice_rotation_angle` (upstream `build_forward_transform`), then
//!   lifted by one plate-wide `z_shift` so the lowest belt-floor point under
//!   the scene sits at `z = 0`. Layers are horizontal planes here, i.e. planes
//!   tilted at the belt angle in the bed frame.
//! * **Machine frame** — what the firmware receives.
//!
//! The rotation is about the world origin and the lift is one rigid
//! translation for the whole plate, so every object keeps its placement
//! relative to the others and to the belt. Upstream lifts each `PrintObject`
//! separately and then has to re-align their layer grids
//! (`_align_belt_purge_layers`); pnp slices on one global grid, so a single
//! lift needs no re-alignment.
//!
//! # Output transform
//!
//! `to_machine` is, in upstream's emit order (`BeltKinematics::to_machine`):
//!
//! 1. undo the lift, then the inverse rotation — slicing → bed frame;
//! 2. `gcode_remap_*` axis remap, including the `rev_*` build-volume offset
//!    (bed max X/Y from `bed_shape`, `printable_height` for Z), computed in the
//!    bed frame before the shear moves the point;
//! 3. machine-frame shear `cot(tilt)` and scale `1/|sin(tilt)|`.
//!
//! `belt_printer = 0` makes every function here the identity.

use crate::{
    resolved_config::BeltConfig, GCodeCommand, GCodeIR, IndexedTriangleSet, MeshIR, ObjectConfig,
    ObjectMesh, Point3, Transform3d,
};

/// Synthetic object ID for the auto-generated belt purge prism.
pub const BELT_PURGE_TOWER_OBJECT_ID: &str = "__belt_purge_tower__";

/// Column-major 4x4 identity.
pub const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// Rotation about `axis` by `angle_deg` (column-major 4x4), matching upstream
/// `Eigen::AngleAxisd(angle, unit_axis).toRotationMatrix()`.
fn rotation_matrix(axis: &str, angle_deg: f32) -> [f64; 16] {
    let a = f64::from(angle_deg).to_radians();
    let (c, s) = (a.cos(), a.sin());
    let mut m = IDENTITY;
    match axis {
        // y → c·y − s·z, z → s·y + c·z
        "x" => {
            m[5] = c;
            m[6] = s;
            m[9] = -s;
            m[10] = c;
        }
        // x → c·x + s·z, z → −s·x + c·z
        "y" => {
            m[0] = c;
            m[2] = -s;
            m[8] = s;
            m[10] = c;
        }
        // x → c·x − s·y, y → s·x + c·y
        "z" => {
            m[0] = c;
            m[1] = s;
            m[4] = -s;
            m[5] = c;
        }
        _ => {}
    }
    m
}

fn translation_z(dz: f64) -> [f64; 16] {
    let mut m = IDENTITY;
    m[14] = dz;
    m
}

/// Apply a column-major 4x4 matrix to a point (f64 throughout).
fn apply(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = p;
    [
        m[0] * x + m[4] * y + m[8] * z + m[12],
        m[1] * x + m[5] * y + m[9] * z + m[13],
        m[2] * x + m[6] * y + m[10] * z + m[14],
    ]
}

fn apply_point(m: &[f64; 16], p: &Point3) -> Point3 {
    let [x, y, z] = apply(m, [f64::from(p.x), f64::from(p.y), f64::from(p.z)]);
    Point3 {
        x: x as f32,
        y: y as f32,
        z: z as f32,
    }
}

/// `a * b` (column-major): applies `b` first.
fn mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

/// An object transform, honouring the host's "all-zero matrix means
/// identity" convention (`slicer_model_io::loader::object_world_z_extent`).
/// Pre-multiplying a zero matrix would otherwise erase the rotation.
fn effective_matrix(t: &Transform3d) -> [f64; 16] {
    if t.matrix.iter().all(|v| *v == 0.0) {
        IDENTITY
    } else {
        t.matrix
    }
}

/// The belt floor in the rotated (unlifted) slicing frame:
/// `z_floor = shear · u`, `u` the from-axis coordinate (0 = X, 1 = Y). It is
/// the image of the bed plane `z = 0` under the rotation — upstream
/// `belt_floor_shear`. `None` when the rotation does not tilt the belt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeltFloor {
    /// `tan(angle)` for an X rotation, `−tan(angle)` for a Y rotation.
    pub shear: f64,
    /// Slicing-frame axis the floor rises along: 0 = X, 1 = Y.
    pub from_axis: usize,
}

impl BeltFloor {
    /// Upstream `belt_floor_shear` / `BeltTransformPipeline::floor_shear`.
    #[must_use]
    pub fn from_config(config: &BeltConfig) -> Option<Self> {
        if !config.belt_printer || !config.has_rotation() {
            return None;
        }
        let a = f64::from(config.rotation_angle).to_radians();
        let (s, c) = (a.sin(), a.cos());
        if c.abs() <= 1e-9 {
            return None;
        }
        let floor = match config.rotation_axis.as_str() {
            "x" => Self {
                shear: s / c,
                from_axis: 1,
            },
            "y" => Self {
                shear: -s / c,
                from_axis: 0,
            },
            _ => return None,
        };
        (floor.shear.abs() > 1e-9).then_some(floor)
    }

    /// Floor Z under a rotated, unlifted point.
    #[must_use]
    pub fn z_at(&self, p: [f64; 3]) -> f64 {
        self.shear * p[self.from_axis]
    }

    /// Upstream `BeltTransformPipeline::frame_margin`: how far below the lowest
    /// floor point under the footprint the slicing frame starts, so a support
    /// base reaching ahead of a leading overhang still has layers to be
    /// trimmed on — 10 mm along the belt.
    #[must_use]
    pub fn frame_margin(&self) -> f64 {
        10.0 * self.shear.abs()
    }
}

/// Belt floor plane in the lifted slicing frame:
/// `z_floor(u) = shear · u + z_shift + support_floor_offset`, where
/// `u = p[from_axis]` (`0 = X`, `1 = Y`).
///
/// A slicing-frame point `(x, y, z)` lies above (or on) the belt when
/// `z >= z_floor(u)` — equivalently `u <= u_floor(z)` when `shear > 0`, or
/// `u >= u_floor(z)` when `shear < 0`, where
/// `u_floor(z) = (z - z_shift - support_floor_offset) / shear`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeltFloorContext {
    /// Underlying rotation-derived floor shear and axis.
    pub floor: BeltFloor,
    /// Plate-wide slicing-frame lift (`belt_z_shift`, mm).
    pub z_shift: f64,
    /// Diagnostic / tuning offset (`belt_support_floor_offset`, mm; negative
    /// lowers the floor).
    pub support_floor_offset: f64,
}

impl BeltFloorContext {
    /// Build from a [`BeltConfig`]. Returns `None` when belt mode is off or the
    /// rotation does not tilt the belt.
    #[must_use]
    pub fn from_config(config: &BeltConfig) -> Option<Self> {
        BeltFloor::from_config(config).map(|floor| Self {
            floor,
            z_shift: f64::from(config.z_shift),
            support_floor_offset: f64::from(config.support_floor_offset),
        })
    }

    /// Slicing-frame floor height at `(x, y)` (mm).
    #[must_use]
    pub fn z_floor_at_xy(&self, x: f64, y: f64) -> f64 {
        let u = if self.floor.from_axis == 0 { x } else { y };
        self.floor.shear * u + self.z_shift + self.support_floor_offset
    }

    /// Whether slicing-frame point `(x, y, z)` lies on or above the belt floor.
    #[must_use]
    pub fn is_above_floor(&self, x: f64, y: f64, z: f64) -> bool {
        z >= self.z_floor_at_xy(x, y) - 1e-6
    }

    /// Coordinate along `from_axis` where the belt plane intersects slicing
    /// plane `z` (mm).
    #[must_use]
    pub fn u_floor_at_z(&self, z: f64) -> f64 {
        (z - self.z_shift - self.support_floor_offset) / self.floor.shear
    }

    /// Axis-aligned half-plane bounds `[u_min, u_max]` (mm) on `from_axis` for
    /// the valid region above the belt floor at slicing height `z`, clamped to
    /// the padded polygon span `[span_min, span_max]`.
    ///
    /// Returns:
    /// - `FloorHalfPlane::AllAbove` when `[span_min, span_max]` is entirely
    ///   above the floor (caller can skip clipping).
    /// - `FloorHalfPlane::AllBelow` when `[span_min, span_max]` is entirely
    ///   below the floor (caller can return empty without clipping).
    /// - `FloorHalfPlane::Clipped(lo, hi)` when the floor cuts through the
    ///   span; the valid region is `u in [lo, hi]`.
    #[must_use]
    pub fn half_plane_span(
        &self,
        z: f64,
        span_min: f64,
        span_max: f64,
        pad: f64,
    ) -> FloorHalfPlane {
        let u_cut = self.u_floor_at_z(z);
        if self.floor.shear > 0.0 {
            if span_max <= u_cut + 1e-6 {
                FloorHalfPlane::AllAbove
            } else if span_min >= u_cut - 1e-6 {
                FloorHalfPlane::AllBelow
            } else {
                FloorHalfPlane::Clipped(span_min - pad, u_cut)
            }
        } else if span_min >= u_cut - 1e-6 {
            FloorHalfPlane::AllAbove
        } else if span_max <= u_cut + 1e-6 {
            FloorHalfPlane::AllBelow
        } else {
            FloorHalfPlane::Clipped(u_cut, span_max + pad)
        }
    }

    /// Interval `[u_lo, u_hi]` (mm) along `from_axis` where the belt floor
    /// passes through the vertical slab `[z - dz, z]`, i.e. the belt-contact
    /// band of a layer of thickness `dz` at slicing height `z`.
    #[must_use]
    pub fn contact_band_u(&self, z: f64, dz: f64) -> (f64, f64) {
        let a = self.u_floor_at_z(z - dz);
        let b = self.u_floor_at_z(z);
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }
}

/// Classification of a 1D span along `from_axis` against the belt floor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FloorHalfPlane {
    /// Entire span lies on or above the belt floor.
    AllAbove,
    /// Entire span lies below the belt floor.
    AllBelow,
    /// Floor cuts through the span; valid region is `[lo, hi]` (mm).
    Clipped(f64, f64),
}

/// The forward (mesh-side) rotation, without the lift.
#[must_use]
pub fn build_forward_transform(config: &BeltConfig) -> Transform3d {
    let matrix = if config.belt_printer {
        rotation_matrix(&config.rotation_axis, config.rotation_angle)
    } else {
        IDENTITY
    };
    Transform3d { matrix }
}

/// Inject a synthetic belt purge prism beside the printed parts in the bed
/// frame (BEFORE [`apply_forward_transform`]) when `belt_printer` and
/// `belt_purge_tower_enabled` are both active.
///
/// Because the prism is injected in the bed frame ahead of the forward
/// transform, it rotates, lifts, slices on the global layer grid, and
/// back-transforms through `to_machine` identically to real parts — matching
/// upstream `BeltPurgeTower` (whose G-code must go through the belt transform).
///
/// Its height scales inversely with `belt_purge_tower_width` from
/// `purge_volume_mm3`: a wider prism results in a shorter one.
///
/// Returns the bed-frame `(min, max)` bounds of the injected prism, or `None`
/// when inactive or `mesh.objects` is empty.
pub fn inject_belt_purge_prism(
    mesh: &mut MeshIR,
    config: &BeltConfig,
    bed_shape: &[f64],
    purge_volume_mm3: f32,
    layer_height: f32,
) -> Option<([f32; 3], [f32; 3])> {
    if !config.belt_printer || !config.purge_tower_enabled || mesh.objects.is_empty() {
        return None;
    }
    if mesh
        .objects
        .iter()
        .any(|o| o.id == BELT_PURGE_TOWER_OBJECT_ID)
    {
        return None;
    }
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for obj in &mesh.objects {
        let m = effective_matrix(&obj.transform);
        for v in &obj.mesh.vertices {
            let w = apply(&m, [f64::from(v.x), f64::from(v.y), f64::from(v.z)]);
            min_x = min_x.min(w[0]);
            max_x = max_x.max(w[0]);
            min_y = min_y.min(w[1]);
            max_y = max_y.max(w[1]);
        }
    }
    if !min_x.is_finite() {
        return None;
    }

    let width = f64::from(config.purge_tower_width.max(4.0));
    let clearance = 5.0_f64;
    let [bed_max_x, _] = bed_max_xy(bed_shape);
    let x0 = if bed_max_x <= 0.0 || max_x + clearance + width <= bed_max_x {
        max_x + clearance
    } else {
        (min_x - clearance - width).max(0.0)
    };
    let x1 = x0 + width;
    let y0 = min_y;
    let y1 = max_y.max(min_y + 10.0);

    let sin_a = f64::from(config.rotation_angle)
        .to_radians()
        .sin()
        .abs()
        .max(0.1);
    let lh = f64::from(layer_height.max(0.1));
    let vol = f64::from(purge_volume_mm3.max(1.0));
    // Layer cross-section along the belt is width * (lh / sin_a); scale height
    // inversely with width so wider prisms are shorter.
    let height =
        (vol / (width * (lh / sin_a))).clamp(4.0, f64::from(config.printable_height.max(10.0)));

    let verts = vec![
        Point3 {
            x: x0 as f32,
            y: y0 as f32,
            z: 0.0,
        },
        Point3 {
            x: x1 as f32,
            y: y0 as f32,
            z: 0.0,
        },
        Point3 {
            x: x1 as f32,
            y: y1 as f32,
            z: 0.0,
        },
        Point3 {
            x: x0 as f32,
            y: y1 as f32,
            z: 0.0,
        },
        Point3 {
            x: x0 as f32,
            y: y0 as f32,
            z: height as f32,
        },
        Point3 {
            x: x1 as f32,
            y: y0 as f32,
            z: height as f32,
        },
        Point3 {
            x: x1 as f32,
            y: y1 as f32,
            z: height as f32,
        },
        Point3 {
            x: x0 as f32,
            y: y1 as f32,
            z: height as f32,
        },
    ];
    let indices: Vec<u32> = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ];
    mesh.objects.push(ObjectMesh {
        id: BELT_PURGE_TOWER_OBJECT_ID.to_string(),
        mesh: IndexedTriangleSet {
            vertices: verts,
            indices,
        },
        transform: Transform3d { matrix: IDENTITY },
        config: ObjectConfig::default(),
        modifier_volumes: Vec::new(),
        paint_data: None,
        world_z_extent: Some((0.0, height as f32)),
    });
    Some((
        [x0 as f32, y0 as f32, 0.0],
        [x1 as f32, y1 as f32, height as f32],
    ))
}

/// Rotate every object's placement into the slicing frame and lift the whole
/// plate by one `z_shift` (P2.2). Returns the lift, which the caller must
/// publish as `belt_z_shift` so `to_machine` and the belt-floor-aware modules
/// see the same frame. `belt_printer = 0` is a no-op returning `0.0`.
///
/// The lift is measured to the lowest point of the support region, not of
/// the mesh (upstream `BeltSliceStrategy::apply_preslice_transforms`): the
/// belt floor under the leading end of an overhang lies below every vertex,
/// and supports must be able to reach it. `frame_margin` is subtracted on top.
/// Unlike upstream the lift is also applied when the scene floats above
/// `z = 0` — pnp rotates plate coordinates about the world origin, so a part
/// placed mid-plate lands tens of millimetres up and would otherwise slice
/// through a long run of empty layers.
///
/// Each object's `world_z_extent` becomes `(0, z_max)`: layer planning lays
/// layers from `z = 0` up to the object's height, and in belt mode every
/// object's slicing frame starts at the belt floor, not at its own lowest
/// vertex. The layers between the floor and the object's first vertex come
/// out empty, which the pipeline already tolerates (the leading corner of a
/// tilted part is a point).
pub fn apply_forward_transform(mesh: &mut MeshIR, config: &BeltConfig) -> f32 {
    if !config.belt_printer {
        return 0.0;
    }
    let r = rotation_matrix(&config.rotation_axis, config.rotation_angle);
    let floor = BeltFloor::from_config(config);

    let mut min_z = f64::INFINITY;
    for object in &mut mesh.objects {
        object.transform = Transform3d {
            matrix: mul(&r, &effective_matrix(&object.transform)),
        };
        for v in &object.mesh.vertices {
            let w = apply(
                &object.transform.matrix,
                [f64::from(v.x), f64::from(v.y), f64::from(v.z)],
            );
            min_z = min_z.min(w[2]);
            if let Some(floor) = floor {
                min_z = min_z.min(floor.z_at(w));
            }
        }
    }
    if !min_z.is_finite() {
        return 0.0;
    }
    if let Some(floor) = floor {
        min_z -= floor.frame_margin();
    }
    let z_shift = -min_z;
    let lift = translation_z(z_shift);

    let mut min = Point3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    };
    let mut max = Point3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    };
    for object in &mut mesh.objects {
        object.transform = Transform3d {
            matrix: mul(&lift, &object.transform.matrix),
        };
        let mut obj_max_z = f32::NEG_INFINITY;
        for v in &object.mesh.vertices {
            let w = apply_point(&object.transform.matrix, v);
            obj_max_z = obj_max_z.max(w.z);
            min.x = min.x.min(w.x);
            min.y = min.y.min(w.y);
            min.z = min.z.min(w.z);
            max.x = max.x.max(w.x);
            max.y = max.y.max(w.y);
            max.z = max.z.max(w.z);
        }
        object.world_z_extent = (obj_max_z > 0.0).then_some((0.0, obj_max_z));
    }
    // `MeshIR::build_volume` is the model AABB (not the plate); keep it
    // describing the geometry layer planning will actually slice.
    if max.x >= min.x {
        mesh.build_volume = crate::BoundingBox3 { min, max };
    }
    z_shift as f32
}

/// Bed max X/Y for the `rev_*` remap offset, from the flattened `bed_shape`
/// polygon `[x0, y0, x1, y1, …]` the GUI sends (upstream reads
/// `BoundingBoxf(printable_area).max`). The GUI's identity pass collapses
/// `printable_area` to its first point, so `bed_shape` is the only full-fidelity
/// carrier of the plate outline on the wire.
#[must_use]
pub fn bed_max_xy(bed_shape: &[f64]) -> [f64; 2] {
    let mut max = [f64::NEG_INFINITY; 2];
    for pair in bed_shape.chunks_exact(2) {
        max[0] = max[0].max(pair[0]);
        max[1] = max[1].max(pair[1]);
    }
    if max[0].is_finite() && max[1].is_finite() {
        max
    } else {
        [0.0, 0.0]
    }
}

/// Slicing → bed frame: undo the lift, then the rotation.
fn back_transform_matrix(config: &BeltConfig) -> [f64; 16] {
    let inverse_rotation = rotation_matrix(&config.rotation_axis, -config.rotation_angle);
    mul(
        &inverse_rotation,
        &translation_z(-f64::from(config.z_shift)),
    )
}

/// `(input axis, sign, reversed)` for one `gcode_remap_*` value. Values are
/// validated by `BeltConfig` parsing, so the fallback arm is unreachable for
/// a parsed config.
fn remap_entry(value: &str) -> (usize, f64, bool) {
    let axis = match value.as_bytes().last() {
        Some(b'x') => 0,
        Some(b'y') => 1,
        _ => 2,
    };
    match value.get(..3) {
        Some("neg") => (axis, -1.0, false),
        Some("rev") => (axis, -1.0, true),
        _ => (axis, 1.0, false),
    }
}

/// The axis remap as an affine matrix: `out_i = sign · in[axis_i]`, plus
/// `vmax[axis_i]` for `rev_*` (upstream `GCodeWriter::apply_axis_remap`).
fn remap_matrix(config: &BeltConfig, vmax: [f64; 3]) -> [f64; 16] {
    let mut m = [0.0; 16];
    m[15] = 1.0;
    for (i, value) in [&config.remap_x, &config.remap_y, &config.remap_z]
        .into_iter()
        .enumerate()
    {
        let (axis, sign, rev) = remap_entry(value);
        m[axis * 4 + i] = sign;
        if rev {
            m[12 + i] = vmax[axis];
        }
    }
    m
}

/// Machine-frame shear/scale from the effective frame tilt — the belt angle,
/// or `belt_frame_tilt_angle` when decoupled (upstream
/// `MachineFrameTransform::init_from_config`): for an X tilt
/// `(x, y, z) → (x, y/|sin a|, z + y·cot a)`; for a Y tilt the same on X with
/// the shear negated. Identity for `none`/`z` or a degenerate angle.
fn machine_frame_matrix(config: &BeltConfig) -> [f64; 16] {
    if !config.belt_printer || !matches!(config.rotation_axis.as_str(), "x" | "y") {
        return IDENTITY;
    }
    let a = f64::from(config.frame_tilt()).to_radians();
    let sin_a = a.sin();
    if sin_a.abs() <= 1e-9 {
        return IDENTITY;
    }
    let cot_a = a.cos() / sin_a;
    let inv_sin = 1.0 / sin_a.abs();
    let mut m = IDENTITY;
    match config.rotation_axis.as_str() {
        "x" => {
            m[4 + 2] = cot_a; // shear(2,1): Z from Y
            m[4 + 1] = inv_sin; // scale(1,1): Y
        }
        "y" => {
            m[2] = -cot_a; // shear(2,0): Z from X
            m[0] = inv_sin; // scale(0,0): X
        }
        _ => return IDENTITY,
    }
    m
}

/// `to_machine = machine_frame ∘ remap ∘ back` as one matrix.
#[must_use]
pub fn to_machine_matrix(config: &BeltConfig, vmax: [f64; 3]) -> [f64; 16] {
    if !config.belt_printer {
        return IDENTITY;
    }
    let back = back_transform_matrix(config);
    let remap = remap_matrix(config, vmax);
    mul(&machine_frame_matrix(config), &mul(&remap, &back))
}

/// Map one slicing-frame point to machine coordinates.
#[must_use]
pub fn to_machine(config: &BeltConfig, vmax: [f64; 3], p: &Point3) -> Point3 {
    apply_point(&to_machine_matrix(config, vmax), p)
}

/// Rewrite every `Move` through `to_machine` (P2.3), emitting full XYZ on
/// every move.
///
/// The remap and shear mix axes — machine Z depends on bed Y *and* Z — so an
/// axis the slicing-frame move leaves out still changes in the machine frame.
/// The rewrite therefore tracks the full slicing-frame position and writes all
/// three machine axes, as upstream's belt writer does
/// (`BeltKinematics::must_emit_all_axes`). A move that changes position before
/// all three axes have been stated cannot be mapped and is an error, never a
/// guess. Moves that state no axis (pure E/F) are left alone.
///
/// # Errors
///
/// Returns the index of the first move issued before the position is fully
/// known.
pub fn apply_to_gcode(
    gcode: &mut GCodeIR,
    config: &BeltConfig,
    vmax: [f64; 3],
) -> Result<(), String> {
    if !config.belt_printer {
        return Ok(());
    }
    let m = to_machine_matrix(config, vmax);
    let mut pos: [Option<f32>; 3] = [None; 3];
    for (index, command) in gcode.commands.iter_mut().enumerate() {
        let GCodeCommand::Move { x, y, z, .. } = command else {
            continue;
        };
        if x.is_none() && y.is_none() && z.is_none() {
            continue;
        }
        for (slot, value) in pos.iter_mut().zip([*x, *y, *z]) {
            if value.is_some() {
                *slot = value;
            }
        }
        let [Some(px), Some(py), Some(pz)] = pos else {
            return Err(format!(
                "belt printer: G-code move #{index} changes position before X, Y and Z are all known; \
                 the machine-frame transform needs the full position"
            ));
        };
        let out = apply_point(
            &m,
            &Point3 {
                x: px,
                y: py,
                z: pz,
            },
        );
        *x = Some(out.x);
        *y = Some(out.y);
        *z = Some(out.z);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn fixture_config() -> BeltConfig {
    // exhaustive: committed belt fixture whose field list must stay compiler-enforced for crates/slicer-ir/src/belt/tests.rs
    BeltConfig {
        belt_printer: true,
        infinite_y: true,
        rotation_axis: "x".to_string(),
        rotation_angle: 45.0,
        tilt: 45.0,
        remap_x: "rev_x".to_string(),
        remap_y: "pos_z".to_string(),
        remap_z: "pos_y".to_string(),
        printable_height: 260.0,
        extruder_ids: vec![1],
        z_shift: 0.0,
        tilt_y: 0.0,
        frame_tilt_decouple: false,
        frame_tilt_angle: 45.0,
        support_floor_offset: 0.0,
        purge_tower_enabled: false,
        purge_tower_width: 35.0,
    }
}

#[cfg(test)]
mod tests;
