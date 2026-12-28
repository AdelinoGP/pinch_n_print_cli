#![allow(missing_docs)]
//! Regression guard: the native `Layer::Infill` dispatch must resolve each
//! region's held fill-claim set per-region (against the configured fill
//! holder), not hand every module its full declared claim set.
//!
//! Root cause (fixed): `build_native_layer_request` set `held_claims =
//! module.claims` (the module's *declared* claims) for every region. Since
//! `should_emit(role)` gates on the held set, every infill module then saw
//! itself as holding all its fill claims on every region and emitted over
//! areas claimed by other modules. The wasm leg already resolved held claims
//! per-region via `held_claims_for`; the native leg now shares the same
//! `resolve_layer_held_claims_map`.

use std::sync::Arc;

use alignedrectilinear_infill::AlignedRectilinearInfill;
use archimedean_chords_infill::ArchimedeanChordsInfill;
use concentric_infill::ConcentricInfill;
use crosshatch_infill::CrossHatchInfill;
use gyroid_infill::GyroidInfill;
use hilbert_curve_infill::HilbertCurveInfill;
use lateral_honeycomb_infill::LateralHoneycombInfill;
use lateral_lattice_infill::LateralLatticeInfill;
use locked_zag_infill::LockedZagInfill;
use monotonic_infill::MonotonicInfill;
use monotonicline_infill::MonotoniclineInfill;
use octagram_spiral_infill::OctagramSpiralInfill;
use rectilinear_infill::RectilinearInfill;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, LayerStageCommit, Point2, Polygon, SliceIR, SlicedRegion,
    StageId,
};
use slicer_runtime::{
    Blackboard, CompiledModuleBuilder, CompiledModuleLive, LayerArena, LayerStageRunner,
    WasmInstancePool, WasmRuntimeDispatcher,
};

use crate::common::wasm_cache;

fn square() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: Vec::new(),
    }
}

fn config() -> Arc<ConfigView> {
    // Bound-view shape (packet 06 5c-prime): this view feeds both the
    // gyroid and rectilinear native entries, so it carries the union of
    // their contract-required reads at manifest defaults
    // (`make_config` in
    // `modules/core-modules/gyroid-infill/tests/gyroid_infill_tdd.rs` and
    // `baseline_config` in
    // `modules/core-modules/rectilinear-infill/tests/rectilinear_infill_tdd.rs`),
    // with this test's density/line_width winning.
    Arc::new(ConfigView::from_map(
        [
            ("sparse_infill_density".into(), ConfigValue::Float(50.0)),
            // Declared required reads since the guests' config-literal
            // fallbacks migrated to `require_*` (gyroid-infill.toml /
            // rectilinear-infill.toml manifest defaults). Density stays the
            // canonical percent key (50 = 50%); the angle/speed keys carry
            // their canonical Orca names.
            ("infill_direction".into(), ConfigValue::Float(45.0)),
            ("sparse_infill_speed".into(), ConfigValue::Float(60.0)),
            ("bridge_speed".into(), ConfigValue::Float(25.0)),
            ("top_surface_speed".into(), ConfigValue::Float(60.0)),
            (
                "internal_solid_infill_speed".into(),
                ConfigValue::Float(60.0),
            ),
            ("internal_bridge_angle".into(), ConfigValue::Float(0.0)),
            ("line_width".into(), ConfigValue::Float(0.4)),
            ("nozzle_diameter".into(), ConfigValue::Float(0.4)),
            ("bridge_line_width".into(), ConfigValue::Float(0.0)),
            ("initial_layer_line_width".into(), ConfigValue::Float(0.0)),
            ("bridge_density".into(), ConfigValue::Float(1.0)),
            ("bridge_flow".into(), ConfigValue::Float(1.0)),
            ("thick_bridges".into(), ConfigValue::Bool(false)),
            ("internal_bridge_density".into(), ConfigValue::Float(1.0)),
            ("internal_bridge_flow".into(), ConfigValue::Float(1.0)),
            ("thick_internal_bridges".into(), ConfigValue::Bool(true)),
            (
                "dont_filter_internal_bridges".into(),
                ConfigValue::Bool(false),
            ),
            ("enable_extra_bridge_layer".into(), ConfigValue::Bool(false)),
            ("top_surface_line_width".into(), ConfigValue::Float(0.0)),
            (
                "internal_solid_infill_line_width".into(),
                ConfigValue::Float(0.0),
            ),
            ("sparse_infill_line_width".into(), ConfigValue::Float(0.0)),
            ("solid_infill_direction".into(), ConfigValue::Float(0.0)),
            // Packet 13 pattern-specific keys.
            ("lateral_lattice_angle_1".into(), ConfigValue::Float(-45.0)),
            ("lateral_lattice_angle_2".into(), ConfigValue::Float(45.0)),
            ("infill_overhang_angle".into(), ConfigValue::Float(60.0)),
            ("skin_infill_depth".into(), ConfigValue::Float(2.0)),
            ("infill_lock_depth".into(), ConfigValue::Float(1.0)),
            ("skin_infill_density".into(), ConfigValue::Float(25.0)),
            ("skeleton_infill_density".into(), ConfigValue::Float(25.0)),
            ("skin_infill_line_width".into(), ConfigValue::Float(0.4)),
            ("skeleton_infill_line_width".into(), ConfigValue::Float(0.4)),
            ("symmetric_infill_y_axis".into(), ConfigValue::Bool(false)),
            ("infill_shift_step".into(), ConfigValue::Float(0.4)),
            ("fill_multiline".into(), ConfigValue::Int(1)),
            (
                "center_of_surface_pattern".into(),
                ConfigValue::String("each_surface".to_string()),
            ),
            ("resolution".into(), ConfigValue::Float(0.01)),
            ("seam_gap".into(), ConfigValue::Float(0.04)),
            // Packet 64 manifest default required read.
            (
                "detect_narrow_internal_solid_infill".into(),
                ConfigValue::Bool(true),
            ),
        ]
        .into_iter()
        .collect(),
    ))
}

