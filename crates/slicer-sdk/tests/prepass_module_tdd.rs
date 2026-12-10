//! TDD tests for PrepassModule trait and WIT bindings.
//!
//! These tests verify the API defined in docs/05_module_sdk.md and docs/03_wit_and_manifest.md.
//! Tests lock down trait signatures, prepass types, and output builders.

use slicer_sdk::prelude::*;
use slicer_sdk::prepass_builders::PaintValueInput;
use slicer_sdk::prepass_types::{PaintLayerView, PaintValueView};
use slicer_sdk::traits::LayerPlanningObject;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};

// =============================================================================
// Test 1: PrepassModule trait exists with run_mesh_analysis and run_layer_planning
// =============================================================================

/// A test module that implements PrepassModule.
struct TestPrepassModule {
    initialized: bool,
}

impl PrepassModule for TestPrepassModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Verify ConfigView is accessible
        let _ = config.len();
        Ok(Self { initialized: true })
    }
}

#[test]
fn test_01_prepass_module_trait_exists_with_from_config() {
    // Test that PrepassModule trait can be implemented with from_config
    let config = ConfigView::from_map(HashMap::new());

    let module = TestPrepassModule::from_config(&config).expect("from_config should succeed");
    assert!(module.initialized, "module should be initialized");
}

// =============================================================================
// Test 2: FacetClass enum has all 6 variants
// =============================================================================

#[test]
fn test_02_facet_class_enum_has_all_variants() {
    // Per docs/03_wit_and_manifest.md (world-prepass.wit):
    // enum facet-class { normal, near-horizontal, overhang, bridge, top-surface, bottom-surface }
    //
    // The expected roster comes from the canonical WIT, not from the enum
    // compared with itself: a WIT variant added or renamed fails the sorted
    // comparison, and an SDK variant renamed fails the `wit_name` mapping.
    // An SDK-only addition is caught by `wit_name`'s exhaustive match (a
    // compile error), not by this test.
    fn wit_name(class: FacetClass) -> &'static str {
        match class {
            FacetClass::Normal => "normal",
            FacetClass::NearHorizontal => "near-horizontal",
            FacetClass::Overhang => "overhang",
            FacetClass::Bridge => "bridge",
            FacetClass::TopSurface => "top-surface",
            FacetClass::BottomSurface => "bottom-surface",
        }
    }

    let wit_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../slicer-schema/wit/deps/prepass-mesh-analysis/prepass-mesh-analysis.wit");
    let wit_source = std::fs::read_to_string(&wit_path)
        .unwrap_or_else(|err| panic!("cannot read canonical WIT at {}: {err}", wit_path.display()));
    let facet_class_body = wit_source
        .split("enum facet-class")
        .nth(1)
        .expect("canonical WIT must declare enum facet-class")
        .split('{')
        .nth(1)
        .expect("enum facet-class must have a body")
        .split('}')
        .next()
        .expect("enum facet-class body must be closed");

    let mut wit_variants: Vec<&str> = facet_class_body
        .split(',')
        .map(str::trim)
        .filter(|variant| !variant.is_empty())
        .collect();
    wit_variants.sort_unstable();

    let mut sdk_variants = vec![
        wit_name(FacetClass::Normal),
        wit_name(FacetClass::NearHorizontal),
        wit_name(FacetClass::Overhang),
        wit_name(FacetClass::Bridge),
        wit_name(FacetClass::TopSurface),
        wit_name(FacetClass::BottomSurface),
    ];
    sdk_variants.sort_unstable();

    assert_eq!(
        sdk_variants, wit_variants,
        "FacetClass must match the canonical WIT enum facet-class roster"
    );
    assert_eq!(sdk_variants.len(), 6);

    let distinct_names: BTreeSet<&str> = sdk_variants.iter().copied().collect();
    assert_eq!(
        distinct_names.len(),
        6,
        "FacetClass WIT names must be pairwise distinct; got {sdk_variants:?}"
    );
}

// =============================================================================
// MeshAnalysisOutput: exact ordered readback of every pushed record
// =============================================================================

