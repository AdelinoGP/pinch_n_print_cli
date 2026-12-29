//! Intermediate Representation (IR) Schemas for Pinch 'n Print
//!
//! All IR types are shared contracts between the host and modules.
//! Every IR struct carries a `schema_version: SemVer`.

#![warn(missing_docs)]
#![warn(unused_imports)]
#![warn(unused_must_use)]
#![recursion_limit = "512"]
// The declare_resolved_config! DSL expands one recursive macro arm per declared
// field; it hit the default 128 limit when the belt-printer keys (ticket 10)
// pushed the invocation past ~117 fields. 512 leaves headroom for further
// printer families.

/// Canonical bed-plate type and bed-temperature selection model (packet 70).
pub mod bed_temp;
/// Belt-printer kinematics (ticket 10, P2.2/P2.3).
pub mod belt;
pub mod config_schema;
pub mod entity_id;
/// Feedrate computation and configuration.
pub mod feedrate;
/// IMEX / iXex multi-gantry parallel printing (ticket 09, P1.0–P1.3).
pub mod imex;
/// Layer-row index ownership: identity lookup and the synthetic-insert shift (packet 11).
pub mod layer_index;
pub mod paint_policy;
/// Canonical `PaintSemantic` key registry and paint-value wire normalization
/// (packet 14, paint-semantic-ssot).
pub mod paint_wire;
pub mod polygon_measure;
pub mod polygon_predicate;
pub mod polyline;
pub mod prepared_regions;
/// Region-id namespace ownership: strides, encodes, and decodes (packet 10).
pub mod region_id;
pub mod region_map_contributors;
pub mod region_split_registry;
pub mod resolved_config;
/// Sequential-print (`print_sequence = "by object"`) configuration (packet 57).
pub mod sequential_print;
pub mod slice_ir;
pub mod stage_io;
pub mod validation;

pub use config_schema::{ConfigFieldEntry, ConfigSchema, VectorScope};
pub use entity_id::LayerEntityIdGen;
pub use feedrate::FeedrateConfig;
pub use imex::{ImexConfig, ImexError, ImexMode, ImexPlan, ImexRole, ImexToolLayout};
pub use layer_index::{find_slice, find_slice_mut, renumber_rows_for_insert, LayerRowIndexError};
pub use paint_wire::{degrade_paint_value, CustomSemanticError, BUILTIN_PAINT_SEMANTIC_KEYS};
pub use polygon_measure::{
    expolygon_area_units2, expolygons_area_units2, ring_area_units2, signed_area_f32,
    signed_area_f64, signed_area_units2, signed_area_units2_i128,
};
pub use polygon_predicate::{
    point_in_contour_winding, point_in_expolygon_units, point_in_polygon_winding,
    point_in_ring_f32, point_in_ring_f32_forward, point_in_ring_f32_forward_with_epsilon,
    point_in_ring_mm, point_in_ring_units, point_in_ring_units_f32, point_in_ring_units_f64,
    point_in_ring_units_f64_div_mul, point_in_ring_units_f64_forward, point_in_ring_units_strict,
    point_in_ring_units_truncating,
};
pub use polyline::{drop_short_segments_mm, simplify_polyline_mm};
pub use prepared_regions::PreparedRegionData;
pub use region_id::{
    is_modifier_namespace_id, modifier_base_region_id, modifier_sub_region_id,
    modifier_sub_region_id_fits, paint_variant_base_region_id, paint_variant_region_id,
    try_paint_variant_region_id, validate_guest_region_id, GuestRegionIdError,
    PaintedRegionIdOutOfRange, MODIFIER_FOOTPRINT_REGION_ID, MODIFIER_VARIANT_REGION_ID_STRIDE,
    PAINT_VARIANT_REGION_ID_STRIDE,
};
pub use region_map_contributors::{
    top_contributors_by_object, TopContributor, DEFAULT_TOP_CONTRIBUTOR_LIMIT,
};
pub use resolved_config::{
    classify_declared_key, is_declared_float_or_percent_key, parse_orca_point_string, BeltConfig,
    BeltConfigError, ConfigResolutionError, DeclaredKeyKind, InputShapingConfig,
    PowerLossRecoveryMode, ResolvedConfig, SpiralVaseConfig, DEFAULT_RESOLUTION_MM,
    RESOLUTION_FLOOR_MM,
};
pub use sequential_print::{PrintSequence, SequentialPrintConfig, SequentialPrintConfigError};
pub use slice_ir::{
    parse_canonical_region_id, AggregatedRegionSplitEntry, RegionIdParseError,
    RegionSplitValueType, ScopedConfigTiers,
};
pub use stage_io::{
    BlackboardError, BlackboardPrepassSlot, Diagnostic, DiagnosticSeverity, FinalizationError,
    FinalizationOutput, LayerArenaError, LayerArenaSlot, LayerStageCommit, LayerStageError,
    LayerStageOutput, PathOptimizationCommit, PostpassError, PostpassOutput, PrepassRunnerError,
    RetractSpec, TravelMoveDest,
};
pub use validation::validate_travel_anchors;
pub use validation::{validate_mesh, MeshValidationError};

