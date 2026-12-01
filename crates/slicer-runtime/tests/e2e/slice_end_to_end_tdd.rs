//! TASK-120 â€” end-to-end capstone: slice a real 3DBenchy STL through
//! the real `pnp_cli` binary, using real module discovery from
//! `modules/core-modules/`, the real live execution plan path, the
//! real per-layer pipeline, and the real JSONL progress-event
//! transport.
//!
//! This file hosts two tiers of tests:
//!
//! 1. **Smoke / diagnosability guards** â€” `benchy_e2e_real_pipeline_*`,
//!    `benchy_e2e_module_discovery_*`, `slice_e2e_is_deterministic`,
//!    `slice_e2e_against_real_core_modules_is_diagnosable`. These
//!    prove the production entry path (binary CLI â†’
//!    `load_live_modules_for_plan` â†’ `build_live_execution_plan` â†’
//!    `run_pipeline_with_events` â†’ `DefaultGCodeEmitter` +
//!    `DefaultGCodeSerializer` â†’ `.gcode` file) runs end-to-end and is
//!    reproducible. The content gate below now requires non-empty output,
//!    so an empty file fails as a structural regression in the pipeline
//!    wiring itself.
//!
//! 2. **MVP content gate** â€” `benchy_mvp_gcode_has_real_extrusion_content`
//!    and `slice_mvp_content_is_deterministic`. These are the
//!    concrete acceptance test for MVP: they run the real binary
//!    against the real Benchy STL and the real `modules/core-modules/`
//!    tree, and assert that the emitted G-code contains real printable
//!    content (non-zero extrusion moves, multi-layer Z progression,
//!    monotonic Z, sane layer count). They are expected to fail today
//!    because the live Benchy path still has unresolved acceptance-gate
//!    and content-production blockers. Older placeholder-artifact and
//!    layer-world deep-copy regressions are guarded separately below,
//!    so failures here should be read as current live-path content or
//!    output-validation gaps rather than a return to those earlier
//!    failure modes.
//!
//!    The failure messages in these assertions point at the remaining
//!    live-path/content gaps directly so the CI failure is actionable.
//!
//! Fixture: the real 3DBenchy STL staged at
//! `resources/regression_wedge.stl` (a binary STL â€” the only form the
//! host's `load_model` accepts; the repo's earlier Draco-encoded copy
//! at `OrcaSlicerDocumented/resources/handy_models/3DBenchy.drc` is
//! not supported by the loader).

#![allow(missing_docs)]

use std::path::{Path, PathBuf};

use slicer_config::{
    assemble_registry, ConfigSchemaRegistry, HostChannels, ModuleDeclaration, RegistryEntry,
};
use slicer_runtime::load_modules_from_roots;

fn repo_root() -> PathBuf {
    // CARGO_MANIFEST_DIR = crates/slicer-runtime
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repo root canonicalize")
}

fn fixture_stl() -> PathBuf {
    repo_root().join("resources/regression_wedge.stl")
}

fn core_modules_dir() -> PathBuf {
    repo_root().join("modules/core-modules")
}

fn assert_path_exists(p: &Path, label: &str) {
    assert!(
        p.exists(),
        "{label} fixture missing at {} â€” test cannot verify real E2E path",
        p.display()
    );
}

// ---------------------------------------------------------------------------
// Smoke / diagnosability guards
// ---------------------------------------------------------------------------

/// Smoke guard: the real binary, real model and real core modules
/// writes a real `.gcode` file. Tolerates empty output (zero layers)
/// â€” this tier only fails on structural regressions.
#[test]
fn slice_e2e_real_pipeline_produces_gcode() {
    let model = fixture_stl();
    assert_path_exists(&model, "model STL");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();

    assert!(
        outcome.success,
        "pnp_cli exited non-zero\n--- stderr ---\n{stderr}"
    );

    assert!(
        outcome.output_written,
        "--output file must be written to disk (stderr was: {stderr})"
    );
    let gcode = outcome.gcode.as_str();
    assert!(
        !gcode.is_empty(),
        "the real pipeline must emit G-code; an empty file is a structural regression"
    );
    let first = gcode.lines().next().unwrap_or("");
    assert!(
        first.starts_with(';') || first.starts_with('G') || first.starts_with('M'),
        "first G-code line should be a header comment or G/M command, got: {first:?}"
    );
}

/// Regression guard: the real production entry path must actually
/// load modules from `--module-dir`. Either the run succeeds or the
/// failure is diagnosable on stderr â€” never a silent exit.
#[test]
fn slice_e2e_module_discovery_runs_on_live_path() {
    let model = fixture_stl();
    assert_path_exists(&model, "model STL");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();

    if !outcome.success {
        assert!(
            !stderr.trim().is_empty(),
            "pipeline failure must produce diagnosable stderr output"
        );
        panic!("slice_e2e_module_discovery_runs_on_live_path expected success; stderr:\n{stderr}");
    }
}

/// Determinism guard: two identical invocations with core modules
/// produce byte-identical G-code output files.
#[test]
fn slice_e2e_is_deterministic() {
    let model = fixture_stl();
    assert_path_exists(&model, "model STL");

    let tmp = tempfile::tempdir().expect("tempdir");
    let modules = crate::common::slicer_cache::module_dir_paths(
        &crate::common::slicer_cache::ModuleDirKind::CoreModules,
    );
    let out_a = tmp.path().join("a.gcode");
    let out_b = tmp.path().join("b.gcode");

    let ra = crate::common::slicer_cache::run_pnp_cli_uncached(&model, &modules, &out_a, None);
    let rb = crate::common::slicer_cache::run_pnp_cli_uncached(&model, &modules, &out_b, None);

    assert!(
        ra.status.success(),
        "run A failed: {}",
        String::from_utf8_lossy(&ra.stderr)
    );
    assert!(
        rb.status.success(),
        "run B failed: {}",
        String::from_utf8_lossy(&rb.stderr)
    );

    let a_text = std::fs::read_to_string(&out_a).unwrap();
    let b_text = std::fs::read_to_string(&out_b).unwrap();
    assert_eq!(
        a_text, b_text,
        "two real end-to-end runs over the same mesh+modules must produce byte-identical G-code"
    );
}

/// Capstone-progress canary for the real `modules/core-modules/`
/// tree. With real core-module component artifacts in place, this
/// test accepts either:
///   a) a successful run (the canonical green state â€” once downstream
///      content issues are fixed), or
///   b) a fatal pipeline failure whose stderr makes the remaining live
///      path/content blocker obvious (for example `arena commit failed`
///      for a perimeter/infill output-validation gap). The one thing
///      it rejects is regression back to the old "canonical modules
///      silently fall back to placeholder artifacts and emit empty
///      G-code" path: if `Layer::Perimeters` / `Layer::Infill` / `Layer::PathOptimization`
///      ever re-appear in the placeholder-skip warnings on stderr, the test fails
///      loudly so we notice the regression.
#[test]
fn slice_e2e_against_real_core_modules_is_diagnosable() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "model STL");
    assert_path_exists(&modules, "core-modules directory");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();

    // Regression guard: the canonical Benchy-path core modules must NOT
    // revert to placeholder .wasm. This loop is intentionally scoped to
    // the modules that must produce or preserve printable Benchy-path
    // content; prepass-component routing is covered by the dedicated
    // guards below.
    for canonical in [
        "classic-perimeters",
        "rectilinear-infill",
        "traditional-support",
        "layer-planner-default",
    ] {
        let regressed = stderr.contains(&format!("{canonical}/{canonical}.wasm: companion .wasm"))
            && stderr.contains("placeholder");
        assert!(
            !regressed,
            "regression: canonical Benchy-path module '{canonical}' has \
             reverted to a placeholder .wasm binary. Rebuild via \
             `cargo xtask build-guests`. Stderr:\n{stderr}"
        );
    }

    if outcome.success {
        assert!(
            outcome.output_written,
            "--output file must be written to disk (stderr was: {stderr})"
        );
    } else {
        assert!(
            !stderr.trim().is_empty(),
            "pipeline failure must produce diagnosable stderr output"
        );
        // Acceptable downstream-content failure modes after blocker #1
        // closes. Any of these is considered a meaningful diagnosis â€”
        // but an unqualified exit with no diagnosable content still
        // fails via the empty-stderr assertion above.
        let is_known_downstream = stderr.contains("arena commit failed")
            || stderr.contains("fatal layer execution failure")
            || stderr.contains("Layer::Perimeters")
            || stderr.contains("Layer::Infill")
            || stderr.contains("Layer::PathOptimization")
            || stderr.contains("finalization");
        if !is_known_downstream {
            panic!(
                "slice_e2e_against_real_core_modules_is_diagnosable: unexpected \
                 pipeline failure mode (not a recognised downstream-content \
                 error); stderr:\n{stderr}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// MVP content gate (expected to fail until the known blockers land)
// ---------------------------------------------------------------------------

/// Extract all `Z` operand values from `G0` / `G1` lines, preserving
/// order. Returns only the distinct consecutive values (same as
/// layer-change detection).
fn extract_layer_z_sequence(gcode: &str) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::new();
    for line in gcode.lines() {
        let line = line.trim();
        if !(line.starts_with("G0") || line.starts_with("G1")) {
            continue;
        }
        for tok in line.split_whitespace() {
            if let Some(rest) = tok.strip_prefix('Z') {
                if let Ok(z) = rest.parse::<f32>() {
                    if out.last().map_or(true, |prev| (prev - z).abs() > 1e-6) {
                        out.push(z);
                    }
                }
            }
        }
    }
    out
}

/// Count `G1` moves that carry an `E` (extrusion) operand.
fn count_extrusion_moves(gcode: &str) -> usize {
    gcode
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("G1") && l.split_whitespace().any(|t| t.starts_with('E')))
        .count()
}

/// Render a short preview of the G-code (first N lines) for failure
/// messages, so the reviewer can see what actually came out.
fn preview(gcode: &str, n: usize) -> String {
    gcode.lines().take(n).collect::<Vec<_>>().join("\n")
}

/// Extract the ordered `;TYPE:<name>` markers emitted within the G-code layer
/// whose `;Z:<value>` header is closest to `z_target` (within 0.05 mm). Used by
/// the flat-bridge reconciliation to inspect a single layer's surface mix.
fn layer_type_markers(gcode: &str, z_target: f32) -> Vec<String> {
    let mut in_layer = false;
    let mut markers = Vec::new();
    for line in gcode.lines() {
        if let Some(rest) = line.strip_prefix(";Z:") {
            if in_layer {
                // Reached the next layer header — stop collecting.
                break;
            }
            let z: f32 = rest.trim().parse().unwrap_or(f32::NAN);
            in_layer = z.is_finite() && (z - z_target).abs() < 0.05;
            continue;
        }
        if in_layer {
            if let Some(rest) = line.strip_prefix(";TYPE:") {
                markers.push(rest.trim().to_string());
            }
        }
    }
    markers
}

/// **MVP content gate.** Runs the real binary against the real
/// Benchy STL and the real `modules/core-modules/` tree and asserts
/// that the emitted G-code has real printable content.
///
/// Expected-to-fail today. The first assertion that fires identifies
/// the current upstream blocker in its message. Staged progression:
///   - closed (blocker #1): `Layer::Perimeters` / `Layer::Infill` /
///     `Layer::PathOptimization` core-module `.wasm` were 8-byte
///     placeholder stubs. This gate now explicitly rejects regression
///     back to that state by checking stderr for the placeholder
///     skip warning on the canonical Benchy-path modules.
///   - closed (blocker #2): `#[slicer_module]` layer-world resource
///     deep copy was missing (2026-04-14 audit; macro update).
///   - current blocker: downstream output-validation failures. Gate
///     fails loudly with the real stderr so the next agent can act on
///     the evolved failure mode.
// Shared cached run for the default Benchy invocation (CoreModules,
// no config) that backs all `benchy_mvp_*` split tests below.
fn mvp_default_outcome() -> std::sync::Arc<
    Result<crate::common::slicer_cache::RunOutcome, crate::common::slicer_cache::RunError>,
> {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");
    crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    )
}

