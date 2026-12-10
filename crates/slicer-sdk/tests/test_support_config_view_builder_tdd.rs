//! TDD tests for ConfigViewBuilder — every `ConfigViewBuilder` setter is
//! covered, including `float_or_percent`.

use slicer_ir::ConfigValue;
use slicer_sdk::test_support::fixtures::ConfigViewBuilder;

#[test]
fn empty_builder_produces_empty_config() {
    let config = ConfigViewBuilder::new().build();
    assert!(config.is_empty());
}

/// Each setter stores its own `ConfigValue` variant under its own key: a
/// setter that writes the wrong variant, or a cross-wired key, fails its row.
#[test]
fn each_setter_stores_its_config_value_variant() {
    let rows: [(
        &str,
        fn(ConfigViewBuilder) -> ConfigViewBuilder,
        ConfigValue,
    ); 10] = [
        (
            "enabled",
            |b| b.bool("enabled", true),
            ConfigValue::Bool(true),
        ),
        (
            "enabled",
            |b| b.bool("enabled", false),
            ConfigValue::Bool(false),
        ),
        ("count", |b| b.int("count", 42), ConfigValue::Int(42)),
        (
            "density",
            |b| b.float("density", 0.15),
            ConfigValue::Float(0.15),
        ),
        (
            "pattern",
            |b| b.string("pattern", "grid"),
            ConfigValue::String("grid".to_string()),
        ),
        (
            "speeds",
            |b| {
                b.list(
                    "speeds",
                    vec![ConfigValue::Float(1.0), ConfigValue::Float(2.0)],
                )
            },
            ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(2.0)]),
        ),
        (
            "empty",
            |b| b.list("empty", vec![]),
            ConfigValue::List(vec![]),
        ),
        (
            "mixed",
            |b| {
                b.list(
                    "mixed",
                    vec![
                        ConfigValue::Int(1),
                        ConfigValue::String("two".to_string()),
                        ConfigValue::Bool(true),
                    ],
                )
            },
            ConfigValue::List(vec![
                ConfigValue::Int(1),
                ConfigValue::String("two".to_string()),
                ConfigValue::Bool(true),
            ]),
        ),
        (
            "first_layer_line_width",
            |b| b.float_or_percent("first_layer_line_width", 50.0, true),
            ConfigValue::FloatOrPercent {
                value: 50.0,
                is_percent: true,
            },
        ),
        (
            "outer_wall_line_width",
            |b| b.float_or_percent("outer_wall_line_width", 0.42, false),
            ConfigValue::FloatOrPercent {
                value: 0.42,
                is_percent: false,
            },
        ),
    ];

    for (key, set, expected) in rows {
        let config = set(ConfigViewBuilder::new()).build();
        assert_eq!(
            config.len(),
            1,
            "setter for key {key:?} must store exactly one entry"
        );
        assert_eq!(
            config.get(key),
            Some(&expected),
            "setter for key {key:?} must store {expected:?}"
        );
    }
}

#[test]
fn chaining_all_variants() {
    let config = ConfigViewBuilder::new()
        .bool("flag", true)
        .int("count", 5)
        .float("ratio", 0.5)
        .string("name", "test")
        .list("items", vec![ConfigValue::Int(1)])
        .build();
    assert_eq!(config.len(), 5);
    assert_eq!(config.get("flag"), Some(&ConfigValue::Bool(true)));
    assert_eq!(config.get("count"), Some(&ConfigValue::Int(5)));
    assert_eq!(config.get("ratio"), Some(&ConfigValue::Float(0.5)));
    assert_eq!(
        config.get("name"),
        Some(&ConfigValue::String("test".to_string()))
    );
    assert_eq!(
        config.get("items"),
        Some(&ConfigValue::List(vec![ConfigValue::Int(1)]))
    );
}

/// A second write to the same key replaces the first, across variants, and
/// leaves no duplicate entry behind.
#[test]
fn last_write_wins_across_variants() {
    let config = ConfigViewBuilder::new().int("x", 1).float("x", 2.0).build();
    assert_eq!(config.get("x"), Some(&ConfigValue::Float(2.0)));
    assert_eq!(config.len(), 1);

    let config = ConfigViewBuilder::new()
        .bool("x", true)
        .string("x", "hello")
        .build();
    assert_eq!(
        config.get("x"),
        Some(&ConfigValue::String("hello".to_string()))
    );
    assert_eq!(config.len(), 1);
}
