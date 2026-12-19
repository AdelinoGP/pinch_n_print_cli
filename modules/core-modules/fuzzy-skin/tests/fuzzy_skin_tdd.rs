//! TDD tests for the fuzzy-skin module (TASK-092).
//!
//! Tests verify selective outer-wall perturbation using propagated feature flags
//! while preserving path/flag cardinality for the `Layer::PerimetersPostProcess` stage.

use slicer_ir::{
    ConfigView, ExtrusionPath3D, ExtrusionRole, LoopType, Point3WithWidth, WallBoundaryType,
    WallFeatureFlags, WallLoop, WidthProfile,
};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::test_support::fixtures::wall_loop_base;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

use fuzzy_skin::FuzzySkinModule;
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;

/// Helper: create default WallFeatureFlags with fuzzy_skin set to the given value.
fn flags(fuzzy: bool) -> WallFeatureFlags {
    WallFeatureFlags {
        fuzzy_skin: fuzzy,
        ..Default::default()
    }
}

/// Helper: create a simple outer wall loop with 4 points forming a square.
fn outer_wall(z: f32, fuzzy_flags: &[bool]) -> WallLoop {
    let points = vec![
        Point3WithWidth {
            x: 0.0,
            y: 0.0,
            z,
            width: 0.4,
            ..Default::default()
        },
        Point3WithWidth {
            x: 10.0,
            y: 0.0,
            z,
            width: 0.4,
            ..Default::default()
        },
        Point3WithWidth {
            x: 10.0,
            y: 10.0,
            z,
            width: 0.4,
            ..Default::default()
        },
        Point3WithWidth {
            x: 0.0,
            y: 10.0,
            z,
            width: 0.4,
            ..Default::default()
        },
    ];
    let feature_flags: Vec<WallFeatureFlags> = fuzzy_flags.iter().map(|f| flags(*f)).collect();
    let widths = vec![0.4; points.len()];
    WallLoop {
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        width_profile: WidthProfile { widths },
        feature_flags,
        ..wall_loop_base(LoopType::Outer, WallBoundaryType::ExteriorSurface)
    }
}

/// Helper: outer wall loop with per-point widths (packet 05 step 4, MX-006).
/// Five points forming a closed 10 mm square; `points[i].width = widths[i]`
/// and `width_profile.widths = widths`, so the two width channels start
/// parallel by point. Segment 0 runs (0,0) -> (10,0) along +x, so an inserted
/// sample's along-segment parameter `t` recovers exactly from its x coordinate
/// (the perpendicular displacement is purely in y on that segment). Flow
/// factors are fixed per point and segment 0's endpoints differ (1.0 -> 1.5)
/// so flow-interpolation checks are not vacuous. Feature flags start
/// all-false; each test sets the `fuzzy_skin` flag it needs.
fn outer_wall_with_widths(z: f32, widths: [f32; 5]) -> WallLoop {
    let xs = [0.0f32, 10.0, 10.0, 0.0, 0.0];
    let ys = [0.0f32, 0.0, 10.0, 10.0, 0.0];
    let flow_factors = [1.0f32, 1.5, 0.8, 1.2, 1.0];
    let points: Vec<Point3WithWidth> = (0..5)
        .map(|i| Point3WithWidth {
            x: xs[i],
            y: ys[i],
            z,
            width: widths[i],
            flow_factor: flow_factors[i],
            ..Default::default()
        })
        .collect();
    WallLoop {
        path: ExtrusionPath3D {
            points,
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        width_profile: WidthProfile {
            widths: widths.to_vec(),
        },
        feature_flags: vec![flags(false); 5],
        ..wall_loop_base(LoopType::Outer, WallBoundaryType::ExteriorSurface)
    }
}

/// Helper: create an inner wall loop.
fn inner_wall(z: f32) -> WallLoop {
    let points = vec![
        Point3WithWidth {
            x: 1.0,
            y: 1.0,
            z,
            width: 0.4,
            ..Default::default()
        },
        Point3WithWidth {
            x: 9.0,
            y: 1.0,
            z,
            width: 0.4,
            ..Default::default()
        },
        Point3WithWidth {
            x: 9.0,
            y: 9.0,
            z,
            width: 0.4,
            ..Default::default()
        },
        Point3WithWidth {
            x: 1.0,
            y: 9.0,
            z,
            width: 0.4,
            ..Default::default()
        },
    ];
    WallLoop {
        perimeter_index: 1,
        path: ExtrusionPath3D {
            points: points.clone(),
            ..extrusion_path3d_base(ExtrusionRole::InnerWall)
        },
        width_profile: WidthProfile {
            widths: vec![0.4; points.len()],
        },
        feature_flags: vec![flags(false); 4],
        ..wall_loop_base(LoopType::Inner, WallBoundaryType::ExteriorSurface)
    }
}

/// Helper: create a PerimeterRegionView with given wall loops.
fn region_with_walls(walls: Vec<WallLoop>) -> PerimeterRegionView {
    {
        let mut tmp = PerimeterRegionView::default();
        tmp.set_object_id("obj-0".to_string());
        tmp.set_region_id(0);
        tmp.set_wall_loops(walls);
        tmp.set_infill_areas(vec![]);
        tmp.set_seam_candidates(vec![]);
        tmp.set_resolved_seam(None);
        tmp
    }
}

/// Helper: default config (no overrides).
fn default_config() -> ConfigView {
    // Declared keys (fuzzy-skin.toml) seeded at their manifest defaults,
    // mirroring the production `seed_registry_defaults` step; a bound view
    // always carries them, so per-test setters remain the only overrides.
    ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.2)
        .float("fuzzy_skin_point_distance", 0.3)
        .bool("apply_to_all", false)
        .build()
}

