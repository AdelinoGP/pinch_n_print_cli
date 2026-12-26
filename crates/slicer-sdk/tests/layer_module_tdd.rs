//! TDD tests for LayerModule trait and WIT bindings.
//!
//! These tests verify the API defined in docs/05_module_sdk.md and docs/03_wit_and_manifest.md.
//! Tests lock down trait signatures, ModuleError type, view types, and output builders.

use slicer_ir::{ObjectSurfaceData, OverhangRegion, SurfaceClassificationIR};
use slicer_schema::preparation::PreparationTransportError;
use slicer_sdk::prelude::*;
use slicer_sdk::preparation::{
    with_prepared_plan, LayerPreparation, PreparationError, PreparationProjectionError,
    PreparationProjectionGeometry, PreparationProjectionOutput, PreparationProjectionPrimitive,
    PreparationProjectionScene, PreparationProjectionWrite, PreparedPieceCallbacks,
    PreparedPlanCallbacks, PreparedPlanOutput, PreparedPlanView, PrintPreparationInput,
};
use slicer_sdk::preparation::{with_prepared_plan_view, PreparedPieceRead, PreparedPlanRead};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::test_support::fixtures::rect_path;
use slicer_sdk::test_support::fixtures::square_polygon;
use slicer_sdk::test_support::fixtures::wall_loop_base;
use slicer_sdk::test_support::fixtures::{PerimeterRegionViewBuilder, SliceRegionViewBuilder};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct ProjectionWriter {
    scenes: Mutex<Vec<PreparationProjectionScene>>,
    views_error: Option<PreparationProjectionError>,
    publish_error: Option<PreparationProjectionError>,
}

impl PreparationProjectionWrite for ProjectionWriter {
    fn requested_views(&self) -> Result<Vec<String>, PreparationProjectionError> {
        match self.views_error {
            Some(error) => Err(error),
            None => Ok(vec!["probe_xy".to_owned()]),
        }
    }

    fn publish(
        &self,
        scene: &PreparationProjectionScene,
    ) -> Result<(), PreparationProjectionError> {
        if let Some(error) = self.publish_error {
            return Err(error);
        }
        self.scenes.lock().unwrap().push(scene.clone());
        Ok(())
    }
}

#[test]
fn preparation_projection_no_request_is_none_and_publishes_nothing() {
    let writer = Arc::new(ProjectionWriter::default());
    let requested = false;
    let callback_writer = Arc::clone(&writer);
    let output = PreparedPlanOutput::from_callbacks(
        |_, _| Ok(()),
        move || {
            Ok(requested
                .then(|| PreparationProjectionOutput::from_host_writer(callback_writer.clone())))
        },
    );
    assert!(output.projection().unwrap().is_none());
    assert!(output.projection().unwrap().is_none());
    assert_eq!(writer.scenes.lock().unwrap().len(), 0);

    let callback_output = PreparedPlanOutput::from_callback(|_, _| Ok(()));
    assert!(callback_output.projection().unwrap().is_none());
    let native_output = PreparedPlanOutput::from_host_writer(Arc::new(|_, _| Ok(())));
    assert!(native_output.projection().unwrap().is_none());
}

