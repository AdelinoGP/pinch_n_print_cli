//! `RegionMap` must honor per-paint-semantic `ResolvedConfig`
//! overrides on the live path.
//!
//! Fixture: cube_4color.3mf stores its paint strokes under the
//! `paint_color="..."` attribute, which the loader maps to
//! `PaintSemantic::Material`; the override key is
//! `paint_config:material:wall_loops`.
//!
//! The test pins the override semantically. Two in-process
//! `run_slice_with_collector` runs share the cached mesh (baseline
//! `wall_loops = 2`; override `+ paint_config:material:wall_loops = 5`). The
//! override run's `SliceOutcome.region_map` must carry at least one painted
//! region whose `variant_chain` holds a `("material", _)` pair and whose
//! resolved `wall_loops` is `5`, and that same entry's
//! `RegionPlan.paint_overrides[PaintSemantic::Material]` must resolve `5` too.
//! The baseline run's map must hold no region at `5`, so the difference is
//! attributable to the override and not to the fixture.
//!
//! G-code-level wall counts are still not asserted: the painted region geometry
//! cannot fit the requested override, and the emitter writes one config block
//! per print rather than per region (the per-region truth lives in the region
//! map this test reads).
//!
//! Both `cached_run` success assertions stay: they cover the CLI JSON parse
//! path for the same override key, which the in-process run does not exercise.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;

use slicer_ir::{ConfigValue, PaintSemantic, RegionKey};
use slicer_runtime::run::{run_slice_with_collector, SliceRunOptions};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repo root canonicalize")
}

fn cube_4color_3mf() -> PathBuf {
    repo_root().join("resources/cube_4color.3mf")
}

/// The two run configs.
///
/// Derivation of the keys, from the fixture and the loader (not from this
/// test's own output):
/// - `cube_4color.3mf` paints with `paint_color`; the loader maps that attribute
///   to `PaintSemantic::Material` (`crates/slicer-model-io/src/loader.rs`).
/// - `PaintSemantic::Material` serializes to the namespace string `material`
///   (`paint_semantic_namespace_key`, `crates/slicer-scheduler/src/config_resolution.rs`),
///   so the override key is `paint_config:material:wall_loops`.
/// - `RegionKey.variant_chain` stores that same namespace string
///   (`crates/slicer-core/src/algos/region_mapping.rs`), which is what the
///   `("material", _)` pin below matches.
fn painted_config(with_material_override: bool) -> HashMap<String, ConfigValue> {
    let mut config = HashMap::from([("wall_loops".to_string(), ConfigValue::Int(2))]);
    if with_material_override {
        config.insert(
            "paint_config:material:wall_loops".to_string(),
            ConfigValue::Int(5),
        );
    }
    config
}

/// One in-process slice over the cached fixture mesh, with the same module tree
/// the CLI run uses (`modules/core-modules`, no default paths).
fn slice_in_process(config: HashMap<String, ConfigValue>) -> slicer_runtime::run::SliceOutcome {
    let painted = cube_4color_3mf();
    let mesh = crate::common::model_cache::cached_load_model(&painted);
    run_slice_with_collector(
        SliceRunOptions {
            mesh,
            model_label: painted.display().to_string(),
            module_dirs: vec![repo_root().join("modules/core-modules")],
            no_default_module_paths: true,
            config_overrides: config,
            ..SliceRunOptions::default()
        },
        None,
    )
    .expect("in-process slice of cube_4color.3mf must succeed")
}

/// Keys whose `variant_chain` carries a `("material", _)` pair.
fn material_variant_keys(region_map: &slicer_ir::RegionMapIR) -> Vec<&RegionKey> {
    region_map
        .entries
        .keys()
        .filter(|key| {
            key.variant_chain
                .iter()
                .any(|(semantic, _)| semantic == "material")
        })
        .collect()
}

// ---------------------------------------------------------------------------
// E2E: paint_config:<semantic>:<key> must change the painted region's resolved
// config on the live path, not merely parse.
// ---------------------------------------------------------------------------

