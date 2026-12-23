//! Typed `config-view` boundary semantics for the WIT host bridge.
//!
//! Mirrors the in-process typed accessors on `slicer_ir::ConfigView`
//! (docs/05_module_sdk.md Â§SDK config) so that a module observes identical
//! numeric semantics whether it reads config in-process or over the WASM
//! component-model boundary. These tests lock in subnormal-normalization
//! parity between `slicer-ir::ConfigView::get_float` and
//! `wit_host::normalize_subnormal_boundary`, plus the pass-through behavior
//! of finite/non-finite values.

#![allow(missing_docs)]

use slicer_wasm_host::host::{config_value_to_storage, normalize_subnormal_boundary};

#[test]
fn boundary_normalizes_subnormal_to_zero() {
    let subnormal = f64::from_bits(1);
    assert!(subnormal.is_subnormal());
    assert_eq!(normalize_subnormal_boundary(subnormal), 0.0);
    assert_eq!(normalize_subnormal_boundary(-subnormal), 0.0);
}

#[test]
fn boundary_passes_through_normal_values() {
    for v in [0.0_f64, 1.0, -1.5, 1e-200, 1e200, f64::MIN_POSITIVE] {
        assert_eq!(normalize_subnormal_boundary(v), v);
    }
}

#[test]
fn boundary_preserves_nan_and_infinity() {
    assert!(normalize_subnormal_boundary(f64::NAN).is_nan());
    assert_eq!(normalize_subnormal_boundary(f64::INFINITY), f64::INFINITY);
    assert_eq!(
        normalize_subnormal_boundary(f64::NEG_INFINITY),
        f64::NEG_INFINITY
    );
}

#[test]
fn config_value_to_storage_round_trips_basic_types() {
    use slicer_ir::ConfigValue;
    use slicer_wasm_host::host::ConfigValueStorage;

    assert!(matches!(
        config_value_to_storage(&ConfigValue::Bool(true)),
        ConfigValueStorage::Bool(true)
    ));
    assert!(matches!(
        config_value_to_storage(&ConfigValue::Int(7)),
        ConfigValueStorage::Int(7)
    ));
    assert!(matches!(
        config_value_to_storage(&ConfigValue::Float(0.25)),
        ConfigValueStorage::Float(v) if v == 0.25
    ));
    assert!(matches!(
        config_value_to_storage(&ConfigValue::String("x".into())),
        ConfigValueStorage::Str(s) if s == "x"
    ));
}

#[test]
fn config_value_to_storage_homogeneous_float_list_collapses() {
    use slicer_ir::ConfigValue;
    use slicer_wasm_host::host::ConfigValueStorage;

    let v = ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(2.0)]);
    match config_value_to_storage(&v) {
        ConfigValueStorage::FloatList(xs) => assert_eq!(xs, vec![1.0, 2.0]),
        other => panic!("expected FloatList, got {other:?}"),
    }
}

/// AC-9: an Int-element list is a numeric vector, not a debug string.
///
/// The WIT wire only carries `list<f64>` / `list<string>`, so the storage
/// conversion decides the leg's answer. `ConfigView::get_float_list` accepts
/// `1` and `1.0` alike, so an int-list key (`filament_map`) must collapse to
/// `FloatList` instead of falling through to a `Str` debug rendering.
#[test]
fn config_value_to_storage_int_list_collapses_to_float_list() {
    use slicer_ir::ConfigValue;
    use slicer_wasm_host::host::ConfigValueStorage;

    let v = ConfigValue::List(vec![
        ConfigValue::Int(1),
        ConfigValue::Float(2.5),
        ConfigValue::Int(3),
    ]);
    match config_value_to_storage(&v) {
        ConfigValueStorage::FloatList(xs) => assert_eq!(xs, vec![1.0, 2.5, 3.0]),
        other => panic!("expected FloatList for a numeric list, got {other:?}"),
    }
}

// ── ADR-0075: typed lists and per-tool / per-extruder child views ────────

