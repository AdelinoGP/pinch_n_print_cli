//! Tests for numeric `[min, max]` bounds enforcement on CLI-sourced config
//! values. The bounds are declared in module manifest `[config.schema]` tables,
//! merged into a `ConfigBoundsIndex` at host startup, and checked at the same
//! point variant `TypeMismatch` is rejected (before `apply_cli_key` writes the
//! value into the macro-generated `ResolvedConfig` field).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use slicer_config::{
    resolve_scope_stack, ExpansionContext, RegistryLoadError, ResolutionError, ResolutionTarget,
};
use slicer_ir::{ConfigValue, ResolvedConfig, SemVer};
use slicer_scheduler::config_resolution::{ingest_resolution_config, resolve_config};
use slicer_scheduler::{
    load_module_from_paths, BoundsDeclaration, ConfigBoundsIndex, ConfigFieldEntry,
    ConfigResolutionError, ConfigSchema, LoadedModule, LoadedModuleBuilder,
};

fn resolve_global_config(
    source: &HashMap<String, ConfigValue>,
    bounds: &ConfigBoundsIndex,
) -> Result<ResolvedConfig, ConfigResolutionError> {
    let mut source = source.clone();
    source
        .entry("nozzle_diameter".to_string())
        .or_insert(ConfigValue::Float(0.4));

    match resolve_config(
        &source,
        bounds,
        &ResolutionTarget::default(),
        &ExpansionContext {
            // The default `line_width` auto expansion needs a positive base.
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    ) {
        Ok(config) => Ok(config),
        Err(ResolutionError::Application(error)) => Err(error),
        Err(error) => panic!("bounds fixture failed unified scope resolution: {error}"),
    }
}

/// Field type the bounds fixture declares for `key`, mirroring the
/// production registry (host `cli` rows for typed `ResolvedConfig` fields,
/// module manifest `[config.schema]` entries for the rest).
fn fixture_field_type(key: &str) -> &'static str {
    match key {
        "wall_loops" => "int",
        "wall_widths" => "float-list",
        "min_width_top_surface" => "float_or_percent",
        _ => "float",
    }
}

/// `[config.schema]` entries for a bounds fixture module: `key` with the
/// declared `[min, max]`, plus `nozzle_diameter` (a plain float). The nozzle
/// key is production-registered by the perimeter modules but absent from an
/// empty-module registry, so a fixture that injects `nozzle_diameter` into
/// the source (see `resolve_global_config`) must register it here too —
/// under warn-then-drop ingestion an unregistered key never reaches Phase-B
/// expansion of `line_width`.
fn fixture_entries(
    key: &str,
    min: Option<f64>,
    max: Option<f64>,
) -> BTreeMap<String, ConfigFieldEntry> {
    let mut entries = BTreeMap::new();
    entries.insert(
        key.to_string(),
        ConfigFieldEntry {
            field_type: fixture_field_type(key).to_string(),
            min,
            max,
            ..Default::default()
        },
    );
    entries.insert(
        "nozzle_diameter".to_string(),
        ConfigFieldEntry {
            field_type: "float".to_string(),
            ..Default::default()
        },
    );
    entries
}

fn fixture_module(module_id: &str, entries: BTreeMap<String, ConfigFieldEntry>) -> LoadedModule {
    LoadedModuleBuilder::new(
        module_id.to_string(),
        SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        "Layer::Perimeter",
        PathBuf::from("fixtures/bounds-fixture.wasm"),
    )
    .config_schema(ConfigSchema { entries })
    .build()
}

/// A fixture module that registers only `nozzle_diameter` (no bounds), used
/// by tests that need an empty bounds index whose registry still carries the
/// injected nozzle diameter through warn-then-drop ingestion.
fn nozzle_only_fixture(module_id: &str) -> LoadedModule {
    let mut entries = BTreeMap::new();
    entries.insert(
        "nozzle_diameter".to_string(),
        ConfigFieldEntry {
            field_type: "float".to_string(),
            ..Default::default()
        },
    );
    fixture_module(module_id, entries)
}

/// One-module bounds index whose schema declares `key` with the given
/// `[min, max]` and registers `nozzle_diameter`, so warn-then-drop ingestion
/// retains the fixture keys and the bounds assertions below actually run.
fn single_module_bounds(key: &str, min: Option<f64>, max: Option<f64>) -> ConfigBoundsIndex {
    ConfigBoundsIndex::try_from_modules([&fixture_module(
        "test.module",
        fixture_entries(key, min, max),
    )])
    .expect("fixture schemas reconcile")
}

fn assert_out_of_range(
    err: ConfigResolutionError,
    expected_key: &str,
    expected_value: f64,
    expected_index: Option<usize>,
) {
    match err {
        ConfigResolutionError::OutOfRange {
            key, value, index, ..
        } => {
            assert_eq!(key, expected_key, "key in OutOfRange mismatched");
            if expected_value.is_nan() {
                assert!(value.is_nan(), "expected NaN value, got {value}");
            } else {
                assert_eq!(value, expected_value, "value in OutOfRange mismatched");
            }
            assert_eq!(index, expected_index, "index in OutOfRange mismatched");
        }
        other => panic!("expected OutOfRange, got {other:?}"),
    }
}

#[test]
fn rejects_value_below_min() {
    let bounds = single_module_bounds("layer_height", Some(0.05), Some(1.0));
    let mut source = HashMap::new();
    source.insert("layer_height".to_string(), ConfigValue::Float(-1.0));

    let err = resolve_global_config(&source, &bounds).expect_err("below-min must reject");
    assert_out_of_range(err, "layer_height", -1.0, None);
}

#[test]
fn rejects_value_above_max() {
    let bounds = single_module_bounds("layer_height", Some(0.05), Some(1.0));
    let mut source = HashMap::new();
    source.insert("layer_height".to_string(), ConfigValue::Float(99.0));

    let err = resolve_global_config(&source, &bounds).expect_err("above-max must reject");
    assert_out_of_range(err, "layer_height", 99.0, None);
}

// KEEP-review (scheduler): builder-fixture route; catches a ConfigFieldEntry
// min/max lost in ConfigBoundsIndex::try_from_modules.
#[test]
fn out_of_range_support_threshold_angle_is_rejected() {
    let bounds = single_module_bounds("support_threshold_angle", Some(0.0), Some(90.0));
    let mut source = HashMap::new();
    source.insert(
        "support_threshold_angle".to_string(),
        ConfigValue::Float(200.0),
    );

    let err = resolve_global_config(&source, &bounds)
        .expect_err("support threshold angle above max must reject");
    assert_out_of_range(err, "support_threshold_angle", 200.0, None);
}

#[test]
fn rejects_unknown_support_style_value() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/tree-support-planner/tree-support-planner.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm).expect("real support manifest must load");
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");
    let mut source = HashMap::new();
    source.insert(
        "support_style".to_string(),
        ConfigValue::String("tree_unknown".to_string()),
    );

    let err = resolve_global_config(&source, &bounds)
        .expect_err("an undeclared support style must be rejected");
    match err {
        ConfigResolutionError::TypeMismatch { key, expected, .. } => {
            assert_eq!(key, "support_style");
            assert_eq!(expected, "one of the manifest-declared enum values");
        }
        other => panic!("expected enum TypeMismatch, got {other:?}"),
    }
}

// KEEP-review (scheduler): real-manifest route; catches traditional-support-planner
// [config.schema] bounds dropped by load_module_from_paths ingestion.
#[test]
fn manifest_declared_bound_rejects_out_of_range_value() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../modules/core-modules/traditional-support-planner/traditional-support-planner.toml",
    );
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm).expect("real support manifest must load");
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");

    let mut source = HashMap::new();
    source.insert(
        "support_threshold_angle".to_string(),
        ConfigValue::Float(200.0),
    );

    let err = resolve_global_config(&source, &bounds)
        .expect_err("manifest-declared support threshold bound must reject");
    assert_out_of_range(err, "support_threshold_angle", 200.0, None);
}

#[test]
fn module_owned_speeds_accept_values_above_the_retired_300_cap() {
    // Wayfinder ticket 133 retired the invented `max = 300.0` from the three
    // module-owned speed rows: canonical `PrintConfigDef::init_fff_params`
    // (`PrintConfig.cpp`) declares no speed maximum, and the cap rejected
    // legitimate high-speed profiles. The behaviour change is at the
    // non-default value: 320 mm/s resolves where it used to be OutOfRange,
    // while each row's kept min still rejects below its floor.
    let cases: [(&str, &str, f64); 3] = [
        ("rectilinear-infill", "internal_solid_infill_speed", 1.0),
        ("support-surface-ironing", "support_ironing_speed", 1.0),
        ("wave-overhangs", "wave_overhang_print_speed", 0.1),
    ];
    for (module_name, key, min) in cases {
        let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../modules/core-modules")
            .join(module_name)
            .join(format!("{module_name}.toml"));
        let wasm = manifest.with_extension("wasm");
        let module = load_module_from_paths(&manifest, &wasm).unwrap_or_else(|error| {
            panic!("real {module_name} manifest must load: {error:?}");
        });
        // `base_key = "nozzle_diameter"` rows reconcile against a declarer of
        // that key and `ConfigBoundsIndex::try_from_modules` fails closed without
        // one, so pair each subject with `classic-perimeters` (a declarer the
        // subject modules that omit `nozzle_diameter` do not ship).
        let nozzle_manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../modules/core-modules/classic-perimeters/classic-perimeters.toml");
        let nozzle_wasm = nozzle_manifest.with_extension("wasm");
        let nozzle_module =
            load_module_from_paths(&nozzle_manifest, &nozzle_wasm).unwrap_or_else(|error| {
                panic!("real classic-perimeters manifest must load: {error:?}");
            });
        let bounds = ConfigBoundsIndex::try_from_modules([&nozzle_module, &module])
            .expect("fixture schemas reconcile");

        let mut source = HashMap::new();
        source.insert(key.to_string(), ConfigValue::Float(320.0));
        resolve_global_config(&source, &bounds).unwrap_or_else(|error| {
            panic!("`{key} = 320.0` must resolve after the cap retirement: {error:?}");
        });

        let below_min = min / 2.0;
        let mut too_small = HashMap::new();
        too_small.insert(key.to_string(), ConfigValue::Float(below_min));
        let err = resolve_global_config(&too_small, &bounds)
            .expect_err("a value below the kept min must still reject");
        assert_out_of_range(err, key, below_min, None);
    }
}

#[test]
fn host_owned_wall_and_gap_speeds_accept_values_above_the_retired_300_cap() {
    // Wayfinder ticket 169: `classic-perimeters.toml` still carried the
    // invented `max = 300.0` on the three host-owned speeds that
    // `SPEED_BOUNDS` (`crates/slicer-ir/src/feedrate.rs`) leaves unbounded.
    // `ConfigBoundsIndex` intersects manifest bounds with the host seed, so
    // the stale manifest row won and rejected values canonical accepts. The
    // real manifest is the subject: `outer_wall_speed = 400` must resolve,
    // while the 0.0 AUTO floor and the negative floor both still hold.
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/classic-perimeters/classic-perimeters.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("real classic-perimeters manifest must load: {error:?}"));
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");

    for key in ["outer_wall_speed", "inner_wall_speed", "gap_infill_speed"] {
        let mut above_cap = HashMap::new();
        above_cap.insert(key.to_string(), ConfigValue::Float(400.0));
        resolve_global_config(&above_cap, &bounds).unwrap_or_else(|error| {
            panic!("`{key} = 400.0` must resolve after the cap retirement: {error:?}");
        });

        let mut auto = HashMap::new();
        auto.insert(key.to_string(), ConfigValue::Float(0.0));
        resolve_global_config(&auto, &bounds).unwrap_or_else(|error| {
            panic!("`{key} = 0.0` must still select volumetric AUTO: {error:?}");
        });

        let mut negative = HashMap::new();
        negative.insert(key.to_string(), ConfigValue::Float(-1.0));
        let err = resolve_global_config(&negative, &bounds)
            .expect_err("a negative speed must still reject");
        assert_out_of_range(err, key, -1.0, None);
    }
}

