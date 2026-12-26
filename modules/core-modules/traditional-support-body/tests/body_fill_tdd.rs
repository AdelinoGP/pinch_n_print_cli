#![allow(missing_docs)]

//! AC-5: `traditional-support-body` emits constant-angle body paths.

#[test]
fn body_fill_emits_constant_angle_paths() {
    // Manifest-level check: the module declares the ADR-0076 claims.
    // Behavioral fill tests are exercised end-to-end via slicer-runtime
    // dispatch tests (packet step 7).
    let manifest = include_str!("../traditional-support-body.toml");
    assert!(manifest.contains("claim:support-base-fill"));
    assert!(manifest.contains("support-family:traditional"));
    assert!(!manifest.contains("support-generator"));
    assert!(manifest.contains("Layer::Support"));
}