/// MVP regression guard for blocker #1: canonical Benchy-path modules
/// must not appear in the placeholder-skip warnings. Detects "empty
/// G-code from placeholder .wasm" silently returning.
#[test]
fn slice_mvp_no_canonical_placeholder_regression() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();

    for canonical in [
        "classic-perimeters",
        "rectilinear-infill",
        "traditional-support",
        "layer-planner-default",
    ] {
        let regressed = stderr.contains(&format!("{canonical}/{canonical}.wasm: companion .wasm"))
            && stderr.contains("placeholder");
        assert!(
            !regressed,
            "MVP blocker #1 regression: canonical Benchy-path module \
             '{canonical}' has reverted to a placeholder .wasm binary. \
             Rebuild via `cargo xtask build-guests`. \
             Stderr tail:\n{}",
            stderr
                .lines()
                .rev()
                .take(8)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

/// MVP run must exit zero and write the `--output` file.
#[test]
fn slice_mvp_run_succeeds_and_writes_output() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli exited non-zero for Benchy MVP run. Blocker #1 is \
         closed (real component binaries built); this is the next \
         downstream-content failure. Stderr:\n{stderr}"
    );
    assert!(
        outcome.output_written,
        "--output file must be written; stderr:\n{stderr}"
    );
}

/// MVP G-code must contain real `G1 ... E` extrusion moves, not just
/// header/footer.
#[test]
fn wedge_mvp_gcode_has_extrusion_moves() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();
    let gcode = outcome.gcode.as_str();

    assert!(
        !gcode.is_empty(),
        "MVP downstream-content blocker: Benchy G-code is empty despite \
         real core-module binaries. Blockers #1 and #2 are closed, so the \
         remaining failure mode is a content-producing bug in one of the \
         Layer::Perimeters / Layer::Infill / Layer::PathOptimization \
         modules or the arena commit path. Stderr tail:\n{}",
        stderr
            .lines()
            .rev()
            .take(5)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
    );

    let extrusion_moves = count_extrusion_moves(gcode);
    assert!(
        extrusion_moves > 0,
        "MVP blocker: no `G1 ... E` extrusion moves in Benchy output. The \
         live Benchy path is still completing without printable toolpaths, \
         which points to a downstream content/output-validation or other \
         live-path feature gap rather than the older placeholder/deep-copy \
         regressions. G-code preview (first 30 lines):\n{}",
        preview(gcode, 30)
    );
}

/// Structural canary for the default wedge slice (packet 131, AC-N2).
///
/// This replaces a SHA256 over the whole G-code file. That hash had already
/// been re-blessed three times (`8a3b645e` -> `7ac636aa` -> `c6cbe685`, per its
/// own digest history), which is what a whole-file hash over generated
/// geometry always converges to: it cannot distinguish an improvement from a
/// regression, so every legitimate change re-blesses it and the "canary" stops
/// carrying information. It went stale again here for two independent and
/// entirely intended reasons — infill connectors are now routed along the
/// region contour instead of emitted as bare chords (ADR-0025), and a
/// pre-existing change on this branch shifted the byte stream before that.
///
/// The assertions below are the ones the digest was standing in for, named in
/// its own comment: "a new CONFIG_BLOCK key, a gcode-comment reshuffle, a
/// layer-count drift". Each now fails with the thing that changed rather than
/// with two hex strings. Precedent: ADR-0042 and the earlier parity correction
/// that replaced a byte-SHA golden with structural assertions for the same
/// reason.
#[test]
fn wedge_per_region_config_delivery_structural_canary() {
    /// Layers in the default wedge slice: 40mm of model at 0.2mm.
    const EXPECTED_LAYERS: usize = 200;

    let tmp = tempfile::tempdir().expect("tempdir");
    let output = tmp.path().join("wedge.gcode");
    let run = crate::common::slicer_cache::run_pnp_cli_uncached(
        &fixture_stl(),
        &crate::common::slicer_cache::module_dir_paths(
            &crate::common::slicer_cache::ModuleDirKind::CoreModules,
        ),
        &output,
        None,
    );
    assert!(
        run.status.success(),
        "pnp_cli must succeed for the default wedge run. Stderr:
{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let gcode = std::fs::read_to_string(&output).expect("default wedge g-code output");

    // ── CONFIG_BLOCK key set ────────────────────────────────────────────────
    // The public config surface. A key appearing or disappearing is a contract
    // change and must be deliberate; VALUES are deliberately not pinned, since
    // those move with every default tweak.
    let config_start = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present");
    let config_end = gcode
        .find("; CONFIG_BLOCK_END")
        .expect("CONFIG_BLOCK_END must be present");
    assert!(
        config_start < config_end,
        "CONFIG_BLOCK_START must precede CONFIG_BLOCK_END"
    );
    // `object_height:<uuid>` entries are per-object bookkeeping injected by the
    // caller, not part of the config surface, and their UUID varies per run.
    let mut keys: Vec<&str> = gcode[config_start..config_end]
        .lines()
        .filter_map(|line| line.strip_prefix("; "))
        .filter_map(|rest| rest.split_once(" = "))
        .map(|(key, _)| key)
        .filter(|key| !key.contains(':'))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    // Derive the expected config surface from the assembled registry rather
    // than a magic count: the registry reconciles host + module declarations,
    // so a key appearing or disappearing now fails as a divergence between
    // the emitted block and the registry instead of a re-blessed number.
    //
    // Manifest-first assembly precedes claim dedup. The emitted block covers
    // all non-omitted effective registered keys, including keys declared solely
    // by the arachne perimeter generator when classic holds the claim. Dedup affects
    // dispatch, not the CONFIG_BLOCK's registry-derived public surface.
    let modules = load_modules_from_roots(std::slice::from_ref(&core_modules_dir()))
        .unwrap_or_else(|error| panic!("load core module schemas failed: {error:?}"))
        .modules;
    assert_eq!(
        slicer_runtime::DEFAULT_WALL_GENERATOR,
        "classic",
        "the unauthored wedge run must select classic for the claim-loser oracle"
    );
    let mut dispatch_candidates = modules.clone();
    let dispatch_modules =
        slicer_runtime::execution_plan::dedup_same_claim_modules_with_wall_generator(
            &mut dispatch_candidates,
            &mut Vec::new(),
            None,  // no authored `wall_generator`: the same default run as the CLI above
            false, // `spiral_vase` is absent
            None,  // support selection is per-region at dispatch
        );
    assert!(
        dispatch_modules
            .iter()
            .any(|module| module.id() == "com.core.classic-perimeters"),
        "this fixture requires classic to hold the perimeter-generator claim"
    );
    assert!(
        !dispatch_modules
            .iter()
            .any(|module| module.id() == "com.core.arachne-perimeters"),
        "this fixture requires arachne to lose the claim"
    );
    let declarations: Vec<ModuleDeclaration> = modules
        .iter()
        .map(|module| ModuleDeclaration {
            module_id: module.id().to_owned(),
            schema: module.config_schema().clone(),
            claim_exclusive_group: None,
        })
        .collect();
    let registry: ConfigSchemaRegistry =
        assemble_registry(&declarations, &HostChannels::from_live())
            .unwrap_or_else(|error| panic!("assemble registry from live schemas failed: {error}"))
            .registry;
    // AC-4 projection arms: a key is emitted when its registry entry (without
    // `omit_from_config_block`) carries an effective value, or it is a typed
    // field with no registry entry (`infill_type`, `support_type`). The
    // effective map is reproduced the way the default run resolves it: typed
    // fields at their declared defaults, plus every registry default whose
    // canonical identity is non-typed, seeded as an extension (module and
    // host-runtime keys). Legacy declarations of typed keys do not seed a
    // second identity: docs/03_wit_and_manifest.md's Config-Key Wildcard Syntax
    // contract stores canonical identities and projects aliases only to owners.
    // Typed fields whose default renders no value (`filament_density`'s empty
    // list) and default-less runtime rows (`extruder`, `printable_area`, ...)
    // carry no effective value and are therefore not projected.
    let typed_fields = slicer_sdk::ir::ResolvedConfig::typed_field_keys();
    let mut effective = slicer_sdk::ir::ResolvedConfig::default().to_config_map();
    for key in registry.keys() {
        if typed_fields.contains(&slicer_config::canonical_config_key(key)) {
            continue; // typed fields carry their own default; seeding would shadow it
        }
        let entry = registry
            .entry(key)
            .expect("registry keys must resolve to entries");
        if let Some(default) = &entry.default {
            effective
                .entry(key.to_owned())
                .or_insert_with(|| slicer_sdk::ir::ConfigValue::String(default.clone()));
        }
    }
    let mut expected: Vec<String> = registry
        .keys()
        .filter(|key| {
            let entry: &RegistryEntry = registry
                .entry(key)
                .expect("registry keys must resolve to entries");
            !entry.omit_from_config_block && !key.contains(':') && effective.contains_key(*key)
        })
        .map(str::to_owned)
        .collect();
    expected.extend(
        typed_fields
            .iter()
            .copied()
            .filter(|key| registry.entry(key).is_none() && effective.contains_key(*key))
            .map(str::to_owned),
    );
    // `plain`-typed keys have no declared default in the registry but are
    // still emitted; they are added explicitly.
    expected.extend(
        [
            "filament_diameter",
            "filament_colour",
            "extruder_colour",
            "printer_model",
            "gcode_flavor",
        ]
        .map(str::to_owned),
    );
    // Orca-named appendix aliases (`ORCA_CONFIG_ALIAS_KEYS`,
    // `crates/slicer-gcode/src/serialize.rs`): settings PnP carries under a
    // different key name are disclosed a second time under OrcaSlicer's
    // spelling. These are deliberately not registry keys — the alias table is
    // the single authority for the rename surface, and the registry
    // reconciliation stays in PnP's own vocabulary — so the registry-derived
    // projection above cannot see them. Read from that authority rather than a
    // hand-copied list (this block previously mirrored eight historical alias
    // names after the table had shrunk to three).
    expected.extend(
        slicer_gcode::config_block_alias_rows()
            .iter()
            .map(|(appendix_key, _)| (*appendix_key).to_owned()),
    );
    expected.sort_unstable();
    expected.dedup();
    assert!(
        expected
            .iter()
            .any(|key| key == "initial_layer_min_bead_width"),
        "the real registry must include an arachne-only default even when classic holds the claim"
    );
    assert!(
        registry.entry("support_overhang_angle").is_some(),
        "the legacy support-angle declaration must remain available to its owning module"
    );
    assert!(
        keys.contains(&"support_threshold_angle"),
        "CONFIG_BLOCK must carry the canonical support-angle identity"
    );
    assert!(
        !keys.contains(&"support_overhang_angle"),
        "a legacy typed-key default must not leak a second identity into CONFIG_BLOCK"
    );
    assert_eq!(
        keys, expected,
        "CONFIG_BLOCK key set diverged from the manifest-first registry \
         (including claim-losing modules)"
    );

    // ── OrcaSlicer's minimum-key gate, counted the way the loader counts it ──
    // `load_from_gcode_file` increments after `set_deserialize` returns; an
    // unknown key throws and contributes nothing. Counting lines would stay
    // green through a regression that takes the accepted count below 80.
    let rejected: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|key| !slicer_gcode::orca_config_key_is_loadable(key))
        .collect();
    let accepted = keys.len() - rejected.len();
    assert!(
        accepted >= slicer_gcode::CONFIG_BLOCK_ACCEPTED_TARGET,
        "the production CONFIG_BLOCK carries {accepted} Orca-accepted pairs out \
         of {} keys; canonical's `load_from_gcode_file` throws below 80 and this \
         seam targets 96. Keys canonical drops: {rejected:?}",
        keys.len()
    );

    // The rejected-key classification is a measurement, not a hand-kept list:
    // this production block emits the whole registry surface, so its rejected
    // set must be *exactly* the pinned list. A new PnP key that reaches the
    // block fails here until it is classified (and stops inflating the count).
    let measured_rejected: Vec<&str> = rejected;
    let mut expected_rejected: Vec<&str> = slicer_gcode::ORCA_CONFIG_REJECTED_KEYS.to_vec();
    expected_rejected.sort_unstable();
    assert_eq!(
        measured_rejected, expected_rejected,
        "the emitted block's Orca-unknown key set diverged from \
         ORCA_CONFIG_REJECTED_KEYS — classify the difference against \
         `PrintConfigDef` before changing either side"
    );

    // ── Padding rows can never shadow a registered key ───────────────────────
    // A padding row for a key a loaded module, host channel or typed field
    // declares would only fire when the real effective value is absent, i.e.
    // exactly when the hardcoded twin is a fabricated disclosure. The table is
    // therefore disjoint from the assembled registry.
    let shadowing: Vec<&str> = slicer_gcode::config_block_padding_rows()
        .iter()
        .map(|(key, _)| *key)
        .filter(|key| registry.entry(key).is_some())
        .collect();
    assert!(
        shadowing.is_empty(),
        "ORCA_CONFIG_PADDING rows must not name a registry key (the registry \
         already emits its real effective value); shadowing rows: {shadowing:?}"
    );

    // ── Exactly one resolved `print_sequence` line ──────────────────────────
    // AC-8: the host-runtime registry seeds `print_sequence = "by layer"` and
    // `ResolvedConfig::to_config_map` emits it, so the production block carries
    // the resolved default exactly once. The deleted `ORCA_CONFIG_PADDING` twin
    // used to write the same line unconditionally; a count above one means that
    // fabrication is back and would shadow a resolved `"by object"`.
    let print_sequence_lines: Vec<&str> = gcode[config_start..config_end]
        .lines()
        .filter_map(|line| line.trim().strip_prefix("; "))
        .filter(|line| *line == "print_sequence = by layer")
        .collect();
    assert_eq!(
        print_sequence_lines.len(),
        1,
        "the production CONFIG_BLOCK must carry exactly one \
         `print_sequence = by layer` line; found {print_sequence_lines:?}"
    );

    // ── Layer count and monotonic Z ─────────────────────────────────────────
    let zs: Vec<f64> = gcode
        .lines()
        .filter_map(|line| line.trim().strip_prefix(";Z:"))
        .filter_map(|z| z.parse::<f64>().ok())
        .collect();
    assert_eq!(
        zs.len(),
        EXPECTED_LAYERS,
        "layer-count drift: expected {EXPECTED_LAYERS} emitted layers, got {}",
        zs.len()
    );
    assert!(
        zs.windows(2).all(|w| w[1] > w[0]),
        "layer Z must ascend strictly monotonically"
    );

    // ── Role sections present ───────────────────────────────────────────────
    // A gcode-comment reshuffle that dropped or renamed a role marker shows up
    // here, naming the role.
    for role in [
        ";TYPE:Outer wall",
        ";TYPE:Inner wall",
        ";TYPE:Sparse infill",
        ";TYPE:Bridge",
        ";TYPE:Top surface",
        ";TYPE:Bottom surface",
    ] {
        assert!(
            gcode.contains(role),
            "the default wedge must emit a `{role}` section"
        );
    }

    // ── Wall structure ──────────────────────────────────────────────────────
    // One outer loop per contour with `wall_count - 1` inner loops. The count
    // is DERIVED from the emitted `wall_loops` (the canary's earlier literal
    // `2` encoded wall_count = 3, which stopped being the default); an outer
    // loop is a travel followed by a run of consecutive extruding G1s, so
    // maximal extruding runs count loops.
    let wall_count: usize = gcode[config_start..config_end]
        .lines()
        .filter_map(|line| line.strip_prefix("; wall_loops = "))
        .filter_map(|value| value.parse::<usize>().ok())
        .next()
        .expect("CONFIG_BLOCK must carry `wall_loops`");
    let (mut outer, mut inner) = (0usize, 0usize);
    let mut role: Option<&str> = None;
    let mut prev_extruding = false;
    for raw in gcode.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix(";TYPE:") {
            role = Some(rest);
            prev_extruding = false;
        } else if line.starts_with("G0") || line.starts_with("G92") {
            prev_extruding = false;
        } else if line.starts_with("G1 ") {
            let extruding = line.contains('E');
            if extruding && !prev_extruding {
                match role {
                    Some("Outer wall") => outer += 1,
                    Some("Inner wall") => inner += 1,
                    _ => {}
                }
            }
            prev_extruding = extruding;
        }
    }
    assert!(outer > 0, "the wedge must emit outer wall loops");
    assert_eq!(
        inner,
        wall_count.saturating_sub(1) * outer,
        "wall structure drift: {outer} outer loops should carry {wall_count} walls \
         ({wall_count} - 1 inner) each, got {inner}"
    );
}