#[test]
fn preparation_projection_callback_preserves_geometry_labels_and_ids() {
    let writer = Arc::new(ProjectionWriter::default());
    let callback_writer = Arc::clone(&writer);
    let output = PreparedPlanOutput::from_callbacks(
        |_, _| Ok(()),
        move || {
            Ok(Some(PreparationProjectionOutput::from_host_writer(
                callback_writer.clone(),
            )))
        },
    );
    let sink = output.projection().unwrap().expect("requested sink");
    assert_eq!(sink.requested_views().unwrap(), ["probe_xy"]);
    let scene = PreparationProjectionScene {
        scene_id: "final".to_owned(),
        view: "probe_xy".to_owned(),
        classes: vec![
            "anchors".to_owned(),
            "domains".to_owned(),
            "paths".to_owned(),
        ],
        primitives: vec![
            // exhaustive: callback contract pins every primitive identity and geometry field
            PreparationProjectionPrimitive {
                id: "anchor_a".to_owned(),
                global_layer_index: 0,
                class: "anchors".to_owned(),
                label: Some("anchor 輪郭".to_owned()),
                geometry: PreparationProjectionGeometry::Point(Point2 { x: 10000, y: 20000 }),
            },
            // exhaustive: callback contract pins every primitive identity and geometry field
            PreparationProjectionPrimitive {
                id: "path_a".to_owned(),
                global_layer_index: 1,
                class: "paths".to_owned(),
                label: Some("route".to_owned()),
                geometry: PreparationProjectionGeometry::Polyline(vec![
                    Point2 { x: 0, y: 0 },
                    Point2 { x: 20000, y: 0 },
                ]),
            },
            // exhaustive: callback contract pins every primitive identity and geometry field
            PreparationProjectionPrimitive {
                id: "domain_a".to_owned(),
                global_layer_index: 0,
                class: "domains".to_owned(),
                label: None,
                geometry: PreparationProjectionGeometry::Polygon {
                    polygon: ExPolygon {
                        contour: Polygon {
                            points: vec![
                                Point2 { x: 0, y: 0 },
                                Point2 { x: 40000, y: 0 },
                                Point2 { x: 40000, y: 40000 },
                                Point2 { x: 0, y: 40000 },
                            ],
                        },
                        holes: vec![Polygon {
                            points: vec![
                                Point2 { x: 10000, y: 10000 },
                                Point2 { x: 10000, y: 30000 },
                                Point2 { x: 30000, y: 30000 },
                                Point2 { x: 30000, y: 10000 },
                            ],
                        }],
                    },
                    filled: true,
                },
            },
        ],
    };
    sink.publish(&scene).unwrap();

    let scenes = writer.scenes.lock().unwrap();
    assert_eq!(scenes.len(), 1);
    let received = &scenes[0];
    assert_eq!(received.scene_id, "final");
    assert_eq!(received.view, "probe_xy");
    assert_eq!(received.classes, ["anchors", "domains", "paths"]);
    assert_eq!(received.primitives.len(), 3);
    let identities: Vec<_> = received
        .primitives
        .iter()
        .map(|primitive| {
            (
                primitive.id.as_str(),
                primitive.global_layer_index,
                primitive.class.as_str(),
                primitive.label.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        identities,
        [
            ("anchor_a", 0, "anchors", Some("anchor 輪郭")),
            ("path_a", 1, "paths", Some("route")),
            ("domain_a", 0, "domains", None),
        ]
    );
    assert_eq!(
        received.primitives[0].geometry,
        PreparationProjectionGeometry::Point(Point2 { x: 10000, y: 20000 })
    );
    assert_eq!(
        received.primitives[1].geometry,
        PreparationProjectionGeometry::Polyline(vec![
            Point2 { x: 0, y: 0 },
            Point2 { x: 20000, y: 0 },
        ])
    );
    let PreparationProjectionGeometry::Polygon { polygon, filled } =
        &received.primitives[2].geometry
    else {
        panic!("domain_a must remain a polygon");
    };
    assert!(*filled);
    let coordinates =
        |points: &[Point2]| -> Vec<_> { points.iter().map(|point| (point.x, point.y)).collect() };
    assert_eq!(
        coordinates(&polygon.contour.points),
        [(0, 0), (40000, 0), (40000, 40000), (0, 40000)]
    );
    assert_eq!(polygon.holes.len(), 1);
    assert_eq!(
        coordinates(&polygon.holes[0].points),
        [
            (10000, 10000),
            (10000, 30000),
            (30000, 30000),
            (30000, 10000)
        ]
    );
}

#[test]
fn preparation_projection_callbacks_preserve_exact_typed_errors() {
    let denied = PreparedPlanOutput::from_callbacks(
        |_, _| Ok(()),
        || Err(PreparationProjectionError::AccessDenied),
    );
    assert_eq!(
        denied.projection().err(),
        Some(PreparationProjectionError::AccessDenied)
    );

    let writer = Arc::new(ProjectionWriter {
        views_error: Some(PreparationProjectionError::UndeclaredView),
        publish_error: Some(PreparationProjectionError::InvalidCoordinate),
        ..Default::default()
    });
    let callback_writer = Arc::clone(&writer);
    let output = PreparedPlanOutput::from_callbacks(
        |_, _| Ok(()),
        move || {
            Ok(Some(PreparationProjectionOutput::from_host_writer(
                callback_writer.clone(),
            )))
        },
    );
    let sink = output.projection().unwrap().expect("requested sink");
    assert_eq!(
        sink.requested_views(),
        Err(PreparationProjectionError::UndeclaredView)
    );
    let scene = PreparationProjectionScene {
        scene_id: "final".to_owned(),
        view: "probe_xy".to_owned(),
        classes: vec!["anchors".to_owned()],
        primitives: Vec::new(),
    };
    assert_eq!(
        sink.publish(&scene),
        Err(PreparationProjectionError::InvalidCoordinate)
    );
    assert_eq!(writer.scenes.lock().unwrap().len(), 0);
}

struct TransportPiece(&'static [u8]);

impl PreparedPieceRead for TransportPiece {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read(&self, offset: u64, max_bytes: u64) -> Result<Vec<u8>, PreparationTransportError> {
        let start = usize::try_from(offset).map_err(|_| PreparationTransportError::RangeError)?;
        if start > self.0.len() {
            return Err(PreparationTransportError::RangeError);
        }
        let take = max_bytes.min((self.0.len() - start) as u64) as usize;
        Ok(self.0[start..start + take].to_vec())
    }
}

struct TransportPlan(&'static [u8]);

struct RecordingTransportPiece {
    reads: Arc<Mutex<Vec<(u64, u64)>>>,
}

impl PreparedPieceRead for RecordingTransportPiece {
    fn len(&self) -> u64 {
        4
    }

    fn read(&self, offset: u64, max_bytes: u64) -> Result<Vec<u8>, PreparationTransportError> {
        self.reads.lock().unwrap().push((offset, max_bytes));
        TransportPiece(&[3, 5, 11, 17]).read(offset, max_bytes)
    }
}

struct RecordingTransportPlan {
    reads: Arc<Mutex<Vec<(u64, u64)>>>,
}

impl PreparedPlanRead for RecordingTransportPlan {
    fn open(
        &self,
        name: &str,
    ) -> Result<Option<Arc<dyn PreparedPieceRead + Send + Sync>>, PreparationTransportError> {
        Ok((name == "fixture").then(|| {
            Arc::new(RecordingTransportPiece {
                reads: Arc::clone(&self.reads),
            }) as Arc<dyn PreparedPieceRead + Send + Sync>
        }))
    }
}

#[test]
fn preparation_transport_host_preserves_original_read_maximum() {
    let reads = Arc::new(Mutex::new(Vec::new()));
    let plan = PreparedPlanView::from_host_view(Arc::new(RecordingTransportPlan {
        reads: Arc::clone(&reads),
    }));
    let piece = plan.require("fixture").unwrap();
    assert_eq!(piece.read(0, u64::MAX).unwrap(), [3, 5, 11, 17]);
    assert_eq!(piece.read(1, u64::MAX).unwrap(), [5, 11, 17]);
    assert_eq!(*reads.lock().unwrap(), [(0, u64::MAX), (1, u64::MAX)]);
}

#[test]
fn preparation_transport_callbacks_preserve_original_read_maximum() {
    let reads = Arc::new(Mutex::new(Vec::new()));
    with_prepared_plan_view(
        Arc::new(RecordingTransportPlan {
            reads: Arc::clone(&reads),
        }),
        || {
            let plan = PreparedPlanView::current().unwrap();
            let piece = plan.require("fixture").unwrap();
            assert_eq!(piece.read(0, u64::MAX).unwrap(), [3, 5, 11, 17]);
            assert_eq!(piece.read(1, u64::MAX).unwrap(), [5, 11, 17]);
        },
    );
    assert_eq!(*reads.lock().unwrap(), [(0, u64::MAX), (1, u64::MAX)]);
}

impl PreparedPlanRead for TransportPlan {
    fn open(
        &self,
        name: &str,
    ) -> Result<Option<Arc<dyn PreparedPieceRead + Send + Sync>>, PreparationTransportError> {
        match name {
            "fixture" => Ok(Some(Arc::new(TransportPiece(self.0)))),
            "denied" => Err(PreparationTransportError::AccessDenied),
            _ => Ok(None),
        }
    }
}

#[test]
fn preparation_transport_control_character_names_are_exact_nonempty_utf8() {
    let written = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&written);
    let mut output = PreparedPlanOutput::from_callback(move |name, bytes| {
        recorded
            .borrow_mut()
            .push((name.to_owned(), bytes.to_vec()));
        Ok(())
    });
    assert_eq!(output.put("\u{0}", &[1]), Ok(()));
    assert_eq!(output.put("a\tb\n", &[2]), Ok(()));
    assert_eq!(output.put("", &[3]), Err(PreparationError::InvalidName));
    assert_eq!(
        *written.borrow(),
        [
            ("\u{0}".to_owned(), vec![1]),
            ("a\tb\n".to_owned(), vec![2])
        ]
    );

    let view = PreparedPlanView::from_host_view(Arc::new(TransportPlan(b"abc")));
    assert!(view.open("\u{0}").expect("valid absent NUL name").is_none());
    assert!(view
        .open("a\tb\n")
        .expect("valid absent control name")
        .is_none());
    assert_eq!(view.open("").err(), Some(PreparationError::InvalidName));
}

#[test]
fn preparation_transport_require_missing_is_fatal_57401() {
    let view = PreparedPlanView::from_host_view(Arc::new(TransportPlan(b"abc")));
    let error = view.require("absent").err().expect("missing must fail");
    assert_eq!(error.code, 57401);
    assert!(error.fatal);
    assert_eq!(error.message, "required preparation piece missing: absent");
    assert_eq!(view.require("fixture").unwrap().len().unwrap(), 3);
}

#[test]
fn preparation_transport_require_does_not_decode() {
    let view = PreparedPlanView::from_host_view(Arc::new(TransportPlan(b"\xff\x00{broken")));
    let piece = view
        .require("fixture")
        .expect("opaque bytes must not be decoded");
    assert_eq!(piece.read(0, u64::MAX).unwrap(), b"\xff\x00{broken");
}

#[test]
fn preparation_transport_host_reader_writer_round_trip() {
    let reads = Arc::new(Mutex::new(Vec::new()));
    let recorded_reads = Arc::clone(&reads);
    let input = PrintPreparationInput::from_host_reader(Arc::new(move |offset, max_bytes| {
        recorded_reads.lock().unwrap().push((offset, max_bytes));
        match (offset, max_bytes) {
            (2, 3) => Ok(b"xyz".to_vec()),
            (5, 0) => Ok(Vec::new()),
            _ => Err(PreparationTransportError::RangeError),
        }
    }));
    let writes = Arc::new(Mutex::new(Vec::new()));
    let recorded_writes = Arc::clone(&writes);
    let mut output = PreparedPlanOutput::from_host_writer(Arc::new(move |name, bytes| {
        recorded_writes
            .lock()
            .unwrap()
            .push((name.to_owned(), bytes.to_vec()));
        Ok(())
    }));
    let bytes = input.read_fixture(2, 3).unwrap();
    assert_eq!(bytes, b"xyz");
    output.put("payload", &bytes).unwrap();
    let empty = input.read_fixture(5, 0).unwrap();
    assert_eq!(empty, Vec::<u8>::new());
    output.put("empty", &empty).unwrap();
    assert_eq!(output.complete(Ok(())), Ok(()));
    assert_eq!(*reads.lock().unwrap(), [(2, 3), (5, 0)]);
    assert_eq!(
        *writes.lock().unwrap(),
        [
            ("payload".to_owned(), b"xyz".to_vec()),
            ("empty".to_owned(), Vec::new()),
        ]
    );
}

#[test]
fn preparation_transport_scoped_binding_restores_on_unwind() {
    let mut escaped = None;
    with_prepared_plan(
        || Ok(preparation_fixture_plan(b"previous")),
        || {
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                with_prepared_plan_view(Arc::new(TransportPlan(b"outer")), || {
                    with_prepared_plan_view(Arc::new(TransportPlan(b"inner")), || {
                        assert_eq!(
                            PreparedPlanView::current()
                                .unwrap()
                                .require("fixture")
                                .unwrap()
                                .read(0, u64::MAX)
                                .unwrap(),
                            b"inner"
                        );
                    });
                    let outer = PreparedPlanView::current()
                        .unwrap()
                        .require("fixture")
                        .unwrap();
                    assert_eq!(outer.read(0, u64::MAX).unwrap(), b"outer");
                    escaped = Some(outer);
                    panic!("transport unwind sentinel");
                });
            }));
            assert_eq!(
                panic.unwrap_err().downcast_ref::<&str>(),
                Some(&"transport unwind sentinel")
            );
            assert_eq!(
                PreparedPlanView::current()
                    .unwrap()
                    .require("fixture")
                    .unwrap()
                    .read(0, u64::MAX)
                    .unwrap(),
                b"previous"
            );
            assert_eq!(
                escaped.as_ref().unwrap().read(0, 1),
                Err(PreparationError::NotReady)
            );
        },
    );
    assert_eq!(
        PreparedPlanView::current().err(),
        Some(PreparationError::NotReady)
    );
}