#[test]
fn rejects_max_bridge_length_below_min() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/tree-support-planner/tree-support-planner.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm).expect("real support manifest must load");
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");

    let mut source = HashMap::new();
    source.insert("max_bridge_length".to_string(), ConfigValue::Float(-1.0));

    let err = resolve_global_config(&source, &bounds)
        .expect_err("max bridge length below minimum must reject");
    assert_out_of_range(err, "max_bridge_length", -1.0, None);
}

#[test]
fn rejects_support_max_branches_per_layer_zero() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/tree-support-planner/tree-support-planner.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm).expect("real support manifest must load");
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");

    let mut source = HashMap::new();
    source.insert(
        "support_max_branches_per_layer".to_string(),
        ConfigValue::Int(0),
    );

    let err = resolve_global_config(&source, &bounds)
        .expect_err("zero support branches per layer must reject");
    assert_out_of_range(err, "support_max_branches_per_layer", 0.0, None);
}

#[test]
fn rejects_negative_support_branch_merge_distance() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/tree-support-planner/tree-support-planner.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm).expect("real support manifest must load");
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");

    let mut source = HashMap::new();
    source.insert(
        "support_branch_merge_distance_mm".to_string(),
        ConfigValue::Float(-0.5),
    );

    let err = resolve_global_config(&source, &bounds)
        .expect_err("negative support branch merge distance must reject");
    assert_out_of_range(err, "support_branch_merge_distance_mm", -0.5, None);
}

#[test]
fn accepts_boundary_min() {
    // `wall_loops` is an Int-typed declared field so the value lands on the
    // matching `ResolvedConfig` slot via `apply_cli_key`.
    let bounds = single_module_bounds("wall_loops", Some(2.0), Some(8.0));
    let mut source = HashMap::new();
    source.insert("wall_loops".to_string(), ConfigValue::Int(2));

    let resolved = resolve_global_config(&source, &bounds).expect("min boundary must accept");
    assert_eq!(resolved.wall_loops, 2);
}

#[test]
fn accepts_boundary_max() {
    let bounds = single_module_bounds("wall_loops", Some(2.0), Some(8.0));
    let mut source = HashMap::new();
    source.insert("wall_loops".to_string(), ConfigValue::Int(8));

    let resolved = resolve_global_config(&source, &bounds).expect("max boundary must accept");
    assert_eq!(resolved.wall_loops, 8);
}

#[test]
fn accepts_when_only_min_declared() {
    let bounds = single_module_bounds("wall_loops", Some(1.0), None);
    let mut source = HashMap::new();
    source.insert("wall_loops".to_string(), ConfigValue::Int(1_000));

    resolve_global_config(&source, &bounds).expect("unbounded above: large value must accept");
}

#[test]
fn rejects_below_min_when_only_min_declared() {
    let bounds = single_module_bounds("wall_loops", Some(1.0), None);
    let mut source = HashMap::new();
    source.insert("wall_loops".to_string(), ConfigValue::Int(0));

    let err = resolve_global_config(&source, &bounds).expect_err("below min must reject");
    assert_out_of_range(err, "wall_loops", 0.0, None);
}

#[test]
fn rejects_nan_for_numeric_field() {
    let bounds = single_module_bounds("layer_height", Some(0.05), Some(1.0));
    let mut source = HashMap::new();
    source.insert("layer_height".to_string(), ConfigValue::Float(f64::NAN));

    // Packet 03 moved non-finite declared-value rejection to the ingestion boundary.
    let err = resolve_global_config(&source, &bounds).expect_err("NaN must reject");
    match err {
        ConfigResolutionError::TypeMismatch {
            key,
            expected,
            actual,
        } => {
            assert_eq!(key, "layer_height");
            assert_eq!(expected, "Float");
            assert_eq!(actual, "Float(NaN)");
        }
        other => panic!("expected ingestion TypeMismatch, got {other:?}"),
    }
}

#[test]
fn rejects_infinity_for_numeric_field() {
    let bounds = single_module_bounds("layer_height", None, Some(1.0));
    let mut source = HashMap::new();
    source.insert(
        "layer_height".to_string(),
        ConfigValue::Float(f64::INFINITY),
    );

    let err = resolve_global_config(&source, &bounds).expect_err("infinity must reject");
    match err {
        ConfigResolutionError::TypeMismatch {
            key,
            expected,
            actual,
        } => {
            assert_eq!(key, "layer_height");
            assert_eq!(expected, "Float");
            assert_eq!(actual, "Float(inf)");
        }
        other => panic!("expected ingestion TypeMismatch, got {other:?}"),
    }
}