/// Helper: config with apply-to-all = true.
fn apply_to_all_config() -> ConfigView {
    ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.2)
        .float("fuzzy_skin_point_distance", 0.3)
        .bool("apply_to_all", true)
        .build()
}

// ============================================================================
// Test 1: Segments with feature_flags.fuzzy_skin = true are perturbed
// ============================================================================

#[test]
fn fuzzy_flagged_segments_are_perturbed() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let wall = outer_wall(0.3, &[true, true, true, true]);
    let regions = vec![region_with_walls(vec![wall.clone()])];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    let out_walls = output.wall_loops();
    assert_eq!(out_walls.len(), 1, "should produce one wall loop");
    // Output path must differ from input (perturbation applied)
    assert_ne!(
        out_walls[0].path.points, wall.path.points,
        "fuzzy_skin=true segments should be perturbed"
    );
}

// ============================================================================
// Test 2: Segments with feature_flags.fuzzy_skin = false are unchanged
// ============================================================================

#[test]
fn non_fuzzy_segments_unchanged() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let wall = outer_wall(0.3, &[false, false, false, false]);
    let regions = vec![region_with_walls(vec![wall.clone()])];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    let out_walls = output.wall_loops();
    assert_eq!(out_walls.len(), 1);
    assert_eq!(
        out_walls[0].path.points, wall.path.points,
        "fuzzy_skin=false segments should be unchanged"
    );
}

// ============================================================================
// Test 3: apply-to-all = true perturbs all outer wall segments regardless of flags
// ============================================================================

#[test]
fn apply_to_all_perturbs_all_outer() {
    let config = apply_to_all_config();
    let module = FuzzySkinModule::from_config(&config).unwrap();
    // All flags false, but apply-to-all overrides
    let wall = outer_wall(0.3, &[false, false, false, false]);
    let regions = vec![region_with_walls(vec![wall.clone()])];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &config)
        .unwrap();

    let out_walls = output.wall_loops();
    assert_eq!(out_walls.len(), 1);
    assert_ne!(
        out_walls[0].path.points, wall.path.points,
        "apply-to-all should perturb even when flags are false"
    );
}

// ============================================================================
// Test 4: No perturbation on inner walls when apply-to-all is false
// ============================================================================