#[test]
fn mesh_analysis_output_preserves_pushed_facet_annotations() {
    let mut output = MeshAnalysisOutput::new();
    let annotations = vec![
        (
            "obj-1".to_string(),
            FacetAnnotation {
                facet_index: 42,
                slope_angle_deg: 45.0,
                classification: FacetClass::Overhang,
            },
        ),
        (
            "obj-2".to_string(),
            FacetAnnotation {
                facet_index: 100,
                slope_angle_deg: 30.0,
                classification: FacetClass::Bridge,
            },
        ),
        (
            "obj-1".to_string(),
            FacetAnnotation {
                facet_index: 0,
                slope_angle_deg: 45.0,
                classification: FacetClass::Normal,
            },
        ),
    ];

    for (object_id, annotation) in &annotations {
        assert_eq!(
            output.push_facet_annotation(object_id.clone(), annotation.clone()),
            Ok(())
        );
    }
    assert_eq!(output.facet_annotations(), annotations.as_slice());
}

#[test]
fn mesh_analysis_output_preserves_pushed_surface_groups() {
    let mut output = MeshAnalysisOutput::new();
    let groups = vec![
        (
            "obj-1".to_string(),
            SurfaceGroupProposal {
                facet_indices: vec![1, 2, 3, 4],
                z_min: 0.0,
                z_max: 10.5,
                shell_count: 2,
            },
        ),
        (
            "obj-2".to_string(),
            SurfaceGroupProposal {
                facet_indices: vec![5, 6, 7],
                z_min: 1.0,
                z_max: 5.0,
                shell_count: 3,
            },
        ),
        (
            "obj-1".to_string(),
            SurfaceGroupProposal {
                facet_indices: vec![0, 1, 2],
                z_min: 0.0,
                z_max: 5.0,
                shell_count: 2,
            },
        ),
    ];

    for (object_id, group) in &groups {
        assert_eq!(
            output.push_surface_group(object_id.clone(), group.clone()),
            Ok(())
        );
    }
    assert_eq!(output.surface_groups(), groups.as_slice());
}

// =============================================================================
// LayerPlanOutput: exact ordered readback of every pushed proposal
// =============================================================================

#[test]
fn layer_plan_output_preserves_pushed_layer_proposals() {
    let mut output = LayerPlanOutput::new();
    let proposals = vec![
        LayerProposal {
            z: 0.2,
            active_regions: vec![
                // exhaustive: WIT record test pins every RegionLayerProposal field
                RegionLayerProposal {
                    object_id: "obj-1".to_string(),
                    region_id: "region-1".to_string(),
                    effective_layer_height: 0.2,
                    is_catchup: false,
                    catchup_z_bottom: 0.0,
                },
            ],
            is_raft: false,
            is_sync_layer: false,
        },
        LayerProposal {
            z: 0.4,
            active_regions: vec![
                // exhaustive: constructor test pins every RegionLayerProposal field
                RegionLayerProposal {
                    object_id: "obj-1".to_string(),
                    region_id: "r1".to_string(),
                    effective_layer_height: 0.2,
                    is_catchup: false,
                    catchup_z_bottom: 0.0,
                },
                // exhaustive: constructor test pins every RegionLayerProposal field
                RegionLayerProposal {
                    object_id: "obj-2".to_string(),
                    region_id: "r2".to_string(),
                    effective_layer_height: 0.2,
                    is_catchup: false,
                    catchup_z_bottom: 0.0,
                },
            ],
            is_raft: false,
            is_sync_layer: false,
        },
        LayerProposal {
            z: 0.2,
            active_regions: vec![],
            is_raft: false,
            is_sync_layer: false,
        },
        LayerProposal {
            z: 0.6,
            active_regions: vec![
                // exhaustive: WIT record test pins every RegionLayerProposal field
                RegionLayerProposal {
                    object_id: "obj-1".to_string(),
                    region_id: "region-42".to_string(),
                    effective_layer_height: 0.2,
                    is_catchup: false,
                    catchup_z_bottom: 0.0,
                },
                // exhaustive: catchup record test pins every RegionLayerProposal field
                RegionLayerProposal {
                    object_id: "obj-2".to_string(),
                    region_id: "region-99".to_string(),
                    effective_layer_height: 0.15,
                    is_catchup: true,
                    catchup_z_bottom: 1.5,
                },
            ],
            is_raft: false,
            is_sync_layer: false,
        },
    ];

    for proposal in &proposals {
        assert_eq!(output.push_layer(proposal.clone()), Ok(()));
    }
    assert_eq!(output.layers(), proposals.as_slice());
}