#[test]
fn unknown_key_skips_bounds_check() {
    // Index declares bounds for `layer_height`, but the source carries a
    // different (undeclared) key. Under warn-then-drop the undeclared key is
    // dropped before bounds checking, so no bounds error may surface and the
    // key must not reach extensions.
    let bounds = single_module_bounds("layer_height", Some(0.05), Some(1.0));
    let mut source = HashMap::new();
    source.insert(
        "unrelated_extension".to_string(),
        ConfigValue::Float(-9999.0),
    );

    let resolved = resolve_config(
        &source,
        &bounds,
        &ResolutionTarget::default(),
        // The dropped key leaves no `nozzle_diameter` for Phase-B expansion of
        // `line_width`, so the expansion context supplies it (the canonical
        // resolved-config-view fixture does the same).
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect("an undeclared key must not surface a bounds error");
    assert!(
        !resolved.extensions.contains_key("unrelated_extension"),
        "an undeclared key must be dropped, not kept in extensions"
    );
}

#[test]
fn no_bounds_declared_accepts_any_value() {
    // The bounds index is empty (no module declared min/max); no rejection
    // should occur on any numeric value. The fixture module only carries the
    // `nozzle_diameter` registration (no bounds) so the injected nozzle
    // diameter survives ingestion for Phase-B expansion.
    let bounds = ConfigBoundsIndex::try_from_modules([&nozzle_only_fixture("test.module")])
        .expect("fixture schemas reconcile");
    let mut source = HashMap::new();
    source.insert("layer_height".to_string(), ConfigValue::Float(-1.0));

    resolve_global_config(&source, &bounds).expect("empty bounds: any value must accept");
}

#[test]
fn int_value_coerced_to_f64_for_check() {
    // Int values are coerced to f64 for the bounds comparison.
    let bounds = single_module_bounds("wall_loops", Some(0.0), Some(100.0));
    let mut source = HashMap::new();
    source.insert("wall_loops".to_string(), ConfigValue::Int(2_000_000_000));

    let err = resolve_global_config(&source, &bounds).expect_err("Int above max must reject");
    assert_out_of_range(err, "wall_loops", 2_000_000_000.0, None);
}

#[test]
fn list_element_out_of_range_reports_index() {
    // `float-list` fields validate every element against the same [min, max].
    // Wall_widths is not a declared CLI-bound field, but the bounds check
    // applies before apply_cli_key, so an unknown numeric-list key still
    // triggers the bounds check when present in the index.
    let bounds = single_module_bounds("wall_widths", Some(0.0), Some(1.0));
    let mut source = HashMap::new();
    source.insert(
        "wall_widths".to_string(),
        ConfigValue::List(vec![
            ConfigValue::Float(0.5),
            ConfigValue::Float(99.0),
            ConfigValue::Float(0.75),
        ]),
    );

    let err =
        resolve_global_config(&source, &bounds).expect_err("list element out of range must reject");
    assert_out_of_range(err, "wall_widths", 99.0, Some(1));
}

#[test]
fn intersection_strictest_min_max_wins() {
    // Module A declares [0, 10]; module B declares [5, 100]; effective
    // range is [5, 10] â€” strictest of each side.
    let bounds = ConfigBoundsIndex::try_from_modules([
        &fixture_module(
            "mod.a",
            fixture_entries("wall_loops", Some(0.0), Some(10.0)),
        ),
        &fixture_module(
            "mod.b",
            fixture_entries("wall_loops", Some(5.0), Some(100.0)),
        ),
    ])
    .expect("fixture schemas reconcile");

    let mut below = HashMap::new();
    below.insert("wall_loops".to_string(), ConfigValue::Int(3));
    let err =
        resolve_global_config(&below, &bounds).expect_err("3 below strictest min (5) must reject");
    assert_out_of_range(err, "wall_loops", 3.0, None);

    let mut inside = HashMap::new();
    inside.insert("wall_loops".to_string(), ConfigValue::Int(7));
    let resolved = resolve_global_config(&inside, &bounds).expect("7 inside [5,10] must accept");
    assert_eq!(resolved.wall_loops, 7);

    let mut above = HashMap::new();
    above.insert("wall_loops".to_string(), ConfigValue::Int(50));
    let err = resolve_global_config(&above, &bounds)
        .expect_err("50 above strictest max (10) must reject");
    assert_out_of_range(err, "wall_loops", 50.0, None);
}

#[test]
fn intersection_empty_range_rejects_all_values() {
    // Module A declares [0, 5]; module B declares [10, 100]; the
    // intersection is empty (5 < 10). Every value must be rejected.
    let bounds = ConfigBoundsIndex::from_declarations([
        BoundsDeclaration {
            key: "wall_loops".to_string(),
            min: Some(0.0),
            max: Some(5.0),
            module_id: "mod.a".to_string(),
        },
        BoundsDeclaration {
            key: "wall_loops".to_string(),
            min: Some(10.0),
            max: Some(100.0),
            module_id: "mod.b".to_string(),
        },
    ]);

    for v in [-5, 0, 3, 7, 50, 200] {
        let mut source = HashMap::new();
        source.insert("wall_loops".to_string(), ConfigValue::Int(v));
        let err = resolve_global_config(&source, &bounds)
            .expect_err("every value must reject when intersection is empty");
        match err {
            ConfigResolutionError::OutOfRange { .. } => {}
            other => panic!("expected OutOfRange for value {v}, got {other:?}"),
        }
    }
}

#[test]
fn bool_value_skips_numeric_bounds_check() {
    // A Bool value supplied for a numerically-bounded key passes the bounds
    // check (which only applies to numeric variants); the downstream
    // `apply_cli_key` path raises `TypeMismatch` if the declared field is
    // numeric, otherwise routes to extensions.
    let bounds = single_module_bounds("layer_height", Some(0.05), Some(1.0));
    let mut source = HashMap::new();
    source.insert("layer_height".to_string(), ConfigValue::Bool(true));

    let err = resolve_global_config(&source, &bounds)
        .expect_err("Bool for Float field must surface TypeMismatch");
    match err {
        ConfigResolutionError::TypeMismatch { key, .. } => {
            assert_eq!(key, "layer_height");
        }
        other => panic!("expected TypeMismatch, got {other:?}"),
    }
}

#[test]
fn percent_bounds_rejects_value_below_min() {
    // A `percent`-typed field (packet 150) IS numeric per
    // `is_numeric_field_type`, so a declared min/max is enforced against
    // the raw percent number itself (the resolution base is unknown here).
    let bounds = single_module_bounds("min_width_top_surface", Some(0.0), None);
    let mut source = HashMap::new();
    source.insert(
        "min_width_top_surface".to_string(),
        ConfigValue::Percent(-5.0),
    );

    let err = resolve_global_config(&source, &bounds)
        .expect_err("percent value below declared min must reject");
    assert_out_of_range(err, "min_width_top_surface", -5.0, None);
}

#[test]
fn percent_bounds_accepts_value_within_range() {
    let bounds = single_module_bounds("min_width_top_surface", Some(0.0), None);
    let mut source = HashMap::new();
    source.insert(
        "min_width_top_surface".to_string(),
        ConfigValue::Percent(300.0),
    );

    resolve_global_config(&source, &bounds)
        .expect("percent value within declared bounds must accept");
}

#[test]
fn percent_bounds_rejects_float_or_percent_value_below_min() {
    // `float_or_percent` is likewise numeric; bounds are checked against
    // the raw literal `value` field regardless of `is_percent`.
    let bounds = single_module_bounds("min_width_top_surface", Some(0.0), None);
    let mut source = HashMap::new();
    source.insert(
        "min_width_top_surface".to_string(),
        ConfigValue::FloatOrPercent {
            value: -1.0,
            is_percent: true,
        },
    );

    let err = resolve_global_config(&source, &bounds)
        .expect_err("float_or_percent value below declared min must reject");
    assert_out_of_range(err, "min_width_top_surface", -1.0, None);
}

#[test]
fn percent_bounds_accepts_float_or_percent_value_within_range() {
    let bounds = single_module_bounds("min_width_top_surface", Some(0.0), None);
    let mut source = HashMap::new();
    source.insert(
        "min_width_top_surface".to_string(),
        ConfigValue::FloatOrPercent {
            value: 300.0,
            is_percent: true,
        },
    );

    resolve_global_config(&source, &bounds)
        .expect("float_or_percent value within declared bounds must accept");
}

// ── Host `[speeds]` bounds (wayfinder ticket 113) ───────────────────────────
//
// `FeedrateConfig` had no bounds machinery at all: `read_speed`
// (`crates/slicer-ir/src/feedrate.rs`) coerces any numeric value and returns
// `None` otherwise, so a configured `0` or a negative reached
// `DefaultGCodeEmitter::resolve_feedrate` (`crates/slicer-gcode/src/emit.rs`),
// which applies no floor and emits `F0` or a negative feedrate. Before this,
// only the 14 of 26 `SPEED_KEYS` that some module manifest happened to also
// declare were range-checked; the rest were unchecked.
//
// Canonical declares `def->min` on these keys but never enforces it —
// `set_deserialize` ignores it and `Print::validate`'s speed check is commented
// out — so rejecting is a deliberate divergence, not parity. See ticket 113.

/// The bounds index seeds host speed bounds even with no modules loaded.
fn host_speed_bounds() -> ConfigBoundsIndex {
    ConfigBoundsIndex::try_from_modules(std::iter::empty::<&slicer_scheduler::LoadedModule>())
        .expect("fixture schemas reconcile")
}

#[test]
fn host_speed_keys_are_bounds_checked_without_any_module_declaring_them() {
    // `travel_speed` is one of the 12 keys no module manifest declares, so
    // before ticket 113 nothing checked it at all.
    let bounds = host_speed_bounds();
    let mut source = HashMap::new();
    source.insert("travel_speed".to_string(), ConfigValue::Float(-5.0));

    let err = resolve_global_config(&source, &bounds)
        .expect_err("a negative travel speed must reject, not emit a negative F");
    assert_out_of_range(err, "travel_speed", -5.0, None);
}

#[test]
fn zero_is_rejected_for_a_speed_that_has_no_zero_meaning() {
    // `top_surface_speed` carries canonical `min = 1` and neither canonical
    // nor ADR-0072 gives it a zero sentinel, so a 0 would reach the emitter as
    // F0.
    let bounds = host_speed_bounds();
    let mut source = HashMap::new();
    source.insert("top_surface_speed".to_string(), ConfigValue::Float(0.0));

    let err = resolve_global_config(&source, &bounds)
        .expect_err("zero top surface speed must reject — it would emit F0");
    assert_out_of_range(err, "top_surface_speed", 0.0, None);
}

#[test]
fn zero_is_accepted_for_the_volumetric_auto_speeds() {
    // ADR-0072: `0` on exactly these three keys selects the emitter-owned
    // volumetric AUTO speed (`role_base_speed_mm_per_s`,
    // `crates/slicer-gcode/src/emit.rs`). Canonical declares `min = 1` on all
    // three, so this floor is the port's deliberate deviation; a `1.0` floor
    // here rejected the sentinel before the emitter could honour it.
    let bounds = host_speed_bounds();
    for key in ["outer_wall_speed", "inner_wall_speed", "gap_infill_speed"] {
        let mut source = HashMap::new();
        source.insert(key.to_string(), ConfigValue::Float(0.0));
        resolve_global_config(&source, &bounds).unwrap_or_else(|e| {
            panic!("zero must be accepted for volumetric AUTO key `{key}`: {e:?}")
        });

        // The floor moved to 0, not away: a negative still rejects.
        let mut negative = HashMap::new();
        negative.insert(key.to_string(), ConfigValue::Float(-1.0));
        let err = resolve_global_config(&negative, &bounds)
            .expect_err("a negative AUTO-key speed must still reject");
        assert_out_of_range(err, key, -1.0, None);
    }
}

#[test]
fn zero_is_accepted_for_the_sentinel_speeds() {
    // Canonical assigns zero a meaning on these keys, so the bound admits it:
    // `skirt_speed` 0 = default layer extrusion speed, `travel_speed_z` 0 = use
    // `travel_speed`, `overhang_*_speed` 0 = use the wall speed,
    // `filament_ironing_speed` 0 = use `ironing_speed`.
    let bounds = host_speed_bounds();
    for key in [
        "skirt_speed",
        "travel_speed_z",
        "overhang_1_4_speed",
        "overhang_2_4_speed",
        "overhang_3_4_speed",
        "overhang_4_4_speed",
        "wipe_speed",
        "filament_ironing_speed",
    ] {
        let mut source = HashMap::new();
        source.insert(key.to_string(), ConfigValue::Float(0.0));
        resolve_global_config(&source, &bounds)
            .unwrap_or_else(|e| panic!("zero must be accepted for sentinel key `{key}`: {e:?}"));
    }
}

#[test]
fn wipe_tower_max_purge_speed_carries_canonical_min_ten() {
    // The bound ticket 108 recorded as inexpressible. Canonical declares
    // `min = 10` on this key in `PrintConfigDef::init_fff_params`.
    let bounds = host_speed_bounds();
    let mut source = HashMap::new();
    source.insert(
        "wipe_tower_max_purge_speed".to_string(),
        ConfigValue::Float(9.0),
    );
    let err = resolve_global_config(&source, &bounds).expect_err("below canonical min 10 rejects");
    assert_out_of_range(err, "wipe_tower_max_purge_speed", 9.0, None);

    let mut ok = HashMap::new();
    ok.insert(
        "wipe_tower_max_purge_speed".to_string(),
        ConfigValue::Float(10.0),
    );
    resolve_global_config(&ok, &bounds).expect("exactly the canonical min is accepted");
}

#[test]
fn no_speed_key_carries_an_upper_bound() {
    // No canonical speed key declares a `max`. The `max = 300.0` rows that used
    // to sit on the module-manifest twins were a PnP invention and would have
    // rejected legitimate high-speed profiles; this pins their removal.
    let bounds = host_speed_bounds();
    for (key, _, max) in slicer_ir::feedrate::speed_bounds() {
        assert!(
            max.is_none(),
            "`{key}` declares an upper bound; canonical declares none for any speed key"
        );
        let mut source = HashMap::new();
        source.insert(key.to_string(), ConfigValue::Float(1000.0));
        resolve_global_config(&source, &bounds)
            .unwrap_or_else(|e| panic!("1000 mm/s must be accepted for `{key}`: {e:?}"));
    }
}

#[test]
fn every_speed_key_is_bounds_checked() {
    // The registration table and the bounds table cannot drift: every key the
    // emitter reads is range-checked at config resolution.
    let bounds = host_speed_bounds();
    for (key, min, _) in slicer_ir::feedrate::speed_bounds() {
        let mut source = HashMap::new();
        source.insert(key.to_string(), ConfigValue::Float(min - 1.0));
        let err = resolve_global_config(&source, &bounds)
            .err()
            .unwrap_or_else(|| panic!("`{key}` must reject a value below its min {min}"));
        assert_out_of_range(err, key, min - 1.0, None);
    }
}

/// Packet 66 (P92) AC-N1: the new thermal / exhaust-manifold keys enforce
/// their canonical manifest bounds and type, and the whole-print-only
/// `support_air_filtration` key is rejected at `Tool` scope.
#[test]
fn p92_thermal_and_exhaust_bounds() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .expect("real machine-gcode-emit manifest must load");
    let bounds = ConfigBoundsIndex::try_from_modules([&module])
        .expect("machine-gcode-emit schema reconciles");

    // Canonical `max_temp = 1500`: one above rejects.
    let over_temp = HashMap::from([("nozzle_temperature".to_string(), ConfigValue::Int(1501))]);
    let error = resolve_global_config(&over_temp, &bounds)
        .expect_err("nozzle_temperature = 1501 must reject above max 1500");
    assert!(
        matches!(
            &error,
            ConfigResolutionError::OutOfRange { key, value, .. }
                if key == "nozzle_temperature" && *value == 1501.0
        ),
        "expected OutOfRange naming nozzle_temperature, got {error:?}"
    );

    // Canonical `during_print_exhaust_fan_speed` bounds are [0, 100] percent.
    let over_speed = HashMap::from([(
        "during_print_exhaust_fan_speed".to_string(),
        ConfigValue::Int(101),
    )]);
    let error = resolve_global_config(&over_speed, &bounds)
        .expect_err("during_print_exhaust_fan_speed = 101 must reject above max 100");
    assert!(
        matches!(
            &error,
            ConfigResolutionError::OutOfRange { key, value, .. }
                if key == "during_print_exhaust_fan_speed" && *value == 101.0
        ),
        "expected OutOfRange naming during_print_exhaust_fan_speed, got {error:?}"
    );

    // Declared `bool`: a non-boolean spelling must be a typed rejection naming
    // the key. Canonical CLI bool spellings (`true`/`false`/`yes`/`no`/`0`/`1`)
    // are normalized by `slicer_ir::slice_ir::cli_bool_spelling`, so the
    // rejecting fixture is a string outside that roster.
    let wrong_type = HashMap::from([(
        "activate_chamber_temp_control".to_string(),
        ConfigValue::String("maybe".to_string()),
    )]);
    let error = resolve_global_config(&wrong_type, &bounds)
        .expect_err("activate_chamber_temp_control = \"maybe\" must reject as a type mismatch");
    assert!(
        matches!(
            &error,
            ConfigResolutionError::TypeMismatch { key, .. }
                if key == "activate_chamber_temp_control"
        ),
        "expected TypeMismatch naming activate_chamber_temp_control, got {error:?}"
    );

    // `support_air_filtration` is whole-print-only (`denied_scopes` includes
    // `tool`): a `tool_config:0:` override must fail with ScopeDenied.
    let tool_scope = HashMap::from([(
        "tool_config:0:support_air_filtration".to_string(),
        ConfigValue::Bool(false),
    )]);
    let error = resolve_config(
        &tool_scope,
        &bounds,
        &ResolutionTarget {
            tool_index: Some(0),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect_err("support_air_filtration at tool scope must be denied");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "support_air_filtration".to_owned(),
            scope: slicer_config::ConfigScope::Tool(0),
        }
    );
}

