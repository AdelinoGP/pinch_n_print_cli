//! Packet 59 Step 1 / AC-8: `tool_config:<idx>:<module key>` for a
//! `path-optimization-default` key must land in the per-tool `ResolvedConfig`
//! that the emitter receives.
//!
//! This is the plumbing gate for the emitter's per-tool reads. Canonical
//! `GCode::_do_export` lifts by `z_hop.get_at(incoming filament)` and the
//! boundary `GCode::retract()` uses the live filament's retraction length and
//! speed (`src/libslic3r/GCode.cpp`). The port reaches those values through
//! `DefaultGCodeEmitter::tool_configs` → `ResolvedConfig::extensions`, which is
//! `resolve_runtime_scopes`' per-tool map. This test proves the production
//! resolver puts authored per-tool values there before the emitter relies on
//! them, and that module defaults are seeded into the default config.
//!
//! The module directory is the workspace `modules/core-modules`; the keys are
//! declared only by `path-optimization-default`'s manifest, so a loaded and
//! assembled registry is load-bearing here.
//!
//! Verification: `cargo test -p slicer-runtime --test integration -- by_object_tool_keys`

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::ConfigValue;
use slicer_runtime::run::prepare_prepass_context;

/// Workspace root, derived the same way sibling integration tests derive it
/// (`crates/slicer-runtime` is two levels below the root).
fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

fn cube_model() -> PathBuf {
    workspace_root().join("resources").join("20mm_cube.obj")
}

/// Assert that `extensions[key]` is exactly `ConfigValue::Float(expected)`.
///
/// The authored values (`1.5`, `20.0`) and the manifest default (`0.4`) are all
/// exactly representable as `f64`, and `parse_registry_default` parses float
/// defaults directly into `ConfigValue::Float(f64)`, so exact equality is the
/// contract — a tolerance would hide a resolver that rounded through `f32`.
/// The whole map is printed on failure so the observed shape is recorded, not
/// just the missing key.
fn assert_float_extension(
    map: &std::collections::BTreeMap<String, ConfigValue>,
    key: &str,
    expected: f64,
    label: &str,
) {
    match map.get(key) {
        Some(ConfigValue::Float(actual)) => assert_eq!(
            *actual, expected,
            "{label}.extensions[{key:?}] expected Float({expected}), got Float({actual}); \
             observed extensions: {map:?}"
        ),
        other => panic!(
            "{label}.extensions[{key:?}] expected Float({expected}), got {other:?}; \
             observed extensions: {map:?}"
        ),
    }
}

#[test]
fn by_object_tool_keys_reach_per_tool_resolved_config() {
    let mesh = Arc::new(
        slicer_model_io::load_model(&cube_model()).expect("resources/20mm_cube.obj must load"),
    );
    let module_dirs = vec![core_modules_dir()];

    let mut config_source = HashMap::new();
    config_source.insert("tool_config:1:z_hop".to_string(), ConfigValue::Float(1.5));
    config_source.insert(
        "tool_config:1:retraction_speed".to_string(),
        ConfigValue::Float(20.0),
    );

    // Layer ranges are not part of this contract; an empty set keeps the
    // resolver on the global + tool scopes this test observes.
    let context =
        prepare_prepass_context(mesh, config_source, Vec::new(), &module_dirs, true, false)
            .expect("prepare_prepass_context must resolve by-object tool keys");

    let tool_config = context.tool_configs.get(&1).unwrap_or_else(|| {
        panic!(
            "per-tool config for tool 1 is missing; resolved tool keys: {:?}",
            context.tool_configs.keys().collect::<Vec<_>>()
        )
    });

    // AC-8: authored `tool_config:1:*` values reach the per-tool map the
    // emitter receives through `with_tool_configs`.
    assert_float_extension(&tool_config.extensions, "z_hop", 1.5, "tool_configs[1]");
    assert_float_extension(
        &tool_config.extensions,
        "retraction_speed",
        20.0,
        "tool_configs[1]",
    );

    // AC-8: the default config carries the `path-optimization-default` manifest
    // default (`z_hop = 0.4`), seeded by `seed_registry_defaults` rather than
    // authored. This is the emitter's second resolution step.
    assert_float_extension(
        &context.default_resolved_config.extensions,
        "z_hop",
        0.4,
        "default_resolved_config",
    );
}
