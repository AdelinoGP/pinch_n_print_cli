//! Unit tests for sequential-print clearance validation (packet 57, Step 3).
//!
//! Every case calls `slicer_runtime::sequential_print::validate_sequential_print_clearance`
//! directly and names the canonical oracle it pins: `Print::sequential_print_clearance_valid`
//! (`src/libslic3r/Print.cpp`). Geometry is a synthetic axis-aligned box whose base
//! sits at Z = 0; an explicit `Transform3d { matrix: [0.0; 16] }` (the legacy
//! all-zero matrix) exercises the shared identity guard in `transform_point3` /
//! `object_world_z_extent`.

use slicer_ir::sequential_print::{PrintSequence, SequentialPrintConfig};
use slicer_ir::{IndexedTriangleSet, ObjectConfig, ObjectId, ObjectMesh, Point3, Transform3d};
use slicer_runtime::sequential_print::{
    validate_sequential_print_clearance, SequentialPrintError, SequentialPrintViolation,
    ViolationKind,
};

/// Axis-aligned box `width_mm x depth_mm x height_mm`, centred at
/// `(center_x_mm, center_y_mm)` in XY, with its base at Z = 0.
fn box_mesh(
    center_x_mm: f32,
    center_y_mm: f32,
    width_mm: f32,
    depth_mm: f32,
    height_mm: f32,
) -> IndexedTriangleSet {
    let x0 = center_x_mm - 0.5 * width_mm;
    let x1 = center_x_mm + 0.5 * width_mm;
    let y0 = center_y_mm - 0.5 * depth_mm;
    let y1 = center_y_mm + 0.5 * depth_mm;
    let z0 = 0.0;
    let z1 = height_mm;
    let vertex = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    IndexedTriangleSet {
        vertices: vec![
            vertex(x0, y0, z0),
            vertex(x1, y0, z0),
            vertex(x1, y1, z0),
            vertex(x0, y1, z0),
            vertex(x0, y0, z1),
            vertex(x1, y0, z1),
            vertex(x1, y1, z1),
            vertex(x0, y1, z1),
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, // -Z
            4, 5, 6, 4, 6, 7, // +Z
            0, 1, 5, 0, 5, 4, // -Y
            2, 6, 5, 2, 5, 3, // +Y
            0, 4, 7, 0, 7, 3, // -X
            1, 2, 6, 1, 6, 5, // +X
        ],
    }
}

fn object(id: &str, mesh: IndexedTriangleSet) -> ObjectMesh {
    // exhaustive: fixture pins every ObjectMesh field explicitly, not via defaults
    ObjectMesh {
        id: id.to_string(),
        mesh,
        // The legacy all-zero matrix, stated explicitly: this file's purpose
        // is exercising the zero-as-identity arm, which `Default` (now the
        // identity) no longer provides.
        transform: Transform3d { matrix: [0.0; 16] },
        config: ObjectConfig::default(),
        modifier_volumes: vec![],
        paint_data: None,
        world_z_extent: None,
        ..Default::default()
    }
}

fn box_object(
    id: &str,
    center_x_mm: f32,
    center_y_mm: f32,
    width_mm: f32,
    depth_mm: f32,
    height_mm: f32,
) -> ObjectMesh {
    object(
        id,
        box_mesh(center_x_mm, center_y_mm, width_mm, depth_mm, height_mm),
    )
}

fn by_object_config() -> SequentialPrintConfig {
    SequentialPrintConfig {
        print_sequence: PrintSequence::ByObject,
        ..SequentialPrintConfig::default()
    }
}

fn expect_ok(result: Result<(), SequentialPrintError>) {
    assert_eq!(result, Ok(()), "expected Ok, got {result:?}");
}

