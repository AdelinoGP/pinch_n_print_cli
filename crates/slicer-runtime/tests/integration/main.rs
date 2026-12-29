// crates/slicer-runtime/tests/integration/main.rs
//
// Aggregator for integration-scope tests. One Cargo integration-test binary for the whole bucket;
// each test file below is mounted as a submodule. See the migration plan for the taxonomy.

#![allow(missing_docs)]

#[path = "../common/mod.rs"]
mod common;

mod adapt_slice_regions_completeness_tdd;
mod anchored_event_accounting;
mod anchored_event_ordering;
mod anchored_parallel_determinism;
mod anchored_z_span_validation;
mod anchored_z_validation;
mod automatic_value_expansion_tdd;
mod bed_exclusion_abort_tdd;
mod bed_temperature_selection_tdd;
mod by_object_tool_keys_tdd;
mod internal_bridge_angle_alignment_tdd;
mod sidecar_integer_config_spelling_tdd;
mod slice_run_error_tdd;
mod spiral_vase_modes_tdd;
mod structured_support_identity;
mod support_disabled_no_output;
mod support_eligibility_signal_tdd;
mod support_family_closure;
mod support_family_routing;

#[test]
fn support_disabled_no_output() {
    support_disabled_no_output::support_disabled_no_output();
}

#[test]
fn fixture_invariants() {
    support_family_closure::fixture_invariants().expect("SupportTest fixture invariants must hold");
}

#[test]
fn family_reaches_region_routing() {
    support_family_closure::family_reaches_region_routing()
        .expect("selected support family must reach region routing");
}

#[test]
fn invalid_geometry_fails() {
    support_family_closure::invalid_geometry_fails()
        .expect("invalid support geometry must be rejected");
}

#[test]
fn matched_height_evidence() {
    support_family_closure::matched_height_evidence().unwrap();
}

#[test]
fn differential_evidence() {
    support_family_closure::differential_evidence().unwrap();
}

#[test]
fn final_gcode_roles() {
    support_family_closure::final_gcode_roles().unwrap();
}

#[test]
fn interface_band_counts_match_canonical_structure() {
    support_family_closure::interface_band_counts_match_canonical_structure().unwrap();
}

#[test]
fn supersedes_packet_213_and_task_329() {
    support_family_closure::supersedes_packet_213_and_task_329().unwrap();
}

#[test]
fn task_163b_disposition() {
    support_family_closure::task_163b_disposition().unwrap();
}