/// Build the resource a guest's `config-view` handle would point at, projected
/// through a module whitelist of `declared`.
fn scoped_resource(
    declared: &[&str],
    root: &[(&str, slicer_ir::ConfigValue)],
    tiers: &slicer_ir::ScopedConfigTiers,
) -> (
    slicer_wasm_host::host::HostExecutionContext,
    wasmtime::component::Resource<slicer_wasm_host::host::ConfigViewData>,
) {
    use slicer_wasm_host::host::{config_view_to_data, HostExecutionContextBuilder};
    use std::collections::HashMap;

    let source: HashMap<String, slicer_ir::ConfigValue> = root
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect();
    let view = slicer_ir::ConfigView::from_declared(&source, declared.iter().copied())
        .with_scoped_tiers(tiers);
    let mut ctx = HostExecutionContextBuilder::new("config-view-witness", 0.0, 0.2).build();
    let handle = ctx
        .push_config_view(config_view_to_data(&view))
        .expect("config resource");
    (ctx, handle)
}

fn topology(tool_count: u32, extruder_count: u32) -> slicer_ir::ConfigTopology {
    slicer_ir::ConfigTopology {
        tool_count,
        extruder_count,
        filament_map: (0..tool_count)
            .map(|tool| tool.min(extruder_count.saturating_sub(1)))
            .collect(),
    }
}

/// AC-9: the typed list getters read a whole vector and fail closed on a
/// scalar, an absent key, or a mixed vector.
#[test]
fn boundary_typed_list_getters_read_whole_vectors_only() {
    use slicer_ir::ConfigValue;

    let tiers = slicer_ir::ScopedConfigTiers::default();
    let (mut ctx, handle) = scoped_resource(
        &[
            "filament_density",
            "filament_colour",
            "filament_map",
            "mixed_vector",
            "nozzle_diameter",
        ],
        &[
            (
                "filament_density",
                ConfigValue::List(vec![ConfigValue::Float(1.24), ConfigValue::Float(1.27)]),
            ),
            (
                "filament_colour",
                ConfigValue::List(vec![
                    ConfigValue::String("#ff0000".into()),
                    ConfigValue::String("#00ff00".into()),
                ]),
            ),
            // Canonical `int-list` (`filament_map`): an Int element is a valid
            // spelling of the same number, so this must cross as a numeric
            // vector exactly like `filament_density` does (AC-9 parity with
            // `ConfigView::get_float_list`).
            (
                "filament_map",
                ConfigValue::List(vec![
                    ConfigValue::Int(1),
                    ConfigValue::Int(1),
                    ConfigValue::Int(2),
                ]),
            ),
            // A genuinely mixed vector: not numeric and not a string vector.
            (
                "mixed_vector",
                ConfigValue::List(vec![ConfigValue::Int(1), ConfigValue::String("x".into())]),
            ),
            ("nozzle_diameter", ConfigValue::Float(0.4)),
        ],
        &tiers,
    );

    assert_eq!(
        ctx.config_view_float_list(&handle, "filament_density")
            .unwrap(),
        Some(vec![1.24, 1.27]),
        "the whole per-filament vector, not its first element"
    );
    assert_eq!(
        ctx.config_view_string_list(&handle, "filament_colour")
            .unwrap(),
        Some(vec!["#ff0000".to_string(), "#00ff00".to_string()])
    );
    // A scalar key is not a list, and a missing key is absent: both fail closed.
    assert_eq!(
        ctx.config_view_float_list(&handle, "nozzle_diameter")
            .unwrap(),
        None
    );
    assert_eq!(ctx.config_view_float_list(&handle, "absent").unwrap(), None);
    assert_eq!(
        ctx.config_view_string_list(&handle, "absent").unwrap(),
        None
    );
    assert_eq!(
        ctx.config_view_string_list(&handle, "filament_density")
            .unwrap(),
        None,
        "a numeric vector is not a string vector"
    );
    // An Int-element list reads as numbers on both legs, so a WASM guest sees
    // the same `Some(vec![1.0, 1.0, 2.0])` a native module does.
    assert_eq!(
        ctx.config_view_float_list(&handle, "filament_map").unwrap(),
        Some(vec![1.0, 1.0, 2.0]),
        "an int-list key must cross as a numeric vector, not a debug string"
    );
    assert_eq!(
        ctx.config_view_string_list(&handle, "filament_map")
            .unwrap(),
        None,
        "an int-list key is not a string vector"
    );
    // A mixed vector is neither: both getters fail closed rather than
    // truncating it to the elements that happen to match.
    assert_eq!(
        ctx.config_view_float_list(&handle, "mixed_vector").unwrap(),
        None
    );
    assert_eq!(
        ctx.config_view_string_list(&handle, "mixed_vector")
            .unwrap(),
        None
    );
}