fn slice_with_sparse_region() -> SliceIR {
    let sq = square();
    SliceIR {
        schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: "obj".into(),
            region_id: 0,
            polygons: vec![sq.clone()],
            infill_areas: vec![sq.clone()],
            sparse_infill_area: vec![sq.clone()],
            effective_layer_height: 0.2,
            ..Default::default()
        }],
    }
}

fn cube_mesh() -> Arc<slicer_ir::MeshIR> {
    use slicer_ir::{IndexedTriangleSet, ObjectMesh, Point3, Transform3d};
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 10.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 10.0,
            y: 10.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 10.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 5.0,
        },
        Point3 {
            x: 10.0,
            y: 0.0,
            z: 5.0,
        },
        Point3 {
            x: 10.0,
            y: 10.0,
            z: 5.0,
        },
        Point3 {
            x: 0.0,
            y: 10.0,
            z: 5.0,
        },
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6,
        3, 0, 4, 3, 4, 7,
    ];
    let mut matrix = Transform3d::IDENTITY.matrix;
    matrix[12] = 40.0;
    matrix[13] = 60.0;
    Arc::new(slicer_ir::MeshIR {
        objects: vec![ObjectMesh {
            id: "obj".to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: Transform3d { matrix },
            ..Default::default()
        }],
        ..Default::default()
    })
}

fn slice_with_all_fill_buckets() -> SliceIR {
    let sq = square();
    SliceIR {
        schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: "obj".into(),
            region_id: 0,
            polygons: vec![sq.clone()],
            infill_areas: vec![sq.clone()],
            sparse_infill_area: vec![sq.clone()],
            top_shell_index: Some(1),
            top_solid_fill: vec![sq.clone()],
            bottom_shell_index: Some(0),
            bottom_solid_fill: vec![sq.clone()],
            internal_solid_fill: vec![sq.clone()],
            bridge_areas: vec![sq.clone()],
            is_bridge: true,
            bridge_orientation_deg: 0.0,
            effective_layer_height: 0.2,
            ..Default::default()
        }],
    }
}