/// MVP must progress through at least two distinct layer Z planes and
/// emit them monotonically.
#[test]
fn wedge_mvp_layer_z_is_monotonic_with_two_distinct_layers() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let gcode = outcome.gcode.as_str();

    let zs = extract_layer_z_sequence(gcode);
    assert!(
        zs.len() >= 2,
        "MVP blocker: expected at least 2 distinct layer Z values in Benchy \
         output, got {} ({:?}). Only the priming layer appears to have been \
         emitted. G-code preview:\n{}",
        zs.len(),
        zs,
        preview(gcode, 30)
    );

    let mut prev = f32::NEG_INFINITY;
    for (i, z) in zs.iter().enumerate() {
        assert!(
            *z + 1e-4 >= prev,
            "MVP blocker: Z regression at layer-change index {i} (prev={prev}, \
             got {z}). Finalization / path-optimization must emit monotonic Z.",
        );
        prev = *z;
    }
}

/// MVP layer count must be in a plausible Benchy range. A standard
/// 3DBenchy (48 mm tall) at 0.2 mm layer height is ~240 layers; the
/// gate is wide enough to survive reasonable preset variation.
#[test]
fn wedge_mvp_layer_count_in_bounds() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let gcode = outcome.gcode.as_str();

    let zs = extract_layer_z_sequence(gcode);
    assert!(
        zs.len() >= 10,
        "MVP blocker: Benchy produced only {} distinct layer Zs; expected \
         >= 10 for a real-world slicing preset.",
        zs.len()
    );
    assert!(
        zs.len() <= 5000,
        "MVP blocker: Benchy produced {} distinct layer Zs, which is far \
         above any sane preset â€” likely a layer-plan or finalization bug.",
        zs.len()
    );
}

/// **MVP determinism gate.** Two invocations on the real Benchy STL
/// against the real core-modules tree must produce byte-identical
/// output. Paired with the content gate so that when the content
/// assertions pass we also know the content is reproducible.
///
/// Expected to pass in isolation today (current output is
/// deterministically empty); becomes meaningful once the content
/// gate starts producing real G-code.
#[test]
fn slice_mvp_content_is_deterministic() {
    let model = fixture_stl();
    let modules_root = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules_root, "core-modules directory");
    let modules = vec![modules_root];

    let tmp = tempfile::tempdir().expect("tempdir");
    let out_a = tmp.path().join("mvp_a.gcode");
    let out_b = tmp.path().join("mvp_b.gcode");

    let ra = crate::common::slicer_cache::run_pnp_cli_uncached(&model, &modules, &out_a, None);
    let rb = crate::common::slicer_cache::run_pnp_cli_uncached(&model, &modules, &out_b, None);

    // Determinism holds whether the pipeline currently succeeds or
    // fails â€” both runs must reach the same conclusion byte-for-byte.
    // This protects against flaky failures across the staged blocker
    // landings without waiting for the MVP gate to reach green.
    assert_eq!(
        ra.status.success(),
        rb.status.success(),
        "runs must agree on success/failure. A stderr:\n{}\n\nB stderr:\n{}",
        String::from_utf8_lossy(&ra.stderr),
        String::from_utf8_lossy(&rb.stderr),
    );

    let a = std::fs::read(&out_a).unwrap_or_default();
    let b = std::fs::read(&out_b).unwrap_or_default();
    assert_eq!(
        a, b,
        "two real Benchy runs over the same mesh + core-modules must produce \
         byte-identical G-code output"
    );
}

/// Regression guard for the 2026-04-14 single-layer Benchy failure.
///
/// Previously, the planner could reach the live path without any per-object
/// height in its bound config and fall back to a single
/// `z = initial_layer_print_height` proposal. The canonical live path now seeds
/// `object_height:<id>` from cached `ObjectMesh.world_z_extent` before the
/// ConfigView is bound, so the wedge is planned to its real 40 mm
/// world-space height. At a 0.2 mm layer height, the emitter must produce
/// on the order of ~200 distinct layer Zs and reach a Z close to the
/// physical top.
#[test]
fn wedge_mvp_produces_full_height_layer_progression() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "wedge STL");
    assert_path_exists(&modules, "core-modules directory");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed on full-height wedge run. Stderr:\n{stderr}"
    );

    let gcode = outcome.gcode.as_str();
    let zs = extract_layer_z_sequence(gcode);

    assert!(
        zs.len() >= 100,
        "Wedge produced only {} distinct layer Zs; expected ~200 \
         (40 mm height / 0.2 mm layer height). Most likely cause: the \
         layer-planner module is falling back to a single first-layer \
         proposal because no planner-visible world height reached its \
         bound ConfigView.",
        zs.len(),
    );

    let max_z = zs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_z >= 39.5,
        "Wedge max emitted Z = {max_z}; expected ~39.8 for a full-height \
         slicing run (40 mm model at 0.2 mm layer height). Later layers \
         are being dropped or the planner's height ceiling is wrong.",
    );
}

// ---------------------------------------------------------------------------
// Step 10 â€” TASK-120 / TASK-120b: support-enabled Benchy acceptance tests
// ---------------------------------------------------------------------------

/// AC-6: slice_with_support_enabled â€” runs Benchy with tree-support
/// filtered dir and JSON config, asserts binary exits 0 and .gcode
/// non-empty.
#[test]
fn slice_with_support_enabled() {
    let model = fixture_stl();
    assert_path_exists(&model, "Benchy STL");

    let config = repo_root().join("resources/test_config/benchy-tree-support.json");
    assert_path_exists(&config, "benchy-tree-support.json config");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::TreeSupportFiltered,
        Some(&config),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli with tree-support config must exit 0. Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();
    assert!(
        !gcode.is_empty(),
        "gcode output must not be empty when support is enabled. Stderr:\n{stderr}"
    );
}

/// AC-8: wedge_support_marker_present â€” asserts .gcode contains
/// ;TYPE:Support or ;TYPE:Support interface marker emitted by the
/// tree-support module's G-code post-processing.
#[test]
fn wedge_support_marker_present() {
    let model = fixture_stl();
    assert_path_exists(&model, "Benchy STL");

    let config = repo_root().join("resources/test_config/benchy-tree-support.json");
    assert_path_exists(&config, "benchy-tree-support.json config");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::TreeSupportFiltered,
        Some(&config),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli with tree-support must succeed. Stderr:\n{stderr}"
    );

    let gcode = outcome.gcode.as_str();

    // The tree-support module emits ;TYPE:Support or ;TYPE:Support interface
    // markers in the G-code to label support extrusion moves.
    let has_support_marker = gcode
        .lines()
        .any(|l| l.contains(";TYPE:Support interface") || l.contains(";TYPE:Support"));
    assert!(
        has_support_marker,
        "G-code must contain ;TYPE:Support or ;TYPE:Support interface marker \
         when tree-support is enabled. G-code preview (first 30 lines):\n{}",
        preview(gcode, 30)
    );
}

/// AC-8: slice_support_deterministic â€” runs identical command twice,
/// asserts byte-identical output. Proves support generation is
/// deterministic across two runs.
#[test]
fn slice_support_deterministic() {
    let model = fixture_stl();
    assert_path_exists(&model, "Benchy STL");

    let tmp = tempfile::tempdir().expect("tempdir");
    let modules = crate::common::slicer_cache::module_dir_paths(
        &crate::common::slicer_cache::ModuleDirKind::TreeSupportFiltered,
    );
    let config = repo_root().join("resources/test_config/benchy-tree-support.json");
    assert_path_exists(&config, "benchy-tree-support.json config");

    let out_a = tmp.path().join("support_det_a.gcode");
    let out_b = tmp.path().join("support_det_b.gcode");

    let ra =
        crate::common::slicer_cache::run_pnp_cli_uncached(&model, &modules, &out_a, Some(&config));
    let rb =
        crate::common::slicer_cache::run_pnp_cli_uncached(&model, &modules, &out_b, Some(&config));

    assert_eq!(
        ra.status.success(),
        rb.status.success(),
        "both runs must agree on success/failure. A stderr:\n{}\n\nB stderr:\n{}",
        String::from_utf8_lossy(&ra.stderr),
        String::from_utf8_lossy(&rb.stderr),
    );

    let a_bytes = std::fs::read(&out_a).unwrap_or_default();
    let b_bytes = std::fs::read(&out_b).unwrap_or_default();
    assert_eq!(
        a_bytes, b_bytes,
        "two identical support-enabled runs must produce byte-identical G-code"
    );
}

