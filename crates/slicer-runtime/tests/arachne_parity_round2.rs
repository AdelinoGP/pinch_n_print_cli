//! # Arachne parity audit round 3 — green parity regression locks.
//!
//! Four GREEN parity regression locks covering the three parity gaps audited
//! against `parity/arachne` (G12, G15, G20). All four pass on the current
//! tree; each one pins a named OrcaSlicer behavior and panics with a message
//! of the form:
//!
//! `PARITY GAP: <feature> | expected: <orcaslicer behavior> | got: <current
//! behavior> | ref: <OrcaSlicer path:line>`
//!
//! if that behavior regresses. Do not `#[ignore]`, weaken, or delete these
//! tests to keep the build green — each one is the regression lock for the
//! OrcaSlicer behavior it names.
//!
//! Coordinate convention (`docs/08_coordinate_system.md`): 1 unit = 100 nm =
//! 10⁻⁴ mm. All config keys are snake_case.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;
#[path = "fixtures/arachne_parity/mod.rs"]
mod fixtures;

use slicer_core::arachne::{run_arachne_pipeline, simplify_toolpaths, ArachneParams};
use slicer_core::beading::factory::{BeadingFactoryParams, BeadingStrategyFactory};
use slicer_ir::{
    ConfigValue, ExPolygon, ExtrusionLine, Point2, Polygon, SemVer, SliceIR, SlicedRegion,
};
use slicer_runtime::instance_pool::{build_wasm_instance_pool, WasmArtifactMetadata};
use slicer_runtime::manifest::LoadedModuleBuilder;
use slicer_runtime::{Blackboard, CompiledModuleBuilder, LayerArena, WasmRuntimeDispatcher};
use slicer_wasm_host::host::HOST_ARACHNE_WALL_SEQUENCE_CAPTURE;
use std::collections::HashMap;
use std::sync::Arc;

// ===========================================================================
// G12 — wall region ordering: inner (odd) region must follow enclosing even
// region (OrcaSlicer `WallToolPaths::getRegionOrder`; PerimeterGenerator's
// finalized-extrusion walk).
// ===========================================================================

