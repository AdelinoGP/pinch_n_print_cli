//! Sequential-print clearance validation (`print_sequence = "by object"`).
//!
//! Host-side port of `Print::sequential_print_clearance_valid`
//! (`src/libslic3r/Print.cpp`): the pre-slice arrangement check canonical runs
//! from `Print::validate` when `print_sequence == PrintSequence::ByObject`.
//! Every object's world-space XY footprint is reduced to a convex hull, inflated
//! by a toolhead-clearance margin, and tested against the hulls accumulated so
//! far; a second pass tests each object's height against the lid, rod, or
//! printable-height limit for its position in the print order.
//!
//! By-object **emission** is out of scope (ticket 196): an arrangement this
//! validator accepts still fails closed at the runner with
//! [`emission_not_implemented_message`].
//!
//! # Divergences from canonical
//!
//! - `S = object_skirt_offset` is pinned to zero (packet 57 divergence 2); the
//!   port has neither `skirt_type` nor a per-object skirt.
//! - `bed_exclude_area`'s hull test is not implemented (ticket 197 is the skirt
//!   half; the exclusion-area test lives with packet 05).
//! - Violations are sorted by object order (and kind) for determinism, and the
//!   measured clearance/height values are appended to the canonical messages.
//! - `printable_height_mm` is this port's typed-field value (250 at default),
//!   not canonical's 100.

use std::fmt;

use slicer_core::polygon_ops::{self, OffsetJoinType};
use slicer_core::transform_point3;
use slicer_ir::sequential_print::{PrintSequence, SequentialPrintConfig};
use slicer_ir::{ExPolygon, ObjectId, ObjectMesh, Point2, Point3};

/// Canonical `MAX_OUTER_NOZZLE_DIAMETER` (`Print.hpp`), in millimetres.
///
/// The short-object branch uses half of it as the minimum required nozzle
/// diameter: `max(0.5 * MAX_OUTER_NOZZLE_DIAMETER, S) - 0.1`.
pub const MAX_OUTER_NOZZLE_DIAMETER_MM: f32 = 4.0;

/// Canonical Clipper `ArcTolerance` for the hull offset (`scale_(0.1)`) in mm.
const OFFSET_ARC_TOLERANCE_MM: f32 = 0.1;

/// Canonical `S = object_skirt_offset` in mm.
///
/// `Print::object_skirt_offset` returns `(0, 0)` unless the print has a
/// per-object skirt, which this port does not model (packet 57 divergence 2).
const OBJECT_SKIRT_OFFSET_MM: f32 = 0.0;

/// Canonical `-0.1` mm shrink that keeps an arrange-satisfied layout from
/// tripping the clearance test on a rounding difference.
const CLEARANCE_EPSILON_MM: f32 = 0.1;

/// One clearance problem found for an object.
///
/// Canonical accumulates the same information in `StringObjectException` as
/// one message per offending instance; this port keeps the structured form and
/// renders the canonical sentence in [`fmt::Display`].
#[derive(Debug, Clone, PartialEq)]
pub struct SequentialPrintViolation {
    /// The object that would collide (or be too tall).
    pub object: ObjectId,
    /// The clearance rule it breaks.
    pub kind: ViolationKind,
}

/// The canonical clearance rule a [`SequentialPrintViolation`] breaks.
#[derive(Debug, Clone, PartialEq)]
pub enum ViolationKind {
    /// The object's inflated hull overlaps an earlier object's inflated hull
    /// (`sequential_print_clearance_valid`'s horizontal pass).
    TooClose {
        /// The first earlier object whose inflated hull overlaps.
        other: ObjectId,
        /// Required edge-to-edge clearance in millimetres (`2 * d`).
        required_mm: f32,
    },
    /// The object is taller than the limit for its print position
    /// (`sequential_print_clearance_valid`'s vertical pass).
    TooTall {
        /// Height limit in millimetres (lid, rod, or printable height).
        limit_mm: f32,
        /// The object's world-space top Z in millimetres.
        z_max_mm: f32,
    },
}