/// Packet 20 AC-12: the new prime-tower body keys enforce their manifest
/// bounds, enum domain, and whole-print-only `wipe_tower_no_sparse_layers`
/// denial; `"110%"`, `-1.0`, and a tool-scoped `filament_prime_volume`
/// override are accepted.
#[test]
fn p20_prime_tower_body_bounds_and_scopes() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/wipe-tower/wipe-tower.toml");
    let wasm = manifest.with_extension("wasm");
    let module =
        load_module_from_paths(&manifest, &wasm).expect("real wipe-tower manifest must load");
    let bounds =
        ConfigBoundsIndex::try_from_modules([&module]).expect("wipe-tower schema reconciles");

    let rejected = [
        ("wipe_tower_filament", ConfigValue::Int(-1)),
        (
            "prime_tower_infill_gap",
            ConfigValue::String("99%".to_string()),
        ),
        ("prime_tower_brim_width", ConfigValue::Float(-2.0)),
        ("filament_prime_volume", ConfigValue::Float(0.5)),
        ("timelapse_type", ConfigValue::String("spiral".to_string())),
    ];
    for (key, value) in rejected {
        let source = HashMap::from([(key.to_string(), value)]);
        let error = resolve_global_config(&source, &bounds)
            .expect_err("out-of-range/invalid prime-tower value must reject");
        match error {
            ConfigResolutionError::OutOfRange {
                key: ref rejected_key,
                ..
            }
            | ConfigResolutionError::TypeMismatch {
                key: ref rejected_key,
                ..
            } => assert_eq!(
                rejected_key, key,
                "rejection must name the offending key {key}"
            ),
            other => panic!("expected OutOfRange/TypeMismatch naming {key}, got {other:?}"),
        }
    }

    // `wipe_tower_no_sparse_layers` is whole-print-only: rejected at tool scope.
    let tool_scope = HashMap::from([(
        "tool_config:0:wipe_tower_no_sparse_layers".to_string(),
        ConfigValue::Bool(true),
    )]);
    let error = resolve_config(
        &tool_scope,
        &bounds,
        &ResolutionTarget {
            tool_index: Some(0),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect_err("wipe_tower_no_sparse_layers at tool scope must be denied");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "wipe_tower_no_sparse_layers".to_owned(),
            scope: slicer_config::ConfigScope::Tool(0),
        }
    );

    // Accepted: 110% gap (>= 100), -1.0 auto brim (>= -1.0), and a tool-scoped
    // per-filament prime volume (vector_scope = "tool").
    resolve_global_config(
        &HashMap::from([(
            "prime_tower_infill_gap".to_string(),
            ConfigValue::String("110%".to_string()),
        )]),
        &bounds,
    )
    .expect("prime_tower_infill_gap = 110% must be accepted");
    resolve_global_config(
        &HashMap::from([(
            "prime_tower_brim_width".to_string(),
            ConfigValue::Float(-1.0),
        )]),
        &bounds,
    )
    .expect("prime_tower_brim_width = -1.0 (auto) must be accepted");
    resolve_config(
        &HashMap::from([(
            "tool_config:1:filament_prime_volume".to_string(),
            ConfigValue::Float(60.0),
        )]),
        &bounds,
        &ResolutionTarget {
            tool_index: Some(1),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect("tool_config:1:filament_prime_volume = 60.0 must be accepted");
}

/// Packet 03 AC-11: the prime-tower interface / ramming / cooling keys enforce
/// their manifest bounds and denied scopes, while the canonical `-1` interface
/// temperature sentinel and a per-tool interface purge volume are accepted.
#[test]
fn p03_prime_tower_interface_bounds_and_scopes() {
    let wipe_manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/wipe-tower/wipe-tower.toml");
    let wipe = load_module_from_paths(&wipe_manifest, &wipe_manifest.with_extension("wasm"))
        .expect("real wipe-tower manifest must load");
    let emit_manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml");
    let emit = load_module_from_paths(&emit_manifest, &emit_manifest.with_extension("wasm"))
        .expect("real machine-gcode-emit manifest must load");
    let bounds = ConfigBoundsIndex::try_from_modules([&wipe, &emit])
        .expect("wipe-tower and machine-gcode-emit schemas reconcile");

    let rejected = [
        (
            "filament_tower_interface_purge_volume",
            ConfigValue::Float(-1.0),
        ),
        ("filament_tower_ironing_area", ConfigValue::Float(-1.0)),
        (
            "filament_tower_interface_pre_extrusion_dist",
            ConfigValue::Float(-1.0),
        ),
        ("filament_tower_interface_print_temp", ConfigValue::Int(-2)),
    ];
    for (key, value) in rejected {
        let source = HashMap::from([(key.to_string(), value)]);
        let error = resolve_global_config(&source, &bounds)
            .expect_err("out-of-range prime-tower interface value must reject");
        match error {
            ConfigResolutionError::OutOfRange {
                key: ref rejected_key,
                ..
            } => assert_eq!(
                rejected_key, key,
                "rejection must name the offending key {key}"
            ),
            other => panic!("expected OutOfRange naming {key}, got {other:?}"),
        }
    }

    resolve_global_config(
        &HashMap::from([(
            "filament_tower_interface_print_temp".to_string(),
            ConfigValue::Int(-1),
        )]),
        &bounds,
    )
    .expect("filament_tower_interface_print_temp = -1 must be accepted");

    let tool_scope = HashMap::from([(
        "tool_config:0:enable_filament_ramming".to_string(),
        ConfigValue::Bool(false),
    )]);
    let error = resolve_config(
        &tool_scope,
        &bounds,
        &ResolutionTarget {
            tool_index: Some(0),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect_err("enable_filament_ramming at tool scope must be denied");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "enable_filament_ramming".to_owned(),
            scope: slicer_config::ConfigScope::Tool(0),
        }
    );

    resolve_config(
        &HashMap::from([(
            "tool_config:1:filament_tower_interface_purge_volume".to_string(),
            ConfigValue::Float(35.0),
        )]),
        &bounds,
        &ResolutionTarget {
            tool_index: Some(1),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect("tool_config:1:filament_tower_interface_purge_volume = 35.0 must be accepted");
}

/// Packet 04 AC-10: the wall-shape / rotation / extra-flow keys enforce their
/// manifest bounds and enum domain, unbounded-negative keys pass, and
/// `wipe_tower_extra_flow` default seeds as `ConfigValue::Percent(100.0)`.
#[test]
fn p04_wipe_tower_geometry_bounds_and_percent_seed() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/wipe-tower/wipe-tower.toml");
    let module = load_module_from_paths(&manifest, &manifest.with_extension("wasm"))
        .expect("real wipe-tower manifest must load");
    let bounds =
        ConfigBoundsIndex::try_from_modules([&module]).expect("wipe-tower schema reconciles");

    let rejected = [
        ("wipe_tower_cone_angle", ConfigValue::Float(91.0)),
        ("wipe_tower_rib_width", ConfigValue::Float(301.0)),
        ("wipe_tower_extra_rib_length", ConfigValue::Float(301.0)),
        (
            "wipe_tower_extra_flow",
            ConfigValue::String("99%".to_string()),
        ),
        (
            "wipe_tower_extra_flow",
            ConfigValue::String("301%".to_string()),
        ),
        (
            "wipe_tower_wall_type",
            ConfigValue::String("hexagon".to_string()),
        ),
    ];
    for (key, value) in rejected {
        let source = HashMap::from([(key.to_string(), value)]);
        let error = resolve_global_config(&source, &bounds)
            .expect_err("out-of-range/invalid geometry value must reject");
        match error {
            ConfigResolutionError::OutOfRange {
                key: ref rejected_key,
                ..
            }
            | ConfigResolutionError::TypeMismatch {
                key: ref rejected_key,
                ..
            } => assert_eq!(
                rejected_key, key,
                "rejection must name the offending key {key}"
            ),
            other => panic!("expected OutOfRange/TypeMismatch naming {key}, got {other:?}"),
        }
    }

    // No-min keys accept negative values.
    resolve_global_config(
        &HashMap::from([(
            "wipe_tower_extra_rib_length".to_string(),
            ConfigValue::Float(-50.0),
        )]),
        &bounds,
    )
    .expect("wipe_tower_extra_rib_length = -50.0 must be accepted");
    resolve_global_config(
        &HashMap::from([(
            "wipe_tower_rotation_angle".to_string(),
            ConfigValue::Float(-270.0),
        )]),
        &bounds,
    )
    .expect("wipe_tower_rotation_angle = -270.0 must be accepted");

    // seed_registry_defaults seeds percent defaults into extensions.
    let resolved = resolve_global_config(&HashMap::new(), &bounds)
        .expect("empty source must resolve with seeded defaults");
    assert_eq!(
        resolved.extensions.get("wipe_tower_extra_flow"),
        Some(&ConfigValue::Percent(100.0)),
        "seed_registry_defaults must seed wipe_tower_extra_flow as Percent(100.0)"
    );
}

/// AC-4 (packet 09 steps 4-5): a module-schema disagreement must become a typed
/// `Err` instead of a panic. The step-4 failing-first RED drove the old
/// panicking constructor (since deleted) and panicked inside
/// `assemble_config_registry`
/// (`crates/slicer-scheduler/src/config_resolution.rs`) with "loaded module
/// config schemas must reconcile" — the panic step 5 removed. The call below now uses
/// `ConfigBoundsIndex::try_from_modules` and asserts the
/// `RegistryLoadError::TypeDisagreement` match, including the sorted
/// declarer ids. No `#[should_panic]`:
/// asserting on the `Err` is the panic-free proof.
/// AC-N1 (packet `orca-feature-gaps_70`): the bed-temperature keys reject bad
/// enum domains, out-of-bounds plate temperatures, and a per-tool `curr_bed_type`
/// (denied scope), all naming the offending key. Oracle: `init_fff_params`
/// (`PrintConfig.cpp`) enum values / bounds and `PrintConfig.hpp`'s printer
/// scope. The real `machine-gcode-emit` manifest is the subject because the
/// scheduler bounds index aggregates numeric bounds and enum domains from
/// loaded module schemas.
#[test]
fn p38_p78_bed_temp_bounds() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("real machine-gcode-emit manifest must load: {error:?}"));
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let resolve = |key: &str, value: ConfigValue| -> Result<ResolvedConfig, ResolutionError> {
        let mut source = HashMap::new();
        source.insert(key.to_string(), value);
        resolve_config(&source, &bounds, &ResolutionTarget::default(), &expansion)
    };

    for (key, value) in [
        ("curr_bed_type", "Default Plate"),
        ("curr_bed_type", "Glass Plate"),
        ("bed_temperature_formula", "average"),
    ] {
        let error = resolve(key, ConfigValue::String(value.to_string()))
            .expect_err("an invalid enum value must reject");
        match error {
            ResolutionError::Application(ConfigResolutionError::TypeMismatch {
                key: rejected_key,
                expected,
                actual,
            }) => {
                assert_eq!(rejected_key, key, "enum rejection must name the key");
                assert_eq!(
                    expected, "one of the manifest-declared enum values",
                    "enum rejection must be the manifest-domain TypeMismatch"
                );
                assert!(
                    actual.contains(value),
                    "enum rejection must echo the unsupported value {value:?}, got {actual:?}"
                );
            }
            other => panic!("expected enum TypeMismatch for {key} = {value:?}, got {other:?}"),
        }
    }

    for (key, value) in [
        ("cool_plate_temp_initial_layer", 121),
        ("supertack_plate_temp", 121),
        ("hot_plate_temp_initial_layer", -1),
        ("cool_plate_temp", 301),
    ] {
        let error = resolve(key, ConfigValue::Int(value))
            .expect_err("an out-of-bounds plate temperature must reject");
        match error {
            ResolutionError::Application(ConfigResolutionError::OutOfRange {
                key: rejected_key,
                value: rejected_value,
                ..
            }) => {
                assert_eq!(rejected_key, key, "bounds rejection must name the key");
                assert_eq!(rejected_value, value as f64);
            }
            other => panic!("expected OutOfRange for {key} = {value}, got {other:?}"),
        }
    }

    let mut scoped_source = HashMap::new();
    scoped_source.insert(
        "tool_config:0:curr_bed_type".to_string(),
        ConfigValue::String("Cool Plate".to_string()),
    );
    let scoped = ingest_resolution_config(&scoped_source, &bounds)
        .expect("a declared per-tool statement must ingest");
    let error = resolve_scope_stack(
        bounds.registry(),
        &scoped,
        &ResolutionTarget {
            tool_index: Some(0),
            ..ResolutionTarget::default()
        },
        &expansion,
    )
    .expect_err("curr_bed_type is printer-level and must be denied at tool scope");
    match error {
        ResolutionError::ScopeDenied { key, scope } => {
            assert_eq!(key, "curr_bed_type");
            assert_eq!(scope, slicer_config::ConfigScope::Tool(0));
        }
        other => panic!("expected ScopeDenied for tool_config:0:curr_bed_type, got {other:?}"),
    }
}

