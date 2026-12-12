//! A guest output carrying `PaintValue::Custom` fails the call, on both legs.
//!
//! The WIT `paint-value` variant has no `custom` case, so every guest-to-host
//! conversion of one is `ModuleError { code: 12, fatal: true }`. Each test
//! drives one macro-authored test guest through real dispatch twice, as a WASM
//! component and as the same crate's native entry:
//!
//! - the `control` case emits `Scalar`, `Flag` and `ToolIndex` values and the
//!   committed IR must hold them unchanged;
//! - every other case puts a `Custom` value in exactly one output position;
//! - a case suffixed `+error` also makes the module return its own code-77
//!   error. The paint error wins, except for `Layer::Support`, which drains its
//!   output only after `Ok`.
//!
//! The expected messages are literals, not imports of the production constants.

use std::collections::HashMap;
use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, GlobalLayer, LayerPlanIR, LayerStageCommit, MeshIR,
    PaintSemantic, PaintValue, Point2, Polygon, RegionKey, RegionMapIR, RegionPlan, SliceIR,
    SlicedRegion, SupportAnalysisIR, SupportGeometryIR,
};
use slicer_ir::{
    ExtrusionPath3D, ExtrusionRole, LoopType, PerimeterIR, PerimeterRegion, Point3WithWidth,
    WallBoundaryType, WallLoop, WidthProfile,
};
use slicer_sdk::native::NativeStageEntry;
use slicer_wasm_host::binding::{LayerStageInput, PrepassStageInput};
use slicer_wasm_host::selection::{
    build_layer_selection_index, LayerSelectionIndexInput, LayerSelectionModuleInput, STAGES,
};
use slicer_wasm_host::{
    CompiledModuleLive, LayerStageRunner, PrepassStageRunner, WasmInstancePool,
    WasmRuntimeDispatcher,
};

const CHAIN_FATAL: &str = "module error (code=12, fatal=true): \
     custom paint values cannot cross the WIT boundary as variant-chain identity";
const WALL_FLAG_FATAL: &str = "module error (code=12, fatal=true): \
     custom paint values cannot cross the WIT boundary as wall feature flags";
const ANNOTATION_FATAL: &str = "module error (code=12, fatal=true): custom paint values cannot cross the WIT boundary as segment annotations";

const OWN_ERROR: &str = "module error (code=77, fatal=true): custom-paint guest failure";

const LEGS: [(&str, bool); 2] = [("wasm", false), ("native", true)];

fn control_chain() -> Vec<(String, PaintValue)> {
    vec![
        ("density".to_string(), PaintValue::Scalar(0.5)),
        ("fuzzy_skin".to_string(), PaintValue::Flag(true)),
        ("material".to_string(), PaintValue::ToolIndex(2)),
    ]
}

fn module<'a>(
    module_id: &'a String,
    guest: &str,
    case: &str,
    native: Option<NativeStageEntry>,
) -> CompiledModuleLive<'a> {
    let config = Arc::new(ConfigView::from_map(HashMap::from([(
        "custom_paint_case".to_string(),
        ConfigValue::String(case.to_string()),
    )])));
    let component = native
        .is_none()
        .then(|| crate::common::wasm_cache::compiled_guest(guest));
    let module = CompiledModuleLive::new(
        module_id,
        WasmInstancePool::placeholder(),
        component,
        &[],
        config,
    );
    match native {
        Some(entry) => module.with_native_entry(entry),
        None => module,
    }
}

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