#[test]
fn preparation_transport_error_variant_survives_facades() {
    let input = PrintPreparationInput::from_host_reader(Arc::new(|_, _| {
        Err(PreparationTransportError::RangeError)
    }));
    let result = input
        .read_fixture(0, 1)
        .map_err(PreparationTransportError::from);
    assert_eq!(result, Err(PreparationTransportError::RangeError));
    let view = PreparedPlanView::from_host_view(Arc::new(TransportPlan(b"")));
    assert_eq!(
        view.open("denied")
            .err()
            .map(PreparationTransportError::from),
        Some(PreparationTransportError::AccessDenied)
    );
}

#[test]
fn preparation_pilot_callback_binding_signature_and_bytes_unchanged() {
    with_prepared_plan(
        || Ok(preparation_fixture_plan(b"pilot")),
        || {
            assert_eq!(
                PreparedPlanView::current()
                    .unwrap()
                    .open("fixture")
                    .unwrap()
                    .unwrap()
                    .read(0, u64::MAX)
                    .unwrap(),
                b"pilot"
            );
        },
    );
    assert_eq!(
        PreparedPlanView::current().err(),
        Some(PreparationError::NotReady)
    );
}

// =============================================================================
// Test 1: LayerModule trait exists with from_config
// =============================================================================

/// A test module that implements LayerModule.
struct TestModule {
    initialized: bool,
}

impl LayerModule for TestModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Verify ConfigView is accessible
        let _ = config.len();
        Ok(Self { initialized: true })
    }
}

#[test]
fn test_01_layer_module_trait_exists_with_from_config() {
    // Test that LayerModule trait can be implemented with from_config
    let config = ConfigView::from_map(HashMap::new());

    let module = TestModule::from_config(&config).expect("from_config should succeed");
    assert!(module.initialized, "module should be initialized");
}

// =============================================================================
// Test 2: ModuleError has fatal() and non_fatal() constructors
// =============================================================================

#[test]
fn test_02_module_error_fatal_constructor() {
    let err = ModuleError::fatal(1, "fatal error message");
    assert_eq!(err.code, 1);
    assert!(err.fatal, "fatal() should set fatal=true");
    assert_eq!(err.message, "fatal error message");
}

#[test]
fn test_03_module_error_non_fatal_constructor() {
    let err = ModuleError::non_fatal(2, "non-fatal error message");
    assert_eq!(err.code, 2);
    assert!(!err.fatal, "non_fatal() should set fatal=false");
    assert_eq!(err.message, "non-fatal error message");
}

#[test]
fn test_04_module_error_from_str_constructor() {
    let err = ModuleError::from_str("string error");
    assert!(!err.fatal, "from_str() should be non-fatal");
    assert_eq!(err.message, "string error");
}

// =============================================================================
// Test 3: ModuleError has code, message, and fatal fields
// =============================================================================

#[test]
fn test_05_module_error_fields() {
    let err = ModuleError {
        code: 42,
        message: "test message".to_string(),
        fatal: true,
    };

    assert_eq!(err.code, 42);
    assert_eq!(err.message, "test message");
    assert!(err.fatal);
}

// =============================================================================
// LayerModule stage signatures: one waived compile witness per world
// =============================================================================

struct AllStagesLayerModule;

impl LayerModule for AllStagesLayerModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_infill(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        _output: &mut InfillOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_perimeters(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        _output: &mut PerimeterOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_wall_postprocess(
        &self,
        _layer_index: u32,
        _regions: &[PerimeterRegionView],
        _output: &mut PerimeterOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_infill_postprocess(
        &self,
        _layer_index: u32,
        _regions: &[PerimeterRegionView],
        _prior_infill: &[slicer_ir::InfillRegion],
        _output: &mut InfillOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_support(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        _output: &mut SupportOutputBuilder,
        _collection: &mut LayerCollectionBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_support_postprocess(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _prior_support: &[slicer_ir::SupportEntry],
        _support_queries: &slicer_sdk::views::SupportPlanView,
        _output: &mut SupportOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_path_optimization(
        &self,
        _layer_index: u32,
        _regions: &[PerimeterRegionView],
        _output: &mut GcodeOutputBuilder,
        _collection: &mut LayerCollectionBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_anchored_events(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _collection: &mut LayerCollectionBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }
}

// test-quality: compile witness — SDK-local check that all nine LayerModule stage methods (WIT exports infill.run, perimeters.run, perimeters-postprocess.run, infill-postprocess.run, slice-postprocess.run, support.run, support-postprocess.run, path-optimization.run, anchored-events.run) are implementable and callable with SDK-constructible arguments; no production code sits between call and impl, so argument observation would be scaffolding
#[test]
fn layer_module_stage_signatures_match_wit() {
    let config = ConfigView::from_map(HashMap::new());
    let module = AllStagesLayerModule::from_config(&config).unwrap();
    let slice_regions: Vec<SliceRegionView> = vec![];
    let perimeter_regions: Vec<PerimeterRegionView> = vec![];
    let paint = PaintRegionLayerView::new(0);

    assert!(module
        .run_infill(
            0,
            &slice_regions,
            &paint,
            &mut InfillOutputBuilder::new(),
            &config
        )
        .is_ok());
    assert!(module
        .run_perimeters(
            0,
            &slice_regions,
            &paint,
            &mut PerimeterOutputBuilder::new(),
            &config
        )
        .is_ok());
    assert!(module
        .run_wall_postprocess(
            0,
            &perimeter_regions,
            &mut PerimeterOutputBuilder::new(),
            &config
        )
        .is_ok());
    assert!(module
        .run_infill_postprocess(
            0,
            &perimeter_regions,
            &[],
            &mut InfillOutputBuilder::new(),
            &config
        )
        .is_ok());
    assert!(module
        .run_support(
            0,
            &slice_regions,
            &paint,
            &mut SupportOutputBuilder::new(),
            &mut LayerCollectionBuilder::new(),
            &config
        )
        .is_ok());
    let support_plan_view = slicer_sdk::views::SupportPlanView::new(0);
    assert!(module
        .run_support_postprocess(
            0,
            &slice_regions,
            &[],
            &support_plan_view,
            &mut SupportOutputBuilder::new(),
            &config
        )
        .is_ok());
    assert!(module
        .run_path_optimization(
            0,
            &perimeter_regions,
            &mut GcodeOutputBuilder::new(),
            &mut LayerCollectionBuilder::new(),
            &config
        )
        .is_ok());
    assert!(module
        .run_anchored_events(
            0,
            &slice_regions,
            &mut LayerCollectionBuilder::new(),
            &config
        )
        .is_ok());
}

// =============================================================================
// SliceRegionView accessors: one exact readback per set field
// =============================================================================

#[test]
fn slice_region_view_accessors_return_each_set_field() {
    let polygons = vec![support_test_square(0.0, 0.0, 1.0)];
    let infill_areas = vec![
        support_test_square(2.0, 0.0, 1.0),
        support_test_square(4.0, 0.0, 1.0),
    ];
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_region_id(42);
    view.set_polygons(polygons.clone());
    view.set_infill_areas(infill_areas.clone());
    view.set_effective_layer_height(0.25);
    view.set_z(1.5);
    view.set_has_nonplanar(true);

    assert_eq!(view.object_id(), "obj-1");
    assert_eq!(*view.region_id(), 42);
    assert_eq!(view.polygons(), polygons.as_slice());
    assert_eq!(view.infill_areas(), infill_areas.as_slice());
    assert!((view.z() - 1.5).abs() < 1e-6);
    assert!((view.effective_layer_height() - 0.25).abs() < 1e-6);
    assert!(view.has_nonplanar());

    view.set_has_nonplanar(false);
    assert!(!view.has_nonplanar());
}

// =============================================================================
// SurfaceClassificationIR-derived needs_support flag
// (docs/02_ir_schemas.md and docs/01_system_architecture.md §"Layer::Support")
// =============================================================================

#[test]
fn slice_region_view_needs_support_defaults_true() {
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_region_id(0);
    view.set_polygons(vec![]);
    view.set_infill_areas(vec![]);
    view.set_effective_layer_height(0.2);
    view.set_z(1.0);
    view.set_has_nonplanar(false);
    assert!(
        view.needs_support(),
        "default constructor must keep needs_support=true to preserve pre-classification eligibility"
    );
}

#[test]
fn slice_region_view_set_needs_support_overrides() {
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_region_id(0);
    view.set_polygons(vec![]);
    view.set_infill_areas(vec![]);
    view.set_effective_layer_height(0.2);
    view.set_z(1.0);
    view.set_has_nonplanar(false);
    view.set_needs_support(false);
    assert!(!view.needs_support());
    view.set_needs_support(true);
    assert!(view.needs_support());
}

fn support_test_square(x: f32, y: f32, size: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x, y),
                Point2::from_mm(x + size, y),
                Point2::from_mm(x + size, y + size),
                Point2::from_mm(x, y + size),
            ],
        },
        holes: vec![],
    }
}

fn support_test_classification(footprint: ExPolygon) -> SurfaceClassificationIR {
    SurfaceClassificationIR {
        per_object: HashMap::from([(
            "obj-1".to_string(),
            ObjectSurfaceData {
                overhang_regions: vec![OverhangRegion {
                    xy_footprint: vec![footprint],
                    ..Default::default()
                }],
                ..Default::default()
            },
        )]),
        ..Default::default()
    }
}

#[test]
fn slice_region_view_derive_needs_support_disjoint_footprint_is_false() {
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![support_test_square(0.0, 0.0, 1.0)]);
    let classification = support_test_classification(support_test_square(2.0, 0.0, 1.0));
    assert!(!view.derive_needs_support(Some(&classification)));
}

#[test]
fn slice_region_view_derive_needs_support_overlapping_bboxes_but_disjoint_polygons_is_false() {
    // The two triangles' bounding boxes overlap in both axes, but their
    // interiors do not. A bbox-only replacement for the overhang footprint
    // would incorrectly mark this region support-eligible.
    let triangle = |points: [(f32, f32); 3]| ExPolygon {
        contour: Polygon {
            points: points
                .into_iter()
                .map(|(x, y)| Point2::from_mm(x, y))
                .collect(),
        },
        holes: vec![],
    };
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![triangle([(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)])]);
    let classification =
        support_test_classification(triangle([(3.0, 3.0), (7.0, 3.0), (3.0, 7.0)]));
    assert!(!view.derive_needs_support(Some(&classification)));
}