/// G12: drive `run_arachne_pipeline` with two concentric square islands and
/// assert the outer-wall (`inset_idx == 0`) `ExtrusionLine`s precede the
/// inner-wall (`inset_idx >= 1`) ones in the returned `Vec`.
///
/// The direct-core fixture establishes only finalized-line ordering. Separate
/// guest-host and end-to-end tests cover three-state wall-sequence propagation.
// KEEP-review (runtime-reg-merges): G12 regression lock — an inner (odd) wall region must follow its enclosing even region; originally red against parity/arachne.
#[test]
fn arachne_parity_wall_region_order_odd_after_enclosing() {
    let params = ArachneParams {
        wall_sequence: slicer_core::perimeter_utils::WallSequence::OuterInner,
        ..ArachneParams::default()
    };

    let lines = match run_arachne_pipeline(
        &fixtures::ex_polygons_concentric_islands_mm(),
        &params,
        false,
    ) {
        Ok((lines, _inner_contours)) => lines,
        Err(_) => panic!(
            "PARITY GAP: wall region order odd-after-enclosing | expected: \
             emitted wall regions ordered so inner (odd) region follows its \
              enclosing even region (WallToolPaths::getRegionOrder) | got: \
              pipeline did not produce finalized region order | observed \
              first_inner=N/A last_outer=N/A"
        ),
    };

    let unordered_params = ArachneParams {
        wall_sequence: slicer_core::perimeter_utils::WallSequence::InnerOuter,
        ..params
    };
    let baseline = run_arachne_pipeline(
        &fixtures::ex_polygons_concentric_islands_mm(),
        &unordered_params,
        false,
    )
    .expect("same finalized lines should be available without region ordering")
    .0;

    assert_eq!(
        lines.len(),
        baseline.len(),
        "region ordering must retain every finalized line"
    );
    let mut matched = vec![false; baseline.len()];
    for line in &lines {
        let Some(index) = baseline
            .iter()
            .enumerate()
            .find(|(index, candidate)| !matched[*index] && *candidate == line)
            .map(|(index, _)| index)
        else {
            panic!("region ordering output contains a line absent from the baseline")
        };
        matched[index] = true;
    }

    if lines.is_empty() {
        panic!(
            "PARITY GAP: wall region order odd-after-enclosing | expected: \
             emitted wall regions ordered so inner (odd) region follows its \
              enclosing even region (WallToolPaths::getRegionOrder) | got: \
              pipeline returned no finalized lines | observed \
              first_inner=N/A last_outer=N/A"
        );
    }

    // First index of any inner wall and last index of any outer wall.
    let first_inner = lines.iter().position(|l| l.inset_idx >= 1);
    let last_outer = lines.iter().rposition(|l| l.inset_idx == 0);

    let (first_inner, last_outer) = match (first_inner, last_outer) {
        (Some(o), Some(i)) => (o, i),
        _ => panic!(
            "PARITY GAP: wall region order odd-after-enclosing | expected: \
             emitted wall regions ordered so inner (odd) region follows its \
              enclosing even region (WallToolPaths::getRegionOrder) | got: \
              pipeline omitted an outer or inner line | observed \
              first_inner={first_inner:?} last_outer={last_outer:?}"
        ),
    };

    // The first inner line must follow the last enclosing outer line.
    assert!(
        first_inner > last_outer,
        "PARITY GAP: wall region order odd-after-enclosing | expected: \
         emitted wall regions ordered so inner (odd) region follows its \
          enclosing even region (WallToolPaths::getRegionOrder) | got: \
          finalized pipeline order violates the enclosing-region precedence | observed \
          first_inner={first_inner} last_outer={last_outer}"
    );
}

/// AC-5: invoke the production Arachne guest and observe the resolved wall
/// sequence at the host boundary for every mode on both the first and a later
/// layer.  The config is deliberately changed per invocation; a boolean or a
/// host-side default would make at least one of these exact sequences fail.
// KEEP-review (runtime-reg-merges): wasm-boundary regression lock (doc pins AC-5) — the resolved wall sequence must survive the production Arachne guest boundary for every mode and layer.
#[test]
fn arachne_wall_sequence_survives_wasm_boundary() {
    for &(layer_index, mode) in &[
        (0, "InnerOuter"),
        (3, "InnerOuter"),
        (0, "OuterInner"),
        (3, "OuterInner"),
        (0, "InnerOuterInner"),
        (3, "InnerOuterInner"),
    ] {
        HOST_ARACHNE_WALL_SEQUENCE_CAPTURE
            .lock()
            .expect("Arachne wall-sequence capture mutex poisoned")
            .clear();
        run_real_arachne_guest(layer_index, mode);
        let captured = HOST_ARACHNE_WALL_SEQUENCE_CAPTURE
            .lock()
            .expect("Arachne wall-sequence capture mutex poisoned")
            .clone();
        let expected_wit = match mode {
            "InnerOuter" => slicer_wasm_host::host::layer::slicer::common::host_services::WallSequence::InnerOuter,
            "OuterInner" => slicer_wasm_host::host::layer::slicer::common::host_services::WallSequence::OuterInner,
            "InnerOuterInner" => slicer_wasm_host::host::layer::slicer::common::host_services::WallSequence::InnerOuterInner,
            _ => unreachable!("test case has an unsupported wall sequence"),
        };
        assert_eq!(
            captured,
            vec![expected_wit],
            "AC-5: decoded host input for {mode} at layer {layer_index}"
        );
    }
}