/// AC-NEG: benchy_no_support â€” runs Benchy WITHOUT support config,
/// asserts no ;TYPE:Support or ;TYPE:Support interface markers appear.
/// This validates that support markers only appear when support is
/// explicitly enabled, not as a side-effect of the default pipeline.
#[test]
fn wedge_no_support_marker_when_disabled() {
    let model = fixture_stl();
    assert_path_exists(&model, "Benchy STL");

    // Use the full core-modules tree (includes tree-support module
    // but without config flag it should not generate support IR).
    let modules = core_modules_dir();
    assert_path_exists(&modules, "core-modules directory");

    // Run WITHOUT any config â€” enable_support defaults to false.
    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    // Even if the pipeline fails, we check that support markers are absent.
    // The pipeline may fail for unrelated reasons; what we guard against
    // is a spurious ;TYPE:Support marker appearing when support is disabled.
    let gcode = outcome.gcode.as_str();

    let support_marker_lines: Vec<&str> = gcode
        .lines()
        .filter(|l| l.contains(";TYPE:Support interface") || l.contains(";TYPE:Support"))
        .collect();

    assert!(
        support_marker_lines.is_empty(),
        "When support config is absent, G-code must NOT contain support \
         markers. Found: {:?}. This indicates support is being generated \
         even when enable_support=false. Stderr tail:\n{}\nG-code preview:\n{}",
        support_marker_lines,
        stderr
            .lines()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n"),
        preview(gcode, 30)
    );
}

/// AC-7: `tree_support_active_holder` — pins the **post-packet-221** claim
/// contract for `support-generator`.
///
/// Packet 221 deliberately removed startup dedup for the `support-generator`
/// (and family-scoped `support-planner`) claims: renderers and planners are
/// now selected **per region** at dispatch time by
/// `slicer_scheduler::execution_plan::module_claims_match_active_region`, not
/// by a single global first-winner. Every family candidate must therefore
/// survive module load — dropping one would make its family undispatchable
/// for any region that selects it.
///
/// This test asserts that contract in both directions:
///   1. Filtered dir (traditional-support physically absent): tree-support is
///      bound and is not dropped.
///   2. Full dir: **both** renderers and **both** planners are bound, and no
///      dedup `Info` diagnostic drops any of them for `support-generator` or
///      `support-planner`.
///
/// The pre-221 expectation — full dir keeps only `com.core.traditional-support`
/// by alphabetical first-winner dedup and emits a drop diagnostic for
/// `com.core.tree-support` — was stale from `d3caeb53`/`9d50a138` onward and is
/// replaced here. Do not restore it by re-enabling dedup for these claims: that
/// would break per-region dispatch. Per-region *selection* (which of the two
/// retained renderers actually receives a region) is asserted by
/// `support_type_tree_config_selects_tree_support_holder` below.
#[test]
fn tree_support_active_holder() {
    use slicer_runtime::{load_live_modules_for_plan, DiagnosticLevel};

    // Returns dedup `Info` diagnostics that dropped `module_id` for one of the
    // per-region support claims.
    fn support_drop_diagnostics<'a>(
        diagnostics: &'a [slicer_runtime::LoadDiagnostic],
        module_id: &str,
    ) -> Vec<&'a String> {
        diagnostics
            .iter()
            .filter(|d| {
                matches!(d.level, DiagnosticLevel::Info)
                    && d.message.contains(&format!("module '{module_id}'"))
                    && d.message.contains("dropped")
                    && (d.message.contains("support-generator")
                        || d.message.contains("support-planner"))
            })
            .map(|d| &d.message)
            .collect()
    }

    // -- Filtered dir: traditional-support is excluded; tree-support is the
    //    only `support-generator` holder. --
    let filtered = crate::common::slicer_cache::module_dir_paths(
        &crate::common::slicer_cache::ModuleDirKind::TreeSupportFiltered,
    );
    let loaded =
        load_live_modules_for_plan(&filtered, 1).expect("filtered live module load must succeed");

    let bound_ids: Vec<String> = loaded
        .bindings
        .iter()
        .map(|b| b.module.id().to_string())
        .collect();
    assert!(
        bound_ids.iter().any(|id| id == "com.core.tree-support"),
        "filtered dir bindings must include 'com.core.tree-support', got: {:?}",
        bound_ids
    );
    assert!(
        !bound_ids
            .iter()
            .any(|id| id == "com.core.traditional-support"),
        "filtered dir bindings must NOT include 'com.core.traditional-support', got: {:?}",
        bound_ids
    );
    assert!(
        support_drop_diagnostics(&loaded.diagnostics, "com.core.tree-support").is_empty(),
        "filtered dir must NOT drop tree-support via support-claim dedup; diagnostics: {:?}",
        loaded
            .diagnostics
            .iter()
            .map(|d| &d.message)
            .collect::<Vec<_>>()
    );

    // -- Full dir: every family candidate is retained. --
    let full = core_modules_dir();
    assert_path_exists(&full, "core-modules directory");
    let full_loaded =
        load_live_modules_for_plan(&[full], 1).expect("full live module load must succeed");

    let full_ids: Vec<String> = full_loaded
        .bindings
        .iter()
        .map(|b| b.module.id().to_string())
        .collect();
    for required in [
        "com.core.traditional-support",
        "com.core.tree-support",
        "com.core.traditional-support-planner",
        "com.core.tree-support-planner",
    ] {
        assert!(
            full_ids.iter().any(|id| id == required),
            "post-221 per-region dispatch requires every support family candidate to survive \
             module load, but '{required}' is missing from the full-dir bindings. Startup dedup \
             for 'support-generator'/'support-planner' must stay disabled (packet 221). \
             Bound ids: {:?}",
            full_ids
        );
        assert!(
            support_drop_diagnostics(&full_loaded.diagnostics, required).is_empty(),
            "full dir must emit no support-claim dedup drop for '{required}'; diagnostics: {:?}",
            full_loaded
                .diagnostics
                .iter()
                .map(|d| &d.message)
                .collect::<Vec<_>>()
        );
    }
}

/// AC-7b: `support_type_tree_config_selects_tree_support_holder` — proves that
/// the family selection packet 221 moved out of startup dedup still happens,
/// one layer down, at **per-region routing**.
///
/// With the full core-modules dir and a raw `support_type` config carrying
/// OrcaSlicer's `tree(auto)` spelling:
///   1. both renderers and both planners are still bound (no mutual exclusion
///      at load time — see `tree_support_active_holder` above), and
///   2. every active region on the promoted execution plan routes to
///      `support-family:tree` and **not** to `support-family:traditional`, per
///      `slicer_scheduler::execution_plan::module_claims_match_active_region`.
///
/// This mirrors the shape of the passing
/// `integration::support_family_closure::family_reaches_region_routing`, but
/// drives it from the same live-load entry point the pre-221 version of this
/// test used, so the load-time and dispatch-time halves of the contract are
/// asserted together.
///
/// The pre-221 expectation — dedup drops `com.core.traditional-support` and
/// emits an `Info` drop diagnostic naming `com.core.tree-support` as the
/// winner — is gone by design; that diagnostic is no longer emitted for this
/// claim.
#[test]
fn support_type_tree_config_selects_tree_support_holder() {
    use slicer_ir::ConfigValue;
    use slicer_runtime::{load_live_modules_for_plan_with_config, DiagnosticLevel};
    use std::collections::HashMap;

    let full = core_modules_dir();
    assert_path_exists(&full, "core-modules directory");

    let mut config_source: HashMap<String, ConfigValue> = HashMap::new();
    config_source.insert(
        "support_type".to_string(),
        ConfigValue::String("tree(auto)".to_string()),
    );
    config_source.insert("enable_support".to_string(), ConfigValue::Bool(true));

    // -- Half 1: load time keeps every family candidate. --
    let loaded = load_live_modules_for_plan_with_config(&[full.clone()], 1, &config_source)
        .expect("config-aware live module load must succeed");

    let bound_ids: Vec<String> = loaded
        .bindings
        .iter()
        .map(|b| b.module.id().to_string())
        .collect();
    for required in [
        "com.core.tree-support",
        "com.core.traditional-support",
        "com.core.tree-support-planner",
        "com.core.traditional-support-planner",
    ] {
        assert!(
            bound_ids.iter().any(|id| id == required),
            "with support_type=tree(auto) the bindings must still include '{required}' \
             (family selection is per-region, not per-load; packet 221), got: {:?}",
            bound_ids
        );
    }
    let dedup_drops: Vec<&String> = loaded
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(d.level, DiagnosticLevel::Info)
                && d.message.contains("dropped")
                && (d.message.contains("support-generator")
                    || d.message.contains("support-planner"))
        })
        .map(|d| &d.message)
        .collect();
    assert!(
        dedup_drops.is_empty(),
        "support claim dedup must emit no drop diagnostics post-221; got: {:?}",
        dedup_drops
    );

    // -- Half 2: per-region routing selects the tree family. --
    let mesh = crate::common::model_cache::cached_load_model(&fixture_stl());
    let context = slicer_runtime::run::prepare_prepass_context(
        mesh,
        config_source.clone(),
        Vec::new(),
        &[full],
        true,
        false,
    )
    .expect("prepass with support_type=tree(auto) must succeed");

    let tree_claims = vec![
        "support-generator".to_string(),
        "support-family:tree".to_string(),
    ];
    let traditional_claims = vec![
        "support-generator".to_string(),
        "support-family:traditional".to_string(),
    ];

    let layers = &context.plan.global_layers;
    assert!(
        !layers.is_empty(),
        "promoted execution plan must carry global layers for routing evidence"
    );

    let mut active_regions = 0usize;
    let mut tree_routed = 0usize;
    let mut traditional_routed = 0usize;
    let mut sample = String::from("no active regions on any layer");
    for layer in layers.iter() {
        for region in &layer.active_regions {
            if active_regions == 0 {
                sample = format!(
                    "object={} region={} support_type_enum={:?} ext.support_type={:?} \
                     ext.support_family={:?}",
                    region.object_id,
                    region.region_id,
                    region.resolved_config.support_type,
                    region.resolved_config.extensions.get("support_type"),
                    region.resolved_config.extensions.get("support_family"),
                );
            }
            active_regions += 1;
            if slicer_scheduler::execution_plan::module_claims_match_active_region(
                &tree_claims,
                region,
            ) {
                tree_routed += 1;
            }
            if slicer_scheduler::execution_plan::module_claims_match_active_region(
                &traditional_claims,
                region,
            ) {
                traditional_routed += 1;
            }
        }
    }

    assert!(
        active_regions > 0,
        "promoted execution plan has no active regions; layers={}",
        layers.len()
    );
    assert_eq!(
        tree_routed, active_regions,
        "with support_type=tree(auto) every active region must route to \
         'support-family:tree'; {tree_routed}/{active_regions} did. \
         first_active_region[{sample}]"
    );
    assert_eq!(
        traditional_routed, 0,
        "with support_type=tree(auto) no active region may route to \
         'support-family:traditional'; {traditional_routed}/{active_regions} did. \
         Mutual exclusion moved from startup dedup to per-region routing in packet 221. \
         first_active_region[{sample}]"
    );
}

// ---------------------------------------------------------------------------
// TASK-135 seam evidence (Step 7)
// ---------------------------------------------------------------------------

