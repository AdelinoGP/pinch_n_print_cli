//! Packet `orca-feature-gaps_42_slicing-mode-prepass` AC-1 / AC-N1:
//! `slicing_mode` config surface (`regular` / `even_odd` / `close_holes`).
//!
//! The key rides a `HOST_RUNTIME_KEYS` row into `ResolvedConfig::extensions`
//! (frozen `RegionMapIR` Postcard layout — no new typed field) and is read
//! through `ResolvedConfig::slicing_mode()`. Unknown values are rejected
//! strictly with a `TypeMismatch`-family error naming the key.

use slicer_ir::resolved_config::{ConfigResolutionError, HOST_RUNTIME_KEYS};
use slicer_ir::{
    ConfigValue, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SlicingMode,
    SLICING_MODE_VALUES,
};

fn config_with_slicing_mode(raw: &str) -> ResolvedConfig {
    let mut config = ResolvedConfig::default();
    config.extensions.insert(
        "slicing_mode".to_owned(),
        ConfigValue::String(raw.to_owned()),
    );
    config
}

#[test]
fn schema_declares_slicing_mode() {
    let row = HOST_RUNTIME_KEYS
        .iter()
        .find(|row| row.key == "slicing_mode")
        .expect("HOST_RUNTIME_KEYS must declare slicing_mode");
    assert_eq!(row.field_type, "string");
    assert_eq!(row.scope, "print");
    assert_eq!(row.default, Some("regular"));
    assert_eq!(row.meta.wire_type, Some("enum"));
    assert_eq!(row.meta.values, SLICING_MODE_VALUES);
    assert_eq!(
        SLICING_MODE_VALUES,
        ["regular", "even_odd", "close_holes"].as_slice()
    );
    assert!(!row.selector);
    assert!(!row.meta.omit_from_config_block);
    assert_eq!(row.denied_scopes, ["extruder", "tool"]);
    assert_eq!(row.vector_scope, slicer_ir::VectorScope::None);

    // Canonical default and domain round-trip on the enum itself.
    assert_eq!(SlicingMode::default(), SlicingMode::Regular);
    for (mode, spelling) in [
        (SlicingMode::Regular, "regular"),
        (SlicingMode::EvenOdd, "even_odd"),
        (SlicingMode::CloseHoles, "close_holes"),
    ] {
        assert_eq!(mode.as_canonical_str(), spelling);
        assert_eq!(SlicingMode::from_canonical_str(spelling), Some(mode));
    }
    assert_eq!(
        ResolvedConfig::default()
            .slicing_mode()
            .expect("absent slicing_mode defaults to regular"),
        SlicingMode::Regular
    );

    // An extension-carrier key routes through `apply_cli_key`'s unknown-key
    // fallback (`Ok(false)` → extensions) and round-trips exactly through the
    // resolved map and accessor.
    let mut config = ResolvedConfig::default();
    let applied = config
        .apply_cli_key(
            "slicing_mode",
            &ConfigValue::String("close_holes".to_owned()),
        )
        .expect("a string slicing_mode must not raise a type error");
    assert!(
        !applied,
        "slicing_mode is an extension key: apply_cli_key must route it to extensions"
    );
    config.extensions.insert(
        "slicing_mode".to_owned(),
        ConfigValue::String("close_holes".to_owned()),
    );
    assert_eq!(config.slicing_mode(), Ok(SlicingMode::CloseHoles));
    assert_eq!(
        config.to_config_map().get("slicing_mode"),
        Some(&ConfigValue::String("close_holes".to_owned())),
        "close_holes must round-trip through the resolved config map"
    );
    assert_eq!(
        config_with_slicing_mode("even_odd")
            .slicing_mode()
            .expect("even_odd is canonical"),
        SlicingMode::EvenOdd
    );

    // The per-object region-map overlay carries the non-default mode to its
    // own region while the sibling region keeps the default.
    let mut region_map = RegionMapIR::default();
    let default_id = region_map.intern_config(ResolvedConfig::default());
    let close_id = region_map.intern_config(config_with_slicing_mode("close_holes"));
    let regular_target = RegionKey {
        global_layer_index: 0,
        object_id: "object-a".to_owned(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
    let close_holes_target = RegionKey {
        global_layer_index: 0,
        object_id: "object-b".to_owned(),
        region_id: 1,
        variant_chain: Vec::new(),
    };
    region_map.entries.insert(
        regular_target.clone(),
        RegionPlan {
            config: default_id,
            ..Default::default()
        },
    );
    region_map.entries.insert(
        close_holes_target.clone(),
        RegionPlan {
            config: close_id,
            ..Default::default()
        },
    );
    assert_eq!(
        region_map
            .config_for(&regular_target)
            .slicing_mode()
            .expect("default region config"),
        SlicingMode::Regular
    );
    assert_eq!(
        region_map
            .config_for(&close_holes_target)
            .slicing_mode()
            .expect("close_holes region config"),
        SlicingMode::CloseHoles
    );
}

#[test]
fn unknown_slicing_mode_rejected() {
    for bad in ["diagonal", "Regular", "even odd", "evenodd", " close_holes"] {
        assert_eq!(
            SlicingMode::from_canonical_str(bad),
            None,
            "{bad:?} is outside the canonical slicing_mode domain"
        );
        let error = config_with_slicing_mode(bad)
            .slicing_mode()
            .expect_err("an unknown slicing_mode must never fall through to regular");
        match &error {
            ConfigResolutionError::TypeMismatch { key, .. } => {
                assert_eq!(key, "slicing_mode");
            }
            other => panic!("expected a TypeMismatch-family error, got {other:?}"),
        }
        let rendered = error.to_string();
        assert!(
            rendered.contains("slicing_mode"),
            "the rejection must name the key, got {rendered}"
        );
    }

    let mut wrong_type = ResolvedConfig::default();
    wrong_type
        .extensions
        .insert("slicing_mode".to_owned(), ConfigValue::Bool(true));
    let error = wrong_type
        .slicing_mode()
        .expect_err("a non-string slicing_mode must reject");
    assert!(
        matches!(
            error,
            ConfigResolutionError::TypeMismatch { ref key, .. } if key == "slicing_mode"
        ),
        "non-string slicing_mode must be a named TypeMismatch, got {error:?}"
    );

    // Positive control: all three canonical spellings remain accepted.
    for good in SLICING_MODE_VALUES {
        assert!(
            config_with_slicing_mode(good).slicing_mode().is_ok(),
            "{good:?} must resolve"
        );
    }
}
