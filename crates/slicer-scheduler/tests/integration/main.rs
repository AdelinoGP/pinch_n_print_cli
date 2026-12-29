// crates/slicer-scheduler/tests/integration/main.rs
//
// Aggregator for integration-scope tests of the slicer-scheduler crate.
// Wasmtime-free; no slicer-runtime or slicer-wasm-host dependencies.

#![allow(missing_docs)]

mod capability_derived_anchor_closure;
mod claim_holder_validation_tdd;

#[test]
fn capability_derived_anchor_closure() {
    capability_derived_anchor_closure::capability_derived_anchor_closure();
}
mod config_bounds_enforcement_tdd;
mod config_resolution_paint_semantic_tdd;
mod config_resolution_tdd;
mod dag_cli_integration;
mod fuzzy_skin_generator_selection_tdd;
mod integrated_tier_tdd;
mod manifest_ingestion_tdd;
mod manifest_skip_tdd;
mod manifest_unknown_stage_tdd;
mod spiral_vase_modes_tdd;
mod support_family_pairing_rejected;
mod support_family_selection;
mod support_interface_fill_holders_coexist;

#[test]
fn support_family_selection() {
    support_family_selection::support_family_selection();
}

#[test]
fn support_family_candidates_are_retained() {
    support_family_selection::support_family_candidates_are_retained();
}

#[test]
fn support_family_selection_two_planners_coexist() {
    support_family_selection::support_family_selection_two_planners_coexist();
}

#[test]
fn support_family_pairing_rejected() {
    support_family_pairing_rejected::support_family_pairing_rejected();
}