/// Multi-role fixture for AC-N2: every fill bucket is non-empty, with
/// depth-0 top and bottom shells so the exposed surface roles are exercised.
fn slice_with_multi_role_buckets() -> SliceIR {
    let sq = square();
    SliceIR {
        schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: "obj".into(),
            region_id: 0,
            polygons: vec![sq.clone()],
            infill_areas: vec![sq.clone()],
            sparse_infill_area: vec![sq.clone()],
            top_shell_index: Some(0),
            top_solid_fill: vec![sq.clone()],
            bottom_shell_index: Some(0),
            bottom_solid_fill: vec![sq.clone()],
            internal_solid_fill: vec![sq.clone()],
            bridge_areas: vec![sq.clone()],
            is_bridge: true,
            bridge_orientation_deg: 0.0,
            effective_layer_height: 0.2,
            ..Default::default()
        }],
    }
}

#[derive(Debug)]
struct DispatchOutcome {
    sparse: usize,
    solid: usize,
    bridge: usize,
    internal_bridge: usize,
    roles: Vec<slicer_ir::ExtrusionRole>,
    infill: Option<slicer_ir::InfillIR>,
}

#[allow(clippy::too_many_arguments)]
fn dispatch_infill(
    module_id: &str,
    claims: Vec<String>,
    resolved: slicer_ir::ResolvedConfig,
    mesh: Arc<slicer_ir::MeshIR>,
    slice: SliceIR,
    cfg: Arc<ConfigView>,
    z: f32,
) -> Result<DispatchOutcome, slicer_ir::LayerStageError> {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let mut blackboard = Blackboard::new(mesh, 1);
    let mut arena = LayerArena::new();
    arena.set_slice(slice).expect("set slice");
    let slice_ref = arena.slice().expect("staged slice");
    let mut map = slicer_ir::RegionMapIR::default();
    let region = &slice_ref.regions[0];
    let mut resolved = resolved;
    for (key, value) in cfg.iter_entries() {
        resolved.extensions.insert(key.to_owned(), value.clone());
    }
    let config_id = map.intern_config(resolved);
    map.entries.insert(
        slicer_ir::RegionKey {
            global_layer_index: slice_ref.global_layer_index,
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            variant_chain: region.variant_chain.clone(),
        },
        slicer_ir::RegionPlan {
            config: config_id,
            ..Default::default()
        },
    );
    blackboard
        .commit_region_map(Arc::new(map))
        .expect("commit holder config");
    blackboard
        .commit_slice_ir(Arc::new(vec![slice_ref.clone()]))
        .expect("commit selection slice");
    let module = CompiledModuleBuilder::new(module_id)
        .claims(claims)
        .config_view(Arc::clone(&cfg))
        .build();
    let live = CompiledModuleLive::new(
        module.module_id(),
        WasmInstancePool::placeholder(),
        None,
        module.claims(),
        Arc::clone(module.config_view()),
    )
    .with_native_entry(match module_id {
        "com.core.gyroid-infill" => GyroidInfill::__slicer_native_entry(),
        "com.core.rectilinear-infill" => RectilinearInfill::__slicer_native_entry(),
        "com.core.crosshatch-infill" => CrossHatchInfill::__slicer_native_entry(),
        "com.core.monotonic-infill" => MonotonicInfill::__slicer_native_entry(),
        "com.core.monotonicline-infill" => MonotoniclineInfill::__slicer_native_entry(),
        "com.core.alignedrectilinear-infill" => AlignedRectilinearInfill::__slicer_native_entry(),
        "com.core.concentric-infill" => ConcentricInfill::__slicer_native_entry(),
        "com.core.hilbert-curve-infill" => HilbertCurveInfill::__slicer_native_entry(),
        "com.core.archimedean-chords-infill" => ArchimedeanChordsInfill::__slicer_native_entry(),
        "com.core.octagram-spiral-infill" => OctagramSpiralInfill::__slicer_native_entry(),
        "com.core.lateral-lattice-infill" => LateralLatticeInfill::__slicer_native_entry(),
        "com.core.lateral-honeycomb-infill" => LateralHoneycombInfill::__slicer_native_entry(),
        "com.core.locked-zag-infill" => LockedZagInfill::__slicer_native_entry(),
        other => panic!("unhandled module {other}"),
    });
    let layer = slicer_ir::GlobalLayer {
        index: 0,
        z,
        ..Default::default()
    };
    let stage: StageId = "Layer::Infill".into();
    let index =
        crate::common::selection_for_module(&stage, &layer, &module, &blackboard, None, None)
            .expect("build fixture selection");
    let selection = index
        .selection_for(layer.index, module.module_id())
        .expect("fixture selection");
    let input = crate::common::layer_input(&blackboard, &arena, selection);
    let result = LayerStageRunner::run_stage(&dispatcher, &stage, &layer, &live, input)?;
    let infill = match result {
        None => {
            return Ok(DispatchOutcome {
                sparse: 0,
                solid: 0,
                bridge: 0,
                internal_bridge: 0,
                roles: Vec::new(),
                infill: None,
            })
        }
        Some(LayerStageCommit::Infill(infill)) => infill,
        Some(other) => panic!("unexpected commit {other:?}"),
    };
    let mut outcome = DispatchOutcome {
        sparse: 0,
        solid: 0,
        bridge: 0,
        internal_bridge: 0,
        roles: Vec::new(),
        infill: Some(infill),
    };
    if let Some(ir) = &outcome.infill {
        for region in &ir.regions {
            outcome.sparse += region.sparse_infill.len();
            outcome.solid += region.solid_infill.len();
            outcome.internal_bridge += region.internal_bridge_infill.len();
            for path in region
                .sparse_infill
                .iter()
                .chain(region.solid_infill.iter())
                .chain(region.internal_bridge_infill.iter())
            {
                outcome.roles.push(path.role.clone());
                if path.role == slicer_ir::ExtrusionRole::BridgeInfill {
                    outcome.bridge += 1;
                }
            }
        }
    }
    Ok(outcome)
}