#[test]
fn inner_walls_not_perturbed() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let inner = inner_wall(0.3);
    let regions = vec![region_with_walls(vec![inner.clone()])];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    let out_walls = output.wall_loops();
    assert_eq!(out_walls.len(), 1);
    assert_eq!(
        out_walls[0].path.points, inner.path.points,
        "inner walls should never be perturbed"
    );
}

// ============================================================================
// Test 5: Path point count and feature_flags remain parallel after perturbation
// ============================================================================

#[test]
fn feature_flags_parallel_with_points() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let wall = outer_wall(0.3, &[true, true, true, true]);
    let regions = vec![region_with_walls(vec![wall])];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    let out_walls = output.wall_loops();
    assert_eq!(out_walls.len(), 1);
    let w = &out_walls[0];
    assert_eq!(
        w.feature_flags.len(),
        w.path.points.len(),
        "feature_flags.len() must equal path.points.len() after perturbation"
    );
    // Width profile must also be parallel
    assert_eq!(
        w.width_profile.widths.len(),
        w.path.points.len(),
        "width_profile.widths.len() must equal path.points.len() after perturbation"
    );
}

// ============================================================================
// Test 6: Property test — all output points have finite coordinates
// ============================================================================

#[test]
fn all_output_points_finite() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let wall = outer_wall(0.3, &[true, true, true, true]);
    let regions = vec![region_with_walls(vec![wall])];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    for w in output.wall_loops() {
        for pt in &w.path.points {
            assert!(pt.x.is_finite(), "x must be finite, got {}", pt.x);
            assert!(pt.y.is_finite(), "y must be finite, got {}", pt.y);
            assert!(pt.z.is_finite(), "z must be finite, got {}", pt.z);
            assert!(pt.width.is_finite(), "width must be finite");
            assert!(pt.flow_factor.is_finite(), "flow_factor must be finite");
        }
    }
}

// ============================================================================
// Test 7: from_config with default config succeeds
// ============================================================================

#[test]
fn from_config_defaults() {
    let module = FuzzySkinModule::from_config(&default_config());
    assert!(module.is_ok());
}

#[test]
fn empty_config_uses_canonical_fuzzy_skin_defaults() {
    let wall = outer_wall(0.3, &[true, true, true, true]);
    let regions = vec![region_with_walls(vec![wall])];
    let default = default_config();
    let canonical = ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 0.2)
        .float("fuzzy_skin_point_distance", 0.3)
        .bool("apply_to_all", false)
        .build();

    let mut default_output = PerimeterOutputBuilder::new();
    FuzzySkinModule::from_config(&default)
        .unwrap()
        .run_wall_postprocess(0, &regions, &mut default_output, &default)
        .unwrap();

    let mut canonical_output = PerimeterOutputBuilder::new();
    FuzzySkinModule::from_config(&canonical)
        .unwrap()
        .run_wall_postprocess(0, &regions, &mut canonical_output, &canonical)
        .unwrap();

    assert_eq!(default_output.wall_loops(), canonical_output.wall_loops());
}

// ============================================================================
// Test 8: from_config with custom config succeeds
// ============================================================================

#[test]
fn from_config_custom_config() {
    let config = ConfigViewBuilder::new()
        .float("fuzzy_skin_thickness", 1.0)
        .float("fuzzy_skin_point_distance", 0.5)
        .bool("apply_to_all", true)
        .build();
    let module = FuzzySkinModule::from_config(&config);
    assert!(module.is_ok());
}

// ============================================================================
// Test 9: Empty regions produce no output wall loops
// ============================================================================

#[test]
fn empty_regions_no_output() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let regions: Vec<PerimeterRegionView> = vec![];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    assert!(
        output.wall_loops().is_empty(),
        "empty regions should produce no wall loops"
    );
}

// ============================================================================
// Test 10: Deterministic — same inputs produce same outputs (seeded RNG)
// ============================================================================

