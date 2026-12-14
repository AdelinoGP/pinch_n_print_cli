//! TDD test for AC-6 / AC-N2 (Packet 83, Step 2).
//!
//! Asserts that `export_for_stage_id` is total over `STAGES` (every known
//! stage id maps to its `wit_export`) and correctly rejects unknown ids.

#![allow(missing_docs)]

#[test]
fn export_for_stage_id_is_total_over_stages_and_rejects_unknown() {
    // AC-N2 part 1: must return Some(wit_export) for every WIT-backed entry in STAGES.
    for stage in slicer_schema::STAGES {
        // The sole host-built-in stage (packet 97) has no WIT export;
        // every lookup returns None for it. Skip it.
        if stage.stage_id == "PrePass::PaintSegmentation" {
            assert_eq!(
                slicer_schema::export_for_stage_id(stage.stage_id),
                None,
                "host-built-in stage {} should map to None",
                stage.stage_id,
            );
            continue;
        }
        assert_eq!(
            slicer_schema::export_for_stage_id(stage.stage_id),
            Some(stage.wit_export),
            "export_for_stage_id({:?}) returned wrong value",
            stage.stage_id,
        );
    }

    // AC-N2 part 2: unknown ids must return None.
    assert_eq!(
        slicer_schema::export_for_stage_id("NotAStage"),
        None,
        "expected None for unknown stage id \"NotAStage\""
    );
    assert_eq!(
        slicer_schema::export_for_stage_id(""),
        None,
        "expected None for empty stage id"
    );
}

#[test]
fn anchored_events_stage_is_fully_declared() {
    let stage_id = "Layer::AnchoredEvents";
    assert!(slicer_schema::stage_by_id(stage_id).is_some());
    assert_eq!(
        slicer_schema::wit_world_for_stage_id(stage_id),
        Some("anchored-events-module")
    );
    assert_eq!(
        slicer_schema::interface_for_stage_id(stage_id),
        Some("anchored-events")
    );
    assert_eq!(
        slicer_schema::package_for_stage_id(stage_id),
        Some("slicer:layer-anchored-events@1.0.0")
    );
    assert!(!slicer_schema::qualified_export_for_stage_id(stage_id)
        .expect("anchored-events export must be declared")
        .is_empty());
}

/// Packet 60, AC-1 (schema leg): both slice-mutator stage ids are declared,
/// resolve to the one shared package / interface / world / qualified export,
/// and keep distinct, unambiguous SDK methods.
#[test]
fn prepass_slice_mutator_stages_share_one_package_and_export() {
    const PACKAGE: &str = "slicer:prepass-slice-postprocess@1.0.0";
    const EXPORT: &str = "slicer:prepass-slice-postprocess/slice-postprocess@1.0.0#run";
    for (stage_id, method) in [
        ("PrePass::SliceTransform", "run_slice_transform"),
        ("PrePass::SlicePostProcess", "run_prepass_slice_postprocess"),
    ] {
        assert!(
            slicer_schema::VALID_STAGES.contains(&stage_id),
            "{stage_id} must be in VALID_STAGES"
        );
        let spec = slicer_schema::stage_by_id(stage_id)
            .unwrap_or_else(|| panic!("{stage_id} must have a STAGES row"));
        assert_eq!(spec.method, method, "{stage_id}: method");
        assert_eq!(
            spec.tier_id,
            slicer_schema::TIER_PREPASS,
            "{stage_id}: tier"
        );
        assert_eq!(spec.trait_name, "PrepassModule", "{stage_id}: trait");
        assert_eq!(
            slicer_schema::package_for_stage_id(stage_id),
            Some(PACKAGE),
            "{stage_id}: package"
        );
        assert_eq!(
            slicer_schema::interface_for_stage_id(stage_id),
            Some("slice-postprocess"),
            "{stage_id}: interface"
        );
        assert_eq!(
            slicer_schema::wit_world_for_stage_id(stage_id),
            Some("slice-postprocess-module"),
            "{stage_id}: world"
        );
        assert_eq!(
            slicer_schema::qualified_export_for_stage_id(stage_id).as_deref(),
            Some(EXPORT),
            "{stage_id}: qualified export"
        );
        assert_eq!(
            slicer_schema::stage_by_method(method).map(|s| s.stage_id),
            Some(stage_id),
            "{method} must resolve to {stage_id} only"
        );
    }
    // The retired per-layer method no longer resolves to any stage; the two
    // whole-print stages use their own distinct method names above.
    assert!(
        slicer_schema::stage_by_method("run_slice_postprocess").is_none(),
        "the retired Layer::SlicePostProcess method must not resolve"
    );
}
