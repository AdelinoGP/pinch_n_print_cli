//! Packet `orca-feature-gaps_41_print-sequence-tool-ordering` AC-1 / AC-N2:
//! print-sequence config surface (`first_layer_print_sequence`,
//! `other_layers_print_sequence`, `other_layers_print_sequence_nums`).
//!
//! The three keys ride `HOST_RUNTIME_KEYS` rows into `ResolvedConfig::extensions`
//! (frozen `RegionMapIR` Postcard layout — no new typed field) and are read
//! through typed `ResolvedConfig` accessors. Entries are non-negative tool
//! indices; a negative entry rejects with a `TypeMismatch`-family error naming
//! the key.

use slicer_ir::resolved_config::{ConfigResolutionError, HOST_RUNTIME_KEYS};
use slicer_ir::{ConfigValue, ResolvedConfig};

fn float_list(values: &[f64]) -> ConfigValue {
    ConfigValue::List(values.iter().copied().map(ConfigValue::Float).collect())
}

#[test]
fn schema_declares_print_sequence_keys() {
    let expected = [
        ("first_layer_print_sequence", "float-list", "0"),
        ("other_layers_print_sequence", "float-list", "0"),
        ("other_layers_print_sequence_nums", "int", "0"),
    ];
    for (key, field_type, default) in expected {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} field type");
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(
            row.denied_scopes,
            [
                "object",
                "layer_range",
                "modifier",
                "paint_semantic",
                "extruder",
                "tool"
            ],
            "{key} is print-wide and denies every sub-print scope"
        );
        assert_eq!(row.vector_scope, slicer_ir::VectorScope::None, "{key} axis");
        assert!(!row.selector, "{key} is not a selector");
        assert!(!row.meta.omit_from_config_block, "{key} emits naturally");
        assert_eq!(row.meta.min, Some(0.0), "{key} lower bound");
    }

    // Defaults are the canonical `{0}` / `{0}` / `0` values.
    let default = ResolvedConfig::default();
    assert_eq!(default.first_layer_print_sequence(), Ok(vec![0]));
    assert_eq!(default.other_layers_print_sequence(), Ok(vec![0]));
    assert_eq!(default.other_layers_print_sequence_nums(), Ok(0));

    // Extension-carrier keys route through `apply_cli_key`'s unknown-key
    // fallback (`Ok(false)` -> extensions) and round-trip exactly through the
    // resolved map and the typed accessors.
    let mut config = ResolvedConfig::default();
    let first = float_list(&[1.0, 0.0]);
    let other = float_list(&[1.0, 0.0]);
    let nums = ConfigValue::Int(2);
    for (key, value) in [
        ("first_layer_print_sequence", &first),
        ("other_layers_print_sequence", &other),
        ("other_layers_print_sequence_nums", &nums),
    ] {
        let applied = config
            .apply_cli_key(key, value)
            .unwrap_or_else(|error| panic!("{key}: extension key must not type-error: {error}"));
        assert!(
            !applied,
            "{key} is an extension key: apply_cli_key must route it to extensions"
        );
        config.extensions.insert(key.to_owned(), value.clone());
    }
    assert_eq!(config.first_layer_print_sequence(), Ok(vec![1, 0]));
    assert_eq!(config.other_layers_print_sequence(), Ok(vec![1, 0]));
    assert_eq!(config.other_layers_print_sequence_nums(), Ok(2));
    let map = config.to_config_map();
    assert_eq!(map.get("first_layer_print_sequence"), Some(&first));
    assert_eq!(map.get("other_layers_print_sequence"), Some(&other));
    assert_eq!(map.get("other_layers_print_sequence_nums"), Some(&nums));

    // Float-list rounding: a non-integral entry rounds to the nearest tool
    // index (DEV-258(a)).
    let mut rounded = ResolvedConfig::default();
    rounded.extensions.insert(
        "other_layers_print_sequence".to_owned(),
        float_list(&[1.6, 0.4]),
    );
    assert_eq!(
        rounded.other_layers_print_sequence(),
        Ok(vec![2, 0]),
        "float-list entries round to tool indices"
    );
}

#[test]
fn negative_sequence_entry_rejected() {
    // AC-N2: negative entries are never tool indices.
    for key in ["first_layer_print_sequence", "other_layers_print_sequence"] {
        let mut config = ResolvedConfig::default();
        config
            .extensions
            .insert(key.to_owned(), float_list(&[-1.0, 0.0]));
        let error = match key {
            "first_layer_print_sequence" => config
                .first_layer_print_sequence()
                .expect_err("negative first-layer entries must reject"),
            "other_layers_print_sequence" => config
                .other_layers_print_sequence()
                .expect_err("negative other-layer entries must reject"),
            other => panic!("unexpected key {other}"),
        };
        match &error {
            ConfigResolutionError::TypeMismatch { key: error_key, .. } => {
                assert_eq!(error_key, key);
            }
            other => panic!("expected a TypeMismatch-family error, got {other:?}"),
        }
        assert!(
            error.to_string().contains(key),
            "the rejection must name the key, got {error}"
        );
    }

    // A negative entry in a scalar spelling is also rejected, and a
    // non-numeric entry (including a bare list) is a TypeMismatch.
    let mut scalar_negative = ResolvedConfig::default();
    scalar_negative.extensions.insert(
        "first_layer_print_sequence".to_owned(),
        ConfigValue::Int(-2),
    );
    assert!(matches!(
        scalar_negative.first_layer_print_sequence(),
        Err(ConfigResolutionError::TypeMismatch { ref key, .. }) if key == "first_layer_print_sequence"
    ));

    let mut wrong_type = ResolvedConfig::default();
    wrong_type.extensions.insert(
        "other_layers_print_sequence".to_owned(),
        ConfigValue::Bool(true),
    );
    assert!(matches!(
        wrong_type.other_layers_print_sequence(),
        Err(ConfigResolutionError::TypeMismatch { ref key, .. }) if key == "other_layers_print_sequence"
    ));

    // The repeat count is a non-negative integer.
    let mut negative_nums = ResolvedConfig::default();
    negative_nums.extensions.insert(
        "other_layers_print_sequence_nums".to_owned(),
        ConfigValue::Int(-1),
    );
    assert!(matches!(
        negative_nums.other_layers_print_sequence_nums(),
        Err(ConfigResolutionError::TypeMismatch { ref key, .. }) if key == "other_layers_print_sequence_nums"
    ));
}