pub use slice_ir::{
    canonical_support_family,
    ActiveRegion,
    AnchoredEntity,
    AnchoredEntityProvenance,
    AnchoredEventRuntimeHooks,
    AnchoredGeometryContract,
    BoundingBox3,
    BridgeRegion,
    BridgeRegionId,
    CapabilityDerivedEventClosure,

    ConfigDelta,

    // Config types
    ConfigId,
    ConfigKey,
    ConfigTopology,
    ConfigValue,
    ConfigView,
    EntityPointAnnotation,
    EntitySpeedProfile,
    ExPolygon,
    ExtrusionJunction,
    ExtrusionLine,
    ExtrusionPath3D,
    ExtrusionRole,

    FacetClass,
    // Paint types
    FacetPaintData,
    GCodeCommand,
    // GCode types
    GCodeIR,
    GlobalLayer,
    IndexedTriangleSet,
    // Infill types
    InfillIR,
    InfillRegion,

    // Infill type
    InfillType,

    // Layer collection types
    LayerAnnotation,
    LayerAnnotationKind,
    LayerCollectionIR,
    // Layer planning types
    LayerPlanIR,
    LoopType,
    MaterialBoundarySegment,
    MeshIR,
    ModifierId,
    ModifierKind,
    // Modifier types
    ModifierVolume,
    ModuleId,
    ModuleInvocation,

    NonPlanarShellRef,
    ObjectConfig,
    // ID types
    ObjectId,
    ObjectLayerRef,
    ObjectMesh,
    ObjectSurfaceData,
    OrderedEventCollection,

    OverhangRegion,

    OverhangRegionId,
    PaintLayer,
    PaintSemantic,
    PaintStroke,

    PaintValue,
    ParallelVecLengthMismatch,
    // Perimeter types
    PerimeterIR,
    PerimeterRegion,
    // Basic types
    Point2,
    Point2WithWidth,
    Point3,
    Point3WithWidth,
    Polygon,
    PrintEntity,
    PrintMetadata,
    QuartileBand,

    RaftPlan,
    RegionId,
    RegionKey,
    RegionMapIR,
    RegionPlan,
    RetractMode,
    ScoredSeamCandidate,
    SeamCandidate,
    SeamPlanEntry,
    SeamPlanIR,
    SeamPosition,

    SeamReason,
    SemVer,

    // Slice types
    SliceIR,
    SlicedRegion,
    // Mesh-slicing fill rule
    SlicingMode,
    StageId,
    // Support types
    SupportAnalysisIR,
    SupportAnalysisPrintPlaneEntry,
    SupportEntityIdentity,
    SupportEntry,
    SupportGeometryIR,
    SupportGeometryKey,
    SupportIR,
    SupportPlanDeclineReason,
    SupportPlanEntry,
    SupportPlanIR,
    SupportPlanRole,
    SupportPlanRoleRegion,
    SupportPlanSkeleton,
    SupportRole,
    SupportSourceKey,
    SupportType,
    // Surface classification types
    SurfaceClassificationIR,
    SurfaceGroup,
    SurfaceGroupId,
    ThickPolyline,

    ToolChange,
    Transform3d,
    TravelMove,
    TravelRetract,
    VariableWidthLines,
    WallBoundaryType,
    WallFeatureFlags,
    // Wall generator
    WallGenerator,

    WallLoop,
    WidthProfile,
    ZHop,
    // Region map types
    DEFAULT_REGION_MAP_CAP,
    SLICING_MODE_VALUES,
    SUPPORT_FAMILY_TRADITIONAL,
    SUPPORT_FAMILY_TREE,
};

pub use slice_ir::{
    // ExtrusionLine -> ExtrusionPath3D conversion helper
    extrusion_line_to_extrusion_path3d,
    // Helper functions for Point2 coordinate conversion
    mm_to_units,
    mm_to_units_truncating,
    units_to_mm,
    // Variable-width centerline helper
    variable_width,
    // Schema-version constants
    CURRENT_GCODE_IR_SCHEMA_VERSION,
    CURRENT_INFILL_IR_SCHEMA_VERSION,
    CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION,
    CURRENT_LAYER_PLAN_IR_SCHEMA_VERSION,
    CURRENT_MESH_IR_SCHEMA_VERSION,
    CURRENT_PERIMETER_IR_SCHEMA_VERSION,
    CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
    CURRENT_SEAM_PLAN_IR_SCHEMA_VERSION,
    CURRENT_SLICE_IR_SCHEMA_VERSION,
    CURRENT_SUPPORT_GEOMETRY_IR_SCHEMA_VERSION,
    CURRENT_SUPPORT_IR_SCHEMA_VERSION,
    CURRENT_SUPPORT_PLAN_IR_SCHEMA_VERSION,
    CURRENT_SURFACE_CLASSIFICATION_SCHEMA_VERSION,
    // Canonical mm→unit scaling factor (f64); use instead of raw 10_000.0 literals
    UNITS_PER_MM,
};