#[test]
fn paint_config_override_changes_painted_region_wall_loops() {
    let painted = cube_4color_3mf();
    assert!(
        painted.exists(),
        "painted cube 3MF fixture missing at {}",
        painted.display()
    );

    let tmp = tempfile::tempdir().expect("tempdir");

    let baseline_cfg_path = tmp.path().join("baseline.json");
    std::fs::write(
        &baseline_cfg_path,
        br#"{
  "wall_loops": 2
}"#,
    )
    .expect("write baseline config");

    let override_cfg_path = tmp.path().join("override.json");
    std::fs::write(
        &override_cfg_path,
        br#"{
  "wall_loops": 2,
  "paint_config:material:wall_loops": 5
}"#,
    )
    .expect("write override config");

    // --- CLI JSON parse path (unchanged; this is what `cached_run` covers) ---
    let baseline_cached = crate::common::slicer_cache::cached_run(
        &painted,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&baseline_cfg_path),
    );
    let baseline_outcome = crate::common::slicer_cache::expect_outcome(&baseline_cached);
    assert!(
        baseline_outcome.success,
        "baseline slice must succeed; stderr:\n{}",
        baseline_outcome.stderr
    );

    let override_cached = crate::common::slicer_cache::cached_run(
        &painted,
        crate::common::slicer_cache::ModuleDirKind::CoreModules,
        Some(&override_cfg_path),
    );
    let override_outcome = crate::common::slicer_cache::expect_outcome(&override_cached);
    assert!(
        override_outcome.success,
        "override slice must succeed (paint_config namespace must parse cleanly); stderr:\n{}",
        override_outcome.stderr
    );

    // --- In-process semantic path: what the region map actually resolved ---
    let baseline_run = slice_in_process(painted_config(false));
    let override_run = slice_in_process(painted_config(true));

    let baseline_map = baseline_run
        .region_map
        .as_ref()
        .expect("baseline slice's prepass must commit a region map");
    let baseline_at_five = baseline_map
        .entries
        .keys()
        .filter(|key| baseline_map.config_for(key).wall_loops == 5)
        .count();
    assert_eq!(
        baseline_at_five,
        0,
        "baseline region map must have no region resolving wall_loops == 5 \
         (entries={}, material-variant entries={})",
        baseline_map.entries.len(),
        material_variant_keys(baseline_map).len()
    );

    let override_map = override_run
        .region_map
        .as_ref()
        .expect("override slice's prepass must commit a region map");
    let material_variants = material_variant_keys(override_map);
    let hits: Vec<&RegionKey> = material_variants
        .iter()
        .copied()
        .filter(|key| override_map.config_for(key).wall_loops == 5)
        .collect();
    assert!(
        !hits.is_empty(),
        "override region map must have at least 1 material-variant region \
         resolving wall_loops == 5 (entries={}, material-variant entries={}, \
         entries at 5={})",
        override_map.entries.len(),
        material_variants.len(),
        override_map
            .entries
            .keys()
            .filter(|key| override_map.config_for(key).wall_loops == 5)
            .count()
    );

    // The effective config and the recorded paint override agree on the same
    // entry: the `paint_config:` delta reached `RegionPlan.paint_overrides` and
    // was applied to the painted region's resolved config.
    let hit = hits[0];
    let plan = override_map
        .entries
        .get(hit)
        .expect("hit key must be present in the region map");
    let paint_override = plan
        .paint_overrides
        .get(&PaintSemantic::Material)
        .expect("material paint override must be recorded on the painted region");
    assert_eq!(
        paint_override.wall_loops, 5,
        "paint_overrides[PaintSemantic::Material].wall_loops must be 5 for {hit:?}"
    );
    assert_eq!(
        override_map.config_for(hit).wall_loops,
        5,
        "effective config_for(hit).wall_loops must be 5 for {hit:?}"
    );
}

// ---------------------------------------------------------------------------
// E2E (AC-5): the `paint_config:<semantic>:` namespace segment is
// `PaintSemantic::key()`. A FuzzySkin-painted object authoring
// `paint_config:fuzzy_skin:wall_loops = 5` must resolve the override on the
// painted region while the base region keeps the global `wall_loops = 2`.
// ---------------------------------------------------------------------------

fn cube_fuzzy_painted_3mf() -> PathBuf {
    repo_root().join("resources/cube_fuzzyPainted.3mf")
}

/// The two run configs for the fuzzy fixture. `cube_fuzzyPainted.3mf` carries
/// only FuzzySkin paint, which the loader maps to `PaintSemantic::FuzzySkin`
/// (`crates/slicer-model-io/src/loader.rs`), whose registry key is
/// `fuzzy_skin` — so the override key is `paint_config:fuzzy_skin:wall_loops`.
fn fuzzy_painted_config(with_fuzzy_override: bool) -> HashMap<String, ConfigValue> {
    let mut config = HashMap::from([("wall_loops".to_string(), ConfigValue::Int(2))]);
    if with_fuzzy_override {
        config.insert(
            "paint_config:fuzzy_skin:wall_loops".to_string(),
            ConfigValue::Int(5),
        );
    }
    config
}

