//! Packet 60: `module.priority` validation and soft-order manifest parsing.
//!
//! Covers AC-8(e) (core priority at/above the floor and community priority
//! below it are both rejected at manifest load) and the `after` / `before` /
//! `priority` parse path onto `LoadedModule`.

#![allow(missing_docs)]

use std::fs;
use std::path::Path;

use slicer_scheduler::{load_module_from_paths, LoadErrorKind};
use tempfile::TempDir;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/region_split_manifests"
);

fn stage_fixture(name: &str) -> (TempDir, std::path::PathBuf) {
    let source = Path::new(FIXTURES).join(name);
    let tmp = tempfile::Builder::new()
        .prefix(&format!("p60-manifest-{}-", name.trim_end_matches(".toml")))
        .tempdir()
        .expect("create temp dir for fixture");

    let stem = name.trim_end_matches(".toml");
    let manifest_path = tmp.path().join(format!("{stem}.toml"));
    let wasm_path = tmp.path().join(format!("{stem}.wasm"));

    fs::copy(&source, &manifest_path).expect("copy fixture TOML");
    fs::write(&wasm_path, b"placeholder wasm").expect("write dummy wasm");

    (tmp, manifest_path)
}

/// AC-8(e): a `com.core.*` module with `priority >= 1000` is rejected.
#[test]
fn core_priority_at_or_above_floor_is_rejected() {
    let (_tmp, manifest) = stage_fixture("core_priority_out_of_range.toml");
    let wasm = manifest.with_extension("wasm");

    let err = load_module_from_paths(&manifest, &wasm)
        .expect_err("core priority >= floor must be rejected");
    assert!(
        matches!(err.kind, LoadErrorKind::CorePriorityOutOfRange { .. }),
        "expected CorePriorityOutOfRange, got {:?}",
        err.kind
    );
}

/// AC-8(e): a community module with `priority < 1000` is rejected.
#[test]
fn community_priority_below_floor_is_rejected() {
    let (_tmp, manifest) = stage_fixture("community_priority_out_of_range.toml");
    let wasm = manifest.with_extension("wasm");

    let err = load_module_from_paths(&manifest, &wasm)
        .expect_err("community priority below floor must be rejected");
    assert!(
        matches!(err.kind, LoadErrorKind::CommunityPriorityOutOfRange { .. }),
        "expected CommunityPriorityOutOfRange, got {:?}",
        err.kind
    );
}

/// Valid soft-order declarations and a community priority parse onto the
/// `LoadedModule` instead of being rejected.
#[test]
fn soft_ordering_fields_parse_onto_loaded_module() {
    let (_tmp, manifest) = stage_fixture("soft_ordering_valid.toml");
    let wasm = manifest.with_extension("wasm");

    let module =
        load_module_from_paths(&manifest, &wasm).expect("valid soft-order fixture should load");

    assert_eq!(module.priority(), 1500);
    assert_eq!(
        module.after(),
        &[String::from("com.test.soft-ordering-peer")]
    );
    assert_eq!(
        module.before(),
        &[String::from("com.test.soft-ordering-later")]
    );
}
