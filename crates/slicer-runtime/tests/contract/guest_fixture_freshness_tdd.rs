//! TDD tests for guest artifact reproducibility.
//!
//! The roster is every guest `cargo xtask build-guests --list` discovers
//! (core modules and test guests). These tests verify that:
//! - Every discovered guest's component artifact exists on disk
//! - Every discovered guest's component is a valid WASM component (compiles with wasmtime)
//! - `cargo xtask build-guests --check` reports every guest fresh (exit code 0)
//!
//! Stale-artifact detection (a source or manifest file newer than its artifact)
//! is owned by `xtask_check_mode_reports_freshness`: its code-input fingerprint
//! replaces the former mtime comparison, and `cargo xtask test` runs the same
//! gate in its preflight. Regenerate any stale guest with
//! `cargo xtask build-guests`.

use std::path::{Path, PathBuf};

/// One guest as `cargo xtask build-guests --list` discovers it.
struct Guest {
    crate_name: String,
    manifest: PathBuf,
    artifact: PathBuf,
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// The `xtask` executable `cargo xtask test` builds before this binary.
/// Located beside the test binary's deps directory, respecting Cargo's target
/// directory and debug/release profile rather than pinning `target/debug`.
fn xtask() -> std::process::Command {
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe.parent().unwrap().parent().unwrap();
    let mut command = std::process::Command::new(
        profile_dir.join(format!("xtask{}", std::env::consts::EXE_SUFFIX)),
    );
    command.current_dir(workspace_root());
    command
}

/// The roster is the freshness gate's own guest discovery
/// (`discover_guests` in `xtask/src/build_guests.rs`), not a hand-maintained
/// list: every core-module guest and every test guest it would build.
fn guests() -> Vec<Guest> {
    let output = xtask()
        .args(["build-guests", "--list"])
        .output()
        .unwrap_or_else(|err| {
            panic!("cannot run xtask build-guests --list: {err}; run cargo xtask test")
        });
    assert_eq!(
        output.status.code(),
        Some(0),
        "xtask build-guests --list failed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let root = workspace_root();
    let guests: Vec<Guest> = String::from_utf8(output.stdout)
        .expect("utf-8 guest list")
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 3, "malformed --list row: {line:?}");
            Guest {
                crate_name: fields[0].to_string(),
                manifest: root.join(fields[1]),
                artifact: root.join(fields[2]),
            }
        })
        .collect();
    // Both trees must be discovered; an empty or one-sided list would make
    // every loop below vacuous.
    for tree in [
        "modules/core-modules/",
        "crates/slicer-wasm-host/test-guests/",
    ] {
        assert!(
            guests.iter().any(|guest| guest
                .manifest
                .strip_prefix(&root)
                .is_ok_and(|rel| rel.to_string_lossy().replace('\\', "/").starts_with(tree))),
            "xtask build-guests --list discovered no guest under {tree}"
        );
    }
    guests
}

// KEEP-review (runtime-emission-dispatch-accounting): missing-artifact detection — every discovered guest's component artifact must exist and be non-trivial
#[test]
fn all_guest_component_files_exist() {
    for guest in guests() {
        let Guest {
            crate_name,
            manifest,
            artifact,
        } = &guest;
        assert!(
            artifact.exists(),
            "Missing guest component for {crate_name}: {}. Run: cargo xtask build-guests",
            artifact.display()
        );

        // Verify it's not empty
        let meta = std::fs::metadata(artifact).unwrap();
        assert!(
            meta.len() > 100,
            "Guest component {} is suspiciously small ({} bytes)",
            artifact.display(),
            meta.len()
        );

        // Verify the source the artifact is built from exists
        let src = manifest.parent().unwrap().join("src").join("lib.rs");
        assert!(
            src.exists(),
            "Missing source for {crate_name}: expected {}",
            src.display()
        );
    }
}

// KEEP-review (runtime-emission-dispatch-accounting): component compile validity across every discovered guest — a stale or corrupt artifact fails wasmtime component compilation
#[test]
fn guest_components_are_valid_wasm_components() {
    // Engine is shared (cheap) but `compile_component` stays raw — this test
    // is the canonical compile-freshness check for every guest. Routing it
    // through `wasm_cache::compiled_guest` would mean a cache hit no longer
    // exercises a real compile, masking future regressions.
    let engine = crate::common::wasm_cache::shared_engine();

    for guest in guests() {
        let bytes = std::fs::read(&guest.artifact)
            .unwrap_or_else(|err| panic!("read {}: {err}", guest.artifact.display()));
        let result = engine.compile_component(&bytes);
        assert!(
            result.is_ok(),
            "Guest {} ({}) failed to compile as a WASM component: {:?}",
            guest.crate_name,
            guest.artifact.display(),
            result.err()
        );
    }
}

#[test]
fn xtask_check_mode_reports_freshness() {
    let output = xtask()
        .arg("build-guests")
        .arg("--check")
        .output()
        .unwrap_or_else(|err| {
            panic!("cannot run xtask build-guests --check: {err}; run cargo xtask test")
        });

    // EXIT_FRESH is 0; stale (1) and infrastructure failure (3) must not pass.
    assert_eq!(
        output.status.code(),
        Some(0),
        "xtask build-guests --check must confirm fresh artifacts; stdout: {}; stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