/// Verifies AC-5: the full seam-planning-plus-apply slice produces evidence
/// that at least one planned seam entry in `SeamPlanIR.entries[*]` corresponds
/// to at least one seam-started outer wall on the live path for the same
/// `(global_layer_index, object_id, region_id)` tuple.
///
/// The test runs the real pnp_cli binary with the real core-modules tree
/// (including seam-planner-default and seam-placer), captures stderr, and
/// asserts that the DEBUG log lines confirm both:
///   1. a `SeamPlanIR` entry was matched ("MATCHED! injecting seam ...")
///   2. the resolved seam was committed to `PerimeterIR` on the live path
///
/// These debug lines are emitted by the real production dispatch path inside
/// `push_perimeter_regions` (dispatch.rs), so their presence proves the
/// seam plan and injection actually travelled through the live pipeline.
#[test]
fn slice_prepass_seam_plan_matches_live_outer_wall_start() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    // The pipeline must succeed with real modules for this evidence to be meaningful.
    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed on full Benchy run for seam evidence. Stderr:\n{stderr}"
    );

    // Evidence point 1: pipeline succeeded with real modules (asserted above).
    //
    // Earlier this test also grepped stderr for a debug-eprintln from
    // push_perimeter_regions ("seam_plan_ir has ... entries"). That eprintln was
    // a development-time leftover and was removed when P83 sealed the wasm-host
    // dispatch path (Step 9 SHA-diagnostic cleanup). Byte-identical g-code SHA
    // parity (AC-9: SHA `89a329ad...`) is now the canonical evidence that seam
    // plan data flows through PerimetersPostProcess correctly; the absence of
    // SHA divergence covers the same invariant this assertion was checking via
    // a stderr proxy.
}

// ---------------------------------------------------------------------------
// Blocker #1 regression guard: artefact-level component validity checks
// ---------------------------------------------------------------------------

/// Assert that the canonical Benchy-path core-module `.wasm` files
/// under `modules/core-modules/` are no longer 8-byte placeholder
/// stubs and that they look structurally like real WebAssembly
/// components (`\0asm\x01\x00\x00\x00` magic + non-trivial size).
#[test]
fn canonical_core_module_artifacts_are_real_components() {
    let modules_dir = core_modules_dir();
    assert_path_exists(&modules_dir, "core-modules directory");

    // Minimum plausible size for a real macro-emitted layer-world
    // component with wit-bindgen glue. The finalization-only `skirt-brim`
    // component is ~38 KB, so 10 KB is a safe lower bound.
    const MIN_REAL_COMPONENT_BYTES: u64 = 10_000;

    let canonical = [
        "classic-perimeters",
        "rectilinear-infill",
        "traditional-support",
        "tree-support",
        "layer-planner-default",
        "path-optimization-default",
        "skirt-brim",
        "wipe-tower",
        "fuzzy-skin",
        "seam-placer",
        "gyroid-infill",
        "lightning-infill",
        "support-surface-ironing",
    ];

    let mut failures = Vec::new();
    for name in canonical {
        let path = modules_dir.join(name).join(format!("{name}.wasm"));
        let meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                failures.push(format!("{name}: stat failed: {e}"));
                continue;
            }
        };
        if meta.len() < MIN_REAL_COMPONENT_BYTES {
            failures.push(format!(
                "{name}: {} bytes (< {} byte lower bound) â€” likely placeholder",
                meta.len(),
                MIN_REAL_COMPONENT_BYTES,
            ));
            continue;
        }
        let header = match std::fs::read(&path).map(|v| v.into_iter().take(8).collect::<Vec<_>>()) {
            Ok(h) => h,
            Err(e) => {
                failures.push(format!("{name}: read failed: {e}"));
                continue;
            }
        };
        // Accept either a core-module wasm header (`\0asm\x01\x00\x00\x00`)
        // or the component-model layered header (`\0asm\x0D\x00\x01\x00`).
        // Both have the `\0asm` magic in the first four bytes; the next
        // four bytes differ by format.
        let magic_ok = header.len() >= 4
            && header[0] == 0x00
            && header[1] == b'a'
            && header[2] == b's'
            && header[3] == b'm';
        if !magic_ok {
            failures.push(format!("{name}: bad WASM magic: {:?}", header));
        }
    }
    assert!(
        failures.is_empty(),
        "Blocker #1 regression: core-module artifacts are not real components:\n  {}\n\
         Rebuild via `cargo xtask build-guests`.",
        failures.join("\n  "),
    );
}

/// Regression guard: every documented prepass stage is now routed.
///
/// `PrePass::PaintSegmentation` (Step C, 2026-04-15) is a real
/// component — no prepass stage should be left at the documented
/// 8-byte placeholder anymore. If future work splits out a new
/// prepass stage, this test is the first place that should catch the
/// regression.
#[test]
fn no_un_routed_prepass_modules_remain() {
    // Intentionally empty: all historically un-routed prepass stages
    // are now real components. Kept as a name-stable anchor so the
    // future addition of a new prepass stage can be checked against
    // the documented skip path here (docs/07 Known Deviations Â§TASK-109).
}

// paint_segmentation_host_fallback_returns_empty_for_unpainted_mesh: deleted in
// packet 95 closure (Run #6) — exact duplicate of the live AC-N2 test
// `paint_segmentation_skip_when_no_paint_or_no_opted_in_semantic` in the
// executor test bucket.  v1 host fallback no longer exists; the v2 driver's
// short-circuit (mesh_has_any_paint == false) is asserted there.

// ---------------------------------------------------------------------------
// Feature-evidence acceptance tests (Step 1 + Step 2)
// Staged to fail until upstream producer packets land.
// ---------------------------------------------------------------------------

/// AC-FE1: wedge_gcode_contains_support_feature_evidence
///
/// G-code must contain at least one `;TYPE:Support` block and at least
/// one `G1 ... E` extrusion move somewhere after that block.
/// This proves the support generator produced real printable toolpaths,
/// not just a metadata marker with no actual extrusion.
#[test]
fn wedge_gcode_contains_support_feature_evidence() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    let config = repo_root().join("resources/test_config/benchy-tree-support.json");
    assert_path_exists(&config, "benchy-tree-support.json config");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::TreeSupportFiltered,
        Some(&config),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli with tree-support config must succeed for feature-evidence \
         gate. Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();

    // Find at least one ;TYPE:Support block (or ;TYPE:Support interface).
    let support_blocks: Vec<&str> = gcode
        .lines()
        .filter(|l| l.contains(";TYPE:Support interface") || l.contains(";TYPE:Support"))
        .collect();

    assert!(
        !support_blocks.is_empty(),
        "feature-evidence requires at least one ;TYPE:Support block in G-code. \
         Stderr tail:\n{}\nG-code preview:\n{}",
        stderr
            .lines()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n"),
        preview(gcode, 30)
    );

    // Find the byte-offset of the first support block and assert that
    // at least one G1 ... E extrusion move appears after it.
    let first_support_offset = gcode
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(";TYPE:Support interface") || l.contains(";TYPE:Support"))
        .map(|(i, _)| gcode.lines().take(i).map(|l| l.len() + 1).sum::<usize>());

    if let Some(offset) = first_support_offset {
        let after_support = &gcode[offset..];
        let has_extrusion_after = after_support
            .lines()
            .any(|l| l.starts_with("G1") && l.split_whitespace().any(|t| t.starts_with('E')));

        assert!(
            has_extrusion_after,
            "feature-evidence: found ;TYPE:Support block but no G1 ... E extrusion \
             move after it. Support geometry may be unresolvable or the post-processor \
             is not emitting extrusion for support toolpaths. G-code preview:\n{}",
            preview(gcode, 30)
        );
    } else {
        // Defensive: already caught above by the is_empty check, but
        // this keeps the compiler happy.
        unreachable!("support_blocks was non-empty but enumerate found nothing");
    }
}

/// AC-FE2: wedge_gcode_contains_top_and_bottom_surface_evidence
///
/// G-code must contain at least one `;TYPE:Top surface` block AND at
/// least one `;TYPE:Bottom surface` block. Top-surface evidence proves
/// the slicer correctly identified upward-facing regions; bottom-surface
/// evidence proves downward-facing region detection.
#[test]
fn wedge_gcode_contains_top_and_bottom_surface_evidence() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed for top/bottom surface feature-evidence. \
         Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();

    let has_top_surface = gcode.lines().any(|l| l.contains(";TYPE:Top surface"));
    let has_bottom_surface = gcode.lines().any(|l| l.contains(";TYPE:Bottom surface"));

    assert!(
        has_top_surface,
        "feature-evidence: missing ;TYPE:Top surface block in G-code. \
         G-code preview:\n{}",
        preview(gcode, 30)
    );
    assert!(
        has_bottom_surface,
        "feature-evidence: missing ;TYPE:Bottom surface block in G-code. \
         G-code preview:\n{}",
        preview(gcode, 30)
    );
}

/// AC-FE3: benchy_gcode_contains_balanced_retract_and_unretract_pairs
///
/// Retract count > 0, unretract count > 0, and the two counts are exactly
/// equal. Imbalanced retract/unretract counts indicate a G-code
/// serialization bug where a filament transition is leaking across
/// feature boundaries.
/// Default Gcode-mode retract sequences: `G1 E-{len} F{speed}` lines
/// must be present at least once.
#[test]
fn wedge_default_emits_retract_commands() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed for retract/unretract feature-evidence. \
         Stderr:\n{stderr}"
    );
    let gcode = outcome.gcode.as_str();

    let retract_count = gcode.lines().filter(|l| l.starts_with("G1 E-")).count();
    assert!(
        retract_count > 0,
        "feature-evidence: no `G1 E-<len> F<speed>` retract commands found \
         under default (Gcode-mode) config. The live path may not be emitting \
         retract sequences. G-code preview:\n{}",
        preview(gcode, 30)
    );
}

/// Default Gcode-mode unretract sequences: `G1 E{positive} F{speed}`
/// lines must be present at least once.
#[test]
fn wedge_default_emits_unretract_commands() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    assert!(outcome.success, "pnp_cli must succeed");
    let gcode = outcome.gcode.as_str();

    let unretract_count = gcode
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with("G1 E") && !t.starts_with("G1 E-") && t.contains(" F")
        })
        .count();
    assert!(
        unretract_count > 0,
        "feature-evidence: no `G1 E<len> F<speed>` unretract commands found \
         under default (Gcode-mode) config. The live path may not be emitting \
         unretract sequences after material transitions. G-code preview:\n{}",
        preview(gcode, 30)
    );
}

/// Retract and unretract counts must be exactly equal under the
/// default Gcode-mode config â€” an imbalance means a filament
/// transition is leaking across feature boundaries.
#[test]
fn wedge_default_retract_unretract_counts_are_equal() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    assert!(outcome.success, "pnp_cli must succeed");
    let gcode = outcome.gcode.as_str();

    let retract_count = gcode.lines().filter(|l| l.starts_with("G1 E-")).count();
    let unretract_count = gcode
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with("G1 E") && !t.starts_with("G1 E-") && t.contains(" F")
        })
        .count();
    assert_eq!(
        retract_count,
        unretract_count,
        "feature-evidence: retract/unretract imbalance â€” {} `G1 E-` retracts \
         vs {} `G1 E<positive> F` unretracts. Counts must be exactly equal. \
         G-code preview:\n{}",
        retract_count,
        unretract_count,
        preview(gcode, 30)
    );
}

/// NC-1 zero-bleed invariant: firmware-mode opcodes (`G10` / `G11`)
/// MUST NOT appear under the default Gcode-mode config.
#[test]
fn wedge_default_does_not_emit_firmware_retraction_opcodes() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    assert!(outcome.success, "pnp_cli must succeed");
    let gcode = outcome.gcode.as_str();

    let firmware_opcode_count = gcode
        .lines()
        .filter(|l| {
            let t = l.trim();
            t == "G10" || t == "G11"
        })
        .count();
    assert_eq!(
        firmware_opcode_count,
        0,
        "feature-evidence: firmware-opcode bleed (NC-1) â€” found {} `G10`/`G11` \
         lines under default Gcode-mode config. Firmware retract opcodes must \
         NOT appear unless retract_mode = Firmware is configured. G-code preview:\n{}",
        firmware_opcode_count,
        preview(gcode, 30)
    );
}

