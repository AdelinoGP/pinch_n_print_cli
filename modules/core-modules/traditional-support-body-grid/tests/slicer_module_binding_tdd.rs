//! Packet `orca-feature-gaps_53` AC-1: binding surface and manifest ingest
//! guard for `traditional-support-body-grid`.

#![allow(missing_docs)]

use std::collections::BTreeSet;

use slicer_scheduler::{
    load_modules_from_roots_with_integrated, IntegratedModuleRegistration, ModuleProvenance,
};
use traditional_support_body_grid::GridSupportBody;

const MODULE_ID: &str = "com.core.traditional-support-body-grid";

#[test]
fn binding_surface_matches_manifest() {
    assert_eq!(
        GridSupportBody::__slicer_tier_id(),
        slicer_schema::TIER_LAYER
    );
    assert_eq!(GridSupportBody::__slicer_trait_name(), "LayerModule");
    assert_eq!(GridSupportBody::__slicer_stage_name(), "Layer::Support");
    assert_eq!(GridSupportBody::__slicer_stage_export_name(), "run");
    assert_eq!(
        GridSupportBody::__slicer_module_schema().stage_export,
        "slicer:layer-support/support@2.0.0#run"
    );
    let exports = GridSupportBody::__slicer_wit_exports();
    assert!(exports.contains(&"slicer:layer-support/support@2.0.0#run"));
}

/// AC-1: the manifest ingests through `load_modules_from_roots_with_integrated`
/// as `com.core.traditional-support-body-grid` with the holder claims and
/// IR-access surface, and no `support-generator` claim.
#[test]
fn manifest_ingests_as_integrated_holder() {
    let registration = IntegratedModuleRegistration {
        manifest_toml: include_str!("../traditional-support-body-grid.toml"),
        origin_label: "integrated://traditional-support-body-grid",
    };
    let report = load_modules_from_roots_with_integrated(&[], &[registration])
        .expect("manifest must ingest");
    let module = report
        .modules
        .iter()
        .find(|module| module.id() == MODULE_ID)
        .expect("manifest must ingest as com.core.traditional-support-body-grid");

    assert_eq!(module.provenance(), ModuleProvenance::Integrated);
    assert_eq!(module.stage(), "Layer::Support");
    let claims: BTreeSet<&str> = module.claims().iter().map(String::as_str).collect();
    assert!(claims.contains("support-family:traditional"));
    assert!(claims.contains("claim:support-base-fill"));
    assert!(!claims.contains("support-generator"));
    let reads: BTreeSet<&str> = module.ir_reads().iter().map(String::as_str).collect();
    assert_eq!(
        reads,
        BTreeSet::from([
            "PaintRegionIR",
            "SliceIR",
            "SupportPlanIR",
            "SurfaceClassificationIR",
        ])
    );
    assert_eq!(module.ir_writes(), &["SupportIR".to_string()]);
}
