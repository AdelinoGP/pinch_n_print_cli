//! Regression guard: the `#[slicer_module]`-emitted binding surface for
//! traditional-support-interface-grid matches its manifest's declared layer
//! world/stage.

#![allow(missing_docs)]

use traditional_support_interface_grid::TraditionalSupportInterfaceGrid;

#[test]
fn binding_surface_matches_manifest() {
    assert_eq!(
        TraditionalSupportInterfaceGrid::__slicer_tier_id(),
        slicer_schema::TIER_LAYER
    );
    assert_eq!(
        TraditionalSupportInterfaceGrid::__slicer_trait_name(),
        "LayerModule"
    );
    assert_eq!(
        TraditionalSupportInterfaceGrid::__slicer_stage_name(),
        "Layer::Support"
    );
    assert_eq!(
        TraditionalSupportInterfaceGrid::__slicer_stage_export_name(),
        "run"
    );
    assert_eq!(
        TraditionalSupportInterfaceGrid::__slicer_module_schema().stage_export,
        "slicer:layer-support/support@2.0.0#run"
    );
    let exports = TraditionalSupportInterfaceGrid::__slicer_wit_exports();
    assert!(exports.contains(&"slicer:layer-support/support@2.0.0#run"));
}