fn single_violation(result: Result<(), SequentialPrintError>) -> SequentialPrintViolation {
    match result {
        Err(SequentialPrintError::Violations(mut violations)) => {
            assert_eq!(
                violations.len(),
                1,
                "expected exactly one violation, got {violations:?}"
            );
            match violations.pop() {
                Some(violation) => violation,
                None => unreachable!("length asserted above"),
            }
        }
        Ok(()) => panic!("expected a violation, got Ok"),
    }
}

/// `(offending object, earlier offender, required clearance mm)`.
fn expect_too_close(result: Result<(), SequentialPrintError>) -> (ObjectId, ObjectId, f32) {
    let violation = single_violation(result);
    match violation.kind {
        ViolationKind::TooClose { other, required_mm } => (violation.object, other, required_mm),
        kind => panic!("expected TooClose, got {kind:?} for {}", violation.object),
    }
}

/// `(offending object, height limit mm, object top mm)`.
fn expect_too_tall(result: Result<(), SequentialPrintError>) -> (ObjectId, f32, f32) {
    let violation = single_violation(result);
    match violation.kind {
        ViolationKind::TooTall { limit_mm, z_max_mm } => (violation.object, limit_mm, z_max_mm),
        kind => panic!("expected TooTall, got {kind:?} for {}", violation.object),
    }
}

/// AC-2: the horizontal pass at a non-default `extruder_clearance_radius`, and
/// the `print_sequence` gate.
///
/// Oracle: `Print::sequential_print_clearance_valid` (`src/libslic3r/Print.cpp`).
/// Two 10 mm cubes have a 30 mm edge gap. At radius 40 the inflation is
/// `d = 0.5 * 40 - 0.1 = 19.9` mm per side, so the pair overlaps and the later
/// object is reported against the earlier one; at radius 10 (`d = 4.9`) the same
/// scene passes; `by layer` skips the check entirely.
#[test]
fn sequential_print_clearance_horizontal() {
    let objects = vec![
        box_object("cube-a", -20.0, 0.0, 10.0, 10.0, 10.0),
        box_object("cube-b", 20.0, 0.0, 10.0, 10.0, 10.0),
    ];

    let mut config = by_object_config();
    config.extruder_clearance_radius_mm = 40.0;
    let (object, other, required_mm) =
        expect_too_close(validate_sequential_print_clearance(&objects, &config));
    assert_eq!(object, "cube-b", "the later object must be reported");
    assert_eq!(other, "cube-a", "the earlier object must be named");
    assert!(
        (required_mm - 39.8).abs() < 1e-3,
        "required clearance should be 2 * 19.9 = 39.8 mm, got {required_mm}"
    );
    // The canonical sentence plus the appended measured clearance, rendered
    // through `Display` for the fail-closed runner error (Step 4).
    let rendered = validate_sequential_print_clearance(&objects, &config)
        .expect_err("the pair must still collide")
        .to_string();
    assert_eq!(
        rendered,
        "cube-b is too close to others, and collisions may be caused. \
         (required clearance 39.80 mm)"
    );

    config.extruder_clearance_radius_mm = 10.0;
    expect_ok(validate_sequential_print_clearance(&objects, &config));

    let mut by_layer = config;
    by_layer.print_sequence = PrintSequence::ByLayer;
    by_layer.extruder_clearance_radius_mm = 40.0;
    expect_ok(validate_sequential_print_clearance(&objects, &by_layer));
}

