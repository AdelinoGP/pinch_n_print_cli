//! Integration tests for `pnp_cli dag` and `pnp_cli diagnose`.
//!
//! Drives the actual compiled `pnp_cli` binary via
//! `std::process::Command` against the project's `modules/core-modules/`
//! manifest set (no WASM compilation — `dag_cli` and `diagnose` stop at
//! `load_modules_from_roots`).
//!
//! See `docs/specs/agent-cli-debugging.md` §8.2.

use std::path::PathBuf;
use std::process::Command;

use pnp_cli_locator::pnp_cli_bin;
use serde_json::Value;

// The pnp_cli locator, its staleness scan, and the panic wording all live in
// the shared `pnp-cli-locator` crate now (ADR-0054); see
// `pnp_cli_locator::pnp_cli_bin`. It panics loudly when the binary is
// absent or older than `crates/*/src/**` - there is no release/debug fallback
// probe - and the panic names the remedy `cargo build -p pnp-cli`, because a
// narrow `cargo test -p slicer-scheduler` does not rebuild another package's
// binary.

/// Repo root, deliberately **not** canonicalized — do not replace this with the
/// shared `pnp_cli_locator::workspace_root`, which does canonicalize.
///
/// This value flows through [`core_modules_path`] into the `--module-dir`
/// argv of a spawned `pnp_cli`. On Windows `std::fs::canonicalize` returns a
/// `\\?\`-prefixed extended-length path, which child processes mishandle. The
/// equivalent locator in `crates/slicer-runtime/benches/gate_evidence.rs`
/// (`repo_root`) documents the same constraint.
fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/slicer-runtime has a parent")
        .parent()
        .expect("workspace root above crates/")
        .to_path_buf()
}

fn core_modules_path() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