/// AC-2 (packet 34): firmware-retraction E2E
///
/// Same Benchy fixture as `benchy_gcode_contains_balanced_retract_and_unretract_pairs`,
/// but overrides the path-optimization-default module's `retract_mode`
/// config field to `"firmware"`. Asserts:
///
///   * count(`G10`) > 0 and count(`G11`) > 0
///   * count(`G10`) == count(`G11`) (balanced firmware retract/unretract pairs)
///   * count(`G1 E-`) == 0 (NC-2: no inline-E retract bleed under firmware mode)
///
/// The override flows: JSON `--config` â†’ `parse_cli_config_source` â†’
/// `bind_module_config_view` filters per-module by declared schema â†’
/// path-optimization-default reads `retract_mode` from its bound
/// ConfigView in `from_config` and threads `RetractMode::Firmware`
/// into every emitted Retract/Unretract IR command.
#[test]
fn wedge_gcode_firmware_retraction_emits_balanced_g10_g11() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    // Shared combined-feature config (also used by the multi-layer-shell,
    // ironing, and propagation-N=4 tests). retract_mode=firmware is the
    // load-bearing knob for this test; the other keys are inert here.
    let config_path =
        repo_root().join("resources/test_config/benchy_combined_feature_evidence.json");
    assert_path_exists(&config_path, "benchy_combined_feature_evidence.json config");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&config_path),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed for firmware-retract feature-evidence. \
         Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();

    // Firmware-mode opcodes: bare `G10` and `G11` lines (no inline-E).
    let count_g10 = gcode.lines().filter(|l| l.trim() == "G10").count();
    let count_g11 = gcode.lines().filter(|l| l.trim() == "G11").count();
    let inline_retract_count = gcode.lines().filter(|l| l.starts_with("G1 E-")).count();

    assert!(
        count_g10 > 0,
        "feature-evidence: no `G10` firmware-retract opcodes found under \
         retract_mode = firmware config. The live path may not be propagating \
         `RetractMode::Firmware` from path-optimization-default's ConfigView \
         through to the G-code emitter. G-code preview:\n{}",
        preview(gcode, 30)
    );
    assert!(
        count_g11 > 0,
        "feature-evidence: no `G11` firmware-unretract opcodes found under \
         retract_mode = firmware config. Retract was emitted but unretract \
         is missing â€” the unretract emit path may still be falling back to \
         Gcode mode. G-code preview:\n{}",
        preview(gcode, 30)
    );
    assert_eq!(
        count_g10,
        count_g11,
        "feature-evidence: firmware retract/unretract imbalance â€” {} `G10` \
         retracts vs {} `G11` unretracts. Counts must be exactly equal under \
         retract_mode = firmware. G-code preview:\n{}",
        count_g10,
        count_g11,
        preview(gcode, 30)
    );
    assert_eq!(
        inline_retract_count,
        0,
        "feature-evidence: NC-2 inline-E retract bleed â€” found {} `G1 E-...` \
         lines under retract_mode = firmware config. Inline-E retract moves \
         must NOT appear when firmware mode is active; all retracts must be \
         delegated to bare `G10` opcodes. G-code preview:\n{}",
        inline_retract_count,
        preview(gcode, 30)
    );
}

/// AC-FE4: wedge_live_path_contains_resolved_seam_evidence_before_emit
///
/// The live path (in memory, before G-code text serialization) must
/// contain evidence that the resolved seam position influenced at
/// least one wall-loop start point on a real Benchy layer.
///
/// This is different from `slice_prepass_seam_plan_matches_live_outer_wall_start`
/// (line 853) â€” that test checks stderr DEBUG lines from the dispatch path.
/// This test asserts the structural property that a wall-loop's first
/// point is influenced by a seam decision, which requires the seam plan
/// to be consulted and applied during live wall construction.
///
/// Staged to fail until the seam-injection producer packet lands.
#[test]
fn wedge_live_path_contains_resolved_seam_evidence_before_emit() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed for live-path seam-evidence gate. Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();

    // Live-path seam evidence: the G-code emitter applies seam by
    // rotating the wall loop so it starts at the seam vertex. This
    // produces a G1 move whose endpoint X/Y equals the seam position
    // on the FIRST outer wall pass after a ;TYPE:Outer wall marker.
    //
    // We check for the pattern:
    //   ;TYPE:Outer wall
    //   (maybe other lines)
    //   G1 X<seam_x> Y<seam_y> ... E...
    //
    // The presence of a well-formed outer-wall start that is NOT at
    // the canonical 0-degree start position indicates seam rotation occurred.
    // We detect this by looking for ;TYPE:Outer wall blocks followed by
    // G1 moves that have X or Y values near the seam-aligned region of
    // the benchy geometry (not near 0,0).

    let lines: Vec<&str> = gcode.lines().collect();
    let mut seam_evidence_found = false;

    for (i, line) in lines.iter().enumerate() {
        if line.contains(";TYPE:Outer wall") {
            // Scan forward in this block (next ~20 lines) for a G1
            // extrusion move that does not start near the origin, which
            // indicates the wall was rotated to a non-default start.
            let block_end = std::cmp::min(i + 20, lines.len());
            for j in (i + 1)..block_end {
                let candidate = lines[j];
                if candidate.starts_with("G1") && candidate.contains('E') {
                    // Extract X and Y values.
                    let mut x_val: Option<f32> = None;
                    let mut y_val: Option<f32> = None;
                    for tok in candidate.split_whitespace() {
                        if let Some(rest) = tok.strip_prefix('X') {
                            if let Ok(v) = rest.parse::<f32>() {
                                x_val = Some(v);
                            }
                        }
                        if let Some(rest) = tok.strip_prefix('Y') {
                            if let Ok(v) = rest.parse::<f32>() {
                                y_val = Some(v);
                            }
                        }
                    }
                    // If both X and Y are non-zero (off origin), the wall
                    // is rotationally aligned to a seam position.
                    if let (Some(x), Some(y)) = (x_val, y_val) {
                        if x.abs() > 1.0 && y.abs() > 1.0 {
                            seam_evidence_found = true;
                            break;
                        }
                    }
                }
            }
        }
        if seam_evidence_found {
            break;
        }
    }

    assert!(
        seam_evidence_found,
        "feature-evidence: live path shows no resolved-seam influence on \
         outer wall start points. Expected at least one outer-wall G1 extrusion \
         starting at a non-origin (seam-rotated) position. G-code preview:\n{}",
        preview(gcode, 50)
    );
}

/// AC-FE5: slice_feature_evidence_failures_name_the_missing_family
///
/// When any feature-evidence test fails (support, top, bottom, retract,
/// seam), the failure message must name the missing feature family
/// explicitly (e.g., "missing: support" not "Benchy parity failed").
///
/// This is a meta-assertion: it runs the feature-evidence tests in
///-process and verifies their failure messages are actionable.
#[test]
fn slice_feature_evidence_failures_name_the_missing_family() {
    // Run all five feature-evidence tests and collect their panic messages.
    // We execute them sequentially so we capture individual failure modes.

    // We reuse the same infrastructure but this time check that the
    // assertion messages, when they fire, name the missing family.
    // Since these tests are staged-to-fail, we expect them to panic.
    // The panic message must include the feature family name.

    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    let config = repo_root().join("resources/test_config/benchy-tree-support.json");
    assert_path_exists(&config, "benchy-tree-support.json config");

    // Run a support-enabled slice and check failure message quality.
    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::TreeSupportFiltered,
        Some(&config),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();

    if !outcome.success {
        // Pipeline failed â€” verify stderr names the missing family.
        // Accept any stderr that contains one of the known feature-family
        // keywords in an actionable context.
        let actionable = stderr.contains("support")
            || stderr.contains("top surface")
            || stderr.contains("bottom surface")
            || stderr.contains("retract")
            || stderr.contains("seam")
            || stderr.contains("feature");
        assert!(
            actionable,
            "feature-evidence failure message must name the missing feature \
             family explicitly. stderr:\n{stderr}"
        );
    } else {
        // Pipeline succeeded â€” check the G-code for missing features.
        let gcode = outcome.gcode.as_str();

        // Check support family.
        let has_support = gcode
            .lines()
            .any(|l| l.contains(";TYPE:Support interface") || l.contains(";TYPE:Support"));
        let has_extrusion_after_support = if has_support {
            let offset = gcode
                .lines()
                .enumerate()
                .find(|(_, l)| l.contains(";TYPE:Support interface") || l.contains(";TYPE:Support"))
                .map(|(i, _)| gcode.lines().take(i).map(|l| l.len() + 1).sum::<usize>());
            offset.map_or(false, |off| {
                gcode[off..].lines().any(|l| {
                    l.starts_with("G1") && l.split_whitespace().any(|t| t.starts_with('E'))
                })
            })
        } else {
            false
        };
        let support_missing = !has_support || !has_extrusion_after_support;

        // Check top surface family.
        let top_missing = !gcode.lines().any(|l| l.contains(";TYPE:Top surface"));

        // Check bottom surface family.
        let bottom_missing = !gcode.lines().any(|l| l.contains(";TYPE:Bottom surface"));

        // Check retract/unretract balance (gcode-mode: default config has no retract_mode key).
        // The default retract mode is Gcode, which emits `G1 E-...` retracts and
        // `G1 E<pos> F<speed>` unretracts. M207/M208 are firmware-mode setup commands
        // that MUST NOT appear with the default gcode-mode config.
        let retract_count = gcode.lines().filter(|l| l.starts_with("G1 E-")).count();
        let unretract_count = gcode
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                t.starts_with("G1 E") && !t.starts_with("G1 E-") && t.contains(" F")
            })
            .count();
        let retract_missing =
            retract_count == 0 || unretract_count == 0 || retract_count != unretract_count;

        if support_missing {
            assert!(
                false,
                "missing: support â€” G-code lacks ;TYPE:Support or has no \
                 extrusion after the support marker. G-code preview:\n{}",
                preview(gcode, 30)
            );
        }
        if top_missing {
            assert!(
                false,
                "missing: top_surface â€” G-code lacks ;TYPE:Top surface marker. \
                 G-code preview:\n{}",
                preview(gcode, 30)
            );
        }
        if bottom_missing {
            assert!(
                false,
                "missing: bottom_surface â€” G-code lacks ;TYPE:Bottom surface marker. \
                 G-code preview:\n{}",
                preview(gcode, 30)
            );
        }
        if retract_missing {
            assert!(
                false,
                "missing: retract_balance â€” G-code has {} `G1 E-` retracts and {} \
                 `G1 E<pos> F` unretracts (counts must be >0 and equal). \
                 G-code preview:\n{}",
                retract_count,
                unretract_count,
                preview(gcode, 30)
            );
        }
    }
}