#[test]
fn slice_region_view_derive_needs_support_overlapping_footprint_is_true() {
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![support_test_square(0.0, 0.0, 1.0)]);
    let classification = support_test_classification(support_test_square(0.5, 0.0, 1.0));
    assert!(view.derive_needs_support(Some(&classification)));
}

#[test]
fn slice_region_view_derive_needs_support_empty_overhang_regions_is_true() {
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![support_test_square(0.0, 0.0, 1.0)]);
    let classification = SurfaceClassificationIR {
        per_object: HashMap::from([("obj-1".to_string(), ObjectSurfaceData::default())]),
        ..Default::default()
    };
    assert!(view.derive_needs_support(Some(&classification)));
}

#[test]
fn slice_region_view_derive_needs_support_empty_footprints_are_true() {
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![support_test_square(0.0, 0.0, 1.0)]);
    let classification = SurfaceClassificationIR {
        per_object: HashMap::from([(
            "obj-1".to_string(),
            ObjectSurfaceData {
                overhang_regions: vec![OverhangRegion::default()],
                ..Default::default()
            },
        )]),
        ..Default::default()
    };
    assert!(view.derive_needs_support(Some(&classification)));
}

#[test]
fn slice_region_view_derive_needs_support_missing_classification_is_true() {
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![support_test_square(0.0, 0.0, 1.0)]);
    assert!(view.derive_needs_support(None));
    assert!(view.derive_needs_support(Some(&SurfaceClassificationIR::default())));
}

#[test]
fn slice_region_view_derive_needs_support_edge_and_vertex_touching_zero_area_is_false() {
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![support_test_square(0.0, 0.0, 1.0)]);

    // Shared vertical edge at x = 1.0 (zero intersection area).
    let edge_touching = support_test_classification(support_test_square(1.0, 0.0, 1.0));
    assert!(!view.derive_needs_support(Some(&edge_touching)));

    // Shared corner vertex at (1.0, 1.0) (zero intersection area).
    let vertex_touching = support_test_classification(support_test_square(1.0, 1.0, 1.0));
    assert!(!view.derive_needs_support(Some(&vertex_touching)));

    // Shared boundary inside an overlapping bbox (a concave L-shape whose inner
    // reflex edge touches the footprint's edge without interior overlap).
    let l_shape = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(3.0, 0.0),
                Point2::from_mm(3.0, 1.0),
                Point2::from_mm(1.0, 1.0),
                Point2::from_mm(1.0, 3.0),
                Point2::from_mm(0.0, 3.0),
            ],
        },
        holes: vec![],
    };
    view.set_polygons(vec![l_shape]);
    let reflex_touching = support_test_classification(support_test_square(1.0, 1.0, 1.5));
    assert!(!view.derive_needs_support(Some(&reflex_touching)));
}

#[test]
fn slice_region_view_derive_needs_support_footprint_inside_region_hole_is_false() {
    let annulus = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: vec![Polygon {
            // CW hole from (2,2) to (8,8)
            points: vec![
                Point2::from_mm(2.0, 2.0),
                Point2::from_mm(2.0, 8.0),
                Point2::from_mm(8.0, 8.0),
                Point2::from_mm(8.0, 2.0),
            ],
        }],
    };
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![annulus]);

    // Strictly inside the hole -> disjoint from the solid annulus.
    let inside_hole = support_test_classification(support_test_square(3.0, 3.0, 2.0));
    assert!(!view.derive_needs_support(Some(&inside_hole)));

    // Touching the hole boundary from inside the hole -> still zero-area intersection.
    let touching_hole_wall = support_test_classification(support_test_square(2.0, 2.0, 6.0));
    assert!(!view.derive_needs_support(Some(&touching_hole_wall)));
}

#[test]
fn slice_region_view_derive_needs_support_region_inside_footprint_hole_is_false() {
    let footprint_annulus = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: vec![Polygon {
            points: vec![
                Point2::from_mm(2.0, 2.0),
                Point2::from_mm(2.0, 8.0),
                Point2::from_mm(8.0, 8.0),
                Point2::from_mm(8.0, 2.0),
            ],
        }],
    };
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![support_test_square(3.0, 3.0, 2.0)]);
    let classification = support_test_classification(footprint_annulus);
    assert!(!view.derive_needs_support(Some(&classification)));
}

#[test]
fn slice_region_view_derive_needs_support_crossing_bars_without_interior_vertices_is_true() {
    // Horizontal bar [0, 10] x [4, 6] crossed by vertical bar [4, 6] x [0, 10]:
    // neither polygon has a contour vertex inside the other, so the vertex
    // witness passes find nothing and the Clipper2 fallback decides `true`.
    let horiz = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 4.0),
                Point2::from_mm(10.0, 4.0),
                Point2::from_mm(10.0, 6.0),
                Point2::from_mm(0.0, 6.0),
            ],
        },
        holes: vec![],
    };
    let vert = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(4.0, 0.0),
                Point2::from_mm(6.0, 0.0),
                Point2::from_mm(6.0, 10.0),
                Point2::from_mm(4.0, 10.0),
            ],
        },
        holes: vec![],
    };
    let mut view = SliceRegionView::default();
    view.set_object_id("obj-1".to_string());
    view.set_polygons(vec![horiz]);
    let classification = support_test_classification(vert);
    assert!(view.derive_needs_support(Some(&classification)));
}

// =============================================================================
// PerimeterRegionView accessors: one exact readback per set field
// =============================================================================