// =============================================================================
// PrepassModule stage signatures: one waived compile witness per world
// =============================================================================

struct AllStagesPrepassModule {
    paint_calls: Cell<u32>,
    seam_calls: Cell<u32>,
    support_calls: Cell<u32>,
    analysis_calls: Cell<u32>,
}

impl AllStagesPrepassModule {
    fn new() -> Self {
        Self {
            paint_calls: Cell::new(0),
            seam_calls: Cell::new(0),
            support_calls: Cell::new(0),
            analysis_calls: Cell::new(0),
        }
    }
}

impl PrepassModule for AllStagesPrepassModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self::new())
    }

    fn run_mesh_analysis(
        &self,
        _objects: &[ObjectId],
        _output: &mut MeshAnalysisOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_layer_planning(
        &self,
        _objects: &[LayerPlanningObject],
        _output: &mut LayerPlanOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_paint_segmentation(
        &self,
        objects: &[PaintSegmentationObjectView],
        output: &mut PaintSegmentationOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        self.paint_calls.set(self.paint_calls.get() + 1);
        output.push_paint_region(
            0,
            "material".to_string(),
            objects
                .first()
                .map(|o| o.object_id.clone())
                .unwrap_or_default(),
            0,
            PaintValueInput::ToolIndex(2),
            vec![],
        );
        Ok(())
    }

    fn run_seam_planning(
        &self,
        objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        output: &mut SeamPlanningOutput,
        _config: &ConfigView,
        _region_input: &SeamPlanningView,
    ) -> Result<(), ModuleError> {
        self.seam_calls.set(self.seam_calls.get() + 1);
        output
            .push_seam_plan(SeamPlanEntry {
                global_layer_index: 0,
                object_id: objects[0].object_id.clone(),
                region_id: "r1".to_string(),
                chosen_wall_index: 3,
                ..Default::default()
            })
            .map_err(ModuleError::from_str)?;
        Ok(())
    }

    fn run_support_geometry(
        &self,
        objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        _region_segmentation: &RegionSegmentationView,
        _support_geometry: &SupportGeometryView,
        output: &mut SupportGeometryOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        self.support_calls.set(self.support_calls.get() + 1);
        output
            .push_support_plan_entry(SupportPlanEntry {
                global_layer_index: 0,
                object_id: objects[0].object_id.clone(),
                region_id: "r1".to_string(),
                family_id: "tree".to_string(),
                ..Default::default()
            })
            .map_err(ModuleError::from_str)?;
        Ok(())
    }

    fn run_support_geometry_with_analysis(
        &self,
        objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        _region_segmentation: &RegionSegmentationView,
        _support_analysis: &SupportAnalysisView,
        _support_geometry: &SupportGeometryView,
        output: &mut SupportGeometryOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        self.analysis_calls.set(self.analysis_calls.get() + 1);
        output
            .push_support_plan_entry(SupportPlanEntry {
                global_layer_index: 0,
                object_id: objects[0].object_id.clone(),
                region_id: "r1".to_string(),
                family_id: "analysis".to_string(),
                ..Default::default()
            })
            .map_err(ModuleError::from_str)?;
        Ok(())
    }
}

// test-quality: compile witness — SDK-local check that PrepassModule::run_mesh_analysis and PrepassModule::run_layer_planning (WIT exports mesh-analysis.run, layer-planning.run) are implementable and callable with SDK-constructible arguments
#[test]
fn prepass_module_stage_signatures_match_wit() {
    let config = ConfigView::from_map(HashMap::new());
    let module = AllStagesPrepassModule::from_config(&config).unwrap();
    let objects: Vec<ObjectId> = vec!["obj-1".to_string()];
    let mut mesh_output = MeshAnalysisOutput::new();
    assert!(module
        .run_mesh_analysis(&objects, &mut mesh_output, &config)
        .is_ok());

    // exhaustive: all fields exercise the typed layer-planning signature.
    let layer_objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 10.0,
        layer_height: 0.2,
        first_layer_height: 0.24,
        support_raft_layers: 2,
        layer_zs: Vec::new(),
    }];
    let mut layer_output = LayerPlanOutput::new();
    assert!(module
        .run_layer_planning(&layer_objects, &mut layer_output, &config)
        .is_ok());
}