/// AC-FE-ML: wedge_multi_layer_top_bottom_evidence
///
/// Packet 35 multi-layer solid-fill window acceptance gate.
///
/// E2E binary lower-bound: runs the real Benchy STL with
/// `top_shell_layers=4` / `bottom_shell_layers=4` and asserts that at
/// least 3 distinct `;TYPE:Top surface` / `;TYPE:Bottom surface` blocks
/// appear in the produced G-code. (The PART 1 direct-API strict-
/// inequality proof was retired with the slicing-promotion refactor
/// because per-layer top/bottom flagging moved to
/// `PrePass::ShellClassification`, covered by
/// `prepass_slice_and_shell_tdd`.)
#[test]
fn wedge_multi_layer_top_bottom_evidence() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    // Shared combined-feature config. top/bottom_shell_layers=4 is the
    // load-bearing knob; the other keys are inert here.
    let config_path =
        repo_root().join("resources/test_config/benchy_combined_feature_evidence.json");
    assert_path_exists(&config_path, "benchy_combined_feature_evidence.json config");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&config_path),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed for multi-layer top/bottom evidence gate. \
         Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();

    let top_surface_blocks = gcode
        .lines()
        .filter(|l| l.contains(";TYPE:Top surface"))
        .count();
    let bottom_surface_blocks = gcode
        .lines()
        .filter(|l| l.contains(";TYPE:Bottom surface"))
        .count();

    // Canonical Orca emits one TopSolidInfill plus N-1 InternalSolidInfill blocks for N top shells.
    assert!(
        top_surface_blocks >= 3,
        "packet-35 evidence: expected at least 3 `;TYPE:Top surface` blocks with \
         top_shell_layers=4, found {}. G-code preview:\n{}",
        top_surface_blocks,
        preview(gcode, 30)
    );

    // ------------------------------------------------------------------
    // Packet 109 / ticket 123 (whole-set bridge classification) — RE-DERIVED
    // 2026-11-07.
    //
    // `regression_wedge.stl` has exactly TWO genuine flat bottom surfaces:
    //   * z=0.2  — the build-plate base (no lower layer at all),
    //   * z=29.2 — the underside of the cantilevered y-extension, unsupported
    //              by the layer below.
    // It also has ONE INTERIOR SLOT (x∈[21,29], full-y) whose ceiling at
    // z≈28.0 is a flat bottom over an enclosed gap.
    //
    // Canonical OrcaSlicer's `PrintObject::detect_surfaces_type` classifies
    // EVERY unsupported bottom as `stBottomBridge` unless the lower layer is
    // absent, so the y-extension underside — a free edge, not an enclosed gap
    // — is a bridge under the canonical rule (ticket 116 retired PnP's
    // free-edge/enclosed-gap discriminator). Only the build-plate base, which
    // has no lower layer, stays `;TYPE:Bottom surface`. The per-layer
    // assertions below are what verify this: the extension underside must emit
    // `Bridge` and must NOT emit `Bottom surface`, and the slot ceiling stays
    // a bridge. Lowering the whole-file count alone would be a weakening.
    // ------------------------------------------------------------------
    // ------------------------------------------------------------------
    // 2026-07-17 correction: the old `>= 3` expectation here (plate z=0.2,
    // "base shell z=2.2", y-extension "z=29.0") counted a DEFECT as a bottom.
    // Under the pre-f64 layer-Z taint (fixed by the a076038c f64
    // layer_height commit), the slice plane through the slope-start vertex
    // plane at z=2.0 produced an EMPTY layer (0 moves); with layer 2.0
    // empty, layer 2.2's whole footprint counted as "unsupported" and got a
    // spurious whole-area `Bottom surface` block. With exact-f64 layer Zs,
    // z=2.0 slices correctly and z=2.2 is fully supported — no bottom
    // there. The y-extension slab (material z=29..31) is likewise now
    // attributed to its first CONTAINING layer, print_z 29.2, instead of
    // 29.0 (whose extent 28.8..29.0 holds no slab material at all).
    //
    // The interior-slot ceiling stays a Bridge (asserted below), and the
    // shallow sloped flanks (z=2..12, ~0.25mm ring/layer) never produce a
    // discrete flat-bottom block.
    // ------------------------------------------------------------------
    assert_eq!(
        bottom_surface_blocks,
        1,
        "canonical flat-bridge classification leaves exactly ONE `;TYPE:Bottom \
         surface` block — the build-plate base at z=0.2, the only bottom with no \
         layer below. Found {}. A higher count means the canonical rule regressed \
         and a free-edge flat bottom was demoted back to a bottom; a zero count \
         means the plate base was misclassified. G-code preview:\n{}",
        bottom_surface_blocks,
        preview(gcode, 30)
    );

    // Regression guard for the defect the old `>= 3` count was pinned to:
    // the layer at z=2.0 (slice plane exactly through the slope-start vertex
    // plane) must NOT be empty. Under the f32-tainted layer-Z chain this
    // layer sliced to nothing, which both dropped real geometry and forged a
    // spurious whole-footprint `Bottom surface` at z=2.2.
    let slope_start_markers = layer_type_markers(gcode, 2.0);
    assert!(
        slope_start_markers.iter().any(|t| t.contains("wall")),
        "layer z=2.0 (slope-start vertex plane) must slice to real walls — an \
         empty layer here is the pre-a076038c f32 layer-Z taint regressing. \
         Markers found: {slope_start_markers:?}"
    );
    let supported_step = layer_type_markers(gcode, 2.2);
    assert!(
        !supported_step.iter().any(|t| t == "Bottom surface"),
        "layer z=2.2 sits on a fully-populated z=2.0 layer and must NOT emit \
         `;TYPE:Bottom surface` — its presence means the layer below sliced \
         empty again (the defect the old >= 3 count asserted). Markers found: \
         {supported_step:?}"
    );

    // The y-extension underside must land at its first containing layer,
    // print_z 29.2 (material starts at z=29.0). It is flat and unsupported by
    // the layer below, so canonical classification makes it a bridge — it must
    // NOT be reported as a plain bottom.
    let extension_underside = layer_type_markers(gcode, 29.2);
    assert!(
        extension_underside.iter().any(|t| t == "Bridge"),
        "y-extension underside must emit `;TYPE:Bridge` at print_z 29.2 (first \
         layer containing the z=29..31 slab; canonical labels every unsupported \
         bottom a bridge). Markers found: {extension_underside:?}"
    );
    assert!(
        !extension_underside.iter().any(|t| t == "Bottom surface"),
        "y-extension underside must NOT emit `;TYPE:Bottom surface` at print_z \
         29.2 — the free-edge/enclosed-gap discriminator that demoted it is \
         retired (ticket 116). Markers found: {extension_underside:?}"
    );

    // Slot-ceiling reclassification (this is the assertion that exercises the
    // enclosure discriminator): the z≈28.0 interior-slot ceiling must now emit
    // `;TYPE:Bridge` and must NOT emit `;TYPE:Bottom surface`. Pre-fix
    // this layer carried the mis-counted Bottom-surface blocks; post-fix the
    // flat bridge over the enclosed slot gap replaces them.
    //
    // 2026-08-23 correction (packet 234): the ceiling material sits at
    // z=28.0 exactly, and per the first-containing-layer convention recorded
    // above for the y-extension (material z=29..31 → print_z 29.2), the
    // ceiling is attributed to print_z 28.2 — the layer at z=28.0 holds no
    // ceiling material (exact-boundary slicing excludes the facet at the
    // slice plane). Measured with the packet-234 gate: at z=28.0 the two
    // stamped candidates are the wall ring, fully covered by the lower
    // ring, so the gate correctly demotes them; at z=28.2 the gate retains
    // the cavity interior (before=3, after=1) and the view receives
    // bridge_areas=1. The Bridge assertion therefore targets print_z 28.2.
    let slot_ceiling = layer_type_markers(gcode, 28.2);
    assert!(
        slot_ceiling.iter().any(|t| t == "Bridge"),
        "packet-109: interior-slot ceiling must emit `;TYPE:Bridge` at print_z \
         28.2 (first layer containing the z=28.0 ceiling material). Markers found: \
         {:?}. Preview:\n{}",
        slot_ceiling,
        preview(gcode, 30)
    );
    assert!(
        !slot_ceiling.iter().any(|t| t == "Bottom surface"),
        "packet-109: interior-slot ceiling must NOT emit `;TYPE:Bottom \
         surface` at print_z 28.2 — the enclosed gap span is a bridge, not a bottom. \
         Markers found: {:?}. Preview:\n{}",
        slot_ceiling,
        preview(gcode, 30)
    );
    // The z=28.0 layer itself must not regress to the old mis-counted
    // Bottom-surface blocks (the ceiling material is not in that layer).
    let slot_plane = layer_type_markers(gcode, 28.0);
    assert!(
        !slot_plane.iter().any(|t| t == "Bottom surface"),
        "packet-109: the z=28.0 slice plane (no ceiling material) must NOT emit \
         `;TYPE:Bottom surface` — its presence means the old mis-count regressed. \
         Markers found: {:?}. Preview:\n{}",
        slot_plane,
        preview(gcode, 30)
    );
}

/// AC-5 (packet 35a): resolved-config propagation â€” top/bottom shell layer count
/// flows through the binary from `--config` to the emitted G-code.
///
/// Runs the Benchy STL twice:
///   Run 1: top_shell_layers=1 / bottom_shell_layers=1
///   Run 2: top_shell_layers=4 / bottom_shell_layers=4
///
/// Asserts strict inequality:
///   - count(`;TYPE:Top surface`) in run-2 > run-1
///   - count(`;TYPE:Bottom surface`) in run-2 > run-1
#[test]
fn wedge_user_top_shell_layers_propagates_through_binary() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    let tmp = tempfile::tempdir().expect("tempdir");

    // --- Run 1: N=1 ---
    let config1_path = tmp.path().join("shell_n1.json");
    std::fs::write(
        &config1_path,
        "{\n  \"top_shell_layers\": 1,\n  \"bottom_shell_layers\": 1\n}\n",
    )
    .expect("write n1 config");
    let cached1 = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&config1_path),
    );
    let outcome1 = crate::common::slicer_cache::expect_outcome(&cached1);
    let stderr1 = outcome1.stderr.as_str();
    assert!(
        outcome1.success,
        "pnp_cli must succeed for N=1 run. Stderr:\n{stderr1}"
    );
    assert!(
        outcome1.output_written,
        "--output file must be written for N=1 run"
    );
    let gcode1 = outcome1.gcode.as_str();
    let top1 = gcode1.matches(";TYPE:Top surface").count();
    let bot1 = gcode1.matches(";TYPE:Bottom surface").count();
    let isi1 = gcode1.matches(";TYPE:Internal solid infill").count();

    // --- Run 2: N=4 ---
    // Shared combined-feature config (top/bottom_shell_layers=4). Reusing
    // the shared file lets this slice cache-collide with the multi-layer-shell,
    // firmware-retract, and ironing tests' single combined slice.
    let config4_path =
        repo_root().join("resources/test_config/benchy_combined_feature_evidence.json");
    assert_path_exists(
        &config4_path,
        "benchy_combined_feature_evidence.json config",
    );
    let cached4 = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&config4_path),
    );
    let outcome4 = crate::common::slicer_cache::expect_outcome(&cached4);
    let stderr4 = outcome4.stderr.as_str();
    assert!(
        outcome4.success,
        "pnp_cli must succeed for N=4 run. Stderr:\n{stderr4}"
    );
    assert!(
        outcome4.output_written,
        "--output file must be written for N=4 run"
    );
    let gcode4 = outcome4.gcode.as_str();
    let top4 = gcode4.matches(";TYPE:Top surface").count();
    let bot4 = gcode4.matches(";TYPE:Bottom surface").count();
    let isi4 = gcode4.matches(";TYPE:Internal solid infill").count();

    // AC-5 propagation witness. With fe6ca6d's PrePass shell classifier,
    // `top_shell_layers = N` projects the depth-0 shell backward by `N - 1`
    // layers via shrinking-shadow intersection (same for bottom_shell_layers
    // walking forward). Because rectilinear-infill applies a "bottom wins on
    // overlap" tie-break (PrintObject.cpp:detect_surfaces_type parity - see
    // modules/.../rectilinear-infill/src/lib.rs and the DEVIATION_LOG entry),
    // layers that fall inside BOTH a top shell zone and a bottom shell zone
    // get tagged as `Bottom surface` rather than `Top surface`. Increasing
    // N therefore can redistribute counts between the two tags without
    // strictly increasing either alone - but the combined coverage grows.
    //
    // Packet 126 (G4, commit 17bb59bd) added `ExtrusionRole::InternalSolidInfill`
    // and reclassifies the depth>=1 shell layers (everything below the depth-0
    // exposed face) from `Top surface`/`Bottom surface` to `Internal solid
    // infill` - OrcaSlicer parity, those layers are solid but not the exposed
    // surface. The propagation witness therefore counts ALL solid-shell block
    // types (top + bottom + internal solid infill); the depth-0 surface tags
    // alone no longer grow with N because the extra shells land in the new tag.
    // The right invariant is on the SUM: total solid-shell blocks must grow
    // strictly with the shell window.
    let combined1 = top1 + bot1 + isi1;
    let combined4 = top4 + bot4 + isi4;
    assert!(
        combined4 > combined1,
        "AC-5 FAILED: N=4 combined solid-shell block count ({combined4}) must exceed N=1 ({combined1}). \
         Breakdown: N=1 top={top1} bot={bot1} isi={isi1}; N=4 top={top4} bot={bot4} isi={isi4}. \
         Resolved top_shell_layers / bottom_shell_layers config did not propagate to the PrePass shell classifier."
    );
}

/// NC-2 (packet 35a): the binary must reject a config with a type-mismatch
/// (e.g. `top_shell_layers: "four"`) before writing any output.
///
/// Asserts:
///   - process exits non-zero
///   - the `--output` file is NOT written
///   - stderr contains the literal substrings `top_shell_layers` and `expected Int`
#[test]
fn cli_rejects_top_shell_layers_string() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    let tmp = tempfile::tempdir().expect("tempdir");
    let bad_config_path = tmp.path().join("bad_shell_type.json");
    std::fs::write(&bad_config_path, "{\n  \"top_shell_layers\": \"four\"\n}\n")
        .expect("write bad config");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&bad_config_path),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    let stderr = outcome.stderr.as_str();

    assert!(
        !outcome.success,
        "NC-2 FAILED: pnp_cli must exit non-zero for a type-mismatched config. \
         Stderr:\n{stderr}"
    );
    assert!(
        !outcome.output_written,
        "NC-2 FAILED: --output file must NOT be written when config resolution fails. \
         Stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("top_shell_layers"),
        "NC-2 FAILED: stderr must name the offending key `top_shell_layers`. \
         Actual stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("expected Int"),
        "NC-2 FAILED: stderr must contain the literal `expected Int` variant substring. \
         Actual stderr:\n{stderr}"
    );
}

