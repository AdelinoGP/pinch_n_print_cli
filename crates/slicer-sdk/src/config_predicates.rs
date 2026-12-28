//! Cross-module config predicates.
//!
//! A predicate that decides whether one module's output is consumed by another
//! module must be evaluated identically on both sides. These helpers are the
//! single definition for such shared predicates, so a producer cannot skip
//! work that a consumer still reads (or keep doing work nobody reads).

use slicer_ir::slice_ir::ConfigReadError;
use slicer_ir::{ConfigValue, ConfigView};

/// Read a required percent key's raw magnitude without dividing by 100.
///
/// Consumption sites apply their own canonical ratio conversion. Missing and
/// mistyped keys fail through the same `ConfigReadError` path as `require_*`.
pub fn required_percent_magnitude(config: &ConfigView, key: &str) -> Result<f32, ConfigReadError> {
    match config.get(key) {
        Some(ConfigValue::Percent(magnitude)) => Ok(*magnitude as f32),
        _ => Err(ConfigReadError::new(key, "percent")),
    }
}

/// Whether `set_other_flow_ratios && overhang_flow_ratio != 1.0` makes the
/// emitter consume the per-vertex overhang stamps (`GCode::_extrude`'s
/// overhang flow-ratio branch, ticket 142).
///
/// Read leniently: manifests that predate the flow-ratio keys (and fixture
/// `ConfigView`s) omit them, which reads as the canonical inactive default
/// (`false` / `1.0`).
fn overhang_flow_ratio_active(config: &ConfigView) -> bool {
    let enabled = match config.get("set_other_flow_ratios") {
        Some(ConfigValue::Bool(value)) => *value,
        Some(ConfigValue::Int(value)) => *value != 0,
        _ => false,
    };
    if !enabled {
        return false;
    }
    let ratio = match config.get("overhang_flow_ratio") {
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(ConfigValue::String(text)) => text.trim().parse::<f64>().unwrap_or(1.0),
        _ => 1.0,
    };
    ratio != 1.0
}

