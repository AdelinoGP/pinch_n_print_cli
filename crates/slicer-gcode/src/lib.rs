//! `slicer-gcode` — G-code emission and serialization extracted from
//! `slicer-runtime` (packet 86).
//!
//! This crate hosts the pure-IR transformations that convert
//! `LayerCollectionIR` to `GCodeIR` and `GCodeIR` to G-code text. It carries
//! no dependency on `wasmtime`, the WIT host, the scheduler, or the runtime
//! blackboard — the seam confirmed in Step 1.

mod arc_fitter;
pub mod compat;
pub mod emit;
pub mod error;
pub mod estimator;
pub mod flow_ratios;
pub mod m73;
pub mod ooze;
pub mod roles;
mod scarf;
pub mod serialize;
pub mod spiral_vase;
pub mod thumbnail;
pub mod thumbnail_btt;
pub mod thumbnail_colpic;

pub use compat::CompatProfile;
pub use compat::ORCA_CONFIG_REJECTED_KEYS;
pub use emit::{
    partition_instance_rows, reconcile_finalization_travel, take_last_emit_estimate,
    CachedEmitEstimate, DefaultGCodeEmitter, GCodeEmitter,
};
pub use error::{GCodeEmitError, PRINTER_TIMING_NEGATIVE};
pub use estimator::{estimate_print, EstimatorLimits, PrintEstimate};
pub use m73::{
    filament_stats_comment_block, filament_stats_comment_block_with_time_cost, inject_m73,
};
pub use roles::CustomRoleDefinition;
pub use scarf::effective_wipe_speed_mm_s;
pub use serialize::{
    config_block_alias_rows, config_block_padding_rows, format_coord, format_xyz,
    orca_config_key_is_loadable, resolved_config_to_map, tolerance_for_role,
    DefaultGCodeSerializer, GCodeSerializer, ThumbnailAwareSerializer,
    CONFIG_BLOCK_ACCEPTED_TARGET,
};
pub use thumbnail::{
    decode_base64, encode_base64, parse_thumbnails_key, render_thumbnail_entries,
    serialize_thumbnail_block, RenderedThumbnail, ThumbnailBody, ThumbnailError, ThumbnailFormat,
    ThumbnailSpec,
};
pub use thumbnail_btt::encode_btt_tft;
pub use thumbnail_colpic::{encode_colpic, encode_colpic_with_capped_dims};
/// G-code flavor dialect layer ported from OrcaSlicer's `GCodeWriter.cpp`.
pub mod flavor;
pub use flavor::GcodeFlavor;

// Crate-root test so the full path equals the bare name, satisfying the
// packet AC-8 verbatim `cargo test ... --exact` invocation (a test inside
// `mod emit` would carry the `emit::` prefix and never match `--exact`).
#[cfg(all(test, feature = "orca-compat"))]
#[test]
fn base_interface_role_maps_to_support_interface_marker() {
    assert_eq!(
        emit::orca_type_label(&slicer_ir::ExtrusionRole::SupportBaseInterface),
        ";TYPE:Support interface"
    );
    assert_eq!(
        slicer_ir::ExtrusionRole::SupportBaseInterface.default_priority(),
        5250
    );
}
