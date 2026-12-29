// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Host-side port of canonical `get_path_of_change_filament` (`GCode.cpp`).
//!
//! Computes the three filament-change travel points (`travel_point_1..3`)
//! that canonical publishes to the `change_filament_gcode` placeholder
//! resolution. The host runs this once per multi-tool slice and injects the
//! six resulting `travel_point_*` config keys into `config_source` (the
//! `slice_has_paint` host-injected-key pattern); `machine-gcode-emit`
//! declares those keys so its existing `config.keys()` substitution sweep
//! resolves them without a third placeholder source (ADR-0050 §2).
//!
//! The algorithm is a verbatim port of canonical:
//!
//! - Safe default `(54,0), (54,0), (54,245)` when `start_end_points` is
//!   malformed (not exactly two points) or `bed_exclude_area` is not exactly
//!   four points (including absent).
//! - `cutter_area_y = bed_exclude_area[2].y + 2` (the canonical function also
//!   computes `cutter_area_x` from point 2's X, but never reads it).
//! - Per object interval `[min.x - 2, max.x + 2]`, merged with overlapping or
//!   touching intervals; `can_travel_form_left` turns false when an object's
//!   `min.x < start_x && min.y < cutter_area_y`.
//! - Available intervals over `[0, 255]` and the four-branch `new_path`
//!   selection.
//! - Left-travel (`new_path < start_x` → `(start_x, cutter_y)`,
//!   `(new_path, cutter_y)`, `(new_path, end_y)`) versus right-travel
//!   (`(new_path, 0)`, `(new_path, 0)`, `(new_path, end_y)`).

use slicer_ir::{ObjectMesh, Transform3d};

/// Canonical safe-default travel points returned when inputs are malformed.
pub const SAFE_DEFAULT_TRAVEL_POINTS: [(f64, f64); 3] = [(54.0, 0.0), (54.0, 0.0), (54.0, 245.0)];

/// Canonical default for `start_end_points` when the key is absent:
/// `(30,-3), (54,245)` flattened as `[x0, y0, x1, y1]`.
pub const DEFAULT_START_END_POINTS: [f64; 4] = [30.0, -3.0, 54.0, 245.0];

/// World-space XY bounding box of one object, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectXyBounds {
    /// Minimum X.
    pub min_x: f64,
    /// Minimum Y.
    pub min_y: f64,
    /// Maximum X.
    pub max_x: f64,
    /// Maximum Y.
    pub max_y: f64,
}