#[test]
fn deterministic_output() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let wall = outer_wall(0.3, &[true, true, true, true]);
    let regions = vec![region_with_walls(vec![wall])];

    let mut output1 = PerimeterOutputBuilder::new();
    module
        .run_wall_postprocess(0, &regions, &mut output1, &default_config())
        .unwrap();

    let mut output2 = PerimeterOutputBuilder::new();
    module
        .run_wall_postprocess(0, &regions, &mut output2, &default_config())
        .unwrap();

    assert_eq!(
        output1.wall_loops()[0].path.points,
        output2.wall_loops()[0].path.points,
        "same inputs must produce identical outputs (seeded RNG)"
    );
}

#[test]
fn mixed_fuzzy_loops_keep_unflagged_tail_vertices() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let wall = outer_wall(0.3, &[true, false, false, false]);
    let regions = vec![region_with_walls(vec![wall.clone()])];
    let mut output = PerimeterOutputBuilder::new();

    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    let points = &output.wall_loops()[0].path.points;
    let last = points.last().expect("mixed fuzzy loop should keep points");

    assert_eq!(
        *last, wall.path.points[3],
        "unflagged tail segments should retain the original final vertex"
    );
    assert!(
        points.contains(&wall.path.points[2]),
        "unflagged vertices must remain present on mixed loops"
    );
}

// ============================================================================
// Packet 05 (module-canonical-parity) step 4: failing-first tests for the
// inserted fuzzy-skin width (MX-006). The live kernel pushes the segment-START
// width into the profile channel and an interpolated width into the point
// channel for inserted samples; step 5 moves both to the segment END.
// ============================================================================

/// AC-5 (MX-006): every inserted fuzzy-skin sample carries the segment-END
/// width on both channels. Fixture: widths [0.4, 0.6, 0.4, 0.6, 0.4] with
/// fuzzy_skin on segment 0 only, so segment 0 runs from width 0.4 to width 0.6
/// and its inserts must carry 0.6 — the endpoint, not the start.
#[test]
fn inserted_sample_carries_segment_end_width_on_both_channels() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let mut wall = outer_wall_with_widths(0.3, [0.4, 0.6, 0.4, 0.6, 0.4]);
    wall.feature_flags[0] = flags(true); // fuzzy_skin on segment 0 only
    let regions = vec![region_with_walls(vec![wall.clone()])];
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    let out = &output.wall_loops()[0];
    let points = &out.path.points;
    let widths = &out.width_profile.widths;
    assert_eq!(
        points.len(),
        widths.len(),
        "width channels stay parallel in length"
    );
    assert_eq!(
        out.feature_flags.len(),
        points.len(),
        "feature flags stay parallel in length"
    );
    // Output layout: [p0, ...segment-0 inserts..., p1, p2, p3, p4]. Segments
    // 1-3 are unflagged (apply_to_all is false), so they emit no inserts and
    // their endpoints pass through verbatim as the last four entries.
    let insert_count = points.len() - 5;
    assert!(
        insert_count > 0,
        "segment 0 (10 mm at the default 0.3 mm point distance) must emit inserted samples"
    );
    let inserts = &points[1..1 + insert_count];
    let insert_widths = &widths[1..1 + insert_count];

    // AC-5: every inserted sample on segment 0 carries the SEGMENT-END width
    // 0.6 (widths[1]) on BOTH channels — canonical fuzzy_extrusion_line's
    // Displacement arm emits p1.w — not the segment-start 0.4. Asserted before
    // the parallelism sweep so the failing-first RED lands on this expectation.
    for (i, (pt, w)) in inserts.iter().zip(insert_widths.iter()).enumerate() {
        assert!(
            pt.width == 0.6 && *w == 0.6,
            "inserted sample {i} on segment 0 must carry the segment-end width 0.6 on both \\
             channels, got point {} / profile {w}",
            pt.width
        );
    }

    // Parallel-by-point contract (docs/02_ir_schemas.md): for every emitted
    // index k across the whole loop, path.points[k].width == width_profile.widths[k].
    for k in 0..points.len() {
        assert_eq!(
            points[k].width, widths[k],
            "index {k} breaks the parallel-by-point width contract: point {} vs profile {}",
            points[k].width, widths[k]
        );
    }
}