#[test]
fn perimeter_region_view_accessors_return_each_set_field() {
    let wall_loops = vec![WallLoop {
        path: ExtrusionPath3D {
            points: vec![],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        width_profile: slicer_ir::WidthProfile { widths: vec![] },
        ..wall_loop_base(
            slicer_ir::LoopType::Outer,
            slicer_ir::WallBoundaryType::ExteriorSurface,
        )
    }];
    let infill_areas = vec![support_test_square(1.0, 1.0, 1.0)];
    let mut view = PerimeterRegionView::default();
    view.set_object_id("obj-2".to_string());
    view.set_region_id(99);
    view.set_wall_loops(wall_loops.clone());
    view.set_infill_areas(infill_areas.clone());
    view.set_seam_candidates(vec![]);
    view.set_resolved_seam(None);

    assert_eq!(view.object_id(), "obj-2");
    assert_eq!(*view.region_id(), 99);
    assert_eq!(view.wall_loops(), wall_loops.as_slice());
    assert_eq!(view.infill_areas(), infill_areas.as_slice());
}

// =============================================================================
// Test 12: InfillOutputBuilder methods per docs/03_wit_and_manifest.md
// =============================================================================

#[test]
fn test_23_infill_output_builder_push_sparse_path() {
    let mut builder = InfillOutputBuilder::new();
    let path = ExtrusionPath3D {
        points: vec![],
        ..extrusion_path3d_base(ExtrusionRole::SparseInfill)
    };
    let result = builder.push_sparse_path(path);
    assert!(result.is_ok());
    assert_eq!(builder.sparse_paths().len(), 1);
}

#[test]
fn test_24_infill_output_builder_push_solid_path() {
    let mut builder = InfillOutputBuilder::new();
    let path = ExtrusionPath3D {
        points: vec![],
        ..extrusion_path3d_base(ExtrusionRole::TopSolidInfill)
    };
    let result = builder.push_solid_path(path);
    assert!(result.is_ok());
    assert_eq!(builder.solid_paths().len(), 1);
}

#[test]
fn test_25_infill_output_builder_push_ironing_path() {
    let mut builder = InfillOutputBuilder::new();
    let path = ExtrusionPath3D {
        points: vec![],
        ..extrusion_path3d_base(ExtrusionRole::Ironing)
    };
    let result = builder.push_ironing_path(path);
    assert!(result.is_ok());
    assert_eq!(builder.ironing_paths().len(), 1);
}

// =============================================================================
// Test 13: PerimeterOutputBuilder methods per docs/03_wit_and_manifest.md
// =============================================================================

#[test]
fn test_26_perimeter_output_builder_push_wall_loop() {
    let mut builder = PerimeterOutputBuilder::new();
    let wall = WallLoop {
        path: ExtrusionPath3D {
            points: vec![],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        width_profile: slicer_ir::WidthProfile { widths: vec![] },
        ..wall_loop_base(
            slicer_ir::LoopType::Outer,
            slicer_ir::WallBoundaryType::ExteriorSurface,
        )
    };
    let result = builder.push_wall_loop(wall);
    assert!(result.is_ok());
    assert_eq!(builder.wall_loops().len(), 1);
}

#[test]
fn test_27_perimeter_output_builder_set_infill_areas() {
    let mut builder = PerimeterOutputBuilder::new();
    let areas = vec![ExPolygon {
        contour: Polygon { points: vec![] },
        holes: vec![],
    }];
    let result = builder.set_infill_areas(areas);
    assert!(result.is_ok());
    assert_eq!(builder.infill_areas().len(), 1);
}

#[test]
fn test_28_perimeter_output_builder_push_seam_candidate() {
    let mut builder = PerimeterOutputBuilder::new();
    let pos = Point3 {
        x: 1.0,
        y: 2.0,
        z: 0.5,
    };
    let result = builder.push_seam_candidate(pos, 0.8);
    assert!(result.is_ok());
    assert_eq!(builder.seam_candidates().len(), 1);
}

// =============================================================================
// Test 14: Trait can be implemented on a custom struct (compile test)
// =============================================================================

struct CustomModule {
    density: f32,
}

impl LayerModule for CustomModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        let density = config
            .get("density")
            .and_then(|v| match v {
                ConfigValue::Float(f) => Some(*f as f32),
                _ => None,
            })
            .unwrap_or(0.15);
        Ok(Self { density })
    }

    fn run_infill(
        &self,
        _layer_index: u32,
        _regions: &[SliceRegionView],
        _paint: &PaintRegionLayerView,
        _output: &mut InfillOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if self.density <= 0.0 || self.density >= 1.0 {
            return Err(ModuleError::fatal(1, "density must be in (0, 1)"));
        }
        Ok(())
    }
}

#[test]
fn test_29_custom_module_implementation() {
    let mut fields = HashMap::new();
    fields.insert("density".to_string(), ConfigValue::Float(0.2));
    let config = ConfigView::from_map(fields);

    let module = CustomModule::from_config(&config).expect("should create module");
    assert!((module.density - 0.2).abs() < 1e-6);
}

// =============================================================================
// Test 15: All types are accessible via slicer_sdk::prelude::*
// =============================================================================

// KEEP-review (sdk-module-contracts): a dropped or renamed prelude re-export of the LayerModule view/builder types would surface only as downstream module compile errors; this test is the SDK-local witness
// test-quality: compile witness — sole compile check that slicer_sdk::prelude re-exports the LayerModule view/builder types
#[test]
fn test_30_prelude_exports_all_types() {
    // Verify all types are accessible via prelude
    fn _check_types() {
        let _: ModuleError;
        let _: fn(&ConfigView) -> Result<TestModule, ModuleError> = TestModule::from_config;
        let _: SliceRegionView;
        let _: PerimeterRegionView;
        let _: InfillOutputBuilder;
        let _: PerimeterOutputBuilder;
        let _: SupportOutputBuilder;
        let _: PaintRegionLayerView;
    }
}

// =============================================================================
// Packet 32 — TASK-152g: SDK builder rejects a second set_entity_order
// =============================================================================

#[test]
fn set_entity_order_second_call_returns_err() {
    let mut collection = LayerCollectionBuilder::new();
    let first = vec![(0u32, false), (1, false), (2, false)];
    let second = vec![(2u32, false), (1, false), (0, false)];

    collection
        .set_entity_order(first.clone())
        .expect("first set_entity_order must succeed");

    let err = collection
        .set_entity_order(second)
        .expect_err("second set_entity_order must return Err");
    assert!(
        err.contains("set-entity-order called twice"),
        "diagnostic must mention the double-call rule; got: {err}"
    );

    assert_eq!(
        collection.proposal(),
        Some(first.as_slice()),
        "first proposal must be preserved after rejected second call"
    );
}

// =============================================================================
// Packet 15 — AC-4: both builder channels record at most one proposal each,
// keep the snapshot readable after a proposal, and keep their exact messages.
// =============================================================================

fn ac4_entity_view(original_index: u32) -> OrderedEntityView {
    // exhaustive: channel pin names every view field
    OrderedEntityView {
        original_index,
        tool_index: 1,
        order_lock: None,
        region_key: RegionKey {
            global_layer_index: 5,
            object_id: "obj-A".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
        role: ExtrusionRole::OuterWall,
        start_point: Point3WithWidth {
            x: 0.0,
            y: 0.0,
            z: 0.2,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        },
        end_point: Point3WithWidth {
            x: 1.0,
            y: 0.0,
            z: 0.2,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        },
        point_count: 4,
    }
}

fn ac4_collection(anchor_global_layer_index: u32) -> slicer_ir::OrderedEventCollection {
    slicer_ir::OrderedEventCollection {
        anchor_global_layer_index,
        events: Vec::new(),
        runtime_hooks: slicer_ir::AnchoredEventRuntimeHooks::default(),
    }
}

#[test]
fn layer_collection_builder_channels_record_one_proposal_each() {
    let mut builder = LayerCollectionBuilder::new();
    assert!(builder.proposal().is_none());
    assert!(builder.anchored_proposal().is_none());

    // Entity-order channel: one proposal, exact rejection message, and the
    // snapshot stays readable and updatable around the proposal.
    let first = vec![(0u32, false), (1u32, true)];
    builder
        .set_entity_order(first.clone())
        .expect("first entity-order proposal");
    let err = builder
        .set_entity_order(vec![(1u32, false)])
        .expect_err("second entity-order proposal must be rejected");
    assert!(
        err.contains("set-entity-order called twice within one run-path-optimization"),
        "rejection message must stay byte-identical; got: {err}"
    );
    assert_eq!(builder.proposal(), Some(first.as_slice()));

    builder.set_ordered_entities(vec![ac4_entity_view(0)]);
    assert_eq!(
        builder.proposal(),
        Some(first.as_slice()),
        "a snapshot write must not drop the recorded proposal"
    );
    assert_eq!(builder.get_ordered_entities().len(), 1);
    assert_eq!(builder.get_ordered_entities()[0].original_index, 0);

    // Anchored channel: snapshot before and after the single proposal.
    builder.set_anchored_event_snapshot(ac4_collection(3));
    assert_eq!(
        builder
            .get_anchored_event_collection()
            .map(|c| c.anchor_global_layer_index),
        Some(3)
    );
    assert!(builder.anchored_proposal().is_none());

    builder
        .set_anchored_event_collection(ac4_collection(7))
        .expect("first anchored proposal");
    let err = builder
        .set_anchored_event_collection(ac4_collection(9))
        .expect_err("second anchored proposal must be rejected");
    assert!(
        err.contains(
            "set-anchored-event-collection called twice within one anchored-events dispatch"
        ),
        "rejection message must stay byte-identical; got: {err}"
    );
    assert_eq!(
        builder
            .anchored_proposal()
            .map(|c| c.anchor_global_layer_index),
        Some(7)
    );

    builder.set_anchored_event_snapshot(ac4_collection(11));
    assert_eq!(
        builder
            .anchored_proposal()
            .map(|c| c.anchor_global_layer_index),
        Some(7),
        "a snapshot write must not drop the recorded proposal"
    );
    assert_eq!(
        builder
            .get_anchored_event_collection()
            .map(|c| c.anchor_global_layer_index),
        Some(11),
        "the snapshot read must reflect the latest write"
    );
}

// =============================================================================
// Test 19: LayerModule defaults are non-panicking Ok(())
// =============================================================================

struct MinimalModule;

impl LayerModule for MinimalModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }
}

