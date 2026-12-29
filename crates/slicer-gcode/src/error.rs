//! Error type returned by the `slicer-gcode` emission and serialization paths.
//!
//! `GCodeEmitError` mirrors the failure modes that the original
//! `crates/slicer-runtime/src/gcode_emit.rs` surfaced via
//! `slicer_ir::PostpassError`. Keeping the error type local to
//! `slicer-gcode` lets the crate stand alone without re-importing the
//! runtime's broader postpass error vocabulary; the runtime adapter is
//! responsible for translating `GCodeEmitError` back into the
//! `PostpassError` variants that `Postpass` callers expect.

use thiserror::Error;

/// Stable validation code for a negative or non-finite printer timing/cost
/// value (`machine_load_filament_time`, `machine_unload_filament_time`,
/// `machine_tool_change_time`, `time_cost`).
///
/// Canonical `PrintConfig.cpp` declares only a GUI `min = 0` hint and
/// `Config.cpp` never enforces it; the emitter rejects negatives as a
/// deliberate ticket-113-class divergence (DEV-260(c)). The code prefixes the
/// `GCodeEmitError::Config` message and is the stable token callers/tests match.
pub const PRINTER_TIMING_NEGATIVE: &str = "PRINTER_TIMING_NEGATIVE";

/// Failure modes produced by `slicer-gcode` emission and serialization.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GCodeEmitError {
    /// A `ToolChange` was emitted without a surrounding wipe/purge while
    /// `enable_prime_tower` is true. Maps to
    /// `PostpassError::MissingToolchangePurge` at the runtime seam.
    #[error(
        "missing toolchange purge: layer {layer_index} tool_change[{tool_change_index}] \
         has no wipe entity in the layer"
    )]
    MissingToolchangePurge {
        /// Layer index (global) where the bare ToolChange was detected.
        layer_index: u32,
        /// Index of the ToolChange within `layer.tool_changes` (0-based).
        tool_change_index: u32,
    },

    /// G-code emission failed (e.g. invalid layer data, malformed feedrate
    /// config). Maps to `PostpassError::GCodeEmit { message }` at the
    /// runtime seam.
    #[error("gcode emit failed: {0}")]
    Emit(String),

    /// A resolved config value the emitter reads failed to parse.
    ///
    /// Emission is behaviour-gated on the resolved print order
    /// (`print_sequence`, packet 58): a malformed value is reported here
    /// instead of panicking or silently emitting layer-major geometry for a
    /// by-object print. Maps to `PostpassError::GCodeEmit { message }` at the
    /// runtime seam.
    #[error("gcode emit config error: {0}")]
    Config(String),

    /// G-code serialization failed (e.g. unsupported command, writer error).
    /// Maps to `PostpassError::GCodeSerialization { message }` at the
    /// runtime seam.
    #[error("gcode serialization failed: {0}")]
    Serialization(String),

    /// A tool/extruder index in `filament_per_tool` exceeded the plausible
    /// maximum (likely a corrupted or garbage `region_id` propagated through
    /// the pipeline). Allocating `vec![0.0f32; tool + 1]` would require
    /// multi-gigabyte memory; this error is the emitter-side safety net that
    /// rejects the request before touching the allocator.
    #[error(
        "tool index {tool} exceeds maximum plausible extruder count {max}; \
         rejecting to prevent multi-GB allocation"
    )]
    ToolIndexOutOfRange {
        /// The out-of-range tool index that was encountered.
        tool: u32,
        /// The inclusive upper bound that was violated.
        max: u32,
    },

    /// A duplicate `entity_id` within one layer. The side-data lookups in
    /// `emit_instance` (`speed_profiles_by_entity`, travel moves) key on
    /// `entity_id`, so a duplicate would silently alias one entity's profile
    /// onto another; this error is the boundary that rejects the layer
    /// instead of emitting aliased side data. Maps to
    /// `PostpassError::GCodeEmit { message }` at the runtime seam like its
    /// neighbours.
    #[error(
        "duplicate entity_id {entity_id} in layer {layer_index}; \
         entity_ids must be unique per layer"
    )]
    DuplicateEntityId {
        /// Global layer index (`LayerCollectionIR::global_layer_index`) whose
        /// entities collided.
        layer_index: u32,
        /// The duplicated entity id.
        entity_id: u64,
    },
}
