#![allow(missing_docs)]

//! AC-7: `support-linker` manifest and claim checks.

#[test]
fn support_linker_manifest_declares_postprocess_stage_and_claim() {
    let manifest = include_str!("../support-linker.toml");
    assert!(manifest.contains("Layer::SupportPostProcess"));
    assert!(manifest.contains("claim:support-link"));
    assert!(manifest.contains("SupportIR"));
    assert!(manifest.contains("SupportPlanIR"));
}