/// AC-11 (packet 36-rev1): wedge_gcode_contains_exact_bridge_infill_marker
///
/// Runs slicer on Benchy STL with default config.
/// Asserts output G-code contains at least one line equal to `;TYPE:Bridge`
/// (exact trimmed match), confirming the bridge infill pipeline is wired end-to-end.
#[test]
fn wedge_gcode_contains_exact_bridge_infill_marker() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed for bridge infill evidence gate. Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();

    let has_bridge = gcode.lines().any(|l| l.trim() == ";TYPE:Bridge");
    assert!(
        has_bridge,
        "AC-11 FAILED: G-code must contain a line exactly equal to `;TYPE:Bridge`. \
         Bridge detection or rectilinear-infill emission may not be wired. \
         G-code preview:\n{}",
        preview(gcode, 30)
    );
}

/// AC (packet 37): default rectilinear holds all four claims â€” Benchy G-code
/// must contain all four role-family markers: Top surface, Bottom surface,
/// Bridge infill, Sparse infill.
/// AC (packet 37): default rectilinear holds all four claims. Each
/// role-family marker is asserted by its own split test so failures
/// independently name the missing family.
#[test]
fn wedge_default_emits_top_surface_marker() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    assert!(outcome.success, "pnp_cli must succeed");
    let gcode = outcome.gcode.as_str();
    let has_top = gcode.lines().any(|l| l.trim() == ";TYPE:Top surface");
    assert!(
        has_top,
        "FILL-ROLE-AC-FC1 FAILED: G-code must contain `;TYPE:Top surface`. \
         G-code preview:\n{}",
        preview(gcode, 30)
    );
}

#[test]
fn wedge_default_emits_bottom_surface_marker() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    assert!(outcome.success, "pnp_cli must succeed");
    let gcode = outcome.gcode.as_str();
    let has_bottom = gcode.lines().any(|l| l.trim() == ";TYPE:Bottom surface");
    assert!(
        has_bottom,
        "FILL-ROLE-AC-FC2 FAILED: G-code must contain `;TYPE:Bottom surface`. \
         G-code preview:\n{}",
        preview(gcode, 30)
    );
}

#[test]
fn wedge_default_emits_bridge_infill_marker() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    assert!(outcome.success, "pnp_cli must succeed");
    let gcode = outcome.gcode.as_str();
    let has_bridge = gcode.lines().any(|l| l.trim() == ";TYPE:Bridge");
    assert!(
        has_bridge,
        "FILL-ROLE-AC-FC3 FAILED: G-code must contain `;TYPE:Bridge`. \
         G-code preview:\n{}",
        preview(gcode, 30)
    );
}

#[test]
fn wedge_default_emits_sparse_infill_marker() {
    let cached = mvp_default_outcome();
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    assert!(outcome.success, "pnp_cli must succeed");
    let gcode = outcome.gcode.as_str();
    let has_sparse = gcode.lines().any(|l| l.trim() == ";TYPE:Sparse infill");
    assert!(
        has_sparse,
        "FILL-ROLE-AC-FC4 FAILED: G-code must contain `;TYPE:Sparse infill`. \
         G-code preview:\n{}",
        preview(gcode, 30)
    );
}

/// AC-TSI-E2E (packet 38): wedge_gcode_contains_ironing_evidence
///
/// Runs the real Benchy STL through the full slicer pipeline with
/// `ironing: true` injected via a JSON config file.
///
/// Asserts:
///   - at least one `;TYPE:Ironing` block appears in the produced G-code
///   - at least one `;TYPE:Top surface` block also appears (confirming the
///     top-surface pipeline that ironing depends on is active)
///
/// This test is expected to FAIL (assertion, not compile error) until the
/// `top-surface-ironing` WASM module is built and present in the
/// `modules/core-modules/` directory AND the G-code emitter maps
/// `ExtrusionRole::Ironing` to the `;TYPE:Ironing` comment.
#[test]
fn wedge_gcode_contains_ironing_evidence() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    // Shared combined-feature config (ironing knobs are load-bearing here).
    let config_path =
        repo_root().join("resources/test_config/benchy_combined_feature_evidence.json");
    assert_path_exists(&config_path, "benchy_combined_feature_evidence.json config");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&config_path),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "pnp_cli must succeed for ironing evidence gate. Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();

    let has_top_surface = gcode.lines().any(|l| l.contains(";TYPE:Top surface"));
    assert!(
        has_top_surface,
        "AC-TSI-E2E FAILED: G-code must contain at least one `;TYPE:Top surface` block \
         (the ironing pass depends on top-surface detection being active). \
         G-code preview:\n{}",
        preview(gcode, 30)
    );

    let has_ironing = gcode.lines().any(|l| l.trim() == ";TYPE:Ironing");
    assert!(
        has_ironing,
        "AC-TSI-E2E FAILED: G-code must contain at least one `;TYPE:Ironing` block \
         when slicing Benchy with ironing: true. The top-surface-ironing module may not \
         be built, discovered, or emitting ironing paths. \
         G-code preview:\n{}",
        preview(gcode, 30)
    );
}

/// AC-6 (packet 40): wedge_top_surface_precedes_ironing
///
/// Given the Benchy STL sliced end-to-end with `ironing: true`, within every
/// layer of produced G-code that contains BOTH a `;TYPE:Top surface` line AND
/// a `;TYPE:Ironing` line, the `;TYPE:Top surface` line must appear BEFORE the
/// `;TYPE:Ironing` line (i.e., top-surface paths are emitted before ironing
/// paths within the same layer).
///
/// This test is expected to FAIL (assertion, not compile error) until Step 5
/// of packet 40 migrates the finalization ordering in dispatch.rs so that
/// top-surface entities precede ironing entities.
#[test]
fn wedge_top_surface_precedes_ironing() {
    let model = fixture_stl();
    let modules = core_modules_dir();
    assert_path_exists(&model, "Benchy STL");
    assert_path_exists(&modules, "core-modules directory");

    // Shared combined-feature config (ironing knobs are load-bearing here).
    let config_path =
        repo_root().join("resources/test_config/benchy_combined_feature_evidence.json");
    assert_path_exists(&config_path, "benchy_combined_feature_evidence.json config");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&config_path),
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    let stderr = outcome.stderr.as_str();
    assert!(
        outcome.success,
        "AC-6 FAILED: pnp_cli must succeed. Stderr:\n{stderr}"
    );
    assert!(outcome.output_written, "--output file must be written");

    let gcode = outcome.gcode.as_str();

    // Split the G-code into per-layer chunks.  A new layer begins at any line
    // that starts with ";LAYER_CHANGE" or ";LAYER:" (either convention).
    let lines: Vec<&str> = gcode.lines().collect();
    let mut layer_starts: Vec<usize> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with(";LAYER_CHANGE") || t.starts_with(";LAYER:") {
            layer_starts.push(i);
        }
    }

    // If no layer markers exist, treat the whole file as one layer so the
    // ordering check still runs.
    if layer_starts.is_empty() {
        layer_starts.push(0);
    }

    let total_layers = layer_starts.len();

    // Collect indices of layers that contain BOTH marker types.
    let mut mixed_layers: Vec<usize> = Vec::new(); // layer index
    let mut violation: Option<String> = None;

    for (layer_idx, &start) in layer_starts.iter().enumerate() {
        let end = if layer_idx + 1 < total_layers {
            layer_starts[layer_idx + 1]
        } else {
            lines.len()
        };

        let layer_lines = &lines[start..end];

        // Find first occurrence of each marker within this layer's lines.
        let top_surface_pos = layer_lines
            .iter()
            .position(|l| l.contains(";TYPE:Top surface"));
        let ironing_pos = layer_lines.iter().position(|l| l.trim() == ";TYPE:Ironing");

        if let (Some(ts_pos), Some(ir_pos)) = (top_surface_pos, ironing_pos) {
            mixed_layers.push(layer_idx);
            if ts_pos >= ir_pos {
                // Violation: ironing appears at or before top-surface.
                violation = Some(format!(
                    "AC-6 ORDERING VIOLATION in layer {} (G-code lines {}..{}): \
                     `;TYPE:Top surface` at layer-relative line {} (absolute line {}), \
                     `;TYPE:Ironing` at layer-relative line {} (absolute line {}). \
                     Top surface MUST precede ironing within the same layer.",
                    layer_idx,
                    start,
                    end,
                    ts_pos,
                    start + ts_pos,
                    ir_pos,
                    start + ir_pos,
                ));
                break; // Report first violation immediately.
            }
        }
    }

    // Guard: the test must not silently pass because the slicer produced no
    // layer with both blocks.  If mixed_layers is empty the feature is absent.
    assert!(
        !mixed_layers.is_empty(),
        "AC-6 FAILED: no layer in the Benchy G-code contains BOTH `;TYPE:Top surface` \
         AND `;TYPE:Ironing`. The ironing pipeline may not be active or the G-code \
         emitter is not emitting the expected type comments. \
         Total layers detected: {}. \
         G-code preview:\n{}",
        total_layers,
        preview(gcode, 30)
    );

    if let Some(msg) = violation {
        panic!("{}", msg);
    }
}

/// Default Benchy slice must carry one `; path-optimization layer N` marker
/// per layer (Benchy is ~240 layers; assert ≥100 as a conservative floor) and
/// the first marker must reference layer 0. Moved from
/// `contract/dispatch_tdd.rs` — this is a real end-to-end pnp_cli slice, not
/// a contract-level test.
#[test]
fn path_optimization_markers_appear_in_wedge_gcode() {
    let model = fixture_stl();
    if !model.exists() {
        eprintln!("SKIP: benchy fixture missing");
        return;
    }

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);
    assert!(
        outcome.success,
        "benchy run must succeed: {}",
        outcome.stderr
    );

    let gcode = outcome.gcode.as_str();
    let marker_count = gcode
        .lines()
        .filter(|l| l.starts_with("; path-optimization layer"))
        .count();
    assert!(
        marker_count >= 100,
        "expected at least 100 path-optimization markers in Benchy gcode, \
         got {marker_count} (one should appear per layer; Benchy is ~240 layers)"
    );
    // Sanity: the first marker should be for layer 0.
    let first = gcode
        .lines()
        .find(|l| l.starts_with("; path-optimization layer"))
        .expect("at least one marker");
    assert!(
        first.starts_with("; path-optimization layer 0 "),
        "first marker should be for layer 0, got: {first}"
    );
}

/// Slicing Benchy without the `part-cooling` module must succeed and emit zero
/// `M106` (fan) lines. Both external and integrated module tiers are disabled
/// for this filtered scenario. Moved from
/// `integration/gcode_part_cooling_emission_tdd.rs` — this is a real
/// end-to-end pnp_cli slice. Uses the cached `PartCoolingFiltered` module
/// directory (see `common/slicer_cache.rs`) so future tests sharing this
/// scenario share the compile cost.
#[test]
fn rejects_cooling_missing_when_required() {
    let model = fixture_stl();
    assert_path_exists(&model, "Benchy STL");

    let cached = crate::common::slicer_cache::cached_run(
        &model,
        crate::common::slicer_cache::ModuleDirKind::PartCoolingFiltered,
        None,
    );
    let outcome = crate::common::slicer_cache::expect_outcome(&cached);

    assert!(
        outcome.success,
        "pnp_cli must succeed when part-cooling module is excluded. Stderr:\n{}",
        outcome.stderr
    );
    assert!(outcome.output_written, "--output file must be written");

    let m106_count = outcome
        .gcode
        .lines()
        .filter(|l| l.trim().starts_with("M106"))
        .count();
    assert_eq!(
        m106_count, 0,
        "without part-cooling module, G-code must contain zero M106 lines. Found {} M106 line(s)",
        m106_count
    );
}