/// AC-9: an empty vector reads as `Some(vec![])` on **both** list getters, the
/// same answer the in-process getters give.
///
/// `ConfigValue::List(vec![])` carries no element to type, so the storage
/// conversion reads it as a numeric vector (`all-float` holds vacuously) and
/// `get-string-list` used to answer `none` for it while the native
/// `ConfigView::get_string_list` answered `Some(vec![])`. The native getters are
/// the reference the WIT bridge mirrors, so both legs are read here.
#[test]
fn boundary_empty_list_reads_as_an_empty_vector_on_both_getters() {
    use slicer_ir::ConfigValue;

    let mut native_source: std::collections::HashMap<String, ConfigValue> =
        std::collections::HashMap::new();
    native_source.insert("empty_vector".to_string(), ConfigValue::List(Vec::new()));
    let native_view = slicer_ir::ConfigView::from_map(native_source);

    let tiers = slicer_ir::ScopedConfigTiers::default();
    let (mut ctx, handle) = scoped_resource(
        &["empty_vector"],
        &[("empty_vector", ConfigValue::List(Vec::new()))],
        &tiers,
    );

    // The in-process contract first, so a native regression cannot make both
    // legs agree on `None`.
    assert_eq!(
        native_view.get_float_list("empty_vector"),
        Some(Vec::new()),
        "native get_float_list reads an empty list as an empty vector"
    );
    assert_eq!(
        native_view.get_string_list("empty_vector"),
        Some(Vec::new()),
        "native get_string_list reads an empty list as an empty vector"
    );
    assert_eq!(
        ctx.config_view_float_list(&handle, "empty_vector").unwrap(),
        native_view.get_float_list("empty_vector"),
        "the WIT float-list getter must match the native one"
    );
    assert_eq!(
        ctx.config_view_string_list(&handle, "empty_vector")
            .unwrap(),
        native_view.get_string_list("empty_vector"),
        "the WIT string-list getter must match the native one"
    );
}

/// AC-N5 / AC-9: a declared key reaches `for-tool` even when the print has no
/// print-wide value for it.
///
/// `filament_density` is a scalar `Option<f64>`, so `to_config_map` omits it
/// entirely when unauthored. A print that authors it only on
/// `tool_config:1:filament_density` therefore has a root view without the key
/// and a tool-1 tier that carries it. Projecting the child through the keys the
/// *root happens to hold* would hide tool 1's density from the module that
/// declared `filament_density`; projecting through the declared list — as
/// `ConfigView::with_scoped_tiers` now does — surfaces it.
#[test]
fn boundary_child_view_keeps_a_key_the_root_never_resolved() {
    use slicer_ir::{ConfigValue, ScopedConfigTiers};

    let mut tiers = ScopedConfigTiers {
        topology: topology(2, 1),
        ..ScopedConfigTiers::default()
    };
    // Tool 1 carries the value; tool 0 exists but authors nothing, and the root
    // view has no value for the key either.
    tiers.tools.insert(0, std::collections::HashMap::new());
    tiers.tools.insert(
        1,
        std::collections::HashMap::from([(
            "filament_density".to_string(),
            ConfigValue::Float(1.27),
        )]),
    );

    let (mut ctx, handle) = scoped_resource(
        // The module declares the key; the print resolves no value for it.
        &["filament_density", "nozzle_diameter"],
        &[("nozzle_diameter", ConfigValue::Float(0.4))],
        &tiers,
    );

    let tool_one = ctx
        .config_view_for_tool(&handle, 1)
        .expect("for-tool must answer for an in-range index")
        .expect("tool 1 carries a child view");
    assert_eq!(
        ctx.config_view_float(&tool_one, "filament_density")
            .expect("typed read"),
        Some(1.27),
        "a declared key authored only on the tool-1 tier must survive into for-tool(1)"
    );

    // Tool 0 has no value of its own, so it stays absent rather than inheriting
    // tool 1's: the tier model is per index, not a print-wide fallback.
    let tool_zero = ctx
        .config_view_for_tool(&handle, 0)
        .expect("for-tool must answer for an in-range index")
        .expect("tool 0 carries a child view");
    assert_eq!(
        ctx.config_view_float(&tool_zero, "filament_density")
            .expect("typed read"),
        None,
        "tool 0 authored no density"
    );
}

