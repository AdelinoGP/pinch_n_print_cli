// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/BeltTransform.cpp
//
// This file is an LLM-generated Rust port of the belt-printer kinematics,
// adapted for the Pinch 'n Print architecture. Upstream's `BeltGCode.cpp`,
// `BeltTransform.cpp` and `GCode/MachineFrameTransform.hpp` cannot be ported
// mechanically: `GCodeWriter.hpp`, `GCode.hpp`, `Print.cpp` and
// `PrintObjectSlice.cpp` do not exist in this fork. The math ports; the emit
// hooks are pnp-side (UpstreamSyncMap ticket 10, ticket 12 P2.2/P2.3).
// -----------------------------------------------------------------------------

//! Belt-printer kinematics: forward rotation, back-transform, axis remap and
//! machine-frame shear/scale.
//!
//! The forward transform (P2.2) is the rotation about `belt_slice_rotation`
//! by `belt_slice_rotation_angle`, applied to each object's placement before
//! slicing — upstream `BeltTransformPipeline::build_forward_transform`.
//!
//! The output transform (P2.3) is, in upstream's exact emit order
//! (`BeltKinematics::to_machine`):
//!
//! 1. inverse rotation (the forward transform's transpose) — `BeltBackTransform`;
//! 2. `gcode_remap_*` axis remap, including the `rev_*` build-volume offset
//!    computed from `printable_area` (X/Y) or `printable_height` (Z);
//! 3. machine-frame shear `cot(tilt)` and scale `1/|sin(tilt)|` derived from
//!    the effective tilt — `MachineFrameTransform`.
//!
//! The effective tilt is `belt_slice_rotation_angle` (v1: `belt_frame_tilt_decouple`
//! is out of scope and defaults to false). P2.4's tilt-mismatch refusal lives
//! in [`slicer_ir::ResolvedConfig::belt_config`].
//!
//! `belt_printer = 0` makes every function here the identity.

use crate::{
    resolved_config::BeltConfig, GCodeCommand, GCodeIR, MeshIR, Point3, Transform3d,
};

fn deg2rad(deg: f64) -> f64 {
    deg.to_radians()
}

/// Build the rotation matrix (column-major 4x4) about `axis` by `angle_deg`,
/// matching upstream `Eigen::AngleAxisd(angle, unit_axis).toRotationMatrix()`.
/// Identity for `none`/`z`-with-zero, or a zero angle.
fn rotation_matrix(axis: &str, angle_deg: f32) -> [f64; 16] {
    let a = deg2rad(angle_deg as f64);
    let (c, s) = (a.cos(), a.sin());
    let mut m = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ];
    match axis {
        // Rotation about X: y → c·y − s·z, z → s·y + c·z (column-major).
        "x" => {
            m[5] = c;
            m[6] = s;
            m[9] = -s;
            m[10] = c;
        }
        // Rotation about Y: x → c·x + s·z, z → −s·x + c·z.
        "y" => {
            m[0] = c;
            m[2] = -s;
            m[8] = s;
            m[10] = c;
        }
        // Rotation about Z: x → c·x − s·y, y → s·x + c·y.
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

/// Apply a column-major 4x4 matrix to a point.
fn apply_matrix(m: &[f64; 16], p: &Point3) -> Point3 {
    let (x, y, z) = (p.x as f64, p.y as f64, p.z as f64);
    Point3 {
        x: (m[0] * x + m[4] * y + m[8] * z + m[12]) as f32,
        y: (m[1] * x + m[5] * y + m[9] * z + m[13]) as f32,
        z: (m[2] * x + m[6] * y + m[10] * z + m[14]) as f32,
    }
}

/// Multiply two column-major 4x4 matrices: `a * b` applies `b` first.
fn mul_matrices(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[col * 4 + k];
            }
            out[col * 4 + row] = sum;
        }
    }
    out
}

/// Compose `new = r * old`, applying `r` in world space before `old`.
fn pre_multiply(r: &[f64; 16], old: &Transform3d) -> Transform3d {
    Transform3d {
        matrix: mul_matrices(r, &old.matrix),
    }
}

/// The forward (mesh-side) transform: the rotation only.
pub fn build_forward_transform(config: &BeltConfig) -> Transform3d {
    if !config.belt_printer {
        return Transform3d {
            matrix: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        };
    }
    Transform3d {
        matrix: rotation_matrix(&config.rotation_axis, config.rotation_angle),
    }
}