/// Path-parameterised sibling of `slice_in_process` (which stays pinned to
/// the material fixture for the existing test above).
fn slice_in_process_on(
    model: &PathBuf,
    config: HashMap<String, ConfigValue>,
) -> slicer_runtime::run::SliceOutcome {
    let mesh = crate::common::model_cache::cached_load_model(model);
    run_slice_with_collector(
        SliceRunOptions {
            mesh,
            model_label: model.display().to_string(),
            module_dirs: vec![repo_root().join("modules/core-modules")],
            no_default_module_paths: true,
            config_overrides: config,
            ..SliceRunOptions::default()
        },
        None,
    )
    .expect("in-process slice must succeed")
}

/// Keys whose `variant_chain` carries a `("fuzzy_skin", _)` pair.
fn fuzzy_variant_keys(region_map: &slicer_ir::RegionMapIR) -> Vec<&RegionKey> {
    region_map
        .entries
        .keys()
        .filter(|key| {
            key.variant_chain
                .iter()
                .any(|(semantic, _)| semantic == "fuzzy_skin")
        })
        .collect()
}

#[test]
fn paint_config_key_matches_the_registry_spelling() {
    let painted = cube_fuzzy_painted_3mf();
    assert!(
        painted.exists(),
        "fuzzy-painted cube 3MF fixture missing at {}",
        painted.display()
    );

    let baseline_run = slice_in_process_on(&painted, fuzzy_painted_config(false));
    let override_run = slice_in_process_on(&painted, fuzzy_painted_config(true));

    let baseline_map = baseline_run
        .region_map
        .as_ref()
        .expect("baseline slice's prepass must commit a region map");
    let baseline_at_five = baseline_map
        .entries
        .keys()
        .filter(|key| baseline_map.config_for(key).wall_loops == 5)
        .count();
    assert_eq!(
        baseline_at_five,
        0,
        "baseline region map must have no region resolving wall_loops == 5 \
         (entries={}, fuzzy-variant entries={})",
        baseline_map.entries.len(),
        fuzzy_variant_keys(baseline_map).len()
    );

    let override_map = override_run
        .region_map
        .as_ref()
        .expect("override slice's prepass must commit a region map");
    let fuzzy_variants = fuzzy_variant_keys(override_map);
    let hits: Vec<&RegionKey> = fuzzy_variants
        .iter()
        .copied()
        .filter(|key| override_map.config_for(key).wall_loops == 5)
        .collect();
    assert!(
        !hits.is_empty(),
        "override region map must have at least 1 fuzzy_skin-variant region \
         resolving wall_loops == 5 (entries={}, fuzzy-variant entries={})",
        override_map.entries.len(),
        fuzzy_variants.len()
    );

    // The base (unpainted) region keeps the global wall_loops = 2: the
    // override is scoped to the fuzzy_skin namespace only.
    let base_keys: Vec<&RegionKey> = override_map
        .entries
        .keys()
        .filter(|key| key.variant_chain.is_empty())
        .collect();
    assert!(
        !base_keys.is_empty(),
        "override region map must carry a base (unpainted) region"
    );
    for key in &base_keys {
        assert_eq!(
            override_map.config_for(key).wall_loops,
            2,
            "base region {key:?} must keep wall_loops == 2 under the fuzzy_skin override"
        );
    }

    // The effective config and the recorded paint override agree on the same
    // entry: the `paint_config:fuzzy_skin:` delta reached
    // `RegionPlan.paint_overrides` keyed by `PaintSemantic::FuzzySkin`.
    let hit = hits[0];
    let plan = override_map
        .entries
        .get(hit)
        .expect("hit key must be present in the region map");
    let paint_override = plan
        .paint_overrides
        .get(&PaintSemantic::FuzzySkin)
        .expect("fuzzy_skin paint override must be recorded on the painted region");
    assert_eq!(
        paint_override.wall_loops, 5,
        "paint_overrides[PaintSemantic::FuzzySkin].wall_loops must be 5 for {hit:?}"
    );
    assert_eq!(
        override_map.config_for(hit).wall_loops,
        5,
        "effective config_for(hit).wall_loops must be 5 for {hit:?}"
    );
}