/// AC-9 / AC-N5: child views are whitelisted to the caller's own declared keys,
/// and an out-of-range index returns `None`.
///
/// Every tier that is read carries an UNDECLARED sibling key, so the `None`
/// assertions below are falsifiable: a projection that stopped filtering would
/// hand the secret to the child and the assertion would fail. Each child also
/// reads its declared key, which proves the child was projected rather than
/// merely empty (an empty child answers `None` to every key, secrets included).
#[test]
fn boundary_child_views_are_whitelisted_and_out_of_range_is_none() {
    use slicer_ir::ConfigValue;
    use std::collections::HashMap;

    // The module declares `nozzle_diameter` only — not the sibling keys the
    // tool and extruder tiers also carry, so those must never be visible.
    let mut tiers = slicer_ir::ScopedConfigTiers {
        topology: topology(2, 2),
        ..Default::default()
    };
    tiers.tools.insert(
        0,
        HashMap::from([
            ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
            ("secret_tool_key".to_string(), ConfigValue::Float(9.9)),
        ]),
    );
    tiers.tools.insert(
        1,
        HashMap::from([
            ("nozzle_diameter".to_string(), ConfigValue::Float(0.6)),
            ("secret_tool_key".to_string(), ConfigValue::Float(8.8)),
        ]),
    );
    tiers.extruders.insert(
        0,
        HashMap::from([("nozzle_diameter".to_string(), ConfigValue::Float(0.4))]),
    );
    tiers.extruders.insert(
        1,
        HashMap::from([
            ("nozzle_diameter".to_string(), ConfigValue::Float(0.6)),
            ("secret_extruder_key".to_string(), ConfigValue::Float(7.7)),
        ]),
    );

    let (mut ctx, root) = scoped_resource(
        &["nozzle_diameter"],
        &[("nozzle_diameter", ConfigValue::Float(0.4))],
        &tiers,
    );

    let tool_zero = ctx
        .config_view_for_tool(&root, 0)
        .unwrap()
        .expect("tool 0 is modelled");
    assert_eq!(
        ctx.config_view_float(&tool_zero, "nozzle_diameter")
            .unwrap(),
        Some(0.4),
        "tool 0's declared key survives the projection"
    );
    assert_eq!(
        ctx.config_view_float(&tool_zero, "secret_tool_key")
            .unwrap(),
        None,
        "a child view may not widen the caller's declared reads (tool 0)"
    );

    let tool_one = ctx
        .config_view_for_tool(&root, 1)
        .unwrap()
        .expect("tool 1 is modelled");
    assert_eq!(
        ctx.config_view_float(&tool_one, "nozzle_diameter").unwrap(),
        Some(0.6),
        "the per-tool value, not the print-wide default"
    );
    assert_eq!(
        ctx.config_view_float(&tool_one, "secret_tool_key").unwrap(),
        None,
        "a child view may not widen the caller's declared reads (tool 1)"
    );
    // A child is flat: it cannot walk on to another tier.
    assert!(
        ctx.config_view_for_tool(&tool_one, 0).unwrap().is_none(),
        "a child view is flat"
    );
    assert!(ctx
        .config_view_for_extruder(&tool_one, 0)
        .unwrap()
        .is_none());

    let extruder_one = ctx
        .config_view_for_extruder(&root, 1)
        .unwrap()
        .expect("extruder 1 is modelled");
    assert_eq!(
        ctx.config_view_float(&extruder_one, "nozzle_diameter")
            .unwrap(),
        Some(0.6),
        "extruder 1's declared key survives the projection"
    );
    assert_eq!(
        ctx.config_view_float(&extruder_one, "secret_extruder_key")
            .unwrap(),
        None,
        "a child view may not widen the caller's declared reads (extruder 1)"
    );

    // Out of range is `None`, never a fabricated child.
    assert!(ctx.config_view_for_tool(&root, 7).unwrap().is_none());
    assert!(ctx.config_view_for_extruder(&root, 7).unwrap().is_none());
}