#[test]
fn test_35_layer_module_defaults_do_not_panic() {
    let config = ConfigView::from_map(HashMap::new());
    let module = MinimalModule::from_config(&config).unwrap();
    let slice_regions = vec![SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .add_polygon(square_polygon(0.0, 0.0, 10.0))
        .build()];
    let perim_regions = vec![PerimeterRegionViewBuilder::new()
        .object_id("obj-1")
        .add_outer_wall(rect_path(0.0, 0.0, 10.0, 0.4))
        .add_infill_area(square_polygon(0.0, 0.0, 8.0))
        .build()];
    let paint = PaintRegionLayerView::new(0);

    // The population must be real: a default implementation that copied input
    // geometry into its output builder would otherwise be indistinguishable
    // from one that wrote nothing.
    assert!(!slice_regions[0].polygons().is_empty());
    assert!(!perim_regions[0].wall_loops().is_empty());
    assert!(!perim_regions[0].infill_areas().is_empty());

    // All default methods should return Ok(()) without panicking, and must
    // leave every output builder untouched.
    let mut infill_output = InfillOutputBuilder::new();
    assert!(module
        .run_infill(0, &slice_regions, &paint, &mut infill_output, &config)
        .is_ok());
    assert!(infill_output.sparse_paths().is_empty());
    assert!(infill_output.solid_paths().is_empty());
    assert!(infill_output.ironing_paths().is_empty());
    assert!(infill_output.raft_fill().is_empty());
    assert!(infill_output.sparse_path_origins().is_empty());
    assert!(infill_output.solid_path_origins().is_empty());
    assert!(infill_output.ironing_path_origins().is_empty());
    assert!(infill_output.raft_fill_origins().is_empty());

    let mut perimeter_output = PerimeterOutputBuilder::new();
    assert!(module
        .run_perimeters(0, &slice_regions, &paint, &mut perimeter_output, &config)
        .is_ok());
    assert!(perimeter_output.wall_loops().is_empty());
    assert!(perimeter_output.infill_areas().is_empty());
    assert!(perimeter_output.seam_candidates().is_empty());
    assert!(perimeter_output.rotated_wall_loops().is_empty());
    assert!(perimeter_output.resolved_seam().is_none());
    assert!(perimeter_output.resolved_seam_origin().is_none());
    assert!(perimeter_output.wall_loop_origins().is_empty());
    assert!(perimeter_output.infill_areas_origins().is_empty());
    assert!(perimeter_output.seam_candidate_origins().is_empty());
    assert!(perimeter_output.rotated_wall_loop_origins().is_empty());

    let mut wall_output = PerimeterOutputBuilder::new();
    assert!(module
        .run_wall_postprocess(0, &perim_regions, &mut wall_output, &config)
        .is_ok());
    assert!(wall_output.wall_loops().is_empty());
    assert!(wall_output.infill_areas().is_empty());
    assert!(wall_output.seam_candidates().is_empty());
    assert!(wall_output.rotated_wall_loops().is_empty());
    assert!(wall_output.resolved_seam().is_none());
    assert!(wall_output.resolved_seam_origin().is_none());
    assert!(wall_output.wall_loop_origins().is_empty());
    assert!(wall_output.infill_areas_origins().is_empty());
    assert!(wall_output.seam_candidate_origins().is_empty());
    assert!(wall_output.rotated_wall_loop_origins().is_empty());

    let mut infill_postprocess_output = InfillOutputBuilder::new();
    assert!(module
        .run_infill_postprocess(
            0,
            &perim_regions,
            &[],
            &mut infill_postprocess_output,
            &config
        )
        .is_ok());
    assert!(infill_postprocess_output.sparse_paths().is_empty());
    assert!(infill_postprocess_output.solid_paths().is_empty());
    assert!(infill_postprocess_output.ironing_paths().is_empty());
    assert!(infill_postprocess_output.raft_fill().is_empty());
    assert!(infill_postprocess_output.sparse_path_origins().is_empty());
    assert!(infill_postprocess_output.solid_path_origins().is_empty());
    assert!(infill_postprocess_output.ironing_path_origins().is_empty());
    assert!(infill_postprocess_output.raft_fill_origins().is_empty());

    let mut support_output = SupportOutputBuilder::new();
    let mut support_collection = slicer_sdk::LayerCollectionBuilder::new();
    assert!(module
        .run_support(
            0,
            &slice_regions,
            &paint,
            &mut support_output,
            &mut support_collection,
            &config
        )
        .is_ok());
    assert!(support_output.support_paths().is_empty());
    assert!(support_output.interface_paths().is_empty());
    assert!(support_output.raft_paths().is_empty());
    assert!(support_output.support_path_origins().is_empty());
    assert!(support_output.interface_path_origins().is_empty());
    assert!(support_output.raft_path_origins().is_empty());
    assert!(support_collection.get_ordered_entities().is_empty());
    assert!(support_collection.proposal().is_none());
    assert!(support_collection.anchored_proposal().is_none());
    assert!(support_collection.get_anchored_event_collection().is_none());

    let mut support_postprocess_output = SupportOutputBuilder::new();
    let support_plan_view = slicer_sdk::views::SupportPlanView::new(0);
    assert!(module
        .run_support_postprocess(
            0,
            &slice_regions,
            &[],
            &support_plan_view,
            &mut support_postprocess_output,
            &config
        )
        .is_ok());
    assert!(support_postprocess_output.support_paths().is_empty());
    assert!(support_postprocess_output.interface_paths().is_empty());
    assert!(support_postprocess_output.raft_paths().is_empty());
    assert!(support_postprocess_output.support_path_origins().is_empty());
    assert!(support_postprocess_output
        .interface_path_origins()
        .is_empty());
    assert!(support_postprocess_output.raft_path_origins().is_empty());

    let mut gcode_output = GcodeOutputBuilder::new();
    let mut path_collection = LayerCollectionBuilder::new();
    assert!(module
        .run_path_optimization(
            0,
            &perim_regions,
            &mut gcode_output,
            &mut path_collection,
            &config,
        )
        .is_ok());
    assert!(gcode_output.commands().is_empty());
    assert!(path_collection.get_ordered_entities().is_empty());
    assert!(path_collection.proposal().is_none());
    assert!(path_collection.anchored_proposal().is_none());
    assert!(path_collection.get_anchored_event_collection().is_none());

    // The ninth default: anchored events is the one layer method that writes
    // an anchored proposal, so it gets its own empty-builder check.
    let mut anchored_collection = LayerCollectionBuilder::new();
    assert!(module
        .run_anchored_events(0, &slice_regions, &mut anchored_collection, &config)
        .is_ok());
    assert!(anchored_collection.get_ordered_entities().is_empty());
    assert!(anchored_collection.proposal().is_none());
    assert!(anchored_collection.anchored_proposal().is_none());
    assert!(anchored_collection
        .get_anchored_event_collection()
        .is_none());
}

// =============================================================================
// SDK cache contract: LayerCollectionBuilder::get_ordered_entities returns
// the snapshot stashed by set_ordered_entities and serves repeated reads
// from the local cache without round-tripping anywhere.
// =============================================================================