/// AC-3: the short-object branch selected by `nozzle_height`.
///
/// Oracle: `Print::sequential_print_clearance_valid` +
/// `Print::is_all_objects_are_short` (`src/libslic3r/Print.cpp` / `Print.hpp`).
/// 10 x 10 mm slabs with a 10 mm edge gap: at 1 mm tall both are short, so
/// `d = max(0.5 * 4.0, 0) - 0.1 = 1.9` and the pair passes; at 5 mm tall they
/// are not short, so `d = 19.9` and the pair collides; lowering
/// `nozzle_height` to 0.5 flips the 1 mm scene back to the tall branch.
#[test]
fn sequential_print_clearance_short_objects() {
    let one_mm_slabs = vec![
        box_object("slab-a", -10.0, 0.0, 10.0, 10.0, 1.0),
        box_object("slab-b", 10.0, 0.0, 10.0, 10.0, 1.0),
    ];
    let five_mm_slabs = vec![
        box_object("slab-a", -10.0, 0.0, 10.0, 10.0, 5.0),
        box_object("slab-b", 10.0, 0.0, 10.0, 10.0, 5.0),
    ];

    expect_ok(validate_sequential_print_clearance(
        &one_mm_slabs,
        &by_object_config(),
    ));

    let (object, _, required_mm) = expect_too_close(validate_sequential_print_clearance(
        &five_mm_slabs,
        &by_object_config(),
    ));
    assert_eq!(object, "slab-b");
    assert!(
        (required_mm - 39.8).abs() < 1e-3,
        "tall branch should require 39.8 mm, got {required_mm}"
    );

    let mut low_nozzle = by_object_config();
    low_nozzle.nozzle_height_mm = 0.5;
    let (object, _, required_mm) = expect_too_close(validate_sequential_print_clearance(
        &one_mm_slabs,
        &low_nozzle,
    ));
    assert_eq!(object, "slab-b");
    assert!(
        (required_mm - 39.8).abs() < 1e-3,
        "nozzle_height 0.5 should select the tall branch, got {required_mm}"
    );
}

/// AC-4: `extruder_clearance_height_to_lid`.
///
/// Oracle: `Print::sequential_print_clearance_valid`'s vertical pass
/// (`src/libslic3r/Print.cpp`). Object A is 130 mm tall at `(0, 0)` with a
/// 10 x 10 mm footprint; B is 10 mm tall at `(100, 50)`, so B's inflated Y
/// interval `[25.1, 74.9]` misses A's deflated `[-4.9, 4.9]` and the lid limit
/// (120 mm) applies to A. With the lid raised to 200 the same scene passes.
#[test]
fn sequential_print_clearance_to_lid() {
    let objects = vec![
        box_object("tall-a", 0.0, 0.0, 10.0, 10.0, 130.0),
        box_object("short-b", 100.0, 50.0, 10.0, 10.0, 10.0),
    ];

    let (object, limit_mm, z_max_mm) = expect_too_tall(validate_sequential_print_clearance(
        &objects,
        &by_object_config(),
    ));
    assert_eq!(object, "tall-a");
    assert!(
        (limit_mm - 120.0).abs() < 1e-3,
        "no Y overlap means the lid limit 120 applies, got {limit_mm}"
    );
    assert!((z_max_mm - 130.0).abs() < 1e-3, "z_max {z_max_mm}");
    let rendered = validate_sequential_print_clearance(&objects, &by_object_config())
        .expect_err("the tall object must still violate the lid limit")
        .to_string();
    assert_eq!(
        rendered,
        "tall-a is too tall, and collisions will be caused. (limit 120.00 mm, top 130.00 mm)"
    );

    let mut high_lid = by_object_config();
    high_lid.extruder_clearance_height_to_lid_mm = 200.0;
    expect_ok(validate_sequential_print_clearance(&objects, &high_lid));
}