fn slice() -> SliceIR {
    SliceIR {
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: "obj".into(),
            region_id: 7,
            polygons: vec![square()],
            infill_areas: vec![square()],
            effective_layer_height: 0.2,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn region_map() -> RegionMapIR {
    let mut map = RegionMapIR::default();
    let config = map.intern_config(Default::default());
    map.entries.insert(
        RegionKey {
            global_layer_index: 0,
            object_id: "obj".into(),
            region_id: 7,
            variant_chain: Vec::new(),
        },
        RegionPlan {
            config,
            ..Default::default()
        },
    );
    map
}

/// The committed perimeter the postprocess worlds read their regions from.
fn perimeter_source() -> PerimeterIR {
    // exhaustive: WallLoop has no Default
    let wall = WallLoop {
        perimeter_index: 0,
        loop_type: LoopType::Outer,
        // exhaustive: ExtrusionPath3D has no Default
        path: ExtrusionPath3D {
            points: vec![Point3WithWidth {
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            }],
            role: ExtrusionRole::OuterWall,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        },
        width_profile: WidthProfile { widths: vec![0.4] },
        feature_flags: vec![Default::default()],
        boundary_type: WallBoundaryType::ExteriorSurface,
    };
    PerimeterIR {
        regions: vec![PerimeterRegion {
            object_id: "obj".into(),
            region_id: 7,
            walls: vec![wall],
            infill_areas: vec![square()],
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// Run one layer guest case. `Err` carries the fatal module message.
fn run_layer(
    stage_id: &str,
    guest: &str,
    case: &str,
    native: Option<NativeStageEntry>,
) -> Result<Option<LayerStageCommit>, String> {
    let module_id = guest.to_string();
    let module = module(&module_id, guest, case, native);
    let layer = GlobalLayer {
        z: 0.2,
        ..Default::default()
    };
    let slice = slice();
    let map = region_map();
    // Only these two worlds are delivered perimeter regions.
    let perimeter = matches!(
        stage_id,
        "Layer::PerimetersPostProcess" | "Layer::InfillPostProcess"
    )
    .then(perimeter_source);
    // exhaustive: committed snapshot pins every selection authority channel.
    let selection_index = build_layer_selection_index(LayerSelectionIndexInput {
        stage_roster: STAGES,
        global_layers: std::slice::from_ref(&layer),
        // exhaustive: binding supplies all static module metadata.
        modules: &[LayerSelectionModuleInput {
            stage_id,
            module_id: &module_id,
            claims: &[],
            paint_semantics: None,
            invocation_config: &module.config_view,
        }],
        slices: std::slice::from_ref(&slice),
        region_map: Some(&map),
        support_plan: None,
        perimeters: perimeter.as_slice(),
        scoped_config: None,
    })
    .expect("selection index");
    // exhaustive: stage borrow input has no Default
    let input = LayerStageInput {
        mesh: Arc::new(MeshIR::default()),
        paint_regions: None,
        seam_plan: None,
        support_plan: None,
        region_map: Some(Arc::new(map)),
        slice: Some(&slice),
        perimeter: perimeter.as_ref(),
        layer_collection: None,
        surface_classification: None,
        prepared_regions: None,
        prepared_perimeter_source_regions: None,
        infill: None,
        selection: Some(
            selection_index
                .selection_for(layer.index, &module_id)
                .expect("bound module"),
        ),
    };
    let dispatcher = WasmRuntimeDispatcher::new(crate::common::wasm_cache::shared_engine());
    LayerStageRunner::run_stage(&dispatcher, &stage_id.to_string(), &layer, &module, input).map_err(
        |error| match error {
            slicer_ir::LayerStageError::FatalModule { message, .. } => message,
            other => panic!("unexpected layer error: {other:?}"),
        },
    )
}

fn run_prepass(
    stage_id: &str,
    guest: &str,
    case: &str,
    native: Option<NativeStageEntry>,
) -> Result<slicer_core::PrepassStageOutput, String> {
    let module_id = guest.to_string();
    let module = module(&module_id, guest, case, native);
    // exhaustive: no Default + lifetime param make FRU impossible
    let input = PrepassStageInput {
        mesh: Arc::new(MeshIR::default()),
        layer_plan: Some(Arc::new(LayerPlanIR::default())),
        slice_ir: Some(Arc::new(vec![slice()])),
        region_map: Some(Arc::new(region_map())),
        support_analysis: Some(Arc::new(SupportAnalysisIR::default())),
        support_geometry: Some(Arc::new(SupportGeometryIR::default())),
        _phantom: std::marker::PhantomData,
    };
    let dispatcher = WasmRuntimeDispatcher::new(crate::common::wasm_cache::shared_engine());
    PrepassStageRunner::run_stage(&dispatcher, &stage_id.to_string(), &module, input).map_err(
        |error| match error {
            slicer_ir::PrepassRunnerError::FatalModule { message, .. } => message,
            other => panic!("unexpected prepass error: {other:?}"),
        },
    )
}

#[track_caller]
fn assert_fatal<T: std::fmt::Debug>(result: Result<T, String>, expected: &str, label: &str) {
    match result {
        Ok(committed) => panic!("{label}: expected a fatal module error, got {committed:?}"),
        Err(message) => assert!(
            message.contains(expected),
            "{label}: expected `{expected}`, got `{message}`"
        ),
    }
}

#[test]
fn seam_plan_variant_chain() {
    const GUEST: &str = "custom-paint-seam-guest";
    for (leg, native) in LEGS {
        let entry =
            || native.then(custom_paint_seam_guest::CustomPaintSeamGuest::__slicer_native_entry);
        let run = |case| run_prepass("PrePass::SeamPlanning", GUEST, case, entry());
        match run("control") {
            Ok(slicer_core::PrepassStageOutput::SeamPlan(plan)) => {
                assert_eq!(plan.entries.len(), 1, "{leg}");
                assert_eq!(
                    plan.entries[0].region_key.variant_chain,
                    control_chain(),
                    "{leg}"
                );
            }
            other => panic!("{leg}: expected a seam plan, got {other:?}"),
        }
        assert_fatal(run("custom"), CHAIN_FATAL, leg);
    }
}

#[test]
fn support_plan_variant_chain() {
    const GUEST: &str = "custom-paint-support-plan-guest";
    for (leg, native) in LEGS {
        let entry = || {
            native.then(
                custom_paint_support_plan_guest::CustomPaintSupportPlanGuest::__slicer_native_entry,
            )
        };
        let run = |case| run_prepass("PrePass::SupportGeometry", GUEST, case, entry());
        match run("control") {
            Ok(slicer_core::PrepassStageOutput::SupportPlan(plan)) => {
                assert_eq!(plan.entries.len(), 1, "{leg}");
                assert_eq!(plan.entries[0].variant_chain, control_chain(), "{leg}");
            }
            other => panic!("{leg}: expected a support plan, got {other:?}"),
        }
        assert_fatal(run("custom"), CHAIN_FATAL, leg);
    }
}

#[test]
fn slice_postprocess_polygons_and_path_z_keys() {
    const GUEST: &str = "custom-paint-slice-postprocess-guest";
    for (leg, native) in LEGS {
        let entry = || {
            native.then(
                custom_paint_slice_postprocess_guest::CustomPaintSlicePostprocessGuest::__slicer_native_entry,
            )
        };
        let run = |case| run_layer("Layer::SlicePostProcess", GUEST, case, entry());
        match run("control") {
            Ok(Some(LayerStageCommit::SlicePostProcess {
                polygon_updates,
                path_z_updates,
                segment_annotations_updates,
            })) => {
                assert_eq!(polygon_updates.len(), 1, "{leg}");
                assert_eq!(polygon_updates[0].0.variant_chain, control_chain(), "{leg}");
                assert_eq!(path_z_updates.len(), 1, "{leg}");
                assert_eq!(path_z_updates[0].0.variant_chain, control_chain(), "{leg}");
                // Segment-annotation updates reach the commit on both legs.
                assert_eq!(segment_annotations_updates.len(), 1, "{leg}");
                let (key, annotations) = &segment_annotations_updates[0];
                assert_eq!(key.variant_chain, control_chain(), "{leg}");
                assert_eq!(
                    annotations,
                    &HashMap::from([(
                        PaintSemantic::Custom("probe".into()),
                        vec![vec![
                            Some(PaintValue::Flag(true)),
                            Some(PaintValue::ToolIndex(2)),
                            None,
                        ]],
                    )]),
                    "{leg}"
                );
            }
            other => panic!("{leg}: expected slice updates, got {other:?}"),
        }
        for case in ["polygons", "path_z", "annotation_key"] {
            assert_fatal(run(case), CHAIN_FATAL, &format!("{leg}/{case}"));
        }
        assert_fatal(
            run("annotation_value"),
            ANNOTATION_FATAL,
            &format!("{leg}/annotation_value"),
        );
    }
}

fn perimeter_entry(native: bool) -> Option<NativeStageEntry> {
    native.then(custom_paint_perimeters_guest::CustomPaintPerimetersGuest::__slicer_native_entry)
}

fn run_perimeters(case: &str, native: bool) -> Result<Option<LayerStageCommit>, String> {
    run_layer(
        "Layer::Perimeters",
        "custom-paint-perimeters-guest",
        case,
        perimeter_entry(native),
    )
}

#[test]
fn perimeter_region_origins() {
    for (leg, native) in LEGS {
        match run_perimeters("control", native) {
            Ok(Some(LayerStageCommit::Perimeters(ir))) => {
                assert_eq!(ir.regions.len(), 1, "{leg}");
                assert_eq!(ir.regions[0].variant_chain, control_chain(), "{leg}");
            }
            other => panic!("{leg}: expected perimeters, got {other:?}"),
        }
        for case in [
            "wall_origin",
            "infill_areas_origin",
            "seam_candidate_origin",
            "rotated_origin",
            "resolved_seam_origin",
        ] {
            assert_fatal(
                run_perimeters(case, native),
                CHAIN_FATAL,
                &format!("{leg}/{case}"),
            );
        }
    }
}

/// A module-emitted resolved seam reaches the committed perimeter on both
/// legs. The WASM glue once converted only the seam's origin chain and never
/// called `push-resolved-seam`, so the seam existed natively and vanished on
/// WASM.
#[test]
fn resolved_seam_reaches_commit_on_both_legs() {
    for (leg, native) in LEGS {
        match run_perimeters("resolved_seam_control", native) {
            Ok(Some(LayerStageCommit::Perimeters(ir))) => {
                assert_eq!(ir.regions.len(), 1, "{leg}");
                assert_eq!(ir.regions[0].variant_chain, control_chain(), "{leg}");
                let seam = ir.regions[0]
                    .resolved_seam
                    .as_ref()
                    .unwrap_or_else(|| panic!("{leg}: resolved seam dropped"));
                assert_eq!(seam.wall_index, 0, "{leg}");
                assert_eq!(
                    (seam.point.x, seam.point.y, seam.point.z),
                    (1.0, 0.0, 0.2),
                    "{leg}"
                );
            }
            other => panic!("{leg}: expected perimeters, got {other:?}"),
        }
    }
}

/// Output holding only a reordered wall loop commits on both legs. The WASM
/// `Layer::Perimeters` emptiness check once ignored rotated loops, so this
/// output committed natively and was dropped on WASM.
#[test]
fn rotated_only_perimeter_output_commits_on_both_legs() {
    for (leg, native) in LEGS {
        match run_perimeters("rotated_only", native) {
            Ok(Some(LayerStageCommit::Perimeters(ir))) => {
                assert_eq!(ir.regions.len(), 1, "{leg}");
                assert_eq!(ir.regions[0].variant_chain, control_chain(), "{leg}");
                assert_eq!(ir.regions[0].walls.len(), 1, "{leg}");
                assert_eq!(
                    ir.regions[0].walls[0].feature_flags[0].custom,
                    control_chain().into_iter().collect::<HashMap<_, _>>(),
                    "{leg}"
                );
            }
            other => panic!("{leg}: expected perimeters, got {other:?}"),
        }
    }
}

#[test]
fn wall_feature_flags() {
    for (leg, native) in LEGS {
        match run_perimeters("control", native) {
            Ok(Some(LayerStageCommit::Perimeters(ir))) => {
                let flags = &ir.regions[0].walls[0].feature_flags[0];
                assert_eq!(
                    flags.custom,
                    control_chain().into_iter().collect::<HashMap<_, _>>(),
                    "{leg}"
                );
            }
            other => panic!("{leg}: expected perimeters, got {other:?}"),
        }
        for case in ["wall_flag", "rotated_wall_flag"] {
            assert_fatal(
                run_perimeters(case, native),
                WALL_FLAG_FATAL,
                &format!("{leg}/{case}"),
            );
        }
    }
}

#[test]
fn infill_region_origins() {
    const GUEST: &str = "sdk-layer-infill-guest";
    for (leg, native) in LEGS {
        let entry =
            || native.then(sdk_layer_infill_guest::SdkLayerInfillModule::__slicer_native_entry);
        let run = |case| run_layer("Layer::Infill", GUEST, case, entry());
        match run("control") {
            Ok(Some(LayerStageCommit::Infill(ir))) => {
                assert_eq!(ir.regions.len(), 1, "{leg}");
                assert_eq!(ir.regions[0].variant_chain, control_chain(), "{leg}");
            }
            other => panic!("{leg}: expected infill, got {other:?}"),
        }
        for case in ["sparse", "solid", "ironing", "raft_fill"] {
            assert_fatal(run(case), CHAIN_FATAL, &format!("{leg}/{case}"));
        }
    }
}

#[test]
fn support_region_origins() {
    const GUEST: &str = "custom-paint-support-guest";
    for (leg, native) in LEGS {
        let entry = || {
            native.then(custom_paint_support_guest::CustomPaintSupportGuest::__slicer_native_entry)
        };
        let run = |case| run_layer("Layer::Support", GUEST, case, entry());
        match run("control") {
            Ok(Some(LayerStageCommit::Support(ir))) => {
                assert_eq!(ir.entries.len(), 1, "{leg}");
                assert_eq!(ir.entries[0].variant_chain, control_chain(), "{leg}");
            }
            other => panic!("{leg}: expected support, got {other:?}"),
        }
        for case in ["support", "interface", "raft"] {
            assert_fatal(run(case), CHAIN_FATAL, &format!("{leg}/{case}"));
        }
    }
}

#[test]
fn perimeters_postprocess_origins_and_wall_flags() {
    const GUEST: &str = "custom-paint-perimeters-postprocess-guest";
    for (leg, native) in LEGS {
        let entry = || {
            native.then(
                custom_paint_perimeters_postprocess_guest::CustomPaintPerimetersPostprocessGuest::__slicer_native_entry,
            )
        };
        let run = |case| run_layer("Layer::PerimetersPostProcess", GUEST, case, entry());
        match run("control") {
            Ok(Some(LayerStageCommit::PerimetersPostProcess(Some(ir)))) => {
                assert_eq!(ir.regions.len(), 1, "{leg}");
                assert_eq!(ir.regions[0].variant_chain, control_chain(), "{leg}");
                assert_eq!(
                    ir.regions[0].walls[0].feature_flags[0].custom,
                    control_chain().into_iter().collect::<HashMap<_, _>>(),
                    "{leg}"
                );
            }
            other => panic!("{leg}: expected post-processed perimeters, got {other:?}"),
        }
        for case in [
            "wall_origin",
            "infill_areas_origin",
            "seam_candidate_origin",
            "rotated_origin",
            "resolved_seam_origin",
        ] {
            assert_fatal(run(case), CHAIN_FATAL, &format!("{leg}/{case}"));
        }
        for case in ["wall_flag", "rotated_wall_flag"] {
            assert_fatal(run(case), WALL_FLAG_FATAL, &format!("{leg}/{case}"));
        }
    }
}

#[test]
fn infill_postprocess_region_origins() {
    const GUEST: &str = "custom-paint-infill-postprocess-guest";
    for (leg, native) in LEGS {
        let entry = || {
            native.then(
                custom_paint_infill_postprocess_guest::CustomPaintInfillPostprocessGuest::__slicer_native_entry,
            )
        };
        let run = |case| run_layer("Layer::InfillPostProcess", GUEST, case, entry());
        match run("control") {
            Ok(Some(LayerStageCommit::InfillPostProcess(ir))) => {
                assert_eq!(ir.regions.len(), 1, "{leg}");
                assert_eq!(ir.regions[0].variant_chain, control_chain(), "{leg}");
            }
            other => panic!("{leg}: expected post-processed infill, got {other:?}"),
        }
        for case in ["sparse", "solid", "ironing", "raft_fill"] {
            assert_fatal(run(case), CHAIN_FATAL, &format!("{leg}/{case}"));
        }
    }
}

#[test]
fn support_postprocess_region_origins() {
    const GUEST: &str = "custom-paint-support-postprocess-guest";
    for (leg, native) in LEGS {
        let entry = || {
            native.then(
                custom_paint_support_postprocess_guest::CustomPaintSupportPostprocessGuest::__slicer_native_entry,
            )
        };
        let run = |case| run_layer("Layer::SupportPostProcess", GUEST, case, entry());
        match run("control") {
            Ok(Some(LayerStageCommit::SupportPostProcess(ir))) => {
                assert_eq!(ir.entries.len(), 1, "{leg}");
                assert_eq!(ir.entries[0].variant_chain, control_chain(), "{leg}");
            }
            other => panic!("{leg}: expected post-processed support, got {other:?}"),
        }
        for case in ["support", "interface", "raft"] {
            assert_fatal(run(case), CHAIN_FATAL, &format!("{leg}/{case}"));
        }
    }
}

/// The module returns its own error in both runs; only the run that also emits
/// a `Custom` value reports the paint error instead.
#[track_caller]
fn assert_paint_error_wins<T: std::fmt::Debug>(
    run: impl Fn(&str) -> Result<T, String>,
    custom_case: &str,
    leg: &str,
) {
    assert_fatal(run("control+error"), OWN_ERROR, &format!("{leg}/control"));
    assert_fatal(
        run(&format!("{custom_case}+error")),
        CHAIN_FATAL,
        &format!("{leg}/{custom_case}"),
    );
}

#[test]
fn seam_planning_paint_error_precedes_module_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry =
                native.then(custom_paint_seam_guest::CustomPaintSeamGuest::__slicer_native_entry);
            run_prepass(
                "PrePass::SeamPlanning",
                "custom-paint-seam-guest",
                case,
                entry,
            )
        };
        assert_paint_error_wins(run, "custom", leg);
    }
}

#[test]
fn support_geometry_paint_error_precedes_module_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry = native.then(
                custom_paint_support_plan_guest::CustomPaintSupportPlanGuest::__slicer_native_entry,
            );
            run_prepass(
                "PrePass::SupportGeometry",
                "custom-paint-support-plan-guest",
                case,
                entry,
            )
        };
        assert_paint_error_wins(run, "custom", leg);
    }
}