#[test]
fn layer_collection_builder_get_ordered_entities_reads_local_cache() {
    let mut builder = slicer_sdk::LayerCollectionBuilder::new();
    let snapshot = vec![
        // exhaustive: cache round-trip pins every view field
        OrderedEntityView {
            original_index: 0,
            tool_index: 1,
            order_lock: None,
            region_key: RegionKey {
                global_layer_index: 5,
                object_id: "obj-A".to_string(),
                region_id: 1,
                variant_chain: Vec::new(),
            },
            role: ExtrusionRole::OuterWall,
            start_point: Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            end_point: Point3WithWidth {
                x: 1.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            point_count: 4,
        },
        // exhaustive: cache round-trip pins every view field
        OrderedEntityView {
            original_index: 1,
            tool_index: 1,
            order_lock: None,
            region_key: RegionKey {
                global_layer_index: 5,
                object_id: "obj-A".to_string(),
                region_id: 1,
                variant_chain: Vec::new(),
            },
            role: ExtrusionRole::SparseInfill,
            start_point: Point3WithWidth {
                x: 1.0,
                y: 1.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            end_point: Point3WithWidth {
                x: 2.0,
                y: 1.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            point_count: 6,
        },
        // exhaustive: cache round-trip pins every view field
        OrderedEntityView {
            original_index: 2,
            tool_index: 2,
            order_lock: None,
            region_key: RegionKey {
                global_layer_index: 5,
                object_id: "obj-B".to_string(),
                region_id: 2,
                variant_chain: Vec::new(),
            },
            role: ExtrusionRole::TopSolidInfill,
            start_point: Point3WithWidth {
                x: 2.0,
                y: 2.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            end_point: Point3WithWidth {
                x: 3.0,
                y: 2.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            point_count: 8,
        },
    ];
    builder.set_ordered_entities(snapshot.clone());
    let first = builder.get_ordered_entities().to_vec();
    let second = builder.get_ordered_entities().to_vec();
    assert_eq!(first.len(), 3);
    assert_eq!(first, second);
    assert_eq!(first, snapshot);
}

// =============================================================================
// Preparation capability: serialized resources are owned by one scoped call.
// The target has no compile-fail harness; LayerPreparation's rustdoc checks
// that omitting prepare_print is rejected with E0046 without new dependencies.
// =============================================================================

fn preparation_fixture_plan(bytes: &'static [u8]) -> PreparedPlanCallbacks {
    PreparedPlanCallbacks::new(move |name| {
        if name != "fixture" {
            return Ok(None);
        }
        Ok(Some(PreparedPieceCallbacks::new(
            move || bytes.len() as u64,
            move |offset, max_bytes| {
                if offset > bytes.len() as u64 {
                    return Err(PreparationError::RangeError);
                }
                let remaining = bytes.len() as u64 - offset;
                let take = max_bytes.min(remaining);
                let take =
                    usize::try_from(take).map_err(|_| PreparationError::ArithmeticOverflow)?;
                let offset = usize::try_from(offset).map_err(|_| PreparationError::RangeError)?;
                Ok(bytes[offset..offset + take].to_vec())
            },
        )))
    })
}

#[test]
fn preparation_scoped_serialized_reads_remove_binding_after_return() {
    with_prepared_plan(
        || Ok(preparation_fixture_plan(b"serialized")),
        || {
            let plan = PreparedPlanView::current().expect("current scoped plan");
            assert!(plan.open("absent").unwrap().is_none());
            let piece = plan.open("fixture").unwrap().expect("serialized piece");
            assert_eq!(piece.len(), Ok(10));
            assert_eq!(piece.is_empty(), Ok(false));
            assert_eq!(piece.read(2, 3).unwrap(), b"ria");
            assert_eq!(piece.read(8, 8).unwrap(), b"ed");
            assert_eq!(piece.read(10, 1).unwrap(), b"");
        },
    );
    assert_eq!(
        PreparedPlanView::current().err(),
        Some(PreparationError::NotReady)
    );
}

#[test]
fn preparation_missing_current_plan_is_an_error() {
    assert_eq!(
        PreparedPlanView::current().err(),
        Some(PreparationError::NotReady)
    );
}

#[test]
fn preparation_unwind_restores_previous_binding_and_invalidates_inner_resources() {
    with_prepared_plan(
        || Ok(preparation_fixture_plan(b"outer")),
        || {
            let outer = PreparedPlanView::current().unwrap();
            let outer_piece = outer.open("fixture").unwrap().unwrap();
            let mut escaped = None;
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                with_prepared_plan(
                    || Ok(preparation_fixture_plan(b"inner")),
                    || {
                        assert_eq!(outer_piece.read(0, 1), Err(PreparationError::AccessDenied));
                        let inner = PreparedPlanView::current().unwrap();
                        let piece = inner.open("fixture").unwrap().unwrap();
                        assert_eq!(piece.read(0, 5).unwrap(), b"inner");
                        escaped = Some(piece);
                        panic!("preparation scope unwind probe");
                    },
                );
            }));
            assert!(panic.is_err());
            assert_eq!(escaped.unwrap().read(0, 1), Err(PreparationError::NotReady));
            assert_eq!(outer_piece.read(0, 5).unwrap(), b"outer");
            assert_eq!(
                PreparedPlanView::current()
                    .unwrap()
                    .open("fixture")
                    .unwrap()
                    .unwrap()
                    .read(0, 5)
                    .unwrap(),
                b"outer"
            );
        },
    );
    assert_eq!(
        PreparedPlanView::current().err(),
        Some(PreparationError::NotReady)
    );
}

struct PreparationResourceDrop(Rc<Cell<usize>>);

impl Drop for PreparationResourceDrop {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn preparation_retained_wrappers_neither_retain_resources_nor_read_another_scope() {
    let dropped = Rc::new(Cell::new(0));
    let observed = Rc::clone(&dropped);
    let (plan, piece) = with_prepared_plan(
        move || {
            let view_resource = PreparationResourceDrop(Rc::clone(&observed));
            Ok(PreparedPlanCallbacks::new(move |_| {
                let piece_resource = PreparationResourceDrop(Rc::clone(&view_resource.0));
                Ok(Some(PreparedPieceCallbacks::new(
                    || 1,
                    move |_, max_bytes| {
                        let _resource = &piece_resource;
                        Ok(b"x"[..max_bytes as usize].to_vec())
                    },
                )))
            }))
        },
        || {
            let plan = PreparedPlanView::current().unwrap();
            let piece = plan.open("fixture").unwrap().unwrap();
            assert_eq!(piece.read(0, 1).unwrap(), b"x");
            (plan, piece)
        },
    );
    assert_eq!(dropped.get(), 2, "scope must drop both imported resources");
    assert_eq!(plan.open("fixture").err(), Some(PreparationError::NotReady));
    assert_eq!(piece.len(), Err(PreparationError::NotReady));
    assert_eq!(piece.read(0, 1), Err(PreparationError::NotReady));
    with_prepared_plan(
        || Ok(preparation_fixture_plan(b"new")),
        || {
            assert_eq!(plan.open("fixture").err(), Some(PreparationError::NotReady));
            assert_eq!(piece.read(0, 1), Err(PreparationError::NotReady));
        },
    );
}

#[test]
fn preparation_current_is_fresh_and_does_not_copy_the_plan_eagerly() {
    let acquisitions = Rc::new(Cell::new(0));
    let reads = Rc::new(Cell::new(0));
    let current_calls = Rc::clone(&acquisitions);
    let read_calls = Rc::clone(&reads);
    with_prepared_plan(
        move || {
            current_calls.set(current_calls.get() + 1);
            let read_calls = Rc::clone(&read_calls);
            Ok(PreparedPlanCallbacks::new(move |_| {
                let read_calls = Rc::clone(&read_calls);
                Ok(Some(PreparedPieceCallbacks::new(
                    || 1,
                    move |_, max_bytes| {
                        read_calls.set(read_calls.get() + 1);
                        Ok(b"x"[..max_bytes as usize].to_vec())
                    },
                )))
            }))
        },
        || {
            assert_eq!(acquisitions.get(), 0, "scope entry must be lazy");
            let first = PreparedPlanView::current().unwrap();
            let _second = PreparedPlanView::current().unwrap();
            assert_eq!(acquisitions.get(), 2, "each facade must invoke current");
            let piece = first.open("fixture").unwrap().unwrap();
            assert_eq!(piece.len(), Ok(1));
            assert_eq!(reads.get(), 0, "acquisition and open must not copy bytes");
            assert_eq!(piece.read(0, 1).unwrap(), b"x");
            assert_eq!(reads.get(), 1);
        },
    );
}

#[test]
fn preparation_binding_does_not_leak_to_another_thread() {
    with_prepared_plan(
        || Ok(preparation_fixture_plan(b"owner")),
        || {
            assert_eq!(
                std::thread::spawn(|| PreparedPlanView::current().err())
                    .join()
                    .unwrap(),
                Some(PreparationError::NotReady)
            );
            let piece = PreparedPlanView::current()
                .unwrap()
                .open("fixture")
                .unwrap()
                .unwrap();
            assert_eq!(piece.read(0, 5).unwrap(), b"owner");
        },
    );
}

#[test]
fn preparation_bounded_reads_reject_invalid_ranges_and_oversized_host_results() {
    with_prepared_plan(
        || Ok(preparation_fixture_plan(b"abc")),
        || {
            let plan = PreparedPlanView::current().unwrap();
            assert_eq!(plan.open("").err(), Some(PreparationError::InvalidName));
            let piece = plan.open("fixture").unwrap().unwrap();
            assert_eq!(piece.read(4, 0), Err(PreparationError::RangeError));
            // EOF bounds are checked first; then clip by remaining length,
            // never by adding the requested maximum to the offset.
            assert_eq!(piece.read(1, u64::MAX), Ok(b"bc".to_vec()));
            assert_eq!(piece.read(u64::MAX, 1), Err(PreparationError::RangeError));
        },
    );
    with_prepared_plan(
        || {
            Ok(PreparedPlanCallbacks::new(|_| {
                Ok(Some(PreparedPieceCallbacks::new(
                    || 3,
                    |_, _| Ok(b"abc".to_vec()),
                )))
            }))
        },
        || {
            let piece = PreparedPlanView::current()
                .unwrap()
                .open("fixture")
                .unwrap()
                .unwrap();
            assert_eq!(piece.read(0, 1), Err(PreparationError::RangeError));
        },
    );
    let input = PrintPreparationInput::from_callback(|_, _| Ok(b"abc".to_vec()));
    assert_eq!(input.read_fixture(0, 1), Err(PreparationError::RangeError));
    // The earlier callback deliberately violates the returned-count bound.
    // This bounded transport checks EOF first and clips by remaining length.
    let input = PrintPreparationInput::from_callback(|offset, max_bytes| {
        let bytes = b"abc";
        let len = u64::try_from(bytes.len()).unwrap();
        if offset > len {
            return Err(PreparationError::RangeError);
        }
        let remaining = len - offset;
        let take = usize::try_from(max_bytes.min(remaining)).unwrap();
        let start = usize::try_from(offset).unwrap();
        Ok(bytes[start..start + take].to_vec())
    });
    assert_eq!(input.read_fixture(1, u64::MAX), Ok(b"bc".to_vec()));
    assert_eq!(
        input.read_fixture(u64::MAX, 1),
        Err(PreparationError::RangeError)
    );
}

#[test]
fn preparation_output_is_unique_complete_and_poisoned_after_any_error() {
    let written = Rc::new(RefCell::new(Vec::new()));
    let staged = Rc::clone(&written);
    let mut output = PreparedPlanOutput::from_callback(move |name, bytes| {
        staged.borrow_mut().push((name.to_owned(), bytes.to_vec()));
        Ok(())
    });
    output.put("piece", b"complete").unwrap();
    assert_eq!(
        output.put("piece", b"replacement"),
        Err(PreparationError::DuplicateName)
    );
    assert_eq!(
        output.put("another", b"later"),
        Err(PreparationError::PoisonedOutput)
    );
    assert_eq!(
        *written.borrow(),
        [("piece".to_owned(), b"complete".to_vec())]
    );

    let mut invalid = PreparedPlanOutput::from_callback(|_, _| panic!("invalid name reached host"));
    assert_eq!(
        invalid.put("", b"bytes"),
        Err(PreparationError::InvalidName)
    );
    assert_eq!(
        invalid.put("valid", b"bytes"),
        Err(PreparationError::PoisonedOutput)
    );
    let mut failed = PreparedPlanOutput::from_callback(|_, _| Err(PreparationError::AccessDenied));
    assert_eq!(
        failed.put("piece", b"bytes"),
        Err(PreparationError::AccessDenied)
    );
    assert_eq!(
        failed.put("next", b"bytes"),
        Err(PreparationError::PoisonedOutput)
    );
}

struct PreparationTestModule;

#[test]
fn preparation_poison_preserves_returned_non_fatal_error() {
    let mut output = PreparedPlanOutput::from_callback(|_, _| Err(PreparationError::AccessDenied));
    assert_eq!(
        output.put("piece", b"bytes"),
        Err(PreparationError::AccessDenied)
    );
    let error = output
        .complete(Err(ModuleError::non_fatal(
            731,
            "distinct mixed preparation failure",
        )))
        .unwrap_err();
    assert_eq!(error.code, 731);
    assert!(!error.fatal);
    assert_eq!(error.message, "distinct mixed preparation failure");
    let poisoned_success = output.complete(Ok(())).unwrap_err();
    assert_eq!(
        poisoned_success.code,
        slicer_sdk::preparation::POISONED_PREPARATION_CODE
    );
    assert!(poisoned_success.fatal);
}

#[test]
fn preparation_panic_reporting_invokes_previous_hook() {
    const CHILD: &str = "PNP_PREPARATION_HOOK_CONTROL";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "preparation_panic_reporting_invokes_previous_hook",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "hook control failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    } else {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let invoked = Arc::new(AtomicBool::new(false));
        let sentinel = invoked.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |_| sentinel.store(true, Ordering::SeqCst)));
        let _input = PrintPreparationInput::from_callback(|_, _| Ok(Vec::new()));
        let panic = std::panic::catch_unwind(|| panic!("previous preparation hook sentinel"));
        std::panic::set_hook(previous);
        assert!(panic.is_err());
        assert!(
            invoked.load(Ordering::SeqCst),
            "previous hook was not chained"
        );
    }
}