// =============================================================================
// Prepass stage overrides: every override writes its output, and the default
// analysis entry point delegates to run_support_geometry
// =============================================================================

#[test]
fn prepass_stage_overrides_write_outputs() {
    let config = ConfigView::from_map(HashMap::new());
    let module = AllStagesPrepassModule::new();

    let paint_objects = vec![PaintSegmentationObjectView {
        object_id: "obj-paint".to_string(),
        ..Default::default()
    }];
    let mesh_objects = vec![MeshObjectView {
        object_id: "obj-seam".to_string(),
        ..Default::default()
    }];
    let layer_plan = LayerPlanView {
        layers: vec![LayerPlanViewEntry {
            global_layer_index: 0,
            z: 0.2,
            effective_layer_height: 0.2,
        }],
    };
    let region_segmentation = RegionSegmentationView::default();
    let support_geometry = SupportGeometryView::default();
    let support_analysis = SupportAnalysisView::default();

    let mut paint_output = PaintSegmentationOutput::new();
    assert!(module
        .run_paint_segmentation(&paint_objects, &mut paint_output, &config)
        .is_ok());
    let paint_regions = paint_output.regions();
    assert_eq!(paint_regions.len(), 1);
    assert_eq!(paint_regions[0].object_id, "obj-paint");
    assert_eq!(paint_regions[0].value, PaintValueInput::ToolIndex(2));

    let mut seam_output = SeamPlanningOutput::new();
    assert!(module
        .run_seam_planning(
            &mesh_objects,
            &layer_plan,
            &mut seam_output,
            &config,
            &SeamPlanningView::default(),
        )
        .is_ok());
    let seam_entries = seam_output.entries();
    assert_eq!(seam_entries.len(), 1);
    assert_eq!(seam_entries[0].object_id, "obj-seam");
    assert_eq!(seam_entries[0].chosen_wall_index, 3);

    let mut support_output = SupportGeometryOutput::new();
    assert!(module
        .run_support_geometry(
            &mesh_objects,
            &layer_plan,
            &region_segmentation,
            &support_geometry,
            &mut support_output,
            &config,
        )
        .is_ok());
    let support_entries = support_output.entries();
    assert_eq!(support_entries.len(), 1);
    assert_eq!(support_entries[0].family_id, "tree");

    let mut analysis_output = SupportGeometryOutput::new();
    assert!(module
        .run_support_geometry_with_analysis(
            &mesh_objects,
            &layer_plan,
            &region_segmentation,
            &support_analysis,
            &support_geometry,
            &mut analysis_output,
            &config,
        )
        .is_ok());
    let analysis_entries = analysis_output.entries();
    assert_eq!(analysis_entries.len(), 1);
    assert_eq!(analysis_entries[0].family_id, "analysis");

    // The output assertions above pin the production builder round-trips; the
    // counters below prove each override itself ran rather than a default.
    assert_eq!(module.paint_calls.get(), 1);
    assert_eq!(module.seam_calls.get(), 1);
    assert_eq!(module.support_calls.get(), 1);
    assert_eq!(module.analysis_calls.get(), 1);
}

/// Overrides only `run_support_geometry`; the trait's default
/// `run_support_geometry_with_analysis` must delegate to it.
struct SupportGeometryOnlyPrepassModule {
    support_calls: Cell<u32>,
}

impl SupportGeometryOnlyPrepassModule {
    fn new() -> Self {
        Self {
            support_calls: Cell::new(0),
        }
    }
}

impl PrepassModule for SupportGeometryOnlyPrepassModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self::new())
    }

    fn run_support_geometry(
        &self,
        _objects: &[MeshObjectView],
        _layer_plan: &LayerPlanView,
        _region_segmentation: &RegionSegmentationView,
        _support_geometry: &SupportGeometryView,
        _output: &mut SupportGeometryOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        self.support_calls.set(self.support_calls.get() + 1);
        Ok(())
    }
}