fn default_resolved(sparse: &str) -> slicer_ir::ResolvedConfig {
    slicer_ir::ResolvedConfig {
        sparse_fill_holder: sparse.into(),
        ..Default::default()
    }
}

/// Run the native `Layer::Infill` dispatch for `module_id` with the given
/// declared claims, returning the total sparse-path count emitted.
fn native_sparse_count(module_id: &str, claims: Vec<String>) -> usize {
    let outcome = dispatch_infill(
        module_id,
        claims,
        default_resolved("rectilinear-infill"),
        Arc::new(slicer_ir::MeshIR::default()),
        slice_with_sparse_region(),
        config(),
        0.2,
    )
    .expect("native dispatch");
    outcome.sparse
}

/// Negative: gyroid declares `claim:sparse-fill` but the default region's
/// `sparse_fill_holder` is `rectilinear-infill`, so gyroid holds nothing and
/// must emit zero sparse paths. Pre-fix this emitted 21 paths (the bug).
#[test]
fn native_gyroid_holds_nothing_by_default() {
    let count = native_sparse_count(
        "com.core.gyroid-infill",
        vec!["claim:sparse-fill".to_string()],
    );
    assert_eq!(
        count, 0,
        "gyroid holds no fill claim on a default region (sparse_fill_holder=rectilinear), \
         but native dispatch emitted {count} sparse paths — held_claims not resolved"
    );
}

/// Positive: rectilinear is the default `sparse_fill_holder`, so it holds the
/// claim and must still emit sparse paths. Guards against the fix over-suppressing.
#[test]
fn native_rectilinear_holds_sparse_by_default() {
    let count = native_sparse_count(
        "com.core.rectilinear-infill",
        vec!["claim:sparse-fill".to_string()],
    );
    assert!(
        count > 0,
        "rectilinear is the default sparse_fill_holder; expected ≥1 sparse path, got {count}"
    );
}

// ── AC-N2: claim scope ────────────────────────────────────────────────────

#[test]
fn ac_n2_crosshatch_emits_no_solid_or_bridge_paths() {
    let outcome = dispatch_infill(
        "com.core.crosshatch-infill",
        vec!["claim:sparse-fill".to_string()],
        default_resolved("crosshatch-infill"),
        cube_mesh(),
        slice_with_all_fill_buckets(),
        config(),
        0.2,
    )
    .expect("crosshatch dispatch");
    assert!(
        outcome.sparse > 0,
        "population guard: crosshatch emits sparse paths"
    );
    assert_eq!(outcome.solid, 0, "crosshatch emits no solid paths");
    assert_eq!(outcome.bridge, 0, "crosshatch emits no bridge paths");
    assert_eq!(
        outcome.internal_bridge, 0,
        "crosshatch emits no internal bridge paths"
    );
    assert!(
        outcome
            .roles
            .iter()
            .all(|role| *role == slicer_ir::ExtrusionRole::SparseInfill),
        "crosshatch may emit only SparseInfill, got {:?}",
        outcome.roles
    );
}

