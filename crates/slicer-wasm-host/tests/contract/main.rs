//! Aggregator for `slicer-wasm-host` contract-scope tests.
//! One Cargo integration-test binary; each test file below is a submodule.

#![allow(missing_docs)]

#[path = "../common/mod.rs"]
mod common;

mod anchored_events_both_legs_tdd;
mod authored_coloring_grant_and_strip_tdd;
mod custom_paint_guest_output_fatal_tdd;
mod effective_perimeter_origin_integration_tdd;
mod exact_z_support_query;
mod finalization_annotation_access_tdd;
mod finalization_annotation_relay_tdd;
mod finalization_region_chain_tdd;
mod finalization_role_round_trip_tdd;
mod host_services_tdd;
mod infill_holder_resolution_painted_region_tdd;
mod infill_postprocess_empty_commit_tdd;
mod infill_postprocess_view_identity_tdd;
mod layer_collection_builder_contract_tdd;
mod layer_height_transport_tdd;
mod lightning_dispatch_per_region_keying_tdd;
mod native_host_view_custom_paint_tdd;
// Historical filename retained; coverage now exercises prepared region queries.
mod lightning_infill_guest_calls_lightning_tree_segments_tdd;
mod order_lock_marshal_round_trip_tdd;
mod perimeter_infill_per_origin_route_tdd;
mod preparation_capability_pilot_tdd;
mod preparation_pilot_host;
#[cfg(feature = "preparation-test-fixtures")]
mod preparation_projection_driver;
#[cfg(feature = "preparation-test-fixtures")]
mod preparation_projection_tdd;
mod preparation_transport_driver;
mod preparation_transport_tdd;
mod prepass_layer_planning_v2_tdd;
mod prepass_output_builder_validation_tdd;
mod production_guest_smoke_tdd;
mod region_eligibility_tdd;
mod sdk_view_transport_parity_tdd;
mod seam_plan_harvest_custom_paint_value_tdd;
mod set_current_origin_routes_to_correct_bucket_tdd;
mod shared_selection_dispatch_tdd;
mod slice_region_view_contract_tdd;
mod source_identity_repair_tdd;
mod support_decline_contract;
mod support_exact_z_seeding_tdd;
mod support_identity_layer_dispatch_tdd;
mod support_plan_off_grid_view_tdd;
mod support_plan_structural_contract;
mod support_plan_validation;
mod surface_group_resolution_tdd;
mod typed_config_boundary_tdd;
mod variant_identity_accessors_tdd;
mod variant_identity_delivery_tdd;
mod view_seam_identity_tdd;
#[cfg(feature = "preparation-test-fixtures")]
mod whole_print_input_driver;
#[cfg(feature = "preparation-test-fixtures")]
mod whole_print_input_tdd;
mod wit_boundary_tdd;
mod z_envelope_contract_tdd;

#[test]
fn exact_z_support_query() {
    exact_z_support_query::exact_z_support_query();
}

#[test]
fn layer_planning_v2_accepts_matching_five_field_object_configs() {
    prepass_layer_planning_v2_tdd::layer_planning_v2_accepts_matching_five_field_object_configs();
}

#[test]
fn layer_planning_v2_adapter_carries_every_field_without_config_lookup() {
    prepass_layer_planning_v2_tdd::layer_planning_v2_adapter_carries_every_field_without_config_lookup();
}

#[test]
fn layer_planning_v2_rejects_mismatched_or_omitted_configs() {
    prepass_layer_planning_v2_tdd::layer_planning_v2_rejects_mismatched_or_omitted_configs();
}

#[test]
fn layer_zs_round_trip_through_wit_record() {
    prepass_layer_planning_v2_tdd::layer_zs_round_trip_through_wit_record();
}

#[test]
fn support_decline_contract() {
    support_decline_contract::support_decline_contract();
}

#[test]
fn support_plan_validation() {
    support_plan_validation::support_plan_validation();
}

#[test]
fn support_plan_structural_contract() {
    support_plan_structural_contract::support_plan_structural_contract();
}