/// AC-5: `extruder_clearance_height_to_rod`.
///
/// Oracle: `Print::sequential_print_clearance_valid`'s vertical pass
/// (`src/libslic3r/Print.cpp`). A is 50 mm tall at `(0, 0)`; B is 10 mm tall at
/// `(100, 8)`. A's inflated box deflated by `0.5 * 40 = 20` leaves Y `[-4.9,
/// 4.9]`, while B's inflated Y `[-16.9, 32.9]` overlaps it by 9.8 mm, so the
/// limit downgrades from lid 120 to rod 40 and A fails; rod 60 passes. Moving B
/// to `(100, 40)` leaves no Y overlap, so the lid limit applies and A passes.
#[test]
fn sequential_print_clearance_to_rod() {
    let overlapping = vec![
        box_object("rod-a", 0.0, 0.0, 10.0, 10.0, 50.0),
        box_object("rod-b", 100.0, 8.0, 10.0, 10.0, 10.0),
    ];
    let config = by_object_config();
    let (object, limit_mm, z_max_mm) =
        expect_too_tall(validate_sequential_print_clearance(&overlapping, &config));
    assert_eq!(object, "rod-a");
    assert!(
        (limit_mm - 40.0).abs() < 1e-3,
        "Y-overlapping successor should select the rod limit 40, got {limit_mm}"
    );
    assert!((z_max_mm - 50.0).abs() < 1e-3, "z_max {z_max_mm}");

    let mut high_rod = config;
    high_rod.extruder_clearance_height_to_rod_mm = 60.0;
    expect_ok(validate_sequential_print_clearance(&overlapping, &high_rod));

    let control = vec![
        box_object("rod-a", 0.0, 0.0, 10.0, 10.0, 50.0),
        box_object("rod-b", 100.0, 40.0, 10.0, 10.0, 10.0),
    ];
    expect_ok(validate_sequential_print_clearance(&control, &config));
}

/// Sorting and message join across the two passes.
///
/// Oracle: `Print::sequential_print_clearance_valid` (`src/libslic3r/Print.cpp`)
/// accumulates horizontal and vertical findings and joins the canonical
/// sentences with `\n`. `tall-a` is 130 mm tall with `near-b` overlapping it in
/// Y, so A gets `TooTall` (rod limit 40) in the vertical pass, while B's
/// inflated hull overlaps A's footprint horizontally (a 20 mm edge gap, below
/// the 39.8 mm requirement) and gets `TooClose` in the horizontal pass. The list
/// must be ordered by object, not by the order the passes found them.
#[test]
fn sequential_print_clearance_multiple_violations_are_ordered() {
    let objects = vec![
        box_object("tall-a", 0.0, 0.0, 10.0, 10.0, 130.0),
        box_object("near-b", 30.0, 8.0, 10.0, 10.0, 10.0),
    ];
    let error = validate_sequential_print_clearance(&objects, &by_object_config())
        .expect_err("A is too tall for the rod and B is too close to A");
    let SequentialPrintError::Violations(violations) = &error;
    assert_eq!(violations.len(), 2, "got {violations:?}");
    assert_eq!(violations[0].object, "tall-a");
    assert!(matches!(violations[0].kind, ViolationKind::TooTall { .. }));
    assert_eq!(violations[1].object, "near-b");
    assert!(matches!(violations[1].kind, ViolationKind::TooClose { .. }));
    assert_eq!(
        error.to_string(),
        "tall-a is too tall, and collisions will be caused. (limit 40.00 mm, top 130.00 mm)\n\
         near-b is too close to others, and collisions may be caused. \
         (required clearance 39.80 mm)"
    );
}

/// AC-6: the last-instance `printable_height` arm.
///
/// Oracle: `Print::sequential_print_clearance_valid`'s vertical pass
/// (`src/libslic3r/Print.cpp`), which uses `printable_height` for
/// `k == print_instance_count - 1`. The runner's `validate_printable_height`
/// gate usually coincides with this arm but does not make it strictly unreachable
/// (per-object limits and a non-positive limit; packet 57 divergence 6), so the
/// validator is exercised directly: the last object tops 110 mm and fails at
/// `printable_height = 100`, then passes at 120.
#[test]
fn sequential_print_clearance_last_instance_height() {
    let objects = vec![
        box_object("early", -100.0, 0.0, 10.0, 10.0, 10.0),
        box_object("last", 100.0, 0.0, 10.0, 10.0, 110.0),
    ];

    let mut config = by_object_config();
    config.printable_height_mm = 100.0;
    let (object, limit_mm, z_max_mm) =
        expect_too_tall(validate_sequential_print_clearance(&objects, &config));
    assert_eq!(object, "last");
    assert!(
        (limit_mm - 100.0).abs() < 1e-3,
        "last instance should use printable_height 100, got {limit_mm}"
    );
    assert!((z_max_mm - 110.0).abs() < 1e-3, "z_max {z_max_mm}");

    config.printable_height_mm = 120.0;
    expect_ok(validate_sequential_print_clearance(&objects, &config));
}

