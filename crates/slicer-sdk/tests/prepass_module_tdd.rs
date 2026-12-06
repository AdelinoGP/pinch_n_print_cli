//! TDD tests for PrepassModule trait and WIT bindings.
//!
//! These tests verify the API defined in docs/05_module_sdk.md and docs/03_wit_and_manifest.md.
//! Tests lock down trait signatures, prepass types, and output builders.

use slicer_sdk::prelude::*;
use slicer_sdk::traits::LayerPlanningObject;
use std::collections::HashMap;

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

    // Test that all variants exist and can be created
    let normal = FacetClass::Normal;
    let near_horizontal = FacetClass::NearHorizontal;
    let overhang = FacetClass::Overhang;
    let bridge = FacetClass::Bridge;
    let top_surface = FacetClass::TopSurface;
    let bottom_surface = FacetClass::BottomSurface;

    // Test equality
    assert_eq!(normal, FacetClass::Normal);
    assert_eq!(near_horizontal, FacetClass::NearHorizontal);
    assert_eq!(overhang, FacetClass::Overhang);
    assert_eq!(bridge, FacetClass::Bridge);
    assert_eq!(top_surface, FacetClass::TopSurface);
    assert_eq!(bottom_surface, FacetClass::BottomSurface);

    // Test inequality
    assert_ne!(normal, overhang);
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
        },
        LayerProposal {
            z: 0.2,
            active_regions: vec![],
            is_raft: false,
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

struct AllStagesPrepassModule;

impl PrepassModule for AllStagesPrepassModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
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
// Test 12: Default implementations exist for both run methods
// =============================================================================

struct MinimalPrepassModule;

impl PrepassModule for MinimalPrepassModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }
    // Both run_mesh_analysis and run_layer_planning have default implementations
}

#[test]
fn test_12_default_implementations_exist() {
    let config = ConfigView::from_map(HashMap::new());
    let module = MinimalPrepassModule::from_config(&config).unwrap();
    let mesh_objects: Vec<ObjectId> = vec![];
    let layer_planning_objects: Vec<LayerPlanningObject> = vec![];
    let mut mesh_output = MeshAnalysisOutput::new();
    let mut layer_output = LayerPlanOutput::new();

    // Both default implementations should succeed
    let mesh_result = module.run_mesh_analysis(&mesh_objects, &mut mesh_output, &config);
    assert!(mesh_result.is_ok());

    let layer_result =
        module.run_layer_planning(&layer_planning_objects, &mut layer_output, &config);
    assert!(layer_result.is_ok());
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
    };
    let _mesh_output = MeshAnalysisOutput::new();
    let _layer_output = LayerPlanOutput::new();
    let _object_id: ObjectId = "test".to_string();
}