impl fmt::Display for SequentialPrintViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ViolationKind::TooClose { required_mm, .. } => write!(
                f,
                "{} is too close to others, and collisions may be caused. \
                 (required clearance {required_mm:.2} mm)",
                self.object
            ),
            ViolationKind::TooTall { limit_mm, z_max_mm } => write!(
                f,
                "{} is too tall, and collisions will be caused. \
                 (limit {limit_mm:.2} mm, top {z_max_mm:.2} mm)",
                self.object
            ),
        }
    }
}

/// Structured rejection from [`validate_sequential_print_clearance`].
///
/// Canonical returns one `StringObjectException` whose `string` joins every
/// message with `\n`; this port returns the violations and renders the same
/// joined text in [`fmt::Display`].
#[derive(Debug, Clone, PartialEq)]
pub enum SequentialPrintError {
    /// One or more objects break the canonical clearance rules.
    Violations(Vec<SequentialPrintViolation>),
}

impl fmt::Display for SequentialPrintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Violations(violations) => {
                for (index, violation) in violations.iter().enumerate() {
                    if index > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "{violation}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for SequentialPrintError {}

/// Fail-closed message for a by-object run that passed clearance validation.
///
/// The validator is the whole decision surface ticket 124 was split around:
/// this port validates the arrangement but cannot honour the mode yet.
/// By-object emission is ticket 196.
#[must_use]
pub fn emission_not_implemented_message() -> &'static str {
    "print_sequence = \"by object\": clearance validation passed, but by-object \
     emission is not implemented in this port; slicing by layer would contradict \
     the configured mode (see ticket 196)."
}

/// One object that contributes to both clearance passes.
///
/// Every object gets an entry, including one whose footprint has fewer than
/// three distinct projected XY points: canonical pushes such an instance too,
/// and only its hull is empty (`ClipperOffset::AddPath` rejects fewer than two
/// points), so it still counts in the short-object test, in the last-instance
/// selection and in its own height test while contributing no horizontal
/// collision and no Y interval. `hull: None` therefore also covers canonical's
/// `STUDIO-2452` workaround — an empty polygon for any object whose inflation
/// yields nothing.
struct Instance {
    id: ObjectId,
    /// Inflated convex hull in workspace units; `None` for the empty polygon.
    hull: Option<ExPolygon>,
    /// Inflated hull's (`x_min`, `y_min`, `x_max`, `y_max`) in millimetres;
    /// `None` when `hull` is empty, so the object contributes no Y overlap.
    bbox: Option<(f32, f32, f32, f32)>,
    /// World-Z extent in millimetres (`z_max - z_min`).
    height_mm: f32,
    /// World-space top Z in millimetres.
    z_max_mm: f32,
}

/// Validates a by-object arrangement against canonical
/// `Print::sequential_print_clearance_valid` (`src/libslic3r/Print.cpp`).
///
/// Returns `Ok(())` when the mode is not `by object` or the scene has at most
/// one object, mirroring canonical's gate and single-object skip. Otherwise
/// every object participates: an object with a non-degenerate XY hull is
/// inflated by the short-object or tall-object clearance margin and tested
/// against the hulls accumulated before it, and **every** object's top is
/// tested against the vertical limit for its position in the print order.
///
/// # Errors
///
/// Returns [`SequentialPrintError::Violations`] with one
/// [`SequentialPrintViolation`] per offending object (at most one `TooClose`
/// and one `TooTall` each), ordered by the object's position in `objects`.
///
/// # Panics
///
/// Does not panic on degenerate geometry: empty meshes, point clouds and
/// all-collinear footprints keep an empty hull, contribute nothing to the
/// horizontal pass, and still receive the height test.
pub fn validate_sequential_print_clearance(
    objects: &[ObjectMesh],
    config: &SequentialPrintConfig,
) -> Result<(), SequentialPrintError> {
    // Canonical `Print::validate` only runs this check for by-object printing,
    // and `sequential_print_clearance_valid` skips a single instance.
    if config.print_sequence != PrintSequence::ByObject || objects.len() <= 1 {
        return Ok(());
    }

    // First pass: project each object's model mesh to world space, hull it, and
    // read its world-Z extent. Canonical's `is_model_part()` filter means
    // `modifier_volumes` are excluded; `mesh` is the model part. A degenerate
    // footprint keeps `hull: None` rather than dropping the instance.
    let mut instances: Vec<Instance> = Vec::with_capacity(objects.len());
    for object in objects {
        let projected: Vec<Point3> = object
            .mesh
            .vertices
            .iter()
            .map(|vertex| transform_point3(&object.transform.matrix, *vertex))
            .collect();
        let points: Vec<Point2> = projected
            .iter()
            .map(|point| Point2::from_mm(point.x, point.y))
            .collect();
        let hull = polygon_ops::convex_hull(&points);

        // `object_world_z_extent` applies the object transform itself (one
        // transform only) and is the same Z the runner's printable-height gate
        // reads. Fall back to the projected vertices when it has no answer
        // (canonical reads `PrintObject::max_z()`/`height()` directly). An
        // object with no vertices at all has neither, and canonical has no such
        // instance; a zero-height object at Z = 0 at least keeps its position in
        // the order instead of silently shifting the last-instance arm.
        let (z_min_mm, z_max_mm) = match slicer_model_io::loader::object_world_z_extent(object) {
            Some(extent) => extent,
            None => projected_z_range_mm(&projected).unwrap_or((0.0, 0.0)),
        };

        instances.push(Instance {
            id: object.id.clone(),
            hull: (hull.points.len() >= 3).then(|| ExPolygon {
                contour: hull,
                holes: Vec::new(),
            }),
            bbox: None,
            height_mm: z_max_mm - z_min_mm,
            z_max_mm,
        });
    }

    // Canonical `Print::is_all_objects_are_short`: every object's height is
    // strictly below `nozzle_height`. Degenerate footprints are included; a
    // vertical degenerate object still has a real height, so it can make the
    // scene tall even though it has no hull.
    let all_objects_short = instances
        .iter()
        .all(|instance| instance.height_mm < config.nozzle_height_mm);

    // Canonical `obj_distance`: the per-hull inflation. `S` is pinned to zero.
    let d_mm = if all_objects_short {
        (0.5 * MAX_OUTER_NOZZLE_DIAMETER_MM).max(OBJECT_SKIRT_OFFSET_MM) - CLEARANCE_EPSILON_MM
    } else {
        0.5 * config.extruder_clearance_radius_mm + OBJECT_SKIRT_OFFSET_MM - CLEARANCE_EPSILON_MM
    };

    // Second pass: inflate each hull and cache the bounding box the vertical
    // pass needs. Canonical keeps only `tmp.front()` and falls back to the
    // empty polygon when the offset yields nothing (STUDIO-2452).
    for instance in &mut instances {
        instance.hull = instance.hull.take().and_then(|hull| {
            polygon_ops::offset(
                std::slice::from_ref(&hull),
                d_mm,
                OffsetJoinType::Round,
                OFFSET_ARC_TOLERANCE_MM,
            )
            .into_iter()
            .next()
        });
        instance.bbox = instance.hull.as_ref().and_then(hull_bbox_mm);
    }

    // (object position in `objects`/`instances`, violation kind). Collected
    // separately so the final list is ordered by object, not by pass.
    let mut violations: Vec<(usize, ViolationKind)> = Vec::new();

    // Horizontal pass: test each inflated hull against every hull accumulated
    // before it, and break at the first hit so one object yields at most one
    // `TooClose`, naming the first earlier offender (canonical's `break`). An
    // empty hull is neither tested nor accumulated.
    let mut accumulated: Vec<(usize, ExPolygon)> = Vec::new();
    for (index, instance) in instances.iter().enumerate() {
        let Some(hull) = &instance.hull else {
            continue;
        };
        for (earlier_index, earlier_hull) in &accumulated {
            if !polygon_ops::intersection(
                std::slice::from_ref(hull),
                std::slice::from_ref(earlier_hull),
            )
            .is_empty()
            {
                violations.push((
                    index,
                    ViolationKind::TooClose {
                        other: instances[*earlier_index].id.clone(),
                        required_mm: 2.0 * d_mm,
                    },
                ));
                break;
            }
        }
        accumulated.push((index, hull.clone()));
    }

    // Vertical pass: deflate the current inflated hull's bounding box by the
    // nozzle-to-rod offset, then downgrade the lid limit to the rod limit when
    // any later instance's (inflated) Y interval overlaps it. The last instance
    // printed — `objects.len() - 1`, whatever its hull — is limited by
    // `printable_height` instead. Every instance runs the height test; an empty
    // hull simply has no Y interval to overlap.
    let deflate_mm = 0.5 * config.extruder_clearance_radius_mm + OBJECT_SKIRT_OFFSET_MM;
    for (index, instance) in instances.iter().enumerate() {
        let mut limit_mm = if index + 1 == instances.len() {
            config.printable_height_mm
        } else {
            config.extruder_clearance_height_to_lid_mm
        };
        if let Some((_, y_min, _, y_max)) = instance.bbox {
            let deflated_min_y = y_min + deflate_mm;
            let deflated_max_y = y_max - deflate_mm;
            for later in &instances[index + 1..] {
                let Some((_, later_min_y, _, later_max_y)) = later.bbox else {
                    continue;
                };
                let overlap = deflated_max_y.min(later_max_y) - deflated_min_y.max(later_min_y);
                if overlap > 0.0 {
                    limit_mm = config.extruder_clearance_height_to_rod_mm;
                    break;
                }
            }
        }
        if limit_mm < instance.z_max_mm {
            violations.push((
                index,
                ViolationKind::TooTall {
                    limit_mm,
                    z_max_mm: instance.z_max_mm,
                },
            ));
        }
    }

    if violations.is_empty() {
        return Ok(());
    }

    // Stable sort by object position; the horizontal pass ran first, so an
    // object with both kinds reports `TooClose` before `TooTall`.
    violations.sort_by_key(|(index, _)| *index);
    Err(SequentialPrintError::Violations(
        violations
            .into_iter()
            .map(|(index, kind)| SequentialPrintViolation {
                object: instances[index].id.clone(),
                kind,
            })
            .collect(),
    ))
}

/// (`x_min`, `y_min`, `x_max`, `y_max`) bounding box of a polygon's contour, in
/// millimetres.
///
/// Returns `None` for a contour with no points, which the validator only
/// produces for canonical's empty-polygon fallback.
fn hull_bbox_mm(polygon: &ExPolygon) -> Option<(f32, f32, f32, f32)> {
    let first = polygon.contour.points.first()?;
    let (mut min_x, mut min_y) = first.to_mm();
    let (mut max_x, mut max_y) = (min_x, min_y);
    for point in &polygon.contour.points[1..] {
        let (x, y) = point.to_mm();
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    Some((min_x, min_y, max_x, max_y))
}

/// Z (`min`, `max`) range of already-transformed vertices, in millimetres.
///
/// Fallback for when [`slicer_model_io::loader::object_world_z_extent`] cannot
/// answer (a degenerate extent). Returns `None` only for an empty vertex list,
/// which the caller treats as a zero-height object at Z = 0.
fn projected_z_range_mm(points: &[Point3]) -> Option<(f32, f32)> {
    let mut iter = points.iter();
    let first = iter.next()?;
    let mut z_min = first.z;
    let mut z_max = first.z;
    for point in iter {
        z_min = z_min.min(point.z);
        z_max = z_max.max(point.z);
    }
    Some((z_min, z_max))
}