fn run_dag(args: &[&str]) -> (Value, i32) {
    let core = core_modules_path();
    let mut cmd = Command::new(pnp_cli_bin());
    cmd.arg("dag");
    for a in args {
        cmd.arg(a);
    }
    cmd.arg("--module-dir")
        .arg(&core)
        .arg("--no-default-module-paths");
    let output = cmd.output().expect("spawn pnp_cli");
    let exit = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    if exit == 0 {
        let value: Value = serde_json::from_str(&stdout).unwrap_or_else(|e| {
            panic!(
                "dag stdout was not JSON (exit={exit}): {e}\nstdout:\n{stdout}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
        (value, exit)
    } else {
        (Value::Null, exit)
    }
}

#[test]
fn dag_stages_against_core_modules_returns_known_stages() {
    let (json, exit) = run_dag(&["stages"]);
    assert_eq!(exit, 0);
    let stages = json["stages"].as_array().expect("stages array");
    assert!(!stages.is_empty(), "core-modules should populate stages");

    // Literal tier pins read from the CLI JSON. Comparing against
    // `slicer_scheduler::stage_order::tier_of` would be self-referential:
    // `dag_cli::tier_of` delegates to it (docs/22 §2.1).
    for (id, expected_tier) in [
        ("Layer::Infill", "per_layer"),
        ("PrePass::LayerPlanning", "prepass"),
        ("PostPass::LayerFinalization", "postpass"),
    ] {
        let stage = stages
            .iter()
            .find(|s| s["id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("expected stage `{id}` in `dag stages` output"));
        assert_eq!(
            stage["tier"].as_str(),
            Some(expected_tier),
            "tier mismatch for stage {id}"
        );
    }

    // Closed set: the CLI reports no tier outside the three canonical phases.
    let known_tiers = ["prepass", "per_layer", "postpass"];
    for s in stages {
        let id = s["id"].as_str().expect("stage id string");
        let tier = s["tier"].as_str().expect("stage tier string");
        assert!(
            known_tiers.contains(&tier),
            "stage {id} reported unknown tier {tier:?}, expected one of {known_tiers:?}"
        );
    }
}

#[test]
fn dag_stages_with_empty_module_dir_surfaces_host_builtin_stages_only() {
    let tmp = std::env::temp_dir().join("dag_cli_empty_dir");
    let _ = std::fs::create_dir_all(&tmp);
    let output = Command::new(pnp_cli_bin())
        .arg("dag")
        .arg("stages")
        .arg("--module-dir")
        .arg(&tmp)
        .arg("--no-default-module-paths")
        .output()
        .expect("spawn");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: Value = serde_json::from_str(&stdout).expect("json");
    let stages = json["stages"].as_array().expect("stages array");
    let stage_ids: Vec<&str> = stages.iter().filter_map(|s| s["id"].as_str()).collect();
    // Packet 95 D1 + D8: `PrePass::PaintSegmentation` is intentionally omitted —
    // it runs as a host stage via `run_builtin_stage` (writing back into SliceIR
    // via `Blackboard::replace_slice_ir`) and does NOT register a distinct
    // `Producer` in `runtime_builtins()`, so `run_dag_stages` (which enumerates
    // stages owned by some Producer) does not surface it. See
    // `crates/slicer-runtime/tests/unit/builtin_producers_tdd.rs` which asserts
    // the 7-producer set excluding paint segmentation.
    for expected in [
        "PrePass::MeshAnalysis",
        "PrePass::RegionMapping",
        "PrePass::Slice",
        "PrePass::ShellClassification",
        "PrePass::SupportGeometry",
        "PostPass::GCodeEmit",
    ] {
        assert!(
            stage_ids.contains(&expected),
            "expected host built-in stage `{expected}` in stages with empty module dir; saw {stage_ids:?}",
        );
    }
}

#[test]
fn dag_stage_layer_infill_returns_serial_edges_with_flat_reasons() {
    let (json, exit) = run_dag(&["stage", "Layer::Infill"]);
    assert_eq!(exit, 0);
    assert_eq!(json["id"].as_str(), Some("Layer::Infill"));
    assert_eq!(json["tier"].as_str(), Some("per_layer"));
    let modules = json["modules"].as_array().expect("modules array");
    assert!(!modules.is_empty(), "Layer::Infill should have modules");
    // Measured on the real core-modules tree: raft-default writes SliceIR and
    // gyroid-infill reads it, so `serial_edges` is nonempty.
    let edges = json["serial_edges"].as_array().expect("serial_edges array");
    assert!(
        !edges.is_empty(),
        "Layer::Infill must report serial IR write/read edges; got none"
    );
    assert!(
        edges.iter().any(|e| {
            e["from"].as_str() == Some("com.core.raft-default")
                && e["to"].as_str() == Some("com.core.gyroid-infill")
                && e["reason"].as_str() == Some("ir_write_read: SliceIR")
        }),
        "expected serial edge com.core.raft-default -> com.core.gyroid-infill \
         with reason `ir_write_read: SliceIR`; got {edges:?}"
    );
    // Any present reason string must start with `ir_write_read: ` or equal
    // `explicit_requires`.
    for e in edges {
        let reason = e["reason"].as_str().unwrap();
        assert!(
            reason == "explicit_requires" || reason.starts_with("ir_write_read: "),
            "unexpected reason flattening: {reason}"
        );
    }
}

#[test]
fn dag_stage_unknown_id_exits_nonzero() {
    let core = core_modules_path();
    let output = Command::new(pnp_cli_bin())
        .arg("dag")
        .arg("stage")
        .arg("Layer::DoesNotExist")
        .arg("--module-dir")
        .arg(&core)
        .arg("--no-default-module-paths")
        .arg("--no-integrated-modules")
        .output()
        .expect("spawn");
    assert_eq!(
        output.status.code(),
        Some(1),
        "unknown dag stage must exit 1\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn dag_depends_for_known_module_returns_global_edges() {
    let (json, exit) = run_dag(&["depends", "com.core.gyroid-infill"]);
    assert_eq!(exit, 0);
    assert_eq!(json["module_id"].as_str(), Some("com.core.gyroid-infill"));
    // gyroid-infill writes InfillIR, which infill-linker reads. Measured on
    // the real core-modules tree as a downstream edge.
    let up = json["upstream"].as_array().unwrap();
    let down = json["downstream"].as_array().unwrap();
    assert!(
        down.iter()
            .any(|e| e["to"].as_str() == Some("com.core.infill-linker")),
        "expected a downstream edge to com.core.infill-linker; downstream: {down:?}"
    );
    for e in up.iter().chain(down.iter()) {
        assert!(e["from"].is_string());
        assert!(e["from_stage"].is_string());
        assert!(e["to"].is_string());
        assert!(e["to_stage"].is_string());
        assert!(e["reason"].is_string());
    }
}

#[test]
fn dag_depends_unknown_module_exits_nonzero() {
    let core = core_modules_path();
    let output = Command::new(pnp_cli_bin())
        .arg("dag")
        .arg("depends")
        .arg("com.example.does-not-exist")
        .arg("--module-dir")
        .arg(&core)
        .arg("--no-default-module-paths")
        .arg("--no-integrated-modules")
        .output()
        .expect("spawn");
    assert_eq!(
        output.status.code(),
        Some(1),
        "unknown dag depends module must exit 1\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn dag_claims_returns_interchangeable_for_multi_holder_claims() {
    let (json, exit) = run_dag(&["claims"]);
    assert_eq!(exit, 0);
    let claims = json["claims"].as_array().expect("claims array");
    assert!(!claims.is_empty(), "core-modules has declared claims");
    // claim:sparse-fill is held by crosshatch, gyroid, lateral-lattice,
    // lateral-honeycomb, lightning, locked-zag, and rectilinear infill
    // modules — must be reported interchangeable.
    let sparse = claims
        .iter()
        .find(|c| c["id"].as_str() == Some("claim:sparse-fill"))
        .expect("claim:sparse-fill present");
    assert_eq!(sparse["interchangeable"].as_bool(), Some(true));
    // Measured on the real core-modules tree; the default `pnp-cli` build
    // registers no integrated modules, so this set is exact.
    let mut holder_ids: Vec<&str> = sparse["holders"]
        .as_array()
        .expect("holders array")
        .iter()
        .map(|h| h.as_str().expect("holder id string"))
        .collect();
    holder_ids.sort_unstable();
    assert_eq!(
        holder_ids,
        vec![
            "com.core.crosshatch-infill",
            "com.core.gyroid-infill",
            "com.core.lateral-honeycomb-infill",
            "com.core.lateral-lattice-infill",
            "com.core.lightning-infill",
            "com.core.locked-zag-infill",
            "com.core.rectilinear-infill",
        ],
        "claim:sparse-fill holders must be exactly the measured seven modules"
    );
}

#[test]
fn diagnose_clean_core_modules_returns_pass_true_exit_zero() {
    let core = core_modules_path();
    let output = Command::new(pnp_cli_bin())
        .arg("module")
        .arg("diagnose")
        .arg("--module-dir")
        .arg(&core)
        .arg("--no-default-module-paths")
        .arg("--no-integrated-modules")
        .output()
        .expect("spawn");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: Value = serde_json::from_str(&stdout).expect("json");
    assert_eq!(json["pass"].as_bool(), Some(true));
    assert!(json["modules_loaded"].as_u64().unwrap() > 0);
    assert!(json["stages"].as_u64().unwrap() > 0);
    assert_eq!(json["diagnostics"].as_array().unwrap().len(), 0);
}

#[test]
fn diagnose_malformed_manifest_is_skipped_with_error_diagnostic_exits_one() {
    // Packet 09 step 2: a malformed manifest *file* inside an
    // otherwise-readable module root no longer reaches the loader's hard Err
    // path — TomlParse is not one of the three ADR-mandated fatal kinds, so
    // the disk loop records an Error diagnostic plus a skipped row and keeps
    // scanning. `module diagnose` therefore exits 1 (Error-level diagnostic
    // present), not 2 (loader itself failed); exit 2 now requires one of the
    // ADR-fatal kinds or an integrated-registration failure.
    let tmp = std::env::temp_dir().join("dag_cli_unreadable");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // Drop a malformed TOML and a same-stem .wasm so the discovery loop
    // ingests it and the scan records a TomlParse diagnostic for it.
    std::fs::write(tmp.join("bad.toml"), "this is not valid toml = [").unwrap();
    std::fs::write(tmp.join("bad.wasm"), &[0u8; 4]).unwrap();

    let output = Command::new(pnp_cli_bin())
        .arg("module")
        .arg("diagnose")
        .arg("--module-dir")
        .arg(&tmp)
        .arg("--no-default-module-paths")
        .arg("--no-integrated-modules")
        .output()
        .expect("spawn");
    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit 1 (diagnosed skip) for a malformed manifest file\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: Value = serde_json::from_str(&stdout).expect("json");
    assert_eq!(json["pass"].as_bool(), Some(false));
    assert_eq!(json["modules_loaded"].as_u64(), Some(0));
    let diagnostics = json["diagnostics"].as_array().unwrap();
    assert_eq!(
        diagnostics.len(),
        1,
        "expected exactly one diagnostic for the malformed manifest: {diagnostics:?}"
    );
    assert_eq!(diagnostics[0]["level"].as_str(), Some("error"));
    assert!(
        diagnostics[0]["file"]
            .as_str()
            .unwrap_or("")
            .contains("bad.toml"),
        "the diagnostic must name the malformed manifest: {diagnostics:?}"
    );
    assert!(
        diagnostics[0]["message"]
            .as_str()
            .unwrap_or("")
            .contains("failed to parse TOML"),
        "the diagnostic must carry the TomlParse reason: {diagnostics:?}"
    );
}

#[test]
fn diagnose_nonexistent_module_dir_exits_one() {
    // A --module-dir root that doesn't exist on disk at all is no longer a
    // hard LoadError: load_modules_from_roots downgrades an unreadable root
    // to an error-level diagnostic and keeps scanning (empty result here,
    // since it's the only root), so this now exits 1, not 2.
    let tmp = std::env::temp_dir().join("dag_cli_nonexistent_root");
    let _ = std::fs::remove_dir_all(&tmp);

    let output = Command::new(pnp_cli_bin())
        .arg("module")
        .arg("diagnose")
        .arg("--module-dir")
        .arg(&tmp)
        .arg("--no-default-module-paths")
        .arg("--no-integrated-modules")
        .output()
        .expect("spawn");
    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit 1 for a nonexistent module root\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: Value = serde_json::from_str(&stdout).expect("json");
    assert_eq!(json["pass"].as_bool(), Some(false));
    assert_eq!(json["modules_loaded"].as_u64(), Some(0));
    let diagnostics = json["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|d| d["level"].as_str() == Some("error")),
        "expected an error-level diagnostic naming the bad root: {diagnostics:?}"
    );
}