/// AC-N2: the `-0.1` epsilon boundary and the short branch's
/// `max(0.5 * 4.0, S)` floor.
///
/// Oracle: `Print::sequential_print_clearance_valid`'s `obj_distance`
/// (`src/libslic3r/Print.cpp`). Two tall (10 mm) 10 mm cubes centred at
/// `-24.925` and `24.925` have a raw edge gap of 39.85 mm. At the default
/// radius 40 the inflation is `d = 0.5 * 40 - 0.1 = 19.9` mm per side, so the
/// requirement is `2 * d = 39.8` mm and the pair passes by 0.05 mm; without the
/// `-0.1` the requirement would be 40.0 mm and this same pair would collide,
/// which is what makes 39.85 mm the epsilon's boundary. The control at 39.7 mm
/// shows the near side of the same boundary. Two 1 mm slabs are short
/// (`d = 1.9`), so a 3 mm gap collides (required 3.8 mm) and 4 mm passes.
#[test]
fn sequential_print_clearance_epsilon() {
    let on_the_boundary = vec![
        box_object("cube-a", -24.925, 0.0, 10.0, 10.0, 10.0),
        box_object("cube-b", 24.925, 0.0, 10.0, 10.0, 10.0),
    ];
    expect_ok(validate_sequential_print_clearance(
        &on_the_boundary,
        &by_object_config(),
    ));

    // 39.7 mm raw gap: 0.1 mm inside the 39.8 mm requirement, so the same
    // tall-branch arithmetic rejects it.
    let just_inside = vec![
        box_object("cube-a", -24.85, 0.0, 10.0, 10.0, 10.0),
        box_object("cube-b", 24.85, 0.0, 10.0, 10.0, 10.0),
    ];
    let (object, other, required_mm) = expect_too_close(validate_sequential_print_clearance(
        &just_inside,
        &by_object_config(),
    ));
    assert_eq!(object, "cube-b");
    assert_eq!(other, "cube-a");
    assert!(
        (required_mm - 39.8).abs() < 1e-3,
        "tall branch should require 2 * 19.9 = 39.8 mm, got {required_mm}"
    );

    let short_three_mm_apart = vec![
        box_object("slab-a", -6.5, 0.0, 10.0, 10.0, 1.0),
        box_object("slab-b", 6.5, 0.0, 10.0, 10.0, 1.0),
    ];
    let (object, _, required_mm) = expect_too_close(validate_sequential_print_clearance(
        &short_three_mm_apart,
        &by_object_config(),
    ));
    assert_eq!(object, "slab-b");
    assert!(
        (required_mm - 3.8).abs() < 1e-3,
        "short branch should require 2 * 1.9 = 3.8 mm, got {required_mm}"
    );

    let short_four_mm_apart = vec![
        box_object("slab-a", -7.0, 0.0, 10.0, 10.0, 1.0),
        box_object("slab-b", 7.0, 0.0, 10.0, 10.0, 1.0),
    ];
    expect_ok(validate_sequential_print_clearance(
        &short_four_mm_apart,
        &by_object_config(),
    ));
}

/// A footprint that projects to one XY line: four vertices, collinear in X at
/// Z 0 and `z_max_mm`, no triangles. `convex_hull` yields two points, so the
/// object has an empty hull everywhere and is canonical's "no hull to test"
/// case with a real height.
fn degenerate_line_object(id: &str, z_max_mm: f32) -> ObjectMesh {
    object(
        id,
        IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 5.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: z_max_mm,
                },
                Point3 {
                    x: 5.0,
                    y: 0.0,
                    z: z_max_mm,
                },
            ],
            indices: vec![],
        },
    )
}