/// Apply the forward transform to every object's placement in `mesh`
/// (P2.2). Object vertices are untouched; the composed placement carries
/// the rotation into slicing, exactly as upstream's `build_forward_transform`.
///
/// `world_z_extent` and `build_volume` are recomputed from the new placement:
/// layer planning reads both, and a stale extent would slice only the
/// lower wedge of the rotated part (the pre-change height).
pub fn apply_forward_transform(mesh: &mut MeshIR, config: &BeltConfig) {
    if !config.belt_printer {
        return;
    }
    let r = build_forward_transform(config).matrix;
    for object in &mut mesh.objects {
        object.transform = pre_multiply(&r, &object.transform);
        // Recompute the world-space Z extent after the placement changed.
        object.world_z_extent = None;
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for v in &object.mesh.vertices {
            let w = apply_matrix(&object.transform.matrix, v);
            min_z = min_z.min(w.z);
            max_z = max_z.max(w.z);
        }
        if max_z > min_z {
            object.world_z_extent = Some((min_z, max_z));
        }
    }
    // Recompute the build volume as the world-space union over placed
    // vertices, so layer planning sees the rotated extents.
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
    for object in &mesh.objects {
        for v in &object.mesh.vertices {
            let w = apply_matrix(&object.transform.matrix, v);
            min.x = min.x.min(w.x);
            min.y = min.y.min(w.y);
            min.z = min.z.min(w.z);
            max.x = max.x.max(w.x);
            max.y = max.y.max(w.y);
            max.z = max.z.max(w.z);
        }
    }
    if max.x >= min.x {
        mesh.build_volume = crate::BoundingBox3 { min, max };
    }
}

/// The inverse rotation (transpose of the forward rotation matrix).
fn back_transform_matrix(config: &BeltConfig) -> [f64; 16] {
    let r = rotation_matrix(&config.rotation_axis, -config.rotation_angle);
    r
}

/// One axis-remap entry: which input axis (0=X,1=Y,2=Z) and its sign, plus
/// the build-volume max for `rev_*` variants.
fn remap_entry(value: &str) -> (usize, f64, bool) {
    match value {
        "pos_x" => (0, 1.0, false),
        "pos_y" => (1, 1.0, false),
        "pos_z" => (2, 1.0, false),
        "neg_x" => (0, -1.0, false),
        "neg_y" => (1, -1.0, false),
        "neg_z" => (2, -1.0, false),
        "rev_x" => (0, -1.0, true),
        "rev_y" => (1, -1.0, true),
        "rev_z" => (2, -1.0, true),
        _ => (0, 1.0, false),
    }
}

/// The axis-remap stage as an affine matrix (out_i = sign · in[r_i], plus
/// `vmax[r_i]` for `rev_*`). `vmax` is the build-volume max: `printable_area`
/// max for X/Y, `printable_height` for Z — upstream's `BoundingBoxf` fill.
fn remap_matrix(config: &BeltConfig, vmax: [f64; 3]) -> [f64; 16] {
    let rems = [
        remap_entry(&config.remap_x),
        remap_entry(&config.remap_y),
        remap_entry(&config.remap_z),
    ];
    let mut m = [0.0; 16];
    m[15] = 1.0;
    for (i, (axis, sign, rev)) in rems.iter().enumerate() {
        // Column-major: output row i reads input column `axis`.
        m[axis * 4 + i] = *sign;
        if *rev {
            m[12 + i] = vmax[*axis];
        }
    }
    m
}

/// The machine-frame shear/scale, derived from the effective tilt.
/// Identity for `none`/`z` axes or a near-zero angle (upstream
/// `MachineFrameTransform::init_from_config`).
fn machine_frame_matrix(config: &BeltConfig) -> [f64; 16] {
    let identity = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    if !config.belt_printer {
        return identity;
    }
    let axis = config.rotation_axis.as_str();
    if axis == "none" || axis == "z" {
        return identity;
    }
    let angle = config.rotation_angle as f64;
    if angle.abs() <= f64::EPSILON {
        return identity;
    }
    let a = deg2rad(angle);
    let sin_a = a.sin();
    if sin_a.abs() <= f64::EPSILON {
        return identity;
    }
    let cot_a = a.cos() / sin_a;
    let inv_sin = 1.0 / sin_a.abs();
    let mut m = identity;
    // Column-major storage: element (row, col) is at `col*4+row`. Upstream's
    // Eigen code writes shear(2,1), i.e. row 2 col 1 → m[1*4+2].
    if axis == "x" {
        m[1 * 4 + 2] = cot_a; // shear(2,1): Z from Y
        m[1 * 4 + 1] = inv_sin; // scale(1,1): Y
    } else {
        m[0 * 4 + 2] = -cot_a; // shear(2,0): Z from X
        m[0 * 4 + 0] = inv_sin; // scale(0,0): X
    }
    m
}