#[test]
fn support_geometry_defaults_error_and_analysis_delegates() {
    let config = ConfigView::from_map(HashMap::new());
    let mesh_objects = vec![MeshObjectView {
        object_id: "obj-1".to_string(),
        ..Default::default()
    }];
    let layer_plan = LayerPlanView {
        layers: vec![LayerPlanViewEntry {
            global_layer_index: 0,
            z: 0.2,
            effective_layer_height: 0.2,
        }],
    };
    let region_segmentation = RegionSegmentationView::default();
    let support_geometry = SupportGeometryView::default();
    let support_analysis = SupportAnalysisView::default();
    let mut output = SupportGeometryOutput::new();

    let minimal = MinimalPrepassModule::from_config(&config).unwrap();
    let err = minimal
        .run_support_geometry(
            &mesh_objects,
            &layer_plan,
            &region_segmentation,
            &support_geometry,
            &mut output,
            &config,
        )
        .expect_err("default run_support_geometry must report itself unimplemented");
    assert!(
        err.message.contains("not implemented"),
        "default run_support_geometry error must name the missing implementation; got: {}",
        err.message
    );
    assert!(
        output.entries().is_empty(),
        "an unimplemented default must not write support entries before returning Err"
    );

    let err = minimal
        .run_support_geometry_with_analysis(
            &mesh_objects,
            &layer_plan,
            &region_segmentation,
            &support_analysis,
            &support_geometry,
            &mut output,
            &config,
        )
        .expect_err("default run_support_geometry_with_analysis must delegate and error");
    assert!(
        err.message.contains("not implemented"),
        "delegated default error must keep the not-implemented message; got: {}",
        err.message
    );
    assert!(
        output.entries().is_empty(),
        "a delegating default must not write support entries before returning Err"
    );

    let delegating = SupportGeometryOnlyPrepassModule::new();
    delegating
        .run_support_geometry_with_analysis(
            &mesh_objects,
            &layer_plan,
            &region_segmentation,
            &support_analysis,
            &support_geometry,
            &mut output,
            &config,
        )
        .expect("default run_support_geometry_with_analysis must delegate to the override");
    assert_eq!(delegating.support_calls.get(), 1);
    assert!(output.entries().is_empty());
}

// =============================================================================
// Test 12: Default implementations exist for the no-op run methods
// =============================================================================

struct MinimalPrepassModule;

impl PrepassModule for MinimalPrepassModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }
    // All six run_* methods have defaults. This test covers the four no-op ones;
    // support_geometry_defaults_error_and_analysis_delegates covers the two
    // support-geometry ones (which return Err by default).
}

#[test]
fn test_12_default_implementations_exist() {
    let config = ConfigView::from_map(HashMap::new());
    let module = MinimalPrepassModule::from_config(&config).unwrap();
    let mesh_objects: Vec<ObjectId> = vec!["obj-1".to_string()];
    // exhaustive: pins every LayerPlanningObject field intentionally
    let layer_planning_objects = vec![LayerPlanningObject {
        object_id: "obj-1".to_string(),
        object_height: 10.0,
        layer_height: 0.2,
        first_layer_height: 0.2,
        support_raft_layers: 0,
        layer_zs: vec![0.2],
    }];
    let mut mesh_output = MeshAnalysisOutput::new();
    let mut layer_output = LayerPlanOutput::new();

    // Every default implementation should succeed without writing anything
    let mesh_result = module.run_mesh_analysis(&mesh_objects, &mut mesh_output, &config);
    assert!(mesh_result.is_ok());
    assert!(mesh_output.facet_annotations().is_empty());
    assert!(mesh_output.surface_groups().is_empty());

    let layer_result =
        module.run_layer_planning(&layer_planning_objects, &mut layer_output, &config);
    assert!(layer_result.is_ok());
    assert!(layer_output.layers().is_empty());

    let paint_layer = PaintLayerView {
        semantic: "support_enforcer".to_string(),
        facet_values: vec![Some(PaintValueView {
            kind: "flag".to_string(),
            flag: Some(true),
            scalar: None,
            tool_index: None,
        })],
        strokes: Vec::new(),
    };
    let paint_objects = vec![PaintSegmentationObjectView {
        object_id: "obj-1".to_string(),
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        triangles: vec![[0, 1, 2]],
        paint_layers: vec![paint_layer.clone()],
        ..Default::default()
    }];
    let mut paint_output = PaintSegmentationOutput::new();
    assert!(module
        .run_paint_segmentation(&paint_objects, &mut paint_output, &config)
        .is_ok());
    assert!(paint_output.regions().is_empty());

    let mesh_objects = vec![MeshObjectView {
        object_id: "obj-1".to_string(),
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        triangles: vec![[0, 1, 2]],
        paint_layers: vec![paint_layer],
    }];
    let layer_plan = LayerPlanView {
        layers: vec![LayerPlanViewEntry {
            global_layer_index: 0,
            z: 0.2,
            effective_layer_height: 0.2,
        }],
    };
    let mut seam_output = SeamPlanningOutput::new();
    assert!(module
        .run_seam_planning(
            &mesh_objects,
            &layer_plan,
            &mut seam_output,
            &config,
            &SeamPlanningView::default(),
        )
        .is_ok());
    assert!(seam_output.entries().is_empty());
}