#[test]
fn ac_n2_monotonic_emits_no_sparse_or_bridge_and_rectilinear_keeps_them() {
    let mut resolved = slicer_ir::ResolvedConfig {
        sparse_fill_holder: "rectilinear-infill".into(),
        bridge_fill_holder: "rectilinear-infill".into(),
        top_fill_holder: "monotonic-infill".into(),
        bottom_fill_holder: "monotonic-infill".into(),
        ..Default::default()
    };
    resolved.extensions.insert(
        "internal_solid_fill_holder".to_string(),
        ConfigValue::String("monotonic-infill".to_string()),
    );
    let monotonic_claims = vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ];
    let monotonic = dispatch_infill(
        "com.core.monotonic-infill",
        monotonic_claims,
        resolved.clone(),
        cube_mesh(),
        slice_with_all_fill_buckets(),
        config(),
        0.2,
    )
    .expect("monotonic dispatch");
    assert!(
        monotonic.solid > 0,
        "population guard: monotonic-emitted solid paths exist"
    );
    assert_eq!(monotonic.sparse, 0, "monotonic emits no SparseInfill");
    assert_eq!(monotonic.bridge, 0, "monotonic emits no BridgeInfill");
    assert_eq!(
        monotonic.internal_bridge, 0,
        "monotonic emits no InternalBridgeInfill"
    );
    assert!(
        monotonic.roles.iter().all(|role| matches!(
            role,
            slicer_ir::ExtrusionRole::TopSolidInfill
                | slicer_ir::ExtrusionRole::BottomSolidInfill
                | slicer_ir::ExtrusionRole::InternalSolidInfill
        )),
        "monotonic may emit only the three solid roles, got {:?}",
        monotonic.roles
    );

    let rectilinear_claims = vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:bridge-fill".to_string(),
        "claim:sparse-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ];
    let rectilinear = dispatch_infill(
        "com.core.rectilinear-infill",
        rectilinear_claims,
        resolved,
        cube_mesh(),
        slice_with_all_fill_buckets(),
        config(),
        0.2,
    )
    .expect("rectilinear dispatch");
    assert!(
        rectilinear.sparse > 0,
        "rectilinear must still hold sparse and emit SparseInfill"
    );
    assert!(
        rectilinear.bridge > 0,
        "rectilinear must still hold bridge and emit BridgeInfill"
    );
    assert!(
        !rectilinear.roles.iter().any(|role| matches!(
            role,
            slicer_ir::ExtrusionRole::TopSolidInfill
                | slicer_ir::ExtrusionRole::BottomSolidInfill
                | slicer_ir::ExtrusionRole::InternalSolidInfill
        )),
        "rectilinear holds none of the solid claims in this config, got {:?}",
        rectilinear.roles
    );
}

// ── AC-N2: pattern-specific sparse holders ────────────────────────────────

#[derive(Debug, Default, PartialEq, Eq)]
struct RoleCounts {
    sparse: usize,
    top: usize,
    bottom: usize,
    internal_solid: usize,
    bridge: usize,
    internal_bridge: usize,
}

fn count_infill_roles(outcome: &DispatchOutcome) -> RoleCounts {
    let mut counts = RoleCounts::default();
    let Some(ir) = &outcome.infill else {
        return counts;
    };
    for region in &ir.regions {
        for path in region
            .sparse_infill
            .iter()
            .chain(region.solid_infill.iter())
            .chain(region.internal_bridge_infill.iter())
        {
            match path.role {
                slicer_ir::ExtrusionRole::SparseInfill => counts.sparse += 1,
                slicer_ir::ExtrusionRole::TopSolidInfill => counts.top += 1,
                slicer_ir::ExtrusionRole::BottomSolidInfill => counts.bottom += 1,
                slicer_ir::ExtrusionRole::InternalSolidInfill => counts.internal_solid += 1,
                slicer_ir::ExtrusionRole::BridgeInfill => counts.bridge += 1,
                slicer_ir::ExtrusionRole::InternalBridgeInfill => counts.internal_bridge += 1,
                _ => {}
            }
        }
    }
    counts
}