impl LayerPreparation for PreparationTestModule {
    fn prepare_print(
        input: &PrintPreparationInput,
        output: &mut PreparedPlanOutput,
    ) -> Result<(), ModuleError> {
        output.put("fixture", &input.read_fixture(0, 3)?)?;
        Ok(())
    }
}

#[test]
fn preparation_errors_map_to_existing_module_error() {
    let input = PrintPreparationInput::from_callback(|_, _| Err(PreparationError::NotReady));
    let mut output =
        PreparedPlanOutput::from_callback(|_, _| panic!("failed input reached output"));
    let error = PreparationTestModule::prepare_print(&input, &mut output).unwrap_err();
    assert!(error.fatal);
    assert_eq!(error.message, "layer preparation: not-ready");
}

#[test]
fn native_prepared_sidecar_calls_preparation_without_changing_ordinary_entry() {
    use slicer_sdk::native::{
        NativePostpassInput, NativePostpassRequest, NativePostpassResponse,
        NativePreparedStageEntry, NativeStageEntry,
    };

    fn ordinary(request: &NativePostpassRequest) -> Result<NativePostpassResponse, ModuleError> {
        match &request.input {
            NativePostpassInput::Text(text) => Ok(NativePostpassResponse::Text(format!(
                "{}:{text}",
                request.stage_export
            ))),
            NativePostpassInput::Gcode(_) => Err(ModuleError::fatal(1, "expected text")),
        }
    }

    let stage = NativeStageEntry::Postpass(ordinary);
    let paired = NativePreparedStageEntry {
        stage,
        prepare: PreparationTestModule::prepare_print,
    };
    let input = PrintPreparationInput::from_callback(|offset, max_bytes| {
        assert_eq!((offset, max_bytes), (0, 3));
        Ok(b"abc".to_vec())
    });
    let pieces = Rc::new(RefCell::new(Vec::new()));
    let staged = Rc::clone(&pieces);
    let mut output = PreparedPlanOutput::from_callback(move |name, bytes| {
        staged.borrow_mut().push((name.to_owned(), bytes.to_vec()));
        Ok(())
    });
    (paired.prepare)(&input, &mut output).unwrap();
    assert_eq!(*pieces.borrow(), [("fixture".to_owned(), b"abc".to_vec())]);
    let (NativeStageEntry::Postpass(original), NativeStageEntry::Postpass(paired_stage)) =
        (stage, paired.stage)
    else {
        panic!("sidecar changed the ordinary stage family");
    };
    assert!(std::ptr::fn_addr_eq(original, paired_stage));
    let request = NativePostpassRequest {
        input: NativePostpassInput::Text("still usable".to_owned()),
        config: ConfigView::from_map(HashMap::new()),
        stage_export: "postpass",
    };
    for call in [original, paired_stage] {
        let NativePostpassResponse::Text(text) = call(&request).unwrap() else {
            panic!("ordinary entry changed its response family");
        };
        assert_eq!(text, "postpass:still usable");
    }
}