/// AC-N5 (packet 18, INV-08): the WIT leg is type-directed and must stay
/// that way — pinned next to the native leg's AC-8 requirement
/// (`scalar_reads_are_type_directed_and_never_read_a_list_element` in
/// `slicer-ir`) so a future change cannot reintroduce the first-element
/// envelope on one leg only.
///
/// The fixture's `machine_max_jerk_x` entry is a two-element numeric list,
/// which `config_value_to_storage` collapses to
/// `ConfigValueStorage::FloatList(vec![9.0, 5.0])`. Every scalar arm — the
/// inherent `config_view_float` helper and the `ct::HostConfigView`
/// `get_float` / `get_int` / `get_string` / `get_bool` trait arms on
/// `HostExecutionContext` — matches the storage variant directly and answers
/// `None` without consulting an element; only the vector accessor returns
/// the whole list.
#[test]
fn boundary_scalar_arms_never_consult_a_list_element() {
    use slicer_ir::ConfigValue;
    use slicer_wasm_host::host::layer::slicer::config::config_types::HostConfigView;
    use slicer_wasm_host::host::ConfigValueStorage;
    use wasmtime::component::Resource;

    // Pin the fixture's storage variant: the two-element list crosses the
    // boundary as a FloatList, not as a scalar.
    let listed = ConfigValue::List(vec![ConfigValue::Float(9.0), ConfigValue::Float(5.0)]);
    match config_value_to_storage(&listed) {
        ConfigValueStorage::FloatList(xs) => assert_eq!(xs, vec![9.0, 5.0]),
        other => panic!("expected FloatList storage, got {other:?}"),
    }

    let tiers = slicer_ir::ScopedConfigTiers::default();
    let (mut ctx, handle) = scoped_resource(
        &["machine_max_jerk_x"],
        &[("machine_max_jerk_x", listed)],
        &tiers,
    );

    // The inherent helper the WIT get-float dispatches through.
    assert_eq!(
        ctx.config_view_float(&handle, "machine_max_jerk_x")
            .unwrap(),
        None,
        "the WIT leg must not read a FloatList as its element 0"
    );
    assert_eq!(
        ctx.config_view_float_list(&handle, "machine_max_jerk_x")
            .unwrap(),
        Some(vec![9.0, 5.0]),
        "the vector accessor returns both elements"
    );

    // The ct::HostConfigView trait arms match the storage variant directly.
    let key = "machine_max_jerk_x".to_string();
    assert_eq!(
        HostConfigView::get_float(&mut ctx, Resource::new_own(handle.rep()), key.clone()).unwrap(),
        None,
        "HostConfigView::get_float must not consult a FloatList element"
    );
    assert_eq!(
        HostConfigView::get_int(&mut ctx, Resource::new_own(handle.rep()), key.clone()).unwrap(),
        None,
        "HostConfigView::get_int must not consult a FloatList element"
    );
    assert_eq!(
        HostConfigView::get_string(&mut ctx, Resource::new_own(handle.rep()), key.clone()).unwrap(),
        None,
        "HostConfigView::get_string must not consult a FloatList element"
    );
    assert_eq!(
        HostConfigView::get_bool(&mut ctx, Resource::new_own(handle.rep()), key).unwrap(),
        None,
        "HostConfigView::get_bool must not consult a FloatList element"
    );
}