#[test]
fn anchored_event_ordering() {
    anchored_event_ordering::anchored_event_ordering();
}
#[test]
fn anchored_event_accounting() {
    anchored_event_accounting::anchored_event_accounting();
}
#[test]
fn anchored_parallel_determinism() {
    anchored_parallel_determinism::anchored_parallel_determinism();
}
#[test]
fn anchored_z_validation() {
    anchored_z_validation::anchored_z_validation();
}
#[test]
fn anchored_entity_planar_z_mismatch() {
    anchored_z_validation::anchored_entity_planar_z_mismatch();
}
#[test]
fn anchored_z_span_validation() {
    anchored_z_span_validation::anchored_z_span_validation();
}
#[test]
fn rejects_out_of_range_point() {
    anchored_z_span_validation::rejects_out_of_range_point();
}
mod arachne_seam_paint_bias_tdd;
#[test]
fn structured_support_identity() {
    structured_support_identity::structured_support_identity();
}
mod arachne_wall_width_follows_config_tdd;
mod classic_min_width_top_surface_tdd;
mod classic_overhang_reverse_tdd;
mod classic_wall_width_resolution_tdd;
mod core_module_components_tdd;
mod core_module_macro_adoption_tdd;
mod extra_bridge_layer_emission_semantics;
mod extra_perimeters_config_tdd;
mod extra_perimeters_on_overhangs_tdd;
mod full_coverage_external_override_tdd;
mod gap_fill_emission_tdd;
mod gcode_flavor_config_block_tdd;
mod gcode_header_thumbnail_config_blocks_tdd;
mod gcode_part_cooling_emission_tdd;
mod gcode_skirt_brim_emission_tdd;
mod gcode_wall_closure_tdd;
mod host_bridge_roundtrip_tdd;
mod hybrid_pilot_external_override_tdd;
mod infill_partition_e2e_tdd;
mod infill_partitioned_input_tdd;
mod layer_range_scope_tdd;
mod live_module_loading_tdd;
mod machine_start_end_gcode_emission_tdd;
mod manifest_default_reconcile_tdd;
mod medial_axis_failure_observable_tdd;
mod mmu_per_color_fragmentation_tdd;
mod multi_infill_holder_dispatch_tdd;
mod narrow_island_smaller_perimeter_tdd;
mod no_linker_module_degraded_raw_output_tdd;
mod nonplanar_shell_emission_tdd;
mod offgrid_rows_tdd;
mod ooze_prevention_end_to_end_tdd;
mod organic_tree_e2e_tdd;
mod outer_inner_width_and_spacing_tdd;
mod overhang_classifier_refactor_regression_tdd;
mod overhang_pipeline_e2e_tdd;
mod painted_seam_enforcer_blocker_tdd;
mod per_object_config_override_tdd;
mod perimeter_acceptance;
mod perimeter_edge_cases;
mod perimeter_parity;
mod perimeter_postprocess_preserve_tdd;
mod perimeter_spatial_capture;
mod pipeline_tdd;
mod pnp_cli_freshness_tdd;
mod precise_outer_wall_tdd;
mod prepass_diagnostic_roundtrip_tdd;
mod progress_events_tdd;
mod raft_band;
mod raft_geometry;
mod region_map_cap_overflow_tdd;
mod region_mapping_paint_semantic_tdd;
mod region_mapping_tdd;
mod region_partition_tdd;
mod region_split_dispatch_filter;
mod run_pipeline_with_instrumentation_tdd;
mod runtime_wiring_tdd;
mod scope_resolution_module_tdd;
mod support_agg_rasterizer_tdd;
mod support_geometry_config_normalization_tdd;
mod support_invariants_wedge_tdd;
mod thin_wall_emission_tdd;
mod threemf_paint_drop_on_modifier_tdd;
mod threemf_transform_tdd;
mod traditional_support_family;
mod travel_path_injection_tdd;
mod tree_support_family;
mod two_tier_tool_identity_run_path_tdd;
mod wasm_instance_pool_tdd;

#[test]
fn support_never_intersects_model_at_exact_z() {
    support_family_closure::support_never_intersects_model_at_exact_z().unwrap();
}

#[test]
fn independent_support_layer_height_emits_support_row_off_object_grid() {
    support_family_closure::independent_support_layer_height_emits_support_row_off_object_grid()
        .unwrap();
}

#[test]
fn coarse_support_pitch_emits_free_floating_extruding_rows() {
    support_family_closure::coarse_support_pitch_emits_free_floating_extruding_rows().unwrap();
}

#[test]
fn disabled_coarse_pitch_reproduces_baseline_z_sequence() {
    support_family_closure::disabled_coarse_pitch_reproduces_baseline_z_sequence().unwrap();
}

#[test]
fn disabled_independent_support_layer_height_reproduces_baseline_z_sequence() {
    support_family_closure::disabled_independent_support_layer_height_reproduces_baseline_z_sequence()
        .unwrap();
}

#[test]
fn support_disabled_emits_no_support_rows_even_with_independent_height() {
    support_family_closure::support_disabled_emits_no_support_rows_even_with_independent_height()
        .unwrap();
}

#[test]
fn accepted_demands_terminate_on_plate_or_model() {
    support_family_closure::accepted_demands_terminate_on_plate_or_model().unwrap();
}

#[test]
fn interface_is_topmost_and_carved_out() {
    support_family_closure::interface_is_topmost_and_carved_out().unwrap();
}

#[test]
fn no_overhang_mesh_produces_zero_support() {
    support_family_closure::no_overhang_mesh_produces_zero_support().unwrap();
}

#[test]
fn overlap_is_inconclusive_and_never_keep() {
    perimeter_acceptance::overlap_is_inconclusive_and_never_keep();
}