/// Compute an object's world-space XY bounding box, applying its `transform`.
///
/// Uses the same zero-matrix-is-identity convention as the mesh loader
/// (`object_world_z_extent`). Returns `None` for an empty mesh or one with no
/// finite vertex coordinates.
#[must_use]
pub fn object_world_xy_bounds(object: &ObjectMesh) -> Option<ObjectXyBounds> {
    if object.mesh.vertices.is_empty() {
        return None;
    }
    let m = &object.transform.matrix;
    let identity = Transform3d::is_all_zero_matrix(m);
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    for v in &object.mesh.vertices {
        let (x, y) = if identity {
            (f64::from(v.x), f64::from(v.y))
        } else {
            let vx = f64::from(v.x);
            let vy = f64::from(v.y);
            let vz = f64::from(v.z);
            (
                m[0] * vx + m[4] * vy + m[8] * vz + m[12],
                m[1] * vx + m[5] * vy + m[9] * vz + m[13],
            )
        };
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        any = true;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    if !any || !min_x.is_finite() || !max_x.is_finite() || !min_y.is_finite() || !max_y.is_finite()
    {
        return None;
    }
    Some(ObjectXyBounds {
        min_x,
        min_y,
        max_x,
        max_y,
    })
}

/// Canonical `get_path_of_change_filament` as a pure function.
///
/// `start_end_points` is `None` when the key is absent (canonical default
/// `[(30,-3), (54,245)]` applies); `Some(values)` expects the flattened
/// `[x0, y0, x1, y1]` form, and any other length yields the safe default.
/// `bed_exclude_area` expects the flattened four-point form
/// `[x0, y0, x1, y1, x2, y2, x3, y3]`; absent or any other length yields the
/// safe default. `objects` carries every printed object's world-space XY
/// bounds.
#[must_use]
pub fn compute_travel_path(
    start_end_points: Option<&[f64]>,
    bed_exclude_area: Option<&[f64]>,
    objects: &[ObjectXyBounds],
) -> [(f64, f64); 3] {
    let points: [f64; 4] = match start_end_points {
        None => DEFAULT_START_END_POINTS,
        Some(values) if values.len() == 4 && values.iter().all(|value| value.is_finite()) => {
            [values[0], values[1], values[2], values[3]]
        }
        Some(_) => return SAFE_DEFAULT_TRAVEL_POINTS,
    };
    let excluse_area: &[f64] = match bed_exclude_area {
        Some(values) if values.len() == 8 && values.iter().all(|value| value.is_finite()) => values,
        _ => return SAFE_DEFAULT_TRAVEL_POINTS,
    };

    let start_x_position = points[0];
    let end_x_position = points[2];
    let end_y_position = points[3];
    // Canonical: `cutter_area_x = excluse_area[2].x() + 2` is dead code;
    // `cutter_area_y = excluse_area[2].y() + 2` is the only used coordinate.
    let cutter_area_y = excluse_area[5] + 2.0;

    let mut can_travel_form_left = true;
    let mut object_intervals: Vec<(f64, f64)> = Vec::new();
    for object in objects {
        if !object.min_x.is_finite()
            || !object.min_y.is_finite()
            || !object.max_x.is_finite()
            || !object.max_y.is_finite()
        {
            continue;
        }
        if object.min_x < start_x_position && object.min_y < cutter_area_y {
            can_travel_form_left = false;
        }
        let scope = (object.min_x - 2.0, object.max_x + 2.0);
        if object_intervals.is_empty() {
            object_intervals.push(scope);
            continue;
        }
        let mut new_object_intervals: Vec<(f64, f64)> = Vec::new();
        let mut intervals_intersect = false;
        let mut new_merged_scope = (0.0_f64, 0.0_f64);
        for object_interval in &object_intervals {
            if object_interval.1 >= scope.0 && object_interval.0 <= scope.1 {
                if intervals_intersect {
                    new_merged_scope = (
                        object_interval.0.min(new_merged_scope.0),
                        object_interval.1.max(new_merged_scope.1),
                    );
                } else {
                    new_merged_scope = (
                        object_interval.0.min(scope.0),
                        object_interval.1.max(scope.1),
                    );
                }
                intervals_intersect = true;
            } else {
                new_object_intervals.push(*object_interval);
            }
        }
        if intervals_intersect {
            new_object_intervals.push(new_merged_scope);
            object_intervals = new_object_intervals;
        } else {
            object_intervals.push(scope);
        }
    }

    object_intervals.sort_by(|left, right| left.0.total_cmp(&right.0));
    let mut available_intervals: Vec<(f64, f64)> = Vec::new();
    let mut start_position = 0.0_f64;
    for object_interval in &object_intervals {
        if object_interval.0 > start_position {
            available_intervals.push((start_position, object_interval.0));
        }
        start_position = object_interval.1;
    }
    available_intervals.push((start_position, 255.0));

    let mut new_path = 255.0_f64;
    for available_interval in &available_intervals {
        if available_interval.0 > end_x_position {
            let distance = available_interval.0 - end_x_position;
            new_path = if (end_x_position - new_path).abs() < distance {
                new_path
            } else {
                available_interval.0
            };
            break;
        } else if available_interval.1 >= end_x_position {
            new_path = end_x_position;
            break;
        } else if !can_travel_form_left && available_interval.1 < start_x_position {
            continue;
        } else {
            new_path = available_interval.1;
        }
    }

    if new_path < start_x_position {
        [
            (start_x_position, cutter_area_y),
            (new_path, cutter_area_y),
            (new_path, end_y_position),
        ]
    } else {
        [(new_path, 0.0), (new_path, 0.0), (new_path, end_y_position)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT_EXCLUSION: [f64; 8] = [0.0, 0.0, 20.0, 0.0, 20.0, 20.0, 0.0, 20.0];
    const START_END: [f64; 4] = [30.0, -3.0, 54.0, 245.0];

    fn bounds(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> ObjectXyBounds {
        ObjectXyBounds {
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }

    /// AC-10: object interval [48, 62] blocks the direct path; canonical
    /// returns the left-travel points (48, 0), (48, 0), (48, 245).
    #[test]
    fn ac10_blocking_object_produces_canonical_left_points() {
        let objects = [bounds(50.0, 10.0, 60.0, 20.0)];
        let got = compute_travel_path(Some(&START_END), Some(&RECT_EXCLUSION), &objects);
        assert_eq!(got, [(48.0, 0.0), (48.0, 0.0), (48.0, 245.0)]);
    }

    /// AC-10: same inputs with bed_exclude_area absent return the canonical
    /// safe-default path.
    #[test]
    fn ac10_absent_bed_exclude_area_returns_safe_default() {
        let objects = [bounds(50.0, 10.0, 60.0, 20.0)];
        let got = compute_travel_path(Some(&START_END), None, &objects);
        assert_eq!(got, [(54.0, 0.0), (54.0, 0.0), (54.0, 245.0)]);
    }

    /// AC-N4: malformed start_end_points or bed_exclude_area return the
    /// canonical safe default and never fail.
    #[test]
    fn ac_n4_malformed_inputs_return_safe_default() {
        let objects = [bounds(50.0, 10.0, 60.0, 20.0)];
        let malformed_starts: [&[f64]; 5] = [
            &[],
            &[30.0, -3.0],
            &[30.0, -3.0, 54.0, 245.0, 1.0],
            &[30.0, -3.0, 54.0],
            &[30.0, -3.0, 54.0, 245.0, 0.0, 0.0],
        ];
        for start in malformed_starts {
            let got = compute_travel_path(Some(start), Some(&RECT_EXCLUSION), &objects);
            assert_eq!(
                got, SAFE_DEFAULT_TRAVEL_POINTS,
                "malformed start_end_points {start:?} must use the safe default"
            );
        }
        let malformed_exclusions: [&[f64]; 4] = [
            &[],
            &[0.0, 0.0, 20.0, 0.0],
            &[0.0, 0.0, 20.0, 0.0, 20.0, 20.0],
            &[0.0, 0.0, 20.0, 0.0, 20.0, 20.0, 0.0, 20.0, 1.0],
        ];
        for exclusion in malformed_exclusions {
            let got = compute_travel_path(Some(&START_END), Some(exclusion), &objects);
            assert_eq!(
                got, SAFE_DEFAULT_TRAVEL_POINTS,
                "malformed bed_exclude_area {exclusion:?} must use the safe default"
            );
        }
    }

    /// Absent start_end_points falls back to the canonical default
    /// `(30,-3), (54,245)` and still computes against bed_exclude_area.
    #[test]
    fn absent_start_end_points_uses_canonical_default() {
        let objects = [bounds(50.0, 10.0, 60.0, 20.0)];
        let got = compute_travel_path(None, Some(&RECT_EXCLUSION), &objects);
        assert_eq!(got, [(48.0, 0.0), (48.0, 0.0), (48.0, 245.0)]);
    }

    /// No objects: `end_x = 54` lies in the free interval [0, 255] and stays
    /// put, producing `(54, 0), (54, 0), (54, 245)`.
    #[test]
    fn no_objects_keeps_end_x() {
        let got = compute_travel_path(Some(&START_END), Some(&RECT_EXCLUSION), &[]);
        assert_eq!(got, [(54.0, 0.0), (54.0, 0.0), (54.0, 245.0)]);
    }

    /// `can_travel_form_left = false` path: an object covering both the left
    /// side (min.x < start_x) and the cutter Y makes the loop skip a gap
    /// whose right edge lies left of start_x.
    #[test]
    fn cannot_travel_from_left_skips_gaps_left_of_start() {
        // start_x = 100, end_x = 54 (canonical allows any two points).
        // Obj1 [-10, 8] x [0, 10] -> min.x < 100 && min.y < 22 => cannot
        // travel from the left; widened [-12, 10].
        // Obj2 [22, 98] x [30, 40] -> widened [20, 100]; covers end_x 54.
        // Available: [10, 20], [100, 255].
        // [10,20]: second 20 < 54 and !can_travel && 20 < start_x 100 ->
        // continue (new_path stays 255). [100,255]: first 100 > 54,
        // distance 46; abs(54 - 255) = 201 not < 46 -> new_path = 100.
        // Without the skip, new_path would be 20 there and
        // abs(54 - 20) = 34 < 46 would keep 20, taking the left-travel
        // branch `(100, cutter_y), (20, cutter_y), (20, end_y)`.
        let start_end = [100.0, -3.0, 54.0, 245.0];
        let objects = [
            bounds(-10.0, 0.0, 8.0, 10.0),
            bounds(22.0, 30.0, 98.0, 40.0),
        ];
        let got = compute_travel_path(Some(&start_end), Some(&RECT_EXCLUSION), &objects);
        assert_eq!(got, [(100.0, 0.0), (100.0, 0.0), (100.0, 245.0)]);
    }

    /// Left-travel construction when `new_path < start_x`: object covers the
    /// right side so the nearest available gap is left of start_x (20 < 30),
    /// producing `(start_x, cutter_y)`, `(new_path, cutter_y)`,
    /// `(new_path, end_y)`.
    #[test]
    fn left_travel_uses_cutter_y_and_start_x() {
        // Object: [35, 70] x [0, 10] -> widened [33, 72].
        // Available: [0, 33], [72, 255].
        // end_x 54: [0,33] second 33 < 54; can_travel_form_left stays true
        // (min.x 35 >= 30), so new_path = 33. Next [72,255]: first 72 > 54,
        // distance 72-54=18; abs(54-33)=21 not < 18 -> new_path = 72.
        // Adjust object to [60,80] so [58,82]: available [0,58],[82,255].
        // end_x 54 -> [0,58] second 58 >= 54 -> new_path=54. So instead put
        // object over end_x and start_x: [20, 80] -> widened [18, 82]:
        // available [0,18],[82,255]; can_travel_form_left stays true
        // (min.x 20 >= 30 is false? 20 < 30 and min.y 0 < 22 -> false).
        // Use object [32,80] x [0,10] with end_x 54: [30,82], available
        // [0,30], [82,255]; new_path on [0,30]: second 30<54 -> 30; next
        // [82,255]: first 82>54, distance 28, abs(54-30)=24<28 -> stays 30.
        // new_path 30 is NOT < start_x 30 (equal) -> right branch. So make
        // interval end 25 < 30: object [27,80] -> [25,82]; min.y 0<22 and
        // min.x 27<30 => cannot_travel_form_left=false; [0,25] second 25<54
        // and !can_travel && 25 < 30 -> continue; [82,255] gives new_path 82.
        // To exercise left-travel with can_travel_form_left true, put the
        // object's min.y >= cutter_y so the flag stays true: object
        // [27, 80] x [30, 40] -> interval [25, 82]; available [0,25],[82,255];
        // [0,25] second 25 < 54, flag true -> new_path 25; [82,255] first 82
        // > 54, distance 28, abs(54-25)=29 not < 28 -> new_path 82. To land
        // on 25 we need abs(54-255) comparison: initial new_path=255; at
        // [82,255]: distance 28; abs(54-25)=29 < 28 false => 82. Hmm
        // canonical selection always prefers nearest boundary; to stay at 25
        // we need distance > abs(54-25): gap first > 54+29=83. Use object
        // [27, 100] -> interval [25, 102]: distance 102-54=48 > 29 -> new_path
        // stays 25. Then new_path 25 < start_x 30 -> left branch.
        let objects = [bounds(27.0, 30.0, 100.0, 40.0)];
        let got = compute_travel_path(Some(&START_END), Some(&RECT_EXCLUSION), &objects);
        assert_eq!(got, [(30.0, 22.0), (25.0, 22.0), (25.0, 245.0)]);
    }

    /// `new_path` starts at 255 and the nearest-boundary comparison prefers
    /// the first available gap's left edge when it is closer to end_x than
    /// the initial 255 sentinel.
    #[test]
    fn new_path_prefers_nearest_gap_left_edge() {
        // Object [70, 100] x [30, 40] -> interval [68, 102]; available
        // [0,68], [102,255]; end_x 54: [0,68] second 68 >= 54 -> new_path=54.
        // Make the gap end before end_x: object [48, 100] -> [46, 102];
        // available [0,46],[102,255]; [0,46] second 46 < 54 -> new_path=46;
        // [102,255] first 102>54, distance 48; abs(54-46)=8 < 48 -> stays 46.
        let objects = [bounds(48.0, 30.0, 100.0, 40.0)];
        let got = compute_travel_path(Some(&START_END), Some(&RECT_EXCLUSION), &objects);
        assert_eq!(got, [(46.0, 0.0), (46.0, 0.0), (46.0, 245.0)]);
    }

    /// Overlapping and touching intervals merge; a later interval absorbs
    /// earlier ones and the merged interval is appended before sorting.
    #[test]
    fn overlapping_object_intervals_merge() {
        // Three intervals: [-2,22] (obj [0,20]), [23,47] (obj [25,45]) touch
        // via widened [23,47] vs [22]? 23 > 22 so no; use obj [24,44] ->
        // [22,46] touches [-2,22] (22>=22): merged [-2,46]; third obj
        // [44,64] -> [42,66] overlaps merged [-2,46]: merged [-2,66].
        // Available: [66,255]. end_x 54: first 66>54, distance 12,
        // abs(54-255)=201 not < 12 -> new_path=66.
        let objects = [
            bounds(0.0, 30.0, 20.0, 40.0),
            bounds(24.0, 30.0, 44.0, 40.0),
            bounds(44.0, 30.0, 64.0, 40.0),
        ];
        let got = compute_travel_path(Some(&START_END), Some(&RECT_EXCLUSION), &objects);
        assert_eq!(got, [(66.0, 0.0), (66.0, 0.0), (66.0, 245.0)]);
    }

    /// The interval math uses `bed_exclude_area[2].y + 2` as `cutter_area_y`.
    #[test]
    fn cutter_y_is_third_point_y_plus_two() {
        // Same object as left_travel but with third point y = 5 -> cutter_y 7.
        let exclusion = [0.0, 0.0, 20.0, 0.0, 20.0, 5.0, 0.0, 5.0];
        let objects = [bounds(27.0, 30.0, 100.0, 40.0)];
        let got = compute_travel_path(Some(&START_END), Some(&exclusion), &objects);
        assert_eq!(got, [(30.0, 7.0), (25.0, 7.0), (25.0, 245.0)]);
    }

    /// `object_world_xy_bounds` applies the transform and honours the legacy
    /// zero-matrix-is-identity convention.
    #[test]
    fn object_world_xy_bounds_applies_transform_and_zero_matrix_identity() {
        use slicer_ir::{IndexedTriangleSet, ObjectMesh, Point3};
        let mesh = IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 1.0,
                    y: 2.0,
                    z: 0.0,
                },
                Point3 {
                    x: 5.0,
                    y: 7.0,
                    z: 3.0,
                },
            ],
            indices: vec![0, 1, 0],
        };
        let mut object = ObjectMesh {
            id: "obj".to_string(),
            mesh,
            ..Default::default()
        };
        object.transform.matrix = [0.0; 16];
        let got = object_world_xy_bounds(&object).expect("zero matrix acts as identity");
        assert_eq!(
            got,
            ObjectXyBounds {
                min_x: 1.0,
                min_y: 2.0,
                max_x: 5.0,
                max_y: 7.0
            }
        );
        object.transform = Transform3d {
            matrix: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 10.0, 20.0, 0.0, 1.0,
            ],
        };
        let got = object_world_xy_bounds(&object).expect("translation applies");
        assert_eq!(
            got,
            ObjectXyBounds {
                min_x: 11.0,
                min_y: 22.0,
                max_x: 15.0,
                max_y: 27.0
            }
        );
    }
}