/// AC-N1 (packet `orca-feature-gaps_71`, P42): the five ooze-prevention /
/// preheat host keys enforce their canonical `PrintConfig.cpp`
/// `init_fff_params` bounds (`max_temp = 1500`, `preheat_time` [0, 120],
/// `preheat_steps` [1, 10]) and `ooze_prevention` is denied at `Tool` scope.
#[test]
fn p42_ooze_prevention_bounds() {
    let bounds = ConfigBoundsIndex::empty();
    for (key, value, expected) in [
        ("preheat_steps", ConfigValue::Int(0), 0.0),
        ("preheat_steps", ConfigValue::Int(11), 11.0),
        ("preheat_time", ConfigValue::Float(-1.0), -1.0),
        ("preheat_time", ConfigValue::Float(121.0), 121.0),
        (
            "standby_temperature_delta",
            ConfigValue::Int(-1501),
            -1501.0,
        ),
        ("idle_temperature", ConfigValue::Int(1501), 1501.0),
    ] {
        let mut source = HashMap::new();
        source.insert(key.to_string(), value);
        let error = resolve_global_config(&source, &bounds)
            .expect_err("out-of-range ooze-prevention value must reject");
        assert_out_of_range(error, key, expected, None);
    }

    let scoped = HashMap::from([(
        "tool_config:0:ooze_prevention".to_string(),
        ConfigValue::Bool(true),
    )]);
    let scoped = ingest_resolution_config(&scoped, &bounds)
        .expect("a declared per-tool statement must ingest");
    let error = resolve_scope_stack(
        bounds.registry(),
        &scoped,
        &ResolutionTarget {
            tool_index: Some(0),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect_err("ooze_prevention is whole-print-only and must be denied at tool scope");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "ooze_prevention".to_owned(),
            scope: slicer_config::ConfigScope::Tool(0),
        }
    );
}

#[test]
fn config_schema_type_disagreement_is_a_typed_error() {
    // Two modules declaring the same key with different field_types.
    // `test_conflict_key` is deliberately NOT a host-declared key (unlike
    // `layer_height`), so host provenance cannot become a third declarer.
    let conflict_entries = |field_type: &str| {
        let mut entries = BTreeMap::new();
        entries.insert(
            "test_conflict_key".to_string(),
            ConfigFieldEntry {
                field_type: field_type.to_string(),
                ..Default::default()
            },
        );
        entries
    };
    let float_module = fixture_module("com.test.conflict-a", conflict_entries("float"));
    let int_module = fixture_module("com.test.conflict-b", conflict_entries("int"));

    let error = ConfigBoundsIndex::try_from_modules([&float_module, &int_module])
        .expect_err("a type disagreement must be a typed Err, not a panic");
    assert!(
        matches!(
            error,
            RegistryLoadError::TypeDisagreement { ref key, ref declarers }
                if key == "test_conflict_key" && declarers.len() == 2
        ),
        "expected TypeDisagreement for test_conflict_key with two declarers, got: {error:?}"
    );
    match &error {
        RegistryLoadError::TypeDisagreement { declarers, .. } => assert_eq!(
            declarers,
            &vec![
                "com.test.conflict-a".to_string(),
                "com.test.conflict-b".to_string()
            ]
        ),
        other => panic!("expected TypeDisagreement, got {other:?}"),
    }
}