fn run_real_arachne_guest(layer_index: u32, wall_sequence: &str) {
    let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("modules/core-modules/arachne-perimeters/arachne-perimeters.wasm");
    assert!(
        wasm_path.exists(),
        "real arachne guest is missing: {}",
        wasm_path.display()
    );

    let engine = crate::common::wasm_cache::shared_engine();
    let component = crate::common::wasm_cache::compiled_component_at(&wasm_path);
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let loaded = LoadedModuleBuilder::new(
        "com.core.arachne-perimeters",
        SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        "Layer::Perimeters",
        wasm_path,
    )
    .ir_reads(vec!["SliceIR".to_string(), "PaintRegionIR".to_string()])
    .ir_writes(vec!["PerimeterIR".to_string()])
    .claims(vec!["perimeter-generator".to_string()])
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 5,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build();
    let pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .unwrap(),
    );
    let mut config = HashMap::new();
    config.insert(
        "wall_sequence".to_string(),
        ConfigValue::String(wall_sequence.to_string()),
    );
    // Required-read baseline (packet 06 5c): classified reads in
    // run_perimeters/arachne_params_from_config are now require_*; the view
    // holds every key the path reads at manifest-default values. line_width
    // holds its post-expansion default (1.125 x nozzle_diameter = 0.45): the
    // raw 0 is the auto sentinel expanded at Phase B and cannot survive the
    // D-162 spacing gate.
    config.insert("layer_height".to_string(), ConfigValue::Float(0.2));
    config.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.4));
    config.insert("line_width".to_string(), ConfigValue::Float(0.45));
    config.insert("resolution".to_string(), ConfigValue::Float(0.01));
    config.insert("bridge_line_width".to_string(), ConfigValue::Float(0.0));
    config.insert(
        "initial_layer_line_width".to_string(),
        ConfigValue::Float(0.0),
    );
    config.insert("inner_wall_line_width".to_string(), ConfigValue::Float(0.0));
    config.insert("outer_wall_line_width".to_string(), ConfigValue::Float(0.0));
    config.insert("wall_loops".to_string(), ConfigValue::Int(3));
    config.insert("extra_perimeters".to_string(), ConfigValue::Int(0));
    config.insert("precise_outer_wall".to_string(), ConfigValue::Bool(false));
    config.insert("support_raft_layers".to_string(), ConfigValue::Int(0));
    config.insert("only_one_wall_top".to_string(), ConfigValue::Bool(false));
    config.insert(
        "wall_direction".to_string(),
        ConfigValue::String("counter_clockwise".to_string()),
    );
    config.insert("alternate_extra_wall".to_string(), ConfigValue::Bool(false));
    config.insert("spiral_mode".to_string(), ConfigValue::Bool(false));
    config.insert(
        "sparse_infill_density".to_string(),
        ConfigValue::Float(20.0),
    );
    config.insert(
        "only_one_wall_first_layer".to_string(),
        ConfigValue::Bool(false),
    );
    config.insert("detect_overhang_wall".to_string(), ConfigValue::Bool(true));
    config.insert("overhang_reverse".to_string(), ConfigValue::Bool(false));
    config.insert(
        "overhang_reverse_internal_only".to_string(),
        ConfigValue::Bool(false),
    );
    config.insert(
        "overhang_reverse_threshold".to_string(),
        ConfigValue::FloatOrPercent {
            value: 50.0,
            is_percent: true,
        },
    );
    config.insert("bridge_flow".to_string(), ConfigValue::Float(1.0));
    config.insert("thick_bridges".to_string(), ConfigValue::Bool(false));
    config.insert(
        "seam_candidate_angle_threshold_deg".to_string(),
        ConfigValue::Float(30.0),
    );
    let bundle = crate::common::TestModuleBundle {
        module: CompiledModuleBuilder::new(loaded.id().to_string())
            .config_view(Arc::new(slicer_ir::ConfigView::from_map(config)))
            .build(),
        pool,
        component: Some(component),
    };
    let side = slicer_ir::mm_to_units(10.0);
    let region = SlicedRegion {
        object_id: "obj-a".to_string(),
        polygons: vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: 0, y: 0 },
                    Point2 { x: side, y: 0 },
                    Point2 { x: side, y: side },
                    Point2 { x: 0, y: side },
                ],
            },
            holes: Vec::new(),
        }],
        effective_layer_height: 0.2,
        ..Default::default()
    };
    let mut arena = LayerArena::new();
    arena
        .set_slice(SliceIR {
            global_layer_index: layer_index,
            z: 0.2,
            regions: vec![region],
            ..Default::default()
        })
        .unwrap();
    let mut blackboard = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    // Direct-dispatch fixture: the staged arena slice supplies selection
    // candidates, and every candidate carries exact build-time config
    // authority (the helper's fallback map is absent here).
    let mut region_map = slicer_ir::RegionMapIR::default();
    let config_id = region_map.intern_config(slicer_ir::ResolvedConfig {
        layer_height: 0.2,
        line_width: 0.45,
        wall_loops: 3,
        ..Default::default()
    });
    region_map.entries.insert(
        slicer_ir::RegionKey {
            global_layer_index: layer_index,
            object_id: "obj-a".into(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        slicer_ir::RegionPlan {
            config: config_id,
            ..Default::default()
        },
    );
    blackboard
        .commit_region_map(Arc::new(region_map))
        .expect("commit exact arachne fixture map");
    let layer = slicer_ir::GlobalLayer {
        index: layer_index,
        z: 0.2,
        ..Default::default()
    };
    crate::common::run_layer_and_commit_with_bundle(
        &dispatcher,
        "Layer::Perimeters",
        &layer,
        &bundle,
        &blackboard,
        &mut arena,
    )
    .unwrap();
}

// ===========================================================================
// G15 — BeadingStrategy::get_split_middle_threshold exposed and consumed by
// RedistributeBeadingStrategy.
// ===========================================================================

/// G15 (TDD-red → closed): `BeadingStrategy::get_split_middle_threshold` and
/// `get_add_middle_threshold` must exist on the `BeadingStrategy` trait and be
/// observable on the `Limited` top of a fully-decorated stack built by
/// `BeadingStrategyFactory::create_stack`.
///
/// OrcaSlicer ref: `BeadingStrategy.hpp` (`getSplitMiddleThreshold` /
/// `getAddMiddleThreshold`); consumed by `RedistributeBeadingStrategy` to pick
/// the optimal bead count.
///
/// The expected values are the canonical WIDTH-denominator forms from
/// `WallToolPaths::generate`:
///
/// ```text
/// bump  = layer_height * (1 - PI/4)                    = 2000 * (1 - PI/4) units
/// split = clamp(2 * min_bead_width / (outer_width + bump) - 1, 0.01, 0.99)
///       = 2 * 4000 / (4000 + 429.20367...) - 1         = 0.80619375...
/// add   = clamp(min_bead_width / (inner_width + bump), 0.01, 0.99)
///       = 4000 / (4000 + 429.20367...)                 = 0.90309687...
/// ```
///
/// with `BeadingFactoryParams::default()` (`min_output_width` = `optimal_width`
/// = `preferred_bead_width_outer` = 4000 units, `layer_height` = 2000 units =
/// 0.2 mm). This test previously pinned `0.99` for both, which was the
/// pre-H2 spacing-denominator result (the `[0.01, 0.99]` clamp saturating);
/// the canonical denominators now produce the values above. Re-derived
/// against `WallToolPaths.cpp`'s formulas, cross-checked by
/// `crates/slicer-core/tests/beading/factory.rs`'s
/// `beading_factory_divides_by_extrusion_widths_not_spacings`.
// KEEP-review (runtime-reg-merges): G15 regression lock — factory split-middle thresholds stay observable and consumed on the Limited top strategy.
#[test]
fn arachne_parity_beading_split_middle_threshold_exposed() {
    // AC-2: G15. The factory-computed thresholds must be observable on the
    // `Limited` top of a fully-decorated stack.
    let params = BeadingFactoryParams {
        print_thin_walls: true,
        outer_wall_offset: 1.0,
        ..BeadingFactoryParams::default()
    };
    let stack = BeadingStrategyFactory::create_stack(&params);

    let bump = params.layer_height * (1.0 - std::f64::consts::FRAC_PI_4);
    let expected_split =
        2.0 * params.min_output_width / (params.preferred_bead_width_outer + bump) - 1.0;
    let expected_add = params.min_output_width / (params.optimal_width + bump);

    let split = stack.get_split_middle_threshold();
    let add = stack.get_add_middle_threshold();
    assert!(
        (split - expected_split).abs() < 1e-12,
        "AC-2 G15: get_split_middle_threshold on Limited top must equal the \
         canonical width-denominator value {expected_split}; got {split}"
    );
    assert!(
        (add - expected_add).abs() < 1e-12,
        "AC-2 G15: get_add_middle_threshold on Limited top must equal the \
         canonical width-denominator value {expected_add}; got {add}"
    );
}

// ===========================================================================
// G20 — simplify: intersection-distance gate preserves near-colinear middle
// junctions whose chord-intersection lies too far from neighbors.
// ===========================================================================

/// G20: build an `ExtrusionLine` from
/// `fixtures::simplify_input_intersection_distance_gate()` (a thin "Z" polyline
/// of four junctions) and run `simplify_toolpaths` with parameters that place
/// the middle junctions *inside* the intersection-distance gate. OrcaSlicer's
/// `ExtrusionLine::simplify` rejects removal when the intersection of the
/// extended `(prev, curr)` lines lies more than
/// `smallest_line_segment_squared` from either neighbor, so the middle
/// junctions are PRESERVED (4 junctions remain).
///
/// OrcaSlicer ref: `Arachne/utils/ExtrusionLine.cpp:163-175`.
// KEEP-review (runtime-reg-merges): G20 regression lock — simplify's intersection-distance gate preserves all four near-colinear junctions in order.
#[test]
fn arachne_parity_simplify_intersection_distance_gate_present() {
    let line = ExtrusionLine {
        junctions: fixtures::simplify_input_intersection_distance_gate(),
        inset_idx: 0,
        is_odd: false,
        is_closed: false,
    };
    let expected: Vec<(f64, f64)> = line
        .junctions
        .iter()
        .map(|j| (j.p.x as f64, j.p.y as f64))
        .collect();

    // AC-6: G20. The previous `smallest_line_segment_squared = 0.0` made the
    // tier-3 gate (`ExtrusionLine.cpp:162-164`) reduce to `length2 < 0` —
    // unsatisfiable for every input — so the intersection/`dist_greater` path
    // (`:166-220`) was dead and the old test could not have exercised the gate
    // it names. The new parameters place junction 2 inside the gate. **The
    // assertion is strengthened, never weakened.**
    let result = simplify_toolpaths(vec![line], 1e-3, 1.0, f64::INFINITY);

    assert!(
        !result.is_empty(),
        "AC-6 G20: simplify must return at least one ExtrusionLine"
    );

    let kept = result[0].junctions.len();
    assert_eq!(
        kept, 4,
        "AC-6 G20: intersection-distance gate must preserve all 4 junctions; observed {kept}"
    );

    // Exact junction-sequence check: the four original junctions must be
    // preserved unchanged (the middle two survive the dist_greater gate).
    let got: Vec<(f64, f64)> = result[0]
        .junctions
        .iter()
        .map(|j| (j.p.x as f64, j.p.y as f64))
        .collect();
    assert_eq!(
        got, expected,
        "AC-6 G20: preserved junction sequence must exactly match the fixture input"
    );

    // Touch Point2 so the import is meaningful for coordinate hygiene.
    let _ = Point2::from_mm(0.0, 0.0);
}