/// Resolved config with `sparse_fill_holder` set to `holder` and the other
/// four holders explicitly pinned to `rectilinear-infill`, so a later default
/// change (ticket 246) cannot invert the control.
fn resolved_with_sparse_holder(holder: &str) -> slicer_ir::ResolvedConfig {
    let mut resolved = slicer_ir::ResolvedConfig {
        sparse_fill_holder: holder.into(),
        top_fill_holder: "rectilinear-infill".into(),
        bottom_fill_holder: "rectilinear-infill".into(),
        bridge_fill_holder: "rectilinear-infill".into(),
        ..Default::default()
    };
    resolved.extensions.insert(
        "internal_solid_fill_holder".to_string(),
        ConfigValue::String("rectilinear-infill".to_string()),
    );
    resolved
}

fn native_role_counts(module_id: &str, claims: Vec<String>, holder: &str) -> RoleCounts {
    let outcome = dispatch_infill(
        module_id,
        claims,
        resolved_with_sparse_holder(holder),
        cube_mesh(),
        slice_with_multi_role_buckets(),
        config(),
        0.2,
    )
    .expect("native dispatch");
    count_infill_roles(&outcome)
}

#[test]
fn ac_n2_new_sparse_holders_emit_only_sparse_and_rectilinear_keeps_the_rest() {
    for (module_id, holder) in [
        ("com.core.lateral-lattice-infill", "lateral-lattice-infill"),
        (
            "com.core.lateral-honeycomb-infill",
            "lateral-honeycomb-infill",
        ),
        ("com.core.locked-zag-infill", "locked-zag-infill"),
    ] {
        let counts = native_role_counts(module_id, vec!["claim:sparse-fill".to_string()], holder);
        assert!(
            counts.sparse > 0,
            "{module_id}: population guard — sparse count must be > 0, got {counts:?}"
        );
        assert_eq!(counts.top, 0, "{module_id}: top count");
        assert_eq!(counts.bottom, 0, "{module_id}: bottom count");
        assert_eq!(
            counts.internal_solid, 0,
            "{module_id}: internal-solid count"
        );
        assert_eq!(counts.bridge, 0, "{module_id}: bridge count");
        assert_eq!(
            counts.internal_bridge, 0,
            "{module_id}: internal-bridge count"
        );
    }

    let rectilinear = native_role_counts(
        "com.core.rectilinear-infill",
        vec![
            "claim:top-fill".to_string(),
            "claim:bottom-fill".to_string(),
            "claim:bridge-fill".to_string(),
            "claim:sparse-fill".to_string(),
            "claim:internal-solid-fill".to_string(),
        ],
        "com.core.lateral-lattice-infill",
    );
    assert_eq!(
        rectilinear.sparse, 0,
        "rectilinear must emit zero sparse paths under the same config"
    );
    assert!(
        rectilinear.top > 0,
        "rectilinear control: top count > 0, got {rectilinear:?}"
    );
    assert!(
        rectilinear.bottom > 0,
        "rectilinear control: bottom count > 0, got {rectilinear:?}"
    );
    assert!(
        rectilinear.internal_solid > 0,
        "rectilinear control: internal-solid count > 0, got {rectilinear:?}"
    );
    assert!(
        rectilinear.bridge > 0,
        "rectilinear control: bridge count > 0, got {rectilinear:?}"
    );
}

// ── AC-10: native MeshIR object_bounds ────────────────────────────────────