// =============================================================================
// Test 13: Trait can be implemented on a custom struct (compile test)
// =============================================================================

struct CustomPrepassModule {
    overhang_threshold_deg: f32,
}

impl PrepassModule for CustomPrepassModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let threshold = config
            .get("overhang_threshold_deg")
            .and_then(|v| match v {
                ConfigValue::Float(f) => Some(*f as f32),
                _ => None,
            })
            .unwrap_or(45.0);
        Ok(Self {
            overhang_threshold_deg: threshold,
        })
    }

    fn run_mesh_analysis(
        &self,
        _objects: &[ObjectId],
        _output: &mut MeshAnalysisOutput,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if self.overhang_threshold_deg <= 0.0 || self.overhang_threshold_deg > 90.0 {
            return Err(ModuleError::fatal(
                1,
                "overhang_threshold_deg must be in (0, 90]",
            ));
        }
        Ok(())
    }
}

#[test]
fn test_13_custom_module_implementation() {
    let mut fields = HashMap::new();
    fields.insert(
        "overhang_threshold_deg".to_string(),
        ConfigValue::Float(60.0),
    );
    let config = ConfigView::from_map(fields);

    let module = CustomPrepassModule::from_config(&config).expect("should create module");
    assert!((module.overhang_threshold_deg - 60.0).abs() < 1e-6);
}

// =============================================================================
// Test 14: All types are accessible via slicer_sdk::prelude::*
// =============================================================================

// KEEP-review (sdk-module-contracts): a dropped or renamed prelude re-export of the PrepassModule trait or prepass record/output types would surface only as downstream module compile errors; this test is the SDK-local witness
// test-quality: compile witness — sole compile check that slicer_sdk::prelude re-exports the PrepassModule trait and the prepass record/output types
#[test]
fn test_14_prelude_exports_all_prepass_types() {
    // Verify all prepass types are accessible via prelude
    fn _check_types() {
        // PrepassModule is a trait, so we check it via a function signature
        fn _takes_prepass_module<T: PrepassModule>(_: T) {}

        let _: FacetClass;
        let _: FacetAnnotation;
        let _: SurfaceGroupProposal;
        let _: RegionLayerProposal;
        let _: LayerProposal;
        let _: MeshAnalysisOutput;
        let _: LayerPlanOutput;
        let _: ObjectId;
    }
}

// KEEP-review (sdk-module-contracts): a prelude re-export that resolves but is no longer constructible from outside the crate (private field, changed type) would surface only as downstream module compile errors; this test is the SDK-local witness
// test-quality: compile witness — sole compile check that the slicer_sdk::prelude prepass record/output types are constructible from their re-exported paths
#[test]
fn test_14b_prelude_types_are_constructible() {
    // Verify types can be constructed via prelude imports
    let _class = FacetClass::Normal;
    let _annotation = FacetAnnotation {
        facet_index: 0,
        slope_angle_deg: 0.0,
        classification: FacetClass::Normal,
    };
    let _group = SurfaceGroupProposal {
        facet_indices: vec![],
        z_min: 0.0,
        z_max: 0.0,
        shell_count: 0,
    };
    // exhaustive: prelude construction test pins every RegionLayerProposal field
    let _region = RegionLayerProposal {
        object_id: "".to_string(),
        region_id: "".to_string(),
        effective_layer_height: 0.0,
        is_catchup: false,
        catchup_z_bottom: 0.0,
    };
    let _layer = LayerProposal {
        z: 0.0,
        active_regions: vec![],
        is_raft: false,
        is_sync_layer: false,
    };
    let _mesh_output = MeshAnalysisOutput::new();
    let _layer_output = LayerPlanOutput::new();
    let _object_id: ObjectId = "test".to_string();
}