/// AC-N2 (MX-006 negative): what the step-5 fix must NOT break. The unselected
/// segments' endpoints pass through bit-exact in point, flag and profile width;
/// every inserted flag equals the segment-start flag; and inserted flow_factor
/// is still interpolated along the segment (the fixture's segment-0 endpoint
/// flow factors differ, 1.0 -> 1.5, so the interpolation check is not vacuous).
#[test]
fn unselected_span_stays_bit_exact_and_inserted_flow_still_interpolates() {
    let module = FuzzySkinModule::from_config(&default_config()).unwrap();
    let mut wall = outer_wall_with_widths(0.3, [0.4, 0.6, 0.4, 0.6, 0.4]);
    wall.feature_flags[0] = flags(true); // fuzzy_skin on segment 0 only
    let regions = vec![region_with_walls(vec![wall.clone()])];
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_wall_postprocess(0, &regions, &mut output, &default_config())
        .unwrap();

    let out = &output.wall_loops()[0];
    let points = &out.path.points;
    let insert_count = points.len() - 5;
    assert!(
        insert_count > 0,
        "segment 0 (10 mm at the default 0.3 mm point distance) must emit inserted samples"
    );
    let inserts = &points[1..1 + insert_count];

    // Unselected spans pass through verbatim: p0 first, then the last four
    // entries are the endpoint pushes p1..p4 (segments 1-3 emit no inserts).
    assert_eq!(
        points[0], wall.path.points[0],
        "first point must pass through bit-exact"
    );
    assert_eq!(
        out.feature_flags[0], wall.feature_flags[0],
        "first point's flag must pass through bit-exact"
    );
    assert_eq!(
        out.width_profile.widths[0], wall.width_profile.widths[0],
        "first point's profile width must pass through bit-exact"
    );
    let tail_start = points.len() - 4;
    for i in 1..5usize {
        let k = tail_start + (i - 1);
        assert_eq!(
            points[k], wall.path.points[i],
            "unselected endpoint points[{i}] must pass through bit-exact in point"
        );
        assert_eq!(
            out.feature_flags[k], wall.feature_flags[i],
            "unselected endpoint {i} must pass through bit-exact in flag"
        );
        assert_eq!(
            out.width_profile.widths[k], wall.width_profile.widths[i],
            "unselected endpoint {i} must pass through bit-exact in profile width"
        );
    }

    // Every inserted flag equals the segment-START flag (flags[0]).
    for (i, f) in out.feature_flags[1..1 + insert_count].iter().enumerate() {
        assert_eq!(
            *f, wall.feature_flags[0],
            "inserted flag {i} must equal the segment-start flag"
        );
    }

    // Inserted flow_factor is still interpolated along segment 0. The segment
    // runs (0,0) -> (10,0) along +x, so t recovers exactly from the emitted x
    // (the perpendicular displacement is purely in y on this segment).
    let p0 = wall.path.points[0];
    let p1 = wall.path.points[1];
    assert!(
        p0.flow_factor != p1.flow_factor,
        "fixture segment-0 endpoint flow factors must differ or the interpolation check is vacuous"
    );
    let lo = p0.flow_factor.min(p1.flow_factor);
    let hi = p0.flow_factor.max(p1.flow_factor);
    for (i, pt) in inserts.iter().enumerate() {
        let t = (pt.x - p0.x) / (p1.x - p0.x);
        let expected = p0.flow_factor + (p1.flow_factor - p0.flow_factor) * t;
        assert!(
            (pt.flow_factor - expected).abs() <= 1e-6,
            "inserted flow_factor {i} must interpolate along segment 0: got {}, expected \
             {expected} at t={t}",
            pt.flow_factor
        );
        assert!(
            pt.flow_factor > lo && pt.flow_factor < hi,
            "inserted flow_factor {i} must sit strictly between the differing endpoints \
             {lo} and {hi}, got {}",
            pt.flow_factor
        );
    }
}