#[test]
fn slice_postprocess_paint_error_precedes_module_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry = native.then(custom_paint_slice_postprocess_guest::CustomPaintSlicePostprocessGuest::__slicer_native_entry);
            run_layer(
                "Layer::SlicePostProcess",
                "custom-paint-slice-postprocess-guest",
                case,
                entry,
            )
        };
        assert_paint_error_wins(run, "polygons", leg);
    }
}

#[test]
fn perimeters_paint_error_precedes_module_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry = native.then(
                custom_paint_perimeters_guest::CustomPaintPerimetersGuest::__slicer_native_entry,
            );
            run_layer(
                "Layer::Perimeters",
                "custom-paint-perimeters-guest",
                case,
                entry,
            )
        };
        assert_paint_error_wins(run, "wall_origin", leg);
    }
}

#[test]
fn perimeters_postprocess_paint_error_precedes_module_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry = native.then(custom_paint_perimeters_postprocess_guest::CustomPaintPerimetersPostprocessGuest::__slicer_native_entry);
            run_layer(
                "Layer::PerimetersPostProcess",
                "custom-paint-perimeters-postprocess-guest",
                case,
                entry,
            )
        };
        assert_paint_error_wins(run, "wall_origin", leg);
    }
}

#[test]
fn infill_paint_error_precedes_module_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry =
                native.then(sdk_layer_infill_guest::SdkLayerInfillModule::__slicer_native_entry);
            run_layer("Layer::Infill", "sdk-layer-infill-guest", case, entry)
        };
        assert_paint_error_wins(run, "sparse", leg);
    }
}