#[test]
fn ac10_crosshatch_native_dispatch_anchors_to_object_centre_and_restores_guard() {
    let cfg = Arc::new(ConfigView::from_map(
        [
            ("sparse_infill_density".into(), ConfigValue::Float(20.0)),
            ("infill_direction".into(), ConfigValue::Float(0.0)),
            ("line_width".into(), ConfigValue::Float(0.45)),
            ("nozzle_diameter".into(), ConfigValue::Float(0.4)),
            ("initial_layer_line_width".into(), ConfigValue::Float(0.0)),
            ("sparse_infill_line_width".into(), ConfigValue::Float(0.0)),
            ("fill_multiline".into(), ConfigValue::Int(1)),
        ]
        .into_iter()
        .collect(),
    ));
    let region_square = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(43.0, 63.0),
                Point2::from_mm(47.0, 63.0),
                Point2::from_mm(47.0, 67.0),
                Point2::from_mm(43.0, 67.0),
            ],
        },
        holes: Vec::new(),
    };
    // Repeat layer for density 20 at print_z = repeat = ls * repeat_ratio.
    let s_flow_mm = 0.45_f32 - 0.2_f32 * (1.0 - std::f32::consts::PI / 4.0);
    let spacing_nm = f64::from(s_flow_mm) * 1_000_000.0;
    let ls_nm = (((spacing_nm / 0.2) as i64) as f64 * 1.08) as i64;
    let repeat_nm = ls_nm as f64 * (1.0 - (-5.0_f64 * 0.2).exp());
    let print_z = (repeat_nm / 1_000_000.0) as f32;
    let slice = SliceIR {
        schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: print_z,
        regions: vec![SlicedRegion {
            object_id: "obj".into(),
            region_id: 0,
            polygons: vec![region_square.clone()],
            infill_areas: vec![region_square.clone()],
            sparse_infill_area: vec![region_square],
            effective_layer_height: 0.2,
            ..Default::default()
        }],
    };

    let outcome = dispatch_infill(
        "com.core.crosshatch-infill",
        vec!["claim:sparse-fill".to_string()],
        default_resolved("crosshatch-infill"),
        cube_mesh(),
        slice,
        cfg,
        print_z,
    )
    .expect("crosshatch native dispatch over MeshIR");
    assert!(
        outcome.sparse > 0,
        "population guard: crosshatch emits sparse paths"
    );
    let ls_port = ls_nm as f64 / 100.0;
    let center_y = 65.0_f64 * 10_000.0;
    let infill = outcome.infill.expect("infill commit");
    let mut checked_rows = 0usize;
    for region in &infill.regions {
        for path in &region.sparse_infill {
            assert!(path.points.len() >= 2);
            let y0 = (path.points[0].y as f64) * 10_000.0;
            let y1 = (path.points[1].y as f64) * 10_000.0;
            assert!((y0 - y1).abs() < 2.0, "repeat rows are horizontal");
            let rel = (y0 - center_y).rem_euclid(ls_port);
            let dist = rel.min(ls_port - rel);
            assert!(
                dist <= 2.0,
                "repeat line y={} is not congruent (mod ls={}) to the object-centre anchor (45,65): offset {rel}",
                path.points[0].y,
                ls_port
            );
            checked_rows += 1;
        }
    }
    assert!(checked_rows > 0, "population guard: repeat rows checked");
    let after = slicer_sdk::host::object_bounds("obj");
    assert!(
        after.is_err(),
        "object_bounds must be Err(HostUnavailable) after dispatch returns"
    );
}

#[test]
fn ac10_missing_object_fails_with_fatal_object_bounds_error() {
    let err = dispatch_infill(
        "com.core.crosshatch-infill",
        vec!["claim:sparse-fill".to_string()],
        default_resolved("crosshatch-infill"),
        Arc::new(slicer_ir::MeshIR::default()),
        slice_with_all_fill_buckets(),
        config(),
        0.2,
    )
    .expect_err("a MeshIR lacking the object must fail dispatch");
    match err {
        slicer_ir::LayerStageError::FatalModule { message, .. } => {
            assert!(
                message.contains("object_bounds"),
                "fatal module error must name object_bounds, got: {message}"
            );
        }
        other => panic!("expected FatalModule, got {other:?}"),
    }
}

// ── AC-11: surface filler claim scope ─────────────────────────────────────

