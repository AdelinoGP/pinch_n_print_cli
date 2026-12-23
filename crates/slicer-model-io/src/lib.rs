//! Host-side model file ingestion and geometry-only writers.
//!
//! Parses STL, OBJ, and 3MF into [`slicer_ir::MeshIR`] and, behind the
//! default-off `scad` feature, evaluates self-contained SCAD text through the
//! strict `slicer_scad` adapter. Writes the geometry-only 3MF and OBJ formats.
//! Extracted from `slicer-runtime` in packet 81 so the runtime no longer touches
//! bytes — its slice entry consumes a pre-loaded [`slicer_ir::MeshIR`] instead
//! of a path.

#![warn(missing_docs)]

pub mod layer_config_ranges;
pub mod limits;
pub mod loader;
pub mod sidecar;
pub mod writer;

pub use layer_config_ranges::{
    map_layer_config_ranges, read_3mf_layer_config_ranges, LayerRangeParseError,
    MappedLayerConfigRange, RawLayerConfigRange,
};
pub use limits::{ModelLoadLimits, ModelLoadOptions};
pub use loader::{
    assemble_object, bed_center_mm, bed_extent_mm, bed_overflow_mm, check_basename_collisions,
    detect_format, ensure_objects_on_bed, is_project_3mf, load_model, load_model_with_options,
    place_bare_mesh_on_bed, read_3mf_plate_metadata, read_3mf_project_settings, BedOverflow,
    BedPlacement, BedShapeDefect, ModelFormat, ModelLoadError,
};
#[cfg(feature = "scad")]
pub use loader::{assemble_scad_mesh_ir, load_scad_model, ScadModelLoad};
pub use sidecar::{parse_3mf_sidecar, ObjectSidecarInfo, PartSubtype};
#[cfg(feature = "scad")]
pub use slicer_scad::{
    engine_info as scad_engine_info, evaluate as evaluate_scad,
    inspect_parameters as inspect_scad_parameters, ScadChoiceValue, ScadDiagnostic, ScadError,
    ScadErrorKind, ScadEvalOptions, ScadEvalOutput, ScadGeometry, ScadInspection,
    ScadInspectionEngine, ScadLimits, ScadParamChoice, ScadParamControl, ScadParamSpec,
    ScadParamValue, ScadParameter, ScadProvenance, ScadSource,
};
pub use writer::{write_3mf, write_obj};