#[test]
fn infill_postprocess_paint_error_precedes_module_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry = native.then(custom_paint_infill_postprocess_guest::CustomPaintInfillPostprocessGuest::__slicer_native_entry);
            run_layer(
                "Layer::InfillPostProcess",
                "custom-paint-infill-postprocess-guest",
                case,
                entry,
            )
        };
        assert_paint_error_wins(run, "sparse", leg);
    }
}

#[test]
fn support_postprocess_paint_error_precedes_module_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry = native.then(custom_paint_support_postprocess_guest::CustomPaintSupportPostprocessGuest::__slicer_native_entry);
            run_layer(
                "Layer::SupportPostProcess",
                "custom-paint-support-postprocess-guest",
                case,
                entry,
            )
        };
        assert_paint_error_wins(run, "support", leg);
    }
}

/// The documented exception: `Layer::Support` never drains the output of a
/// module that failed.
#[test]
fn support_module_error_precedes_paint_error() {
    for (leg, native) in LEGS {
        let run = |case: &str| {
            let entry = native
                .then(custom_paint_support_guest::CustomPaintSupportGuest::__slicer_native_entry);
            run_layer("Layer::Support", "custom-paint-support-guest", case, entry)
        };
        assert_fatal(run("support"), CHAIN_FATAL, &format!("{leg}/support"));
        assert_fatal(
            run("support+error"),
            OWN_ERROR,
            &format!("{leg}/support+error"),
        );
    }
}