/// AC-N3: a degenerate footprint keeps its position in the print order.
///
/// Oracle: `Print::sequential_print_clearance_valid`'s `convex_hull_2d` call
/// and vertical pass (`src/libslic3r/Print.cpp`). A footprint with fewer than
/// three distinct points has no hull, so it contributes no horizontal collision
/// and no Y interval — but canonical still pushes the instance, so it counts in
/// `is_all_objects_are_short`, in the last-instance selection and in its own
/// height test.
#[test]
fn sequential_print_clearance_degenerate() {
    let empty = object("empty", IndexedTriangleSet::default());
    let one_point = object(
        "one-point",
        IndexedTriangleSet {
            vertices: vec![Point3 {
                x: 0.0,
                y: 0.0,
                z: 5.0,
            }],
            indices: vec![],
        },
    );

    // A scene of nothing but degenerate footprints has no pair to collide and
    // no top above the limits.
    let all_degenerate = vec![
        empty.clone(),
        one_point,
        degenerate_line_object("two-point-line", 0.0),
    ];
    expect_ok(validate_sequential_print_clearance(
        &all_degenerate,
        &by_object_config(),
    ));

    // The degenerate object is the LAST instance, so it takes the
    // `printable_height` arm: it tops 110 mm against a 100 mm printable height,
    // while the 10 mm cube before it stays under the lid limit. Skipping the
    // instance would leave `last` pointing at the cube and hide the violation.
    let degenerate_last = vec![
        box_object("valid-a", -100.0, 0.0, 10.0, 10.0, 10.0),
        degenerate_line_object("degenerate-last", 110.0),
    ];
    let mut config = by_object_config();
    config.printable_height_mm = 100.0;
    let (object, limit_mm, z_max_mm) = expect_too_tall(validate_sequential_print_clearance(
        &degenerate_last,
        &config,
    ));
    assert_eq!(object, "degenerate-last");
    assert!(
        (limit_mm - 100.0).abs() < 1e-3,
        "the last instance should use printable_height 100, got {limit_mm}"
    );
    assert!((z_max_mm - 110.0).abs() < 1e-3, "z_max {z_max_mm}");

    // A degenerate object between two valid ones does not hide their pair
    // check: two 10 mm cubes with a 10 mm edge gap still collide at the default
    // radius 40, and the empty mesh contributes nothing on either side.
    let degenerate_between = vec![
        box_object("valid-a", -10.0, 0.0, 10.0, 10.0, 10.0),
        empty,
        box_object("valid-b", 10.0, 0.0, 10.0, 10.0, 10.0),
    ];
    let (object, other, _) = expect_too_close(validate_sequential_print_clearance(
        &degenerate_between,
        &by_object_config(),
    ));
    assert_eq!(object, "valid-b");
    assert_eq!(other, "valid-a");

    // A degenerate instance still counts in the all-short test. Two 1 mm slabs
    // 10 mm apart pass on their own (`d = 1.9`), but a 110 mm degenerate line in
    // the same scene makes `all_objects_are_short` false, so the margin becomes
    // `d = 19.9` and the same pair collides. Leaving degenerate instances out of
    // the short test would hide this.
    let degenerate_makes_scene_tall = vec![
        box_object("slab-a", -10.0, 0.0, 10.0, 10.0, 1.0),
        box_object("slab-b", 10.0, 0.0, 10.0, 10.0, 1.0),
        degenerate_line_object("tall-line", 110.0),
    ];
    let (object, other, required_mm) = expect_too_close(validate_sequential_print_clearance(
        &degenerate_makes_scene_tall,
        &by_object_config(),
    ));
    assert_eq!(object, "slab-b");
    assert_eq!(other, "slab-a");
    assert!(
        (required_mm - 39.8).abs() < 1e-3,
        "the tall degenerate must flip the margin to 2 * 19.9, got {required_mm}"
    );
}