/// AC-N2 (packet `orca-feature-gaps_73`): P94 top-surface expansion bounds and
/// per-object override acceptance. Bounds are declared on the host runtime
/// rows (`crates/slicer-ir/src/resolved_config.rs`); the real classic manifest
/// supplies the co-declaration the runtime reads. `top_surface_expansion` is
/// `coFloat` mm (>= 0), margin is `coFloat` mm in [0, 10].
#[test]
fn p94_top_surface_expansion_bounds() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/classic-perimeters/classic-perimeters.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("real classic-perimeters manifest must load: {error:?}"));
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let resolve = |source: &HashMap<String, ConfigValue>,
                   target: &ResolutionTarget|
     -> Result<ResolvedConfig, ResolutionError> {
        let scoped = ingest_resolution_config(source, &bounds)?;
        resolve_scope_stack(bounds.registry(), &scoped, target, &expansion)
    };

    for (key, value) in [
        ("top_surface_expansion", -0.1),
        ("top_surface_expansion_margin", -0.1),
        ("top_surface_expansion_margin", 10.1),
    ] {
        let source = HashMap::from([(key.to_string(), ConfigValue::Float(value))]);
        let error = resolve(&source, &ResolutionTarget::default())
            .expect_err("out-of-bounds P94 value must reject");
        match error {
            ResolutionError::Application(ConfigResolutionError::OutOfRange {
                key: rejected_key,
                value: rejected_value,
                ..
            }) => {
                assert_eq!(rejected_key, key, "bounds rejection must name the key");
                assert_eq!(rejected_value, value);
            }
            other => panic!("expected OutOfRange for {key} = {value}, got {other:?}"),
        }
    }

    // Per-object override acceptance: object A carries 2.0, object B falls back
    // to the global 0.5; both resolve through `ConfigScope::Object`.
    let source = HashMap::from([
        ("top_surface_expansion".to_string(), ConfigValue::Float(0.5)),
        (
            "object_config:obj-A:top_surface_expansion".to_string(),
            ConfigValue::Float(2.0),
        ),
    ]);
    let object_a = resolve(
        &source,
        &ResolutionTarget {
            object_id: "obj-A".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("object-scoped expansion override must be accepted");
    assert_eq!(
        object_a.extensions.get("top_surface_expansion"),
        Some(&ConfigValue::Float(2.0))
    );
    let object_b = resolve(
        &source,
        &ResolutionTarget {
            object_id: "obj-B".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("unoverridden object must inherit global expansion");
    assert_eq!(
        object_b.extensions.get("top_surface_expansion"),
        Some(&ConfigValue::Float(0.5))
    );
}

/// Packet 67 AC-11: the MMU hardware / SEMM / extruder-bound keys enforce
/// their manifest bounds and ADR-0075 denied scopes, while the unbounded
/// negative `extra_loading_move` and per-tool/per-extruder overrides pass.
#[test]
fn p67_mmu_hardware_bounds_and_scopes() {
    let wipe_manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/wipe-tower/wipe-tower.toml");
    let wipe = load_module_from_paths(&wipe_manifest, &wipe_manifest.with_extension("wasm"))
        .expect("real wipe-tower manifest must load");
    let emit_manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml");
    let emit = load_module_from_paths(&emit_manifest, &emit_manifest.with_extension("wasm"))
        .expect("real machine-gcode-emit manifest must load");
    let bounds = ConfigBoundsIndex::try_from_modules([&wipe, &emit])
        .expect("wipe-tower and machine-gcode-emit schemas reconcile");

    let rejected = [
        ("cooling_tube_retraction", ConfigValue::Float(-1.0)),
        ("cooling_tube_length", ConfigValue::Float(-0.1)),
        ("parking_pos_retraction", ConfigValue::Float(-1.0)),
        ("filament_cooling_moves", ConfigValue::Int(21)),
        (
            "filament_minimal_purge_on_wipe_tower",
            ConfigValue::Float(-1.0),
        ),
        ("extruder_printable_height", ConfigValue::Float(1001.0)),
    ];
    for (key, value) in rejected {
        let source = HashMap::from([(key.to_string(), value)]);
        let error = resolve_global_config(&source, &bounds)
            .expect_err("out-of-range packet 67 value must reject");
        match error {
            ConfigResolutionError::OutOfRange {
                key: ref rejected_key,
                ..
            } => assert_eq!(
                rejected_key, key,
                "rejection must name the offending key {key}"
            ),
            other => panic!("expected OutOfRange naming {key}, got {other:?}"),
        }
    }

    // `extra_loading_move` has no bounds: negatives are canonical defaults.
    resolve_global_config(
        &HashMap::from([("extra_loading_move".to_string(), ConfigValue::Float(-5.0))]),
        &bounds,
    )
    .expect("extra_loading_move = -5.0 must be accepted");

    // `cooling_tube_length` is whole-print-only: tool scope denied.
    let tool_scope = HashMap::from([(
        "tool_config:0:cooling_tube_length".to_string(),
        ConfigValue::Float(10.0),
    )]);
    let error = resolve_config(
        &tool_scope,
        &bounds,
        &ResolutionTarget {
            tool_index: Some(0),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect_err("cooling_tube_length at tool scope must be denied");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "cooling_tube_length".to_owned(),
            scope: slicer_config::ConfigScope::Tool(0),
        }
    );

    // `single_extruder_multi_material` is whole-print-only: extruder scope denied.
    let extruder_scope = HashMap::from([(
        "extruder_config:0:single_extruder_multi_material".to_string(),
        ConfigValue::Bool(false),
    )]);
    let error = resolve_config(
        &extruder_scope,
        &bounds,
        &ResolutionTarget {
            extruder_index: Some(0),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect_err("single_extruder_multi_material at extruder scope must be denied");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "single_extruder_multi_material".to_owned(),
            scope: slicer_config::ConfigScope::Extruder(0),
        }
    );

    // Per-tool `filament_cooling_moves = 0` and per-extruder
    // `extruder_printable_height = 180.0` are in bounds and allowed.
    resolve_config(
        &HashMap::from([(
            "tool_config:1:filament_cooling_moves".to_string(),
            ConfigValue::Int(0),
        )]),
        &bounds,
        &ResolutionTarget {
            tool_index: Some(1),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect("tool_config:1:filament_cooling_moves = 0 must be accepted");
    resolve_config(
        &HashMap::from([(
            "extruder_config:1:extruder_printable_height".to_string(),
            ConfigValue::Float(180.0),
        )]),
        &bounds,
        &ResolutionTarget {
            extruder_index: Some(1),
            ..ResolutionTarget::default()
        },
        &ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        },
    )
    .expect("extruder_config:1:extruder_printable_height = 180.0 must be accepted");
}

/// AC-N1 (packet `orca-feature-gaps_72`): fast-purge enum/bounds rejections and
/// scope denials across the real `wipe-tower` and `machine-gcode-emit`
/// manifests. `prime_volume_mode = "Turbo"`, negative `flush_multiplier_fast`,
/// out-of-range `filament_flush_temp_fast`, `tool_config:0:prime_volume_mode`,
/// `tool_config:0:flush_multiplier_fast` (extruder/global only), and
/// `object_config:obj:filament_flush_temp_fast` all reject naming the key;
/// `extruder_config:1:flush_multiplier_fast = 0.0` and
/// `tool_config:1:filament_flush_temp_fast = 1500` succeed.
#[test]
fn p95_fast_purge_bounds() {
    let wipe_manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/wipe-tower/wipe-tower.toml");
    let wipe = load_module_from_paths(&wipe_manifest, &wipe_manifest.with_extension("wasm"))
        .unwrap_or_else(|error| panic!("real wipe-tower manifest must load: {error:?}"));
    let emit_manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml");
    let emit = load_module_from_paths(&emit_manifest, &emit_manifest.with_extension("wasm"))
        .unwrap_or_else(|error| panic!("real machine-gcode-emit manifest must load: {error:?}"));
    let bounds = ConfigBoundsIndex::try_from_modules([&wipe, &emit])
        .expect("wipe-tower and machine-gcode-emit schemas reconcile");
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };

    for (key, value) in [
        ("prime_volume_mode", ConfigValue::String("Turbo".into())),
        ("flush_multiplier_fast", ConfigValue::Float(-0.1)),
        ("filament_flush_temp_fast", ConfigValue::Int(-1)),
        ("filament_flush_temp_fast", ConfigValue::Int(1501)),
    ] {
        let source = HashMap::from([(key.to_string(), value)]);
        let error = resolve_global_config(&source, &bounds)
            .expect_err("invalid fast-purge value must reject");
        match error {
            ConfigResolutionError::OutOfRange {
                key: ref rejected_key,
                ..
            }
            | ConfigResolutionError::TypeMismatch {
                key: ref rejected_key,
                ..
            } => assert_eq!(
                rejected_key, key,
                "rejection must name the offending key {key}"
            ),
            other => panic!("expected OutOfRange/TypeMismatch naming {key}, got {other:?}"),
        }
    }

    // `prime_volume_mode` is whole-print-only and `flush_multiplier_fast` is
    // extruder/global only: tool-scope overrides are denied.
    for (wire_key, value, expected_key) in [
        (
            "tool_config:0:prime_volume_mode",
            ConfigValue::String("Fast".into()),
            "prime_volume_mode",
        ),
        (
            "tool_config:0:flush_multiplier_fast",
            ConfigValue::Float(1.5),
            "flush_multiplier_fast",
        ),
    ] {
        let source = HashMap::from([(wire_key.to_string(), value)]);
        let error = resolve_config(
            &source,
            &bounds,
            &ResolutionTarget {
                tool_index: Some(0),
                ..ResolutionTarget::default()
            },
            &expansion,
        )
        .expect_err("tool-scoped override of an extruder/global key must be denied");
        assert_eq!(
            error,
            ResolutionError::ScopeDenied {
                key: expected_key.to_owned(),
                scope: slicer_config::ConfigScope::Tool(0),
            },
            "{wire_key} must be denied at Tool(0)"
        );
    }

    // `filament_flush_temp_fast` is tool-capable but not object-scoped.
    let object_source = HashMap::from([(
        "object_config:obj:filament_flush_temp_fast".to_string(),
        ConfigValue::Int(260),
    )]);
    let object_error = resolve_config(
        &object_source,
        &bounds,
        &ResolutionTarget {
            object_id: "obj".to_string(),
            ..ResolutionTarget::default()
        },
        &expansion,
    )
    .expect_err("object-scoped filament_flush_temp_fast must be denied");
    assert_eq!(
        object_error,
        ResolutionError::ScopeDenied {
            key: "filament_flush_temp_fast".to_owned(),
            scope: slicer_config::ConfigScope::Object("obj".to_owned()),
        }
    );

    // Accepted: extruder-scoped `flush_multiplier_fast = 0.0` (min 0.0) and
    // tool-scoped `filament_flush_temp_fast = 1500` (max 1500).
    let extruder_source = HashMap::from([(
        "extruder_config:1:flush_multiplier_fast".to_string(),
        ConfigValue::Float(0.0),
    )]);
    resolve_config(
        &extruder_source,
        &bounds,
        &ResolutionTarget {
            extruder_index: Some(1),
            ..ResolutionTarget::default()
        },
        &expansion,
    )
    .expect("extruder_config:1:flush_multiplier_fast = 0.0 must be accepted");

    let tool_source = HashMap::from([(
        "tool_config:1:filament_flush_temp_fast".to_string(),
        ConfigValue::Int(1500),
    )]);
    resolve_config(
        &tool_source,
        &bounds,
        &ResolutionTarget {
            tool_index: Some(1),
            ..ResolutionTarget::default()
        },
        &expansion,
    )
    .expect("tool_config:1:filament_flush_temp_fast = 1500 must be accepted");
}

fn real_top_surface_ironing_bounds_index() -> ConfigBoundsIndex {
    let core =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/core-modules");
    let top_manifest = core.join("top-surface-ironing/top-surface-ironing.toml");
    let top_wasm = top_manifest.with_extension("wasm");
    let top = load_module_from_paths(&top_manifest, &top_wasm)
        .unwrap_or_else(|error| panic!("real top-surface-ironing manifest must load: {error:?}"));
    let rect_manifest = core.join("rectilinear-infill/rectilinear-infill.toml");
    let rect_wasm = rect_manifest.with_extension("wasm");
    let rect = load_module_from_paths(&rect_manifest, &rect_wasm)
        .unwrap_or_else(|error| panic!("real rectilinear-infill manifest must load: {error:?}"));
    // Pairing the top module with rectilinear-infill proves the co-declared
    // `infill_direction` table reconciles with the existing declarer.
    ConfigBoundsIndex::try_from_modules([&rect, &top])
        .expect("top + rectilinear schemas must reconcile including infill_direction")
}

#[test]
fn top_surface_ironing_p14_enum_and_bounds_enforced() {
    let bounds = real_top_surface_ironing_bounds_index();

    let source = HashMap::from([(
        "ironing_type".to_string(),
        ConfigValue::String("sideways".to_string()),
    )]);
    let err = resolve_global_config(&source, &bounds)
        .expect_err("unknown ironing_type enum value must reject");
    match err {
        ConfigResolutionError::TypeMismatch {
            key,
            expected,
            actual,
        } => {
            assert_eq!(key, "ironing_type");
            assert_eq!(expected, "one of the manifest-declared enum values");
            assert!(
                actual.contains("sideways"),
                "enum rejection must quote the rejected value, got {actual}"
            );
        }
        other => panic!("expected enum TypeMismatch, got {other:?}"),
    }

    for (key, value) in [("ironing_angle", -1.0_f64), ("ironing_inset", -1.0_f64)] {
        let source = HashMap::from([(key.to_string(), ConfigValue::Float(value))]);
        let err = resolve_global_config(&source, &bounds)
            .expect_err("below-min ironing value must reject");
        assert_out_of_range(err, key, value, None);
    }

    let source = HashMap::from([
        (
            "ironing_type".to_string(),
            ConfigValue::String("topmost".to_string()),
        ),
        ("ironing_angle".to_string(), ConfigValue::Float(359.0)),
        ("ironing_inset".to_string(), ConfigValue::Float(100.0)),
    ]);
    let resolved = resolve_global_config(&source, &bounds)
        .expect("ironing_type=topmost, ironing_angle=359, ironing_inset=100 must resolve");
    assert_eq!(
        resolved.extensions.get("ironing_type"),
        Some(&ConfigValue::String("topmost".to_string()))
    );
    assert_eq!(
        resolved.extensions.get("ironing_angle"),
        Some(&ConfigValue::Float(359.0))
    );
    assert_eq!(
        resolved.extensions.get("ironing_inset"),
        Some(&ConfigValue::Float(100.0))
    );

    let source = HashMap::from([("infill_direction".to_string(), ConfigValue::Float(361.0))]);
    let err = resolve_global_config(&source, &bounds)
        .expect_err("infill_direction above both declarers' max must reject");
    assert_out_of_range(err, "infill_direction", 361.0, None);
    let source = HashMap::from([("infill_direction".to_string(), ConfigValue::Float(360.0))]);
    resolve_global_config(&source, &bounds)
        .expect("infill_direction=360 boundary must resolve across both declarers");
}

/// AC-N2 (packet `orca-feature-gaps_74`): P93 ZAA bounds enforcement. Both
/// `zaa_min_z` (mm, [0, 100]) and `zaa_minimize_perimeter_height` (deg,
/// [0, 90]) reject out-of-range values on the real `z-anti-aliasing` manifest
/// and accept object-scoped overrides.
#[test]
fn p93_zaa_bounds() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/z-anti-aliasing/z-anti-aliasing.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("real z-anti-aliasing manifest must load: {error:?}"));
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let resolve = |source: &HashMap<String, ConfigValue>,
                   target: &ResolutionTarget|
     -> Result<ResolvedConfig, ResolutionError> {
        let scoped = ingest_resolution_config(source, &bounds)?;
        resolve_scope_stack(bounds.registry(), &scoped, target, &expansion)
    };

    for (key, value) in [
        ("zaa_min_z", -0.1),
        ("zaa_min_z", 100.1),
        ("zaa_minimize_perimeter_height", -0.1),
        ("zaa_minimize_perimeter_height", 90.1),
    ] {
        let source = HashMap::from([(key.to_string(), ConfigValue::Float(value))]);
        let error = resolve(&source, &ResolutionTarget::default())
            .expect_err("out-of-bounds ZAA value must reject");
        match error {
            ResolutionError::Application(ConfigResolutionError::OutOfRange {
                key: rejected_key,
                value: rejected_value,
                ..
            }) => {
                assert_eq!(rejected_key, key, "bounds rejection must name the key");
                assert_eq!(rejected_value, value);
            }
            other => panic!("expected OutOfRange for {key} = {value}, got {other:?}"),
        }
    }

    // Per-object override acceptance: object A carries 0.08, object B falls
    // back to the global 0.05.
    let source = HashMap::from([
        ("zaa_min_z".to_string(), ConfigValue::Float(0.05)),
        (
            "object_config:obj-A:zaa_min_z".to_string(),
            ConfigValue::Float(0.08),
        ),
        (
            "object_config:obj-A:zaa_enabled".to_string(),
            ConfigValue::Bool(true),
        ),
    ]);
    let object_a = resolve(
        &source,
        &ResolutionTarget {
            object_id: "obj-A".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("object-scoped zaa_min_z override must be accepted");
    assert_eq!(
        object_a.extensions.get("zaa_min_z"),
        Some(&ConfigValue::Float(0.08))
    );
    let object_b = resolve(
        &source,
        &ResolutionTarget {
            object_id: "obj-B".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("unoverridden object must inherit global zaa_min_z");
    assert_eq!(
        object_b.extensions.get("zaa_min_z"),
        Some(&ConfigValue::Float(0.05))
    );
}

/// AC-N2 (packet `orca-feature-gaps_06`): `brim_object_gap` bounds
/// (`[0, 2]`, canonical default `0.0`) and `brim_type` enum domain / default
/// (`auto_brim`) on the real `skirt-brim` manifest, plus object-scoped
/// overrides and tool/extruder denials.
#[test]
fn p06_brim_type_and_gap_bounds() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/skirt-brim/skirt-brim.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("real skirt-brim manifest must load: {error:?}"));
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let resolve = |source: &HashMap<String, ConfigValue>,
                   target: &ResolutionTarget|
     -> Result<ResolvedConfig, ResolutionError> {
        let scoped = ingest_resolution_config(source, &bounds)?;
        resolve_scope_stack(bounds.registry(), &scoped, target, &expansion)
    };

    // Registry-seeded canonical defaults.
    let defaults = resolve(&HashMap::new(), &ResolutionTarget::default())
        .expect("skirt-brim defaults must resolve");
    assert_eq!(
        defaults.extensions.get("brim_type"),
        Some(&ConfigValue::String("auto_brim".to_string())),
        "brim_type canonical default is auto_brim"
    );
    assert_eq!(
        defaults.extensions.get("brim_object_gap"),
        Some(&ConfigValue::Float(0.0)),
        "brim_object_gap canonical default is 0.0"
    );

    // AC-N2: 3.0 is above the canonical max 2 and must reject naming the key.
    let over_max = HashMap::from([("brim_object_gap".to_string(), ConfigValue::Float(3.0))]);
    let error = resolve(&over_max, &ResolutionTarget::default())
        .expect_err("brim_object_gap = 3.0 must reject");
    match error {
        ResolutionError::Application(ConfigResolutionError::OutOfRange { key, value, .. }) => {
            assert_eq!(key, "brim_object_gap");
            assert_eq!(value, 3.0);
        }
        other => panic!("expected OutOfRange naming brim_object_gap, got {other:?}"),
    }
    let below_min = HashMap::from([("brim_object_gap".to_string(), ConfigValue::Float(-0.1))]);
    let error = resolve(&below_min, &ResolutionTarget::default())
        .expect_err("brim_object_gap = -0.1 must reject");
    assert!(
        matches!(
            error,
            ResolutionError::Application(ConfigResolutionError::OutOfRange { ref key, .. })
                if key == "brim_object_gap"
        ),
        "expected OutOfRange naming brim_object_gap, got {error:?}"
    );
    for accepted in [0.0, 2.0] {
        let source = HashMap::from([("brim_object_gap".to_string(), ConfigValue::Float(accepted))]);
        let resolved = resolve(&source, &ResolutionTarget::default())
            .unwrap_or_else(|e| panic!("brim_object_gap = {accepted} must accept: {e:?}"));
        assert_eq!(
            resolved.extensions.get("brim_object_gap"),
            Some(&ConfigValue::Float(accepted))
        );
    }

    // Manifest enum domain rejects an unknown value at the bounds layer.
    let bad_enum = HashMap::from([(
        "brim_type".to_string(),
        ConfigValue::String("gyroid".to_string()),
    )]);
    let error = resolve(&bad_enum, &ResolutionTarget::default())
        .expect_err("brim_type = gyroid must reject at the enum domain");
    match error {
        ResolutionError::Application(ConfigResolutionError::TypeMismatch {
            key,
            expected,
            actual,
        }) => {
            assert_eq!(key, "brim_type");
            assert_eq!(expected, "one of the manifest-declared enum values");
            assert!(
                actual.contains("gyroid"),
                "enum rejection must name the offending value, got {actual}"
            );
        }
        other => panic!("expected enum TypeMismatch naming brim_type, got {other:?}"),
    }
    for shipped in [
        "auto_brim",
        "outer_only",
        "inner_only",
        "outer_and_inner",
        "no_brim",
    ] {
        let source = HashMap::from([(
            "brim_type".to_string(),
            ConfigValue::String(shipped.to_string()),
        )]);
        resolve(&source, &ResolutionTarget::default())
            .unwrap_or_else(|e| panic!("brim_type = {shipped} must accept: {e:?}"));
    }

    // Per-object override: object A carries no_brim and gap 1.0; object B
    // inherits the global outer_only and 0.0 gap.
    let source = HashMap::from([
        (
            "brim_type".to_string(),
            ConfigValue::String("outer_only".to_string()),
        ),
        (
            "object_config:obj-A:brim_type".to_string(),
            ConfigValue::String("no_brim".to_string()),
        ),
        (
            "object_config:obj-A:brim_object_gap".to_string(),
            ConfigValue::Float(1.0),
        ),
    ]);
    let object_a = resolve(
        &source,
        &ResolutionTarget {
            object_id: "obj-A".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("object-scoped brim overrides must be accepted");
    assert_eq!(
        object_a.extensions.get("brim_type"),
        Some(&ConfigValue::String("no_brim".to_string()))
    );
    assert_eq!(
        object_a.extensions.get("brim_object_gap"),
        Some(&ConfigValue::Float(1.0))
    );
    let object_b = resolve(
        &source,
        &ResolutionTarget {
            object_id: "obj-B".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("unoverridden object must inherit global brim values");
    assert_eq!(
        object_b.extensions.get("brim_type"),
        Some(&ConfigValue::String("outer_only".to_string()))
    );
    assert_eq!(
        object_b.extensions.get("brim_object_gap"),
        Some(&ConfigValue::Float(0.0))
    );

    // Whole-print-ish scope denials: both keys deny tool and extruder scopes.
    let tool_scope = HashMap::from([(
        "tool_config:0:brim_type".to_string(),
        ConfigValue::String("outer_only".to_string()),
    )]);
    let error = resolve(
        &tool_scope,
        &ResolutionTarget {
            tool_index: Some(0),
            ..ResolutionTarget::default()
        },
    )
    .expect_err("brim_type at tool scope must be denied");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "brim_type".to_owned(),
            scope: slicer_config::ConfigScope::Tool(0),
        }
    );
    let extruder_scope = HashMap::from([(
        "extruder_config:0:brim_object_gap".to_string(),
        ConfigValue::Float(0.5),
    )]);
    let error = resolve(
        &extruder_scope,
        &ResolutionTarget {
            extruder_index: Some(0),
            ..ResolutionTarget::default()
        },
    )
    .expect_err("brim_object_gap at extruder scope must be denied");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "brim_object_gap".to_owned(),
            scope: slicer_config::ConfigScope::Extruder(0),
        }
    );
}

/// AC-N2 (packet `orca-feature-gaps_07`): `brim_ears_max_angle` bounds
/// (`[0, 180]`, canonical default `125`) and `brim_ears_detection_length`
/// bounds (`>= 0`, no max, canonical default `1.0`) on the real `skirt-brim`
/// manifest, plus object-scoped overrides, `brim_ears` enum acceptance, and
/// `denied_scopes = ["extruder", "tool"]` enforcement.
#[test]
fn p07_brim_ears_bounds() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/skirt-brim/skirt-brim.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("real skirt-brim manifest must load: {error:?}"));
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let resolve = |source: &HashMap<String, ConfigValue>,
                   target: &ResolutionTarget|
     -> Result<ResolvedConfig, ResolutionError> {
        let scoped = ingest_resolution_config(source, &bounds)?;
        resolve_scope_stack(bounds.registry(), &scoped, target, &expansion)
    };

    // Registry-seeded canonical defaults.
    let defaults = resolve(&HashMap::new(), &ResolutionTarget::default())
        .expect("skirt-brim defaults must resolve");
    assert_eq!(
        defaults.extensions.get("brim_ears_max_angle"),
        Some(&ConfigValue::Float(125.0)),
        "brim_ears_max_angle canonical default is 125"
    );
    assert_eq!(
        defaults.extensions.get("brim_ears_detection_length"),
        Some(&ConfigValue::Float(1.0)),
        "brim_ears_detection_length canonical default is 1.0"
    );

    // AC-N2: max_angle above canonical max 180 and below canonical min 0
    // reject naming the key rather than clamping.
    let over_max = HashMap::from([("brim_ears_max_angle".to_string(), ConfigValue::Float(200.0))]);
    let error = resolve(&over_max, &ResolutionTarget::default())
        .expect_err("brim_ears_max_angle = 200 must reject");
    match error {
        ResolutionError::Application(ConfigResolutionError::OutOfRange { key, value, .. }) => {
            assert_eq!(key, "brim_ears_max_angle");
            assert_eq!(value, 200.0);
        }
        other => panic!("expected OutOfRange naming brim_ears_max_angle, got {other:?}"),
    }
    let below_min = HashMap::from([("brim_ears_max_angle".to_string(), ConfigValue::Float(-0.1))]);
    let error = resolve(&below_min, &ResolutionTarget::default())
        .expect_err("brim_ears_max_angle = -0.1 must reject");
    assert!(
        matches!(
            error,
            ResolutionError::Application(ConfigResolutionError::OutOfRange { ref key, .. })
                if key == "brim_ears_max_angle"
        ),
        "expected OutOfRange naming brim_ears_max_angle, got {error:?}"
    );
    for accepted in [0.0, 125.0, 180.0] {
        let source = HashMap::from([(
            "brim_ears_max_angle".to_string(),
            ConfigValue::Float(accepted),
        )]);
        let resolved = resolve(&source, &ResolutionTarget::default())
            .unwrap_or_else(|e| panic!("brim_ears_max_angle = {accepted} must accept: {e:?}"));
        assert_eq!(
            resolved.extensions.get("brim_ears_max_angle"),
            Some(&ConfigValue::Float(accepted))
        );
    }

    // AC-N2: detection length below canonical min 0 rejects naming the key;
    // there is no canonical max, so a large positive value is accepted.
    let negative = HashMap::from([(
        "brim_ears_detection_length".to_string(),
        ConfigValue::Float(-1.0),
    )]);
    let error = resolve(&negative, &ResolutionTarget::default())
        .expect_err("brim_ears_detection_length = -1.0 must reject");
    match error {
        ResolutionError::Application(ConfigResolutionError::OutOfRange { key, value, .. }) => {
            assert_eq!(key, "brim_ears_detection_length");
            assert_eq!(value, -1.0);
        }
        other => panic!("expected OutOfRange naming brim_ears_detection_length, got {other:?}"),
    }
    for accepted in [0.0, 1.0, 50.0] {
        let source = HashMap::from([(
            "brim_ears_detection_length".to_string(),
            ConfigValue::Float(accepted),
        )]);
        let resolved = resolve(&source, &ResolutionTarget::default()).unwrap_or_else(|e| {
            panic!("brim_ears_detection_length = {accepted} must accept: {e:?}")
        });
        assert_eq!(
            resolved.extensions.get("brim_ears_detection_length"),
            Some(&ConfigValue::Float(accepted))
        );
    }

    // `brim_ears` is a valid manifest enum value.
    let ears_type = HashMap::from([(
        "brim_type".to_string(),
        ConfigValue::String("brim_ears".to_string()),
    )]);
    resolve(&ears_type, &ResolutionTarget::default())
        .expect("brim_type = brim_ears must accept at the enum domain");

    // Object-scoped overrides for both ear keys are accepted: object A
    // overrides both, object B inherits the global defaults.
    let source = HashMap::from([
        (
            "object_config:obj-A:brim_ears_max_angle".to_string(),
            ConfigValue::Float(100.0),
        ),
        (
            "object_config:obj-A:brim_ears_detection_length".to_string(),
            ConfigValue::Float(3.0),
        ),
    ]);
    let object_a = resolve(
        &source,
        &ResolutionTarget {
            object_id: "obj-A".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("object-scoped brim ear overrides must be accepted");
    assert_eq!(
        object_a.extensions.get("brim_ears_max_angle"),
        Some(&ConfigValue::Float(100.0))
    );
    assert_eq!(
        object_a.extensions.get("brim_ears_detection_length"),
        Some(&ConfigValue::Float(3.0))
    );
    let object_b = resolve(
        &source,
        &ResolutionTarget {
            object_id: "obj-B".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("unoverridden object must inherit global brim ear values");
    assert_eq!(
        object_b.extensions.get("brim_ears_max_angle"),
        Some(&ConfigValue::Float(125.0))
    );
    assert_eq!(
        object_b.extensions.get("brim_ears_detection_length"),
        Some(&ConfigValue::Float(1.0))
    );

    // Whole-print/tool-denied scope rules: both ear keys deny `tool` and
    // `extruder` scopes at resolution.
    for (wire_key, expected_key, value, target) in [
        (
            "tool_config:0:brim_ears_max_angle",
            "brim_ears_max_angle",
            ConfigValue::Float(100.0),
            ResolutionTarget {
                tool_index: Some(0),
                ..ResolutionTarget::default()
            },
        ),
        (
            "tool_config:0:brim_ears_detection_length",
            "brim_ears_detection_length",
            ConfigValue::Float(2.0),
            ResolutionTarget {
                tool_index: Some(0),
                ..ResolutionTarget::default()
            },
        ),
        (
            "extruder_config:0:brim_ears_max_angle",
            "brim_ears_max_angle",
            ConfigValue::Float(100.0),
            ResolutionTarget {
                extruder_index: Some(0),
                ..ResolutionTarget::default()
            },
        ),
        (
            "extruder_config:0:brim_ears_detection_length",
            "brim_ears_detection_length",
            ConfigValue::Float(2.0),
            ResolutionTarget {
                extruder_index: Some(0),
                ..ResolutionTarget::default()
            },
        ),
    ] {
        let source = HashMap::from([(wire_key.to_string(), value)]);
        let error = match resolve(&source, &target) {
            Ok(_) => panic!("{wire_key} must be denied at its scope"),
            Err(error) => error,
        };
        assert!(
            matches!(
                error,
                ResolutionError::ScopeDenied { ref key, .. } if key == expected_key
            ),
            "expected ScopeDenied naming {expected_key} for {wire_key}, got {error:?}"
        );
    }
}

/// Packet `orca-feature-gaps_08`: the skirt manifest enum domains and numeric
/// bounds reject values before they can reach a `ConfigView`.
#[test]
fn skirt_keys_reject_invalid_enum_domains_and_out_of_range_angles() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/skirt-brim/skirt-brim.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("real skirt-brim manifest must load: {error:?}"));
    let bounds =
        ConfigBoundsIndex::try_from_modules([&module]).expect("skirt-brim schema must reconcile");

    for (key, value) in [("skirt_type", "outer_only"), ("draft_shield", "limited")] {
        let source = HashMap::from([(key.to_string(), ConfigValue::String(value.to_string()))]);
        let error = resolve_global_config(&source, &bounds)
            .expect_err("an invalid skirt enum value must reject");
        match error {
            ConfigResolutionError::TypeMismatch {
                key: rejected_key,
                expected,
                actual,
            } => {
                assert_eq!(rejected_key, key, "enum rejection must name {key}");
                assert_eq!(
                    expected, "one of the manifest-declared enum values",
                    "enum rejection must come from the manifest domain"
                );
                assert!(
                    actual.contains(value),
                    "enum rejection must name the offending value {value:?}, got {actual:?}"
                );
            }
            other => panic!("expected enum TypeMismatch for {key} = {value}, got {other:?}"),
        }
    }

    let source = HashMap::from([("skirt_start_angle".to_string(), ConfigValue::Float(200.0))]);
    let error = resolve_global_config(&source, &bounds)
        .expect_err("skirt_start_angle above max 180 must reject");
    assert_out_of_range(error, "skirt_start_angle", 200.0, None);
}

/// AC-6 (packet `orca-feature-gaps_09`): the real `fuzzy-skin` manifest's enum
/// domains and bool typing are enforced by the scheduler config bounds index:
/// `fuzzy_skin = "bogus"` and `fuzzy_skin_mode = "bogus"` reject with enum
/// `TypeMismatch` naming the key and its manifest-declared value domain, every
/// legal value of both enums resolves, `fuzzy_skin_first_layer = 3` rejects
/// with `TypeMismatch`, and the three PrintRegionConfig keys deny the
/// whole-print-ish tool/extruder scopes.
#[test]
fn p09_fuzzy_skin_enum_and_bounds() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/fuzzy-skin/fuzzy-skin.toml");
    let wasm = manifest.with_extension("wasm");
    let module = load_module_from_paths(&manifest, &wasm)
        .unwrap_or_else(|error| panic!("real fuzzy-skin manifest must load: {error:?}"));
    let bounds = ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let resolve = |source: &HashMap<String, ConfigValue>,
                   target: &ResolutionTarget|
     -> Result<ResolvedConfig, ResolutionError> {
        let scoped = ingest_resolution_config(source, &bounds)?;
        resolve_scope_stack(bounds.registry(), &scoped, target, &expansion)
    };

    // Registry-seeded canonical defaults.
    let defaults = resolve(&HashMap::new(), &ResolutionTarget::default())
        .expect("fuzzy-skin defaults must resolve");
    assert_eq!(
        defaults.extensions.get("fuzzy_skin"),
        Some(&ConfigValue::String("disabled_fuzzy".to_string())),
        "fuzzy_skin canonical default is disabled_fuzzy"
    );
    assert_eq!(
        defaults.extensions.get("fuzzy_skin_first_layer"),
        Some(&ConfigValue::Bool(false)),
        "fuzzy_skin_first_layer canonical default is false"
    );
    assert_eq!(
        defaults.extensions.get("fuzzy_skin_mode"),
        Some(&ConfigValue::String("displacement".to_string())),
        "fuzzy_skin_mode canonical default is displacement"
    );

    // Both enum keys reject an unknown value with the enum TypeMismatch.
    for (key, values) in [
        (
            "fuzzy_skin",
            &[
                "none",
                "external",
                "hole",
                "all",
                "allwalls",
                "disabled_fuzzy",
            ][..],
        ),
        (
            "fuzzy_skin_mode",
            &["displacement", "extrusion", "combined"][..],
        ),
    ] {
        let bad = HashMap::from([(key.to_string(), ConfigValue::String("bogus".to_string()))]);
        let error = resolve(&bad, &ResolutionTarget::default())
            .expect_err("an out-of-domain enum value must reject");
        match error {
            ResolutionError::Application(ConfigResolutionError::TypeMismatch {
                key: rejected_key,
                expected,
                actual,
            }) => {
                assert_eq!(rejected_key, key, "enum rejection must name the key");
                assert_eq!(
                    expected, "one of the manifest-declared enum values",
                    "enum rejection must be the manifest-domain TypeMismatch"
                );
                assert!(
                    actual.contains("bogus"),
                    "enum rejection must echo the unsupported value, got {actual}"
                );
            }
            other => panic!("expected enum TypeMismatch for {key} = bogus, got {other:?}"),
        }

        for legal in values {
            let source =
                HashMap::from([(key.to_string(), ConfigValue::String((*legal).to_string()))]);
            let resolved = resolve(&source, &ResolutionTarget::default())
                .unwrap_or_else(|error| panic!("{key} = {legal} must resolve: {error:?}"));
            assert_eq!(
                resolved.extensions.get(key),
                Some(&ConfigValue::String((*legal).to_string())),
                "{key} = {legal} must be retained in the resolved extensions"
            );
        }
    }

    // A non-boolean value for fuzzy_skin_first_layer rejects with TypeMismatch.
    let bad_bool = HashMap::from([("fuzzy_skin_first_layer".to_string(), ConfigValue::Int(3))]);
    let error = resolve(&bad_bool, &ResolutionTarget::default())
        .expect_err("fuzzy_skin_first_layer = 3 must reject");
    match error {
        ResolutionError::Application(ConfigResolutionError::TypeMismatch {
            key, expected, ..
        }) => {
            assert_eq!(key, "fuzzy_skin_first_layer");
            assert_eq!(expected, "Bool");
        }
        other => panic!("expected Bool TypeMismatch for fuzzy_skin_first_layer = 3, got {other:?}"),
    }

    // PrintRegionConfig keys: object statable, denied at tool/extruder scopes.
    let object_override = HashMap::from([(
        "object_config:obj-A:fuzzy_skin".to_string(),
        ConfigValue::String("external".to_string()),
    )]);
    let object_resolved = resolve(
        &object_override,
        &ResolutionTarget {
            object_id: "obj-A".to_string(),
            ..ResolutionTarget::default()
        },
    )
    .expect("fuzzy_skin is statable per object");
    assert_eq!(
        object_resolved.extensions.get("fuzzy_skin"),
        Some(&ConfigValue::String("external".to_string()))
    );

    for (wire_key, scope, target) in [
        (
            "tool_config:0:fuzzy_skin",
            slicer_config::ConfigScope::Tool(0),
            ResolutionTarget {
                tool_index: Some(0),
                ..ResolutionTarget::default()
            },
        ),
        (
            "extruder_config:0:fuzzy_skin_first_layer",
            slicer_config::ConfigScope::Extruder(0),
            ResolutionTarget {
                extruder_index: Some(0),
                ..ResolutionTarget::default()
            },
        ),
        (
            "tool_config:0:fuzzy_skin_mode",
            slicer_config::ConfigScope::Tool(0),
            ResolutionTarget {
                tool_index: Some(0),
                ..ResolutionTarget::default()
            },
        ),
    ] {
        let key = wire_key.rsplit_once(':').expect("wire key has a field").1;
        let value = if key == "fuzzy_skin_first_layer" {
            ConfigValue::Bool(true)
        } else {
            ConfigValue::String(
                if key == "fuzzy_skin" {
                    "external"
                } else {
                    "extrusion"
                }
                .to_string(),
            )
        };
        let source = HashMap::from([(wire_key.to_string(), value)]);
        let error = resolve(&source, &target).expect_err("denied scope must reject");
        assert_eq!(
            error,
            ResolutionError::ScopeDenied {
                key: key.to_owned(),
                scope
            }
        );
    }
}

/// AC-10 (packet `orca-feature-gaps_10`): the scheduler's config bounds index
/// loaded from the real coherent fuzzy-skin module manifests enforces the
/// canonical ranges for `fuzzy_skin_scale` (0.1..=500), `fuzzy_skin_octaves`
/// (1..=10), and `fuzzy_skin_persistence` (0.01..=1.0): out-of-range values
/// reject with `OutOfRange` and both boundary values resolve.
#[test]
fn p10_fuzzy_skin_noise_parameter_bounds() {
    let modules = [
        "perlin-fuzzy-skin",
        "billow-fuzzy-skin",
        "ridged-multi-fuzzy-skin",
        "voronoi-fuzzy-skin",
    ];
    for stem in modules {
        let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../modules/core-modules")
            .join(stem)
            .join(format!("{stem}.toml"));
        let wasm = manifest.with_extension("wasm");
        let module = load_module_from_paths(&manifest, &wasm)
            .unwrap_or_else(|error| panic!("real {stem} manifest must load: {error:?}"));
        let bounds =
            ConfigBoundsIndex::try_from_modules([&module]).expect("fixture schemas reconcile");
        let expansion = ExpansionContext {
            nozzle_diameter_mm: 0.4,
            ..ExpansionContext::default()
        };
        let resolve =
            |source: &HashMap<String, ConfigValue>| -> Result<ResolvedConfig, ResolutionError> {
                let scoped = ingest_resolution_config(source, &bounds)?;
                resolve_scope_stack(
                    bounds.registry(),
                    &scoped,
                    &ResolutionTarget::default(),
                    &expansion,
                )
            };

        let defaults = resolve(&HashMap::new()).expect("noise-parameter defaults resolve");
        assert_eq!(
            defaults.extensions.get("fuzzy_skin_scale"),
            Some(&ConfigValue::Float(1.0)),
            "{stem}: fuzzy_skin_scale default 1.0"
        );
        assert_eq!(
            defaults.extensions.get("fuzzy_skin_octaves"),
            Some(&ConfigValue::Int(4)),
            "{stem}: fuzzy_skin_octaves default 4"
        );
        assert_eq!(
            defaults.extensions.get("fuzzy_skin_persistence"),
            Some(&ConfigValue::Float(0.5)),
            "{stem}: fuzzy_skin_persistence default 0.5"
        );

        let rejected_cases: [(&str, ConfigValue, f64); 6] = [
            ("fuzzy_skin_octaves", ConfigValue::Int(0), 0.0),
            ("fuzzy_skin_octaves", ConfigValue::Int(11), 11.0),
            ("fuzzy_skin_persistence", ConfigValue::Float(0.0), 0.0),
            ("fuzzy_skin_persistence", ConfigValue::Float(1.5), 1.5),
            ("fuzzy_skin_scale", ConfigValue::Float(0.05), 0.05),
            ("fuzzy_skin_scale", ConfigValue::Float(600.0), 600.0),
        ];
        for (key, value, expected_value) in rejected_cases {
            let source = HashMap::from([(key.to_string(), value)]);
            let error = resolve(&source).expect_err("out-of-range noise parameter must reject");
            match error {
                ResolutionError::Application(ConfigResolutionError::OutOfRange {
                    key: rejected_key,
                    value: rejected_value,
                    ..
                }) => {
                    assert_eq!(rejected_key, key, "{stem}: OutOfRange must name the key");
                    assert_eq!(
                        rejected_value, expected_value,
                        "{stem}: OutOfRange must carry the offending value"
                    );
                }
                other => {
                    panic!("{stem}: expected OutOfRange for {key}={expected_value}, got {other:?}")
                }
            }
        }

        let boundary_cases: [(&str, ConfigValue); 6] = [
            ("fuzzy_skin_octaves", ConfigValue::Int(1)),
            ("fuzzy_skin_octaves", ConfigValue::Int(10)),
            ("fuzzy_skin_persistence", ConfigValue::Float(0.01)),
            ("fuzzy_skin_persistence", ConfigValue::Float(1.0)),
            ("fuzzy_skin_scale", ConfigValue::Float(0.1)),
            ("fuzzy_skin_scale", ConfigValue::Float(500.0)),
        ];
        for (key, value) in boundary_cases {
            let source = HashMap::from([(key.to_string(), value.clone())]);
            let resolved = resolve(&source).unwrap_or_else(|error| {
                panic!("{stem}: boundary {key}={value:?} must resolve: {error:?}")
            });
            assert_eq!(
                resolved.extensions.get(key),
                Some(&value),
                "{stem}: boundary {key}={value:?} must be retained in extensions"
            );
        }
    }
}