/// Whether this slice's config makes any consumer read the per-vertex
/// overhang annotations (`overhang_quartile` / `overhang_distance_mm`).
///
/// True when the overhang-classifier speed path is live
/// (`enable_overhang_speed` on and at least one `overhang_{1..4}_4_speed` band
/// non-zero) or when `set_other_flow_ratios && overhang_flow_ratio != 1.0`
/// makes the emitter's `_extrude` flow-ratio block read the stamps. The
/// classifier calls this same helper, so the producer (`classic-perimeters` /
/// `arachne-perimeters`) and the consumer cannot disagree.
///
/// The bands are `float_or_percent` and are host-expanded to absolute values
/// before a module's `ConfigView` is bound, so `require_float` is the same
/// read the classifier has always performed.
pub fn overhang_annotations_consumed(config: &ConfigView) -> Result<bool, ConfigReadError> {
    if overhang_flow_ratio_active(config) {
        return Ok(true);
    }
    if !config.require_bool("enable_overhang_speed")? {
        return Ok(false);
    }
    for key in [
        "overhang_1_4_speed",
        "overhang_2_4_speed",
        "overhang_3_4_speed",
        "overhang_4_4_speed",
    ] {
        if config.require_float(key)? != 0.0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Producer-side variant of [`overhang_annotations_consumed`]: a missing or
/// mistyped key reports "inactive" instead of failing the perimeter call.
///
/// The producer modules declare all five keys, so on the live path the host
/// seeds them into the resolved view and this fallback is unreachable. If it
/// is ever reached, skipping the stamps is safe: the consumer performs its
/// own required read of the same keys and aborts the slice on that same
/// config defect, so no output can be emitted with a reader that expected
/// values the producer did not stamp.
#[must_use]
pub fn overhang_annotations_consumed_or_inactive(config: &ConfigView) -> bool {
    overhang_annotations_consumed(config).unwrap_or(false)
}

/// Whether the overhang fan (`check_overhang_fan` in canonical
/// `GCode::_extrude`) reads the per-vertex overhang distances: true when
/// `enable_overhang_bridge_fan` is on and `overhang_fan_threshold` is not
/// `"0%"`. (The 0% threshold arm only checks `is_external_perimeter(role)` and
/// never looks at a distance.)
pub fn overhang_fan_consumes_distances(config: &ConfigView) -> Result<bool, ConfigReadError> {
    if !config.require_bool("enable_overhang_bridge_fan")? {
        return Ok(false);
    }
    Ok(config.require_string("overhang_fan_threshold")? != "0%")
}

/// Producer-side predicate: stamp overhang distances when either the
/// overhang-classifier speed path reads them or the part-cooling overhang fan
/// does. Mirrors canonical `need_overhang_detection = enable_overhang_speed ||
/// (enable_overhang_bridge_fan && markers)`; missing/mistyped keys report
/// "inactive" on the producer side, as in
/// [`overhang_annotations_consumed_or_inactive`].
#[must_use]
pub fn overhang_distances_consumed_or_inactive(config: &ConfigView) -> bool {
    overhang_annotations_consumed_or_inactive(config)
        || overhang_fan_consumes_distances(config).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{ConfigKey, ConfigValue};
    use std::collections::HashMap;

    fn view(enable: bool, bands: [f64; 4]) -> ConfigView {
        let mut fields = HashMap::new();
        fields.insert(
            ConfigKey::from("enable_overhang_speed"),
            ConfigValue::Bool(enable),
        );
        for (index, value) in bands.into_iter().enumerate() {
            fields.insert(
                ConfigKey::from(format!("overhang_{}_4_speed", index + 1).as_str()),
                ConfigValue::Float(value),
            );
        }
        ConfigView::from_map(fields)
    }

    #[test]
    fn all_zero_bands_are_unconsumed_even_when_enabled() {
        assert!(!overhang_annotations_consumed(&view(true, [0.0; 4])).unwrap());
    }

    #[test]
    fn disabled_switch_is_unconsumed_even_with_nonzero_bands() {
        assert!(!overhang_annotations_consumed(&view(false, [0.0, 0.0, 30.0, 0.0])).unwrap());
    }

    #[test]
    fn any_nonzero_band_with_the_switch_enabled_is_consumed() {
        assert!(overhang_annotations_consumed(&view(true, [0.0, 0.0, 0.0, 30.0])).unwrap());
        assert!(overhang_annotations_consumed(&view(true, [30.0, 0.0, 0.0, 0.0])).unwrap());
    }

    #[test]
    fn negative_zero_counts_as_zero_like_the_classifier_comparison() {
        assert!(!overhang_annotations_consumed(&view(true, [-0.0, 0.0, 0.0, 0.0])).unwrap());
    }

    #[test]
    fn missing_key_is_a_config_error_not_a_silent_skip() {
        assert!(overhang_annotations_consumed(&ConfigView::new()).is_err());
    }

    #[test]
    fn producer_variant_reports_inactive_for_a_missing_key() {
        assert!(!overhang_annotations_consumed_or_inactive(
            &ConfigView::new()
        ));
        assert!(overhang_annotations_consumed_or_inactive(&view(
            true,
            [0.0, 0.0, 30.0, 0.0]
        )));
    }

    fn with_flow_ratio(mut config: ConfigView, gate: bool, ratio: f64) -> ConfigView {
        let mut map = std::collections::HashMap::new();
        for key in config.keys() {
            if let Some(value) = config.get(&key).cloned() {
                map.insert(ConfigKey::from(key.as_str()), value);
            }
        }
        map.insert(
            ConfigKey::from("set_other_flow_ratios"),
            ConfigValue::Bool(gate),
        );
        map.insert(
            ConfigKey::from("overhang_flow_ratio"),
            ConfigValue::Float(ratio),
        );
        config = ConfigView::from_map(map);
        config
    }

    #[test]
    fn overhang_flow_ratio_activates_annotations_when_speed_is_off() {
        let speed_off = with_flow_ratio(view(false, [0.0; 4]), true, 0.5);
        assert!(overhang_annotations_consumed(&speed_off).unwrap());
        assert!(overhang_annotations_consumed_or_inactive(&speed_off));

        // Gate off, ratio 1.0, or only the overhang-ratio keys active with
        // the speed bands non-zero must reflect the speed predicate.
        assert!(!overhang_annotations_consumed(&with_flow_ratio(
            view(false, [0.0; 4]),
            false,
            0.5
        ))
        .unwrap());
        assert!(
            !overhang_annotations_consumed(&with_flow_ratio(view(false, [0.0; 4]), true, 1.0))
                .unwrap()
        );
        assert!(overhang_annotations_consumed(&with_flow_ratio(
            view(true, [0.0, 0.0, 30.0, 0.0]),
            false,
            0.5
        ))
        .unwrap());
    }

    #[test]
    fn required_percent_magnitude_preserves_raw_value_and_type_errors() {
        let mut fields = HashMap::new();
        fields.insert(
            ConfigKey::from("support_interface_flow"),
            ConfigValue::Percent(125.0),
        );
        fields.insert(ConfigKey::from("line_width"), ConfigValue::Float(0.4));
        let config = ConfigView::from_map(fields);

        assert_eq!(
            required_percent_magnitude(&config, "support_interface_flow").unwrap(),
            125.0
        );
        for key in ["missing", "line_width"] {
            let error = required_percent_magnitude(&config, key).unwrap_err();
            assert_eq!(error.key, key);
            assert_eq!(error.expected, "percent");
        }
    }

    fn fan_view(
        enable_speed: bool,
        bands: [f64; 4],
        enable_bridge_fan: bool,
        threshold: &str,
    ) -> ConfigView {
        let base = view(enable_speed, bands);
        let mut map = std::collections::HashMap::new();
        for key in base.keys() {
            if let Some(value) = base.get(&key).cloned() {
                map.insert(ConfigKey::from(key.as_str()), value);
            }
        }
        map.insert(
            ConfigKey::from("enable_overhang_bridge_fan"),
            ConfigValue::Bool(enable_bridge_fan),
        );
        map.insert(
            ConfigKey::from("overhang_fan_threshold"),
            ConfigValue::String(threshold.to_string()),
        );
        ConfigView::from_map(map)
    }

    // Packet 62 AC-12: the fan consumes distances only when enabled and the
    // threshold is non-zero; the combined producer predicate is
    // speed-consumed OR fan-consumed.
    #[test]
    fn overhang_fan_consumes_distances_matches_canonical_need_overhang_detection() {
        let speed_off = [0.0; 4];
        let with_fan = fan_view(false, speed_off, true, "50%");
        assert!(overhang_fan_consumes_distances(&with_fan).unwrap());
        assert!(overhang_distances_consumed_or_inactive(&with_fan));
        assert!(!overhang_annotations_consumed_or_inactive(&with_fan));

        let zero_threshold = fan_view(false, speed_off, true, "0%");
        assert!(!overhang_fan_consumes_distances(&zero_threshold).unwrap());
        assert!(!overhang_distances_consumed_or_inactive(&zero_threshold));

        let disabled_fan = fan_view(false, speed_off, false, "95%");
        assert!(!overhang_fan_consumes_distances(&disabled_fan).unwrap());
        assert!(!overhang_distances_consumed_or_inactive(&disabled_fan));

        let speed_on = fan_view(true, [0.0, 0.0, 0.0, 30.0], false, "0%");
        assert!(!overhang_fan_consumes_distances(&speed_on).unwrap());
        assert!(overhang_distances_consumed_or_inactive(&speed_on));
    }
}