/// The full output transform `to_machine` = machine_frame ∘ remap ∘ back.
/// Computed in the bed frame: the remap's `rev_*` offset uses the bed's
/// `vmax` before the machine-frame shear moves the point (P2.3).
pub fn to_machine_matrix(config: &BeltConfig, vmax: [f64; 3]) -> [f64; 16] {
    let back = back_transform_matrix(config);
    let remap = remap_matrix(config, vmax);
    let frame = machine_frame_matrix(config);
    mul_matrices(&frame, &mul_matrices(&remap, &back))
}

/// Map one point from slicing coordinates to machine coordinates.
pub fn to_machine(config: &BeltConfig, vmax: [f64; 3], p: &Point3) -> Point3 {
    apply_matrix(&to_machine_matrix(config, vmax), p)
}

/// The inverse of `to_machine` (machine → slicing frame). Used by the
/// round-trip acceptance check.
pub fn to_slicing_matrix(config: &BeltConfig, vmax: [f64; 3]) -> [f64; 16] {
    // Invert the 3x3+translation. The back-transform is a pure rotation
    // (orthogonal), the remap a signed permutation, and the machine frame a
    // shear+scale — the analytic inverse is to reverse those steps.
    let forward_rot = rotation_matrix(&config.rotation_axis, config.rotation_angle);
    // Forward rot maps world→slicing; its transpose is the back-transform we
    // applied, so the inverse's first step is the forward rotation itself.
    let _ = forward_rot;
    // Build the inverse by inverting each affine stage in reverse order:
    // inverse machine frame, inverse remap, then forward rotation.
    let frame = machine_frame_matrix(config);
    let frame_inv = invert_affine(&frame);
    let remap = remap_matrix(config, vmax);
    let remap_inv = invert_affine(&remap);
    let fwd = mul_matrices(&forward_rot, &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    mul_matrices(&fwd, &mul_matrices(&remap_inv, &frame_inv))
}

/// Invert a 4x4 affine matrix with no perspective (last row 0,0,0,1).
fn invert_affine(m: &[f64; 16]) -> [f64; 16] {
    // 3x3 inverse via adjugate.
    let (a, b, c) = (m[0], m[4], m[8]);
    let (d, e, f) = (m[1], m[5], m[9]);
    let (g, h, i) = (m[2], m[6], m[10]);
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    let inv = 1.0 / det;
    let (ia, ib, ic) = ((e * i - f * h) * inv, (c * h - b * i) * inv, (b * f - c * e) * inv);
    let (id, ie, ig) = ((f * g - d * i) * inv, (a * i - c * g) * inv, (c * d - a * f) * inv);
    let (ig2, ih, ii) = ((d * h - e * g) * inv, (b * g - a * h) * inv, (a * e - b * d) * inv);
    let (tx, ty, tz) = (m[12], m[13], m[14]);
    let itx = -(ia * tx + ib * ty + ic * tz);
    let ity = -(id * tx + ie * ty + ig * tz);
    let itz = -(ig2 * tx + ih * ty + ii * tz);
    [
        ia, id, ig2, 0.0, ib, ie, ih, 0.0, ic, ig, ii, 0.0, itx, ity, itz, 1.0,
    ]
}

/// Rewrite every `Move` command's coordinates through `to_machine` (P2.3).
/// `belt_printer = 0` is a no-op.
pub fn apply_to_gcode(gcode: &mut GCodeIR, config: &BeltConfig, vmax: [f64; 3]) {
    if !config.belt_printer {
        return;
    }
    let m = to_machine_matrix(config, vmax);
    for command in &mut gcode.commands {
        if let GCodeCommand::Move { x, y, z, .. } = command {
            let p = Point3 {
                x: x.unwrap_or(0.0),
                y: y.unwrap_or(0.0),
                z: z.unwrap_or(0.0),
            };
            let m_p = apply_matrix(&m, &p);
            if x.is_some() {
                *x = Some(m_p.x);
            }
            if y.is_some() {
                *y = Some(m_p.y);
            }
            if z.is_some() {
                *z = Some(m_p.z);
            }
        }
    }
}

/// Test helper: the transform of the canonical belt fixture (45°/X,
/// `rev_x`/`pos_z`/`pos_y`, 256x256x260 bed).
#[cfg(test)]
pub fn fixture_config() -> BeltConfig {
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
    }
}

#[cfg(test)]
mod tests;