const SURFACE_MODULES: [(&str, &str); 6] = [
    ("com.core.monotonicline-infill", "monotonicline-infill"),
    (
        "com.core.alignedrectilinear-infill",
        "alignedrectilinear-infill",
    ),
    ("com.core.concentric-infill", "concentric-infill"),
    ("com.core.hilbert-curve-infill", "hilbert-curve-infill"),
    (
        "com.core.archimedean-chords-infill",
        "archimedean-chords-infill",
    ),
    ("com.core.octagram-spiral-infill", "octagram-spiral-infill"),
];

fn surface_all_claims_held(holder: &str) -> slicer_ir::ResolvedConfig {
    let mut resolved = slicer_ir::ResolvedConfig {
        sparse_fill_holder: "rectilinear-infill".into(),
        bridge_fill_holder: "rectilinear-infill".into(),
        top_fill_holder: holder.into(),
        bottom_fill_holder: holder.into(),
        ..Default::default()
    };
    resolved.extensions.insert(
        "internal_solid_fill_holder".to_string(),
        ConfigValue::String(holder.to_string()),
    );
    resolved
}

#[test]
fn ac11_surface_fillers_emit_exactly_their_claimed_roles() {
    let all_claims = vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ];
    for (module_id, holder) in SURFACE_MODULES {
        // Depth-0 exposed top and bottom plus the internal bucket: all three
        // roles emit, none of sparse/bridge/internal-bridge.
        let depth0 = dispatch_infill(
            module_id,
            all_claims.clone(),
            surface_all_claims_held(holder),
            cube_mesh(),
            slice_with_multi_role_buckets(),
            config(),
            0.2,
        )
        .expect("depth-0 surface dispatch");
        let counts = count_infill_roles(&depth0);
        assert!(
            counts.top > 0,
            "{module_id}: depth-0 top emits TopSolidInfill"
        );
        assert!(
            counts.bottom > 0,
            "{module_id}: depth-0 bottom emits BottomSolidInfill"
        );
        assert!(
            counts.internal_solid > 0,
            "{module_id}: internal bucket emits InternalSolidInfill"
        );
        assert_eq!(counts.sparse, 0, "{module_id}: no SparseInfill");
        assert_eq!(counts.bridge, 0, "{module_id}: no BridgeInfill");
        assert_eq!(
            counts.internal_bridge, 0,
            "{module_id}: no InternalBridgeInfill"
        );

        // Deep top shell (`top_shell_index = 1`) emits InternalSolidInfill,
        // not TopSolidInfill.
        let deep = dispatch_infill(
            module_id,
            all_claims.clone(),
            surface_all_claims_held(holder),
            cube_mesh(),
            slice_with_all_fill_buckets(),
            config(),
            0.2,
        )
        .expect("deep-shell surface dispatch");
        let deep_counts = count_infill_roles(&deep);
        assert_eq!(
            deep_counts.top, 0,
            "{module_id}: depth>=1 top_solid_fill must not emit TopSolidInfill"
        );
        assert!(
            deep_counts.internal_solid > 0,
            "{module_id}: depth>=1 top_solid_fill emits InternalSolidInfill"
        );
        assert!(
            deep_counts.bottom > 0,
            "{module_id}: depth-0 bottom still emits"
        );

        // Holding only claim:internal-solid-fill emits no top/bottom roles.
        let mut only_internal = surface_all_claims_held("rectilinear-infill");
        only_internal.top_fill_holder = "rectilinear-infill".into();
        only_internal.bottom_fill_holder = "rectilinear-infill".into();
        only_internal.extensions.insert(
            "internal_solid_fill_holder".to_string(),
            ConfigValue::String(holder.to_string()),
        );
        let internal_only = dispatch_infill(
            module_id,
            all_claims.clone(),
            only_internal,
            cube_mesh(),
            slice_with_multi_role_buckets(),
            config(),
            0.2,
        )
        .expect("internal-only surface dispatch");
        let internal_counts = count_infill_roles(&internal_only);
        assert_eq!(
            internal_counts.top, 0,
            "{module_id}: internal-only must emit no TopSolidInfill"
        );
        assert_eq!(
            internal_counts.bottom, 0,
            "{module_id}: internal-only must emit no BottomSolidInfill"
        );
        assert!(
            internal_counts.internal_solid > 0,
            "{module_id}: internal-only still emits InternalSolidInfill"
        );
    }
}
